import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Routes, Route, useLocation } from 'react-router';
import { invoke } from '@tauri-apps/api/core';
import { render, screen, waitFor, within } from '@testing-library/react';
import { toast } from 'sonner';
import {
  CLE_ETABLISSEMENT_ACTIF, EtablissementActifProvider, resoudreEtablissementActif, useEtablissementActif,
} from '../../../context/EtablissementActifContext';
import EtablissementSelecteur, { nomEtablissement, racineRubrique } from '../EtablissementSelecteur';
import FicheAutreEtablissement from '../../ui/FicheAutreEtablissement';
import SuppressionEtablissementSection, { confirmationAttendue } from '../../../modules/etablissement/SuppressionEtablissementSection';
import type { Etablissement } from '../../../types/domain';

// Lot T : établissement actif (mémorisé), sélecteur, création, garde des fiches et suppression.

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const etab = (id: number, denomination: string) =>
  ({ id, denomination, ville: `Ville ${id}`, siret: null } as unknown as Etablissement);

let liste: Etablissement[];

beforeEach(() => {
  vi.clearAllMocks();
  window.localStorage.clear();
  liste = [etab(1, 'Clinique A'), etab(2, 'Clinique B')];
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === 'etablissement_list') return liste;
    if (cmd === 'etablissement_create') {
      const e = etab(3, String((args as { denomination: string }).denomination));
      liste = [...liste, e];
      return 3;
    }
    if (cmd === 'etablissement_delete') {
      liste = liste.filter(e => e.id !== (args as { id: number }).id);
      return null;
    }
    return null;
  });
});

function Sonde() {
  const { etablissementId } = useEtablissementActif();
  const location = useLocation();
  return <div data-testid="sonde">{`${etablissementId} ${location.pathname}`}</div>;
}

function ActifAvecSelecteur() {
  const { etablissementId, etablissements } = useEtablissementActif();
  return (
    <>
      <EtablissementSelecteur etablissement={etablissements.find(e => e.id === etablissementId)} />
      <Sonde />
    </>
  );
}

