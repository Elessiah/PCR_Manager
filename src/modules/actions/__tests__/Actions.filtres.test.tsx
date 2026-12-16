import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useLocation, useNavigate, useNavigationType } from 'react-router';
import { renderWithProviders, screen, fireEvent, within, waitFor } from '../../../test/test-utils';
import Actions from '../Actions';
import { invoke } from '@tauri-apps/api/core';

vi.mock('@tauri-apps/api/core');

// Aujourd'hui : 15/05/2026. Jean : formation RP travailleurs en retard (2023-01-01 + 3 ans),
// visite médicale à prévoir (péremption 2026-06-01), le reste non renseigné ; appareil « Arceau »
// à former (non renseigné) ; établissement absent (numéro et inventaire non renseignés).
function setup() {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'habilitation_get_for_travailleur':
        return {
          id: 1, travailleur_id: 1,
          dosimetrie_passive_date: '2024-01-15', dosimetrie_operationnelle_date: '2024-01-15',
          formation_rp_travailleurs_date: '2023-01-01', formation_rp_patients_date: null,
          visite_medicale_date: '2025-06-01', visite_medicale_date_peremption: '2026-06-01', visite_medicale_duree_mois: 12,
          updated_at: '2025-01-01T00:00:00Z',
          delai_alerte_dosimetrie_passive: null, delai_alerte_dosimetrie_op: null, delai_alerte_formation_rp_trav: null,
          delai_alerte_formation_rp_pat: null, delai_alerte_visite_med: null,
        };
      case 'appareil_list': return [{ id: 7, designation: 'Arceau', etablissement_id: 1 }];
      case 'formation_a_former': return [{ travailleur_id: 1, appareil_id: 7 }];
      case 'evaluation_dernieres': return [];
      case 'etablissement_get': return { id: 1, denomination: 'Clinique', enregistrement_date_echeance: null, irsn_date_echeance: null };
      case 'verification_list':
      case 'controle_qualite_list':
        return [];
      default: return null;
    }
  });
}

function Emplacement() {
  const l = useLocation();
  const navigate = useNavigate();
  return (
    <>
      <div data-testid="emplacement">{`${l.pathname}${l.search}`}</div>
      <button type="button" onClick={() => navigate(-1)}>Précédent</button>
      <button type="button" onClick={() => navigate(1)}>Suivant</button>
    </>
  );
}

const pill = (nom: RegExp) => screen.getByRole('button', { name: nom });
const lignes = () => within(screen.getByRole('table')).getAllByRole('row').slice(1);
const emplacement = () => screen.getByTestId('emplacement').textContent;

/** `toutes` : compteur attendu de « Toutes » une fois tout chargé (9 actions sans filtre de statut). */
async function rendre(route = '/actions', toutes = 9) {
  renderWithProviders(<><Actions /><Emplacement /></>, { route, path: '/actions' });
  // Chargement complet : le compteur « Tout » de la catégorie atteint toutes les actions.
  await waitFor(() => expect(pill(/^Toutes/).textContent).toBe(`Toutes ${toutes}`));
}

