import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useState } from 'react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { ModalShell } from '../AppareilModals';
import VerificationTechniqueCard from '../VerificationsTechniques';
import { EditionSectionsProvider } from '../../../components/ui/EditionSection';
import DelaisAppareilsSection from '../../etablissement/DelaisAppareilsSection';
import type { Appareil, VerificationTechnique, VtInterneGrille } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async () => null);
});

function Declencheur({ dirty }: { dirty?: boolean }) {
  const [ouvert, setOuvert] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOuvert(true)}>Ouvrir</button>
      {ouvert && (
        <ModalShell title="Fenêtre" onClose={() => setOuvert(false)} dirty={dirty}>
          <input aria-label="Champ" autoFocus />
        </ModalShell>
      )}
    </>
  );
}

describe('ModalShell', () => {
  it('ModalShell_fermeture_rendLeFocusAuBoutonQuiLAOuverte', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Declencheur />);
    await user.click(screen.getByRole('button', { name: 'Ouvrir' }));
    expect(screen.getByLabelText('Champ')).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'Fermer' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Ouvrir' })).toHaveFocus());
  });

  it('ModalShell_clicSurLeFond_ferme', async () => {
    const user = userEvent.setup();
    const { container } = renderWithProviders(<Declencheur />);
    await user.click(screen.getByRole('button', { name: 'Ouvrir' }));
    await user.click(container.querySelector('.fixed.inset-0') as HTMLElement);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('ModalShell_saisieEnCours_clicSurLeFondNeFermePas_croixFerme', async () => {
    const user = userEvent.setup();
    const { container } = renderWithProviders(<Declencheur dirty />);
    await user.click(screen.getByRole('button', { name: 'Ouvrir' }));
    await user.click(container.querySelector('.fixed.inset-0') as HTMLElement);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Fermer' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

const appareil = { id: 1, designation: 'Arceau', lieu_utilisation: 'Bloc', date_mise_en_service: '2020-01-01' } as unknown as Appareil;
const verif = (id: number, date: string): VerificationTechnique => ({
  id, appareil_id: 1, type_: 'annuelle_interne', date_realisation: date, date_echeance: date, realise_par: 'PCR', organisme: null, observations: null,
} as unknown as VerificationTechnique);
const grilleAr = (verificationId: number, itemId: number): VtInterneGrille => ({
  verification_id: verificationId, appareil_id: 1, date_realisation: '2025-01-01', intervenant: 'PCR', salle: 'Bloc',
  detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: '2024-01-01',
  reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 2, reglage_mode: 'Graphie',
  dose_1m: 0, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
  items: [{ id: itemId, code: 'affichages', cotation: 'AR', ar_fait_le: null, ar_commentaire: null }],
} as unknown as VtInterneGrille);

describe('VerificationTechniqueCard — historique', () => {
  it('carte_seuleLaDerniereVerification_sonARResteOuvert', () => {
    renderWithProviders(
      <VerificationTechniqueCard
        appareil={appareil}
        type="annuelle_interne"
        echeances={[]}
        verifications={[verif(1, '2024-01-10'), verif(2, '2025-01-10')]}
        grilles={[grilleAr(1, 11), grilleAr(2, 12)]}
        documents={[]}
      />,
    );
    // Décision du 07/12/2026 : la carte ne montre que la dernière vérification (son « À réaliser »
    // reste ouvert) ; l'ancienne, close par la plus récente, est dans l'onglet « Historique ».
    const lignes = screen.getAllByText(/À réaliser :/);
    expect(lignes).toHaveLength(1);
    expect(lignes[0]).toHaveTextContent('non marqué fait');
    expect(screen.queryByText(/clôturé par une vérification technique interne plus récente/)).toBeNull();
    expect(screen.getByTestId('lien-historique')).toHaveTextContent("Voir tout l'historique (1 plus ancienne)");
  });

  it('historique_VTAGrilleAvecObservations_observationsAffichees', () => {
    const v = { ...verif(1, '2025-01-10'), observations: "Réalisé par (saisi sur ce poste avant l'import de la grille) : M. Martin" };
    renderWithProviders(
      <VerificationTechniqueCard appareil={appareil} type="annuelle_interne" echeances={[]} verifications={[v]} grilles={[grilleAr(1, 11)]} documents={[]} />,
    );

    expect(screen.getByTestId('vt-observations')).toHaveTextContent("Observations : Réalisé par (saisi sur ce poste avant l'import de la grille) : M. Martin");
  });

  it('historique_saisieSimpleAvecObservations_pasDeLigneObservations', () => {
    const v = { ...verif(1, '2025-01-10'), observations: 'RAS' };
    renderWithProviders(
      <VerificationTechniqueCard appareil={appareil} type="annuelle_interne" echeances={[]} verifications={[v]} grilles={[]} documents={[]} />,
    );

    expect(screen.queryByTestId('vt-observations')).toBeNull();
  });

  it('carte_regionNommee_parLeTitreDeLaVerification', () => {
    renderWithProviders(
      <VerificationTechniqueCard appareil={appareil} type="triennale_externe" echeances={[]} verifications={[]} grilles={[]} documents={[]} />,
    );
    expect(screen.getByRole('region', { name: 'Vérification technique externe' })).toBeInTheDocument();
  });
});

describe('DelaisAppareilsSection — focus', () => {
  it('modifierLesRappels_donneLeFocusAuPremierChamp_etLeRendAuBoutonALAnnulation', async () => {
    const user = userEvent.setup();
    renderWithProviders(<EditionSectionsProvider><DelaisAppareilsSection /></EditionSectionsProvider>);
    await user.click(screen.getByRole('button', { name: 'Modifier — Rappels des appareils' }));
    await waitFor(() => expect(document.getElementById('delai-appareil-controle_qualite')).toHaveFocus());
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Modifier — Rappels des appareils' })).toHaveFocus());
  });
});