function rendre(ui: React.ReactElement, route = '/travailleurs/12') {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[route]}>
        <Routes>
          <Route path="*" element={<EtablissementActifProvider>{ui}</EtablissementActifProvider>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('resoudreEtablissementActif', () => {
  it('choisiExistant_garde', () => {
    expect(resoudreEtablissementActif([etab(1, 'A'), etab(4, 'B')], 4)).toBe(4);
  });
  it('choisiDisparuOuAbsent_premierCree', () => {
    expect(resoudreEtablissementActif([etab(5, 'A'), etab(2, 'B')], 9)).toBe(2);
    expect(resoudreEtablissementActif([etab(5, 'A'), etab(2, 'B')], null)).toBe(2);
  });
  it('listeVide_null', () => {
    expect(resoudreEtablissementActif([], 1)).toBeNull();
  });
});

describe('utilitaires du sélecteur', () => {
  it('nomEtablissement_sansNom_libelleParDefaut', () => {
    expect(nomEtablissement({ denomination: '  ' })).toBe('Établissement sans nom');
    expect(nomEtablissement({ denomination: ' Clinique ' })).toBe('Clinique');
  });
  it('racineRubrique_ficheRameneALaListe', () => {
    expect(racineRubrique('/travailleurs/12')).toBe('/travailleurs');
    expect(racineRubrique('/appareils/3/controles')).toBe('/appareils');
    expect(racineRubrique('/')).toBe('/');
  });
  it('confirmationAttendue_nomOuSupprimer', () => {
    expect(confirmationAttendue(' Clinique A ')).toBe('Clinique A');
    expect(confirmationAttendue('')).toBe('SUPPRIMER');
    expect(confirmationAttendue(null)).toBe('SUPPRIMER');
  });
});

describe('EtablissementSelecteur', () => {
  it('unSeulEtablissement_nomSansListe', async () => {
    liste = [etab(1, 'Clinique A')];
    rendre(<ActifAvecSelecteur />);
    expect(await screen.findByTestId('etablissement-actif-nom')).toHaveTextContent('Clinique A');
    expect(screen.queryByTestId('etablissement-actif')).not.toBeInTheDocument();
  });

  it('etablissementMemorise_restaureAuLancement', async () => {
    window.localStorage.setItem(CLE_ETABLISSEMENT_ACTIF, '2');
    rendre(<ActifAvecSelecteur />);
    expect(await screen.findByTestId('sonde')).toHaveTextContent(/^2 /);
    expect(screen.getByTestId('etablissement-actif')).toHaveValue('2');
  });

  it('etablissementMemoriseSupprime_premierEtablissementEtMemorise', async () => {
    window.localStorage.setItem(CLE_ETABLISSEMENT_ACTIF, '9');
    rendre(<ActifAvecSelecteur />);
    expect(await screen.findByTestId('sonde')).toHaveTextContent(/^1 /);
    await waitFor(() => expect(window.localStorage.getItem(CLE_ETABLISSEMENT_ACTIF)).toBe('1'));
  });

  it('changement_memoriseEtRevientALaRacineDeLaRubrique', async () => {
    const user = userEvent.setup();
    rendre(<ActifAvecSelecteur />);
    const select = await screen.findByTestId('etablissement-actif');
    await user.selectOptions(select, '2');
    expect(screen.getByTestId('sonde')).toHaveTextContent('2 /travailleurs');
    expect(window.localStorage.getItem(CLE_ETABLISSEMENT_ACTIF)).toBe('2');
  });

  it('creation_nomVide_erreurSansAppel', async () => {
    const user = userEvent.setup();
    rendre(<ActifAvecSelecteur />);
    await user.click(await screen.findByRole('button', { name: /Nouvel établissement/ }));
    await user.click(screen.getByRole('button', { name: "Créer l'établissement" }));
    expect(screen.getByText(/La dénomination est obligatoire/)).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith('etablissement_create', expect.anything());
  });

  it('creation_creeEtPasseSurLeNouvelEtablissement', async () => {
    const user = userEvent.setup();
    rendre(<ActifAvecSelecteur />);
    await user.click(await screen.findByRole('button', { name: /Nouvel établissement/ }));
    await user.type(screen.getByLabelText(/Dénomination/), 'Clinique C');
    await user.click(screen.getByRole('button', { name: "Créer l'établissement" }));
    await waitFor(() => expect(screen.getByTestId('sonde')).toHaveTextContent('3 /etablissement'));
    expect(within(screen.getByTestId('etablissement-actif')).getByRole('option', { name: 'Clinique C' })).toBeInTheDocument();
  });

  it('creation_listeNonRelue_resteSurLEtablissementActifEtLeDit', async () => {
    const user = userEvent.setup();
    rendre(<ActifAvecSelecteur />);
    await user.click(await screen.findByRole('button', { name: /Nouvel établissement/ }));
    const normal = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'etablissement_list') throw 'Base occupée';
      return normal(cmd, args as never);
    });
    await user.type(screen.getByLabelText(/Dénomination/), 'Clinique C');
    await user.click(screen.getByRole('button', { name: "Créer l'établissement" }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("n'a pas pu être relue")));
    expect(screen.getByTestId('sonde')).toHaveTextContent('1 /travailleurs/12');
    expect(window.localStorage.getItem(CLE_ETABLISSEMENT_ACTIF)).toBe('1');
  });

  it('listeIndisponible_messageEtReessayer', async () => {
    vi.mocked(invoke).mockRejectedValue('Base fermée');
    rendre(<ActifAvecSelecteur />);
    expect(await screen.findByText('Impossible de charger les établissements.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Réessayer' })).toBeInTheDocument();
  });
});

describe('FicheAutreEtablissement', () => {
  it('passerSurLEtablissementDeLaFiche', async () => {
    const user = userEvent.setup();
    rendre(<><FicheAutreEtablissement etablissementId={2} retour="/travailleurs" libelleRetour="Retour à la liste" /><Sonde /></>);
    expect(await screen.findByText(/appartient à un autre établissement/)).toHaveTextContent('Clinique B');
    await user.click(screen.getByRole('button', { name: 'Passer sur cet établissement' }));
    expect(screen.getByTestId('sonde')).toHaveTextContent(/^2 /);
  });

  it('retourALaListe', async () => {
    const user = userEvent.setup();
    rendre(<><FicheAutreEtablissement etablissementId={2} retour="/travailleurs" libelleRetour="Retour à la liste" /><Sonde /></>);
    await user.click(await screen.findByRole('button', { name: 'Retour à la liste' }));
    expect(screen.getByTestId('sonde')).toHaveTextContent('1 /travailleurs');
  });
});