describe('Actions — filtres statut et catégorie (lot U)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
    setup();
  });
  afterEach(() => { vi.useRealTimers(); });

  it('filtres_groupesNommesEtBoutonsAriaPressed', async () => {
    await rendre();
    const statut = screen.getByRole('group', { name: 'Statut' });
    const categorie = screen.getByRole('group', { name: 'Catégorie' });
    expect(within(statut).getByRole('button', { name: /^Tout \d/ })).toHaveAttribute('aria-pressed', 'true');
    expect(within(statut).getByRole('button', { name: /^À prévoir/ })).toHaveAttribute('aria-pressed', 'false');
    expect(within(statut).queryByRole('button', { name: /À venir/ })).not.toBeInTheDocument();
    expect(within(categorie).getByRole('button', { name: /^Toutes/ })).toHaveAttribute('aria-pressed', 'true');
    for (const d of ['Travailleurs', 'Appareils', 'Établissement']) {
      expect(within(categorie).getByRole('group', { name: d })).toBeInTheDocument();
    }
    expect(screen.queryByRole('button', { name: 'Réinitialiser les filtres' })).not.toBeInTheDocument();
  });

  it('filtres_combinaison_statutEtCategorie', async () => {
    await rendre();
    fireEvent.click(pill(/^Non renseigné/));
    fireEvent.click(pill(/^Travailleurs/));
    expect(emplacement()).toBe('/actions?statut=non_renseigne&categorie=travailleurs');
    const textes = lignes().map((r) => r.textContent);
    expect(textes.some((t) => t?.includes('À former : Arceau'))).toBe(true);
    expect(textes.some((t) => t?.includes('Formation radioprotection patients'))).toBe(true);
    expect(textes.some((t) => t?.includes('Visite médicale'))).toBe(false);
    expect(textes.some((t) => t?.includes('Inventaire IRSN'))).toBe(false);
    expect(pill(/^Travailleurs/)).toHaveAttribute('aria-pressed', 'true');
  });

  it('filtres_compteurs_suiventLAutreFiltre', async () => {
    await rendre();
    const compte = (nom: RegExp) => Number(/(\d+)$/.exec(pill(nom).textContent ?? '')?.[1]);
    const etabAvant = compte(/^Établissement/);
    expect(etabAvant).toBeGreaterThan(0);
    fireEvent.click(pill(/^En retard/));
    // Aucune échéance de l'établissement n'est en retard : son compteur tombe à 0.
    expect(compte(/^Établissement/)).toBe(0);
    expect(compte(/^Formation RP/)).toBe(1);
    fireEvent.click(pill(/^Établissement/));
    // Les compteurs de statut suivent la catégorie : l'établissement n'a que des non renseignés.
    expect(compte(/^En retard/)).toBe(0);
    expect(compte(/^Non renseigné/)).toBe(etabAvant);
  });

  it('filtres_aucuneCorrespondance_etatVideAvecReinitialisation', async () => {
    await rendre('/actions?statut=en_retard&categorie=etablissement', 1);
    expect(screen.getByText('Aucune action ne correspond aux filtres choisis.')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Aucune action');
    const boutons = screen.getAllByRole('button', { name: 'Réinitialiser les filtres' });
    expect(boutons).toHaveLength(2);
    fireEvent.click(boutons[1]);
    expect(emplacement()).toBe('/actions');
    expect(screen.queryByRole('button', { name: 'Réinitialiser les filtres' })).not.toBeInTheDocument();
  }, 15000);

  it('filtres_adresseInvalide_ignoree', async () => {
    await rendre('/actions?statut=zzz&categorie=autre');
    expect(pill(/^Tout \d/)).toHaveAttribute('aria-pressed', 'true');
    expect(pill(/^Toutes/)).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByRole('button', { name: 'Réinitialiser les filtres' })).not.toBeInTheDocument();
  });

  it('filtres_ancienneValeurAVenir_filtreAPrevoir', async () => {
    renderWithProviders(<><Actions /><Emplacement /></>, { route: '/actions?statut=a_venir', path: '/actions' });
    await waitFor(() => expect(lignes()[0]).toHaveTextContent('Visite médicale'));
    expect(pill(/^À prévoir/)).toHaveAttribute('aria-pressed', 'true');
    expect(lignes()).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('1 action');
  });

  it('filtres_ancienneValeurAVenir_adresseReecriteEnRemplacement', async () => {
    function TypeNavigation() {
      return <div data-testid="type-navigation">{useNavigationType()}</div>;
    }
    renderWithProviders(<><Actions /><Emplacement /><TypeNavigation /></>, { route: '/actions?statut=a_venir&categorie=zzz', path: '/actions' });
    await waitFor(() => expect(emplacement()).toBe('/actions?statut=a_prevoir'));
    expect(pill(/^À prévoir/)).toHaveAttribute('aria-pressed', 'true');
    // Remplacement de l'entrée d'historique, pas d'ajout : le retour arrière ne ramène pas l'ancienne adresse.
    expect(screen.getByTestId('type-navigation').textContent).toBe('REPLACE');
    fireEvent.click(screen.getByRole('button', { name: 'Précédent' }));
    expect(emplacement()).toBe('/actions?statut=a_prevoir');
  });

  it('filtres_retourArriereEtAvant', async () => {
    await rendre();
    fireEvent.click(pill(/^En retard/));
    fireEvent.click(pill(/^Appareils/));
    expect(emplacement()).toBe('/actions?statut=en_retard&categorie=appareils');
    fireEvent.click(screen.getByRole('button', { name: 'Précédent' }));
    expect(emplacement()).toBe('/actions?statut=en_retard');
    expect(pill(/^Toutes/)).toHaveAttribute('aria-pressed', 'true');
    expect(pill(/^En retard/)).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Précédent' }));
    expect(emplacement()).toBe('/actions');
    expect(pill(/^Tout \d/)).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Suivant' }));
    expect(emplacement()).toBe('/actions?statut=en_retard');
  });

  it('filtres_secondClic_statutActifRevientATout', async () => {
    await rendre();
    for (const nom of [/^En retard/, /^À prévoir/, /^Non renseigné/]) {
      fireEvent.click(pill(nom));
      expect(pill(nom)).toHaveAttribute('aria-pressed', 'true');
      fireEvent.click(pill(nom));
      expect(emplacement()).toBe('/actions');
      expect(pill(nom)).toHaveAttribute('aria-pressed', 'false');
      expect(pill(/^Tout \d/)).toHaveAttribute('aria-pressed', 'true');
    }
  });

  it('filtres_secondClic_categorieDomaineEtEtablissementRevientAToutes', async () => {
    await rendre();
    for (const nom of [/^Travailleurs/, /^Appareils/, /^Établissement/, /^Visite médicale/]) {
      fireEvent.click(pill(nom));
      expect(pill(nom)).toHaveAttribute('aria-pressed', 'true');
      expect(pill(/^Toutes/)).toHaveAttribute('aria-pressed', 'false');
      fireEvent.click(pill(nom));
      expect(emplacement()).toBe('/actions');
      expect(pill(nom)).toHaveAttribute('aria-pressed', 'false');
      expect(pill(/^Toutes/)).toHaveAttribute('aria-pressed', 'true');
    }
  });

  it('filtres_secondClic_neTouchePasLAutreFiltre', async () => {
    await rendre();
    fireEvent.click(pill(/^En retard/));
    fireEvent.click(pill(/^Travailleurs/));
    expect(emplacement()).toBe('/actions?statut=en_retard&categorie=travailleurs');
    fireEvent.click(pill(/^Travailleurs/));
    expect(emplacement()).toBe('/actions?statut=en_retard');
    fireEvent.click(pill(/^Appareils/));
    fireEvent.click(pill(/^En retard/));
    expect(emplacement()).toBe('/actions?categorie=appareils');
  });

  it('filtres_boutonsParDefaut_dejaActifs_sansEffetNiHistorique', async () => {
    await rendre();
    fireEvent.click(pill(/^En retard/));
    fireEvent.click(pill(/^Tout \d/));
    expect(emplacement()).toBe('/actions');
    // « Tout » / « Toutes » déjà actifs : rien ne change, aucune entrée d'historique.
    fireEvent.click(pill(/^Tout \d/));
    fireEvent.click(pill(/^Toutes/));
    fireEvent.click(pill(/^Toutes/));
    expect(emplacement()).toBe('/actions');
    expect(pill(/^Tout \d/)).toHaveAttribute('aria-pressed', 'true');
    expect(pill(/^Toutes/)).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Précédent' }));
    expect(emplacement()).toBe('/actions?statut=en_retard');
  });

  it('filtres_reinitialiser_revientATout', async () => {
    await rendre('/actions?statut=a_prevoir&categorie=visite_med', 1);
    fireEvent.click(screen.getByRole('button', { name: 'Réinitialiser les filtres' }));
    expect(emplacement()).toBe('/actions');
    expect(screen.getByText('À former : Arceau')).toBeInTheDocument();
  });

  it('lignes_pastilleDomaineAvecTexte', async () => {
    await rendre();
    const ligne = screen.getByText('À former : Arceau').closest('tr')!;
    const badge = within(ligne).getByTitle('Travailleurs');
    expect(badge).toHaveTextContent('Formation appareil');
    expect((badge.querySelector('[aria-hidden="true"]') as HTMLElement).style.backgroundColor).toBe('var(--dom-travailleurs)');
  });
  it('filtres_etatActif_marqueVisibleSansCouleur', async () => {
    await rendre();
    // Bouton actif : coche (décorative) en plus de la couleur ; inactif : pas de coche.
    expect(pill(/^Tout \d/).querySelector('svg')).not.toBeNull();
    expect(pill(/^À prévoir/).querySelector('svg')).toBeNull();
    fireEvent.click(pill(/^À prévoir/));
    expect(pill(/^À prévoir/).querySelector('svg')).not.toBeNull();
    expect(pill(/^Tout \d/).querySelector('svg')).toBeNull();
  });

  it('filtres_boutonSansResultat_texteAtténuéMaisPresent', async () => {
    await rendre();
    const vide = pill(/^Rapports/);
    expect(vide.textContent).toContain('0');
    expect(vide.className).toContain('text-textMuted');
    expect(pill(/^Travailleurs/).className).not.toContain('text-textMuted');
  });
});