describe('SuppressionEtablissementSection', () => {
  function Section() {
    const { etablissementId, etablissements } = useEtablissementActif();
    const e = etablissements.find(x => x.id === etablissementId);
    return e ? <SuppressionEtablissementSection etablissement={e} /> : null;
  }

  it('seulEtablissement_pasDeSuppressionRenvoiALaReinitialisation', async () => {
    liste = [etab(1, 'Clinique A')];
    rendre(<Section />, '/etablissement');
    expect(await screen.findByText(/seul établissement de ce poste/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Supprimer cet établissement/ })).not.toBeInTheDocument();
  });

  it('boutonActifSeulementAvecLaDenominationExacte', async () => {
    const user = userEvent.setup();
    rendre(<Section />, '/etablissement');
    await user.click(await screen.findByRole('button', { name: /Supprimer cet établissement/ }));
    const bouton = screen.getByRole('button', { name: 'Supprimer définitivement' });
    expect(bouton).toBeDisabled();
    await user.type(screen.getByLabelText(/Pour confirmer/), 'clinique a');
    expect(bouton).toBeDisabled();
    await user.clear(screen.getByLabelText(/Pour confirmer/));
    await user.type(screen.getByLabelText(/Pour confirmer/), 'Clinique A');
    expect(bouton).toBeEnabled();
  });

  it('suppression_appelleLaCommandeEtPasseSurUnAutreEtablissement', async () => {
    const user = userEvent.setup();
    rendre(<><Section /><Sonde /></>, '/etablissement');
    await user.click(await screen.findByRole('button', { name: /Supprimer cet établissement/ }));
    await user.type(screen.getByLabelText(/Pour confirmer/), 'Clinique A');
    await user.click(screen.getByRole('button', { name: 'Supprimer définitivement' }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith('etablissement_delete', { id: 1, confirmation: 'Clinique A' }));
    await waitFor(() => expect(screen.getByTestId('sonde')).toHaveTextContent(/^2 /));
  });

  it('avertitQueLaSauvegardeContientTousLesEtablissements', async () => {
    const user = userEvent.setup();
    rendre(<Section />, '/etablissement');
    await user.click(await screen.findByRole('button', { name: /Supprimer cet établissement/ }));
    expect(screen.getByRole('alert')).toHaveTextContent(/une sauvegarde contient tous les établissements/);
  });

  it('seulEtablissement_citeLeLienDeReinitialisation', async () => {
    liste = [etab(1, 'Clinique A')];
    rendre(<Section />, '/etablissement');
    expect(await screen.findByText(/Code perdu \? Réinitialiser l'application/)).toBeInTheDocument();
  });

  it('annuler_redonneLeFocusAuBoutonDOuverture', async () => {
    const user = userEvent.setup();
    rendre(<Section />, '/etablissement');
    await user.click(await screen.findByRole('button', { name: /Supprimer cet établissement/ }));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Supprimer cet établissement/ })).toHaveFocus());
  });
});

describe('EtablissementSelecteur, noms', () => {
  it('unSeulEtablissementSansNom_afficheLeNomParDefaut', async () => {
    liste = [etab(1, '  ')];
    rendre(<ActifAvecSelecteur />, '/etablissement');
    expect(await screen.findByTestId('etablissement-actif-nom')).toHaveTextContent('Établissement sans nom');
  });

  it('selecteur_porteLeNomCompletEnInfobulle', async () => {
    liste = [etab(1, 'Un nom très très long de clinique'), etab(2, 'B')];
    rendre(<ActifAvecSelecteur />, '/etablissement');
    expect(await screen.findByTestId('etablissement-actif')).toHaveAttribute('title', 'Un nom très très long de clinique');
  });
});
