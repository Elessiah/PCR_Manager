import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import VerificationTechniqueCard from '../VerificationsTechniques';
import { VT_ITEMS } from '../../../lib/vtInterne';
import type { Appareil, VerificationTechnique, VtInterneGrille } from '../../../types/domain';

// Revue data-integrity cycle 4 : les observations d'une VT interne à grille (notes ajoutées par
// un import comprises) se corrigent depuis « Modifier ».

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async (cmd: string) => (cmd.endsWith('_list') ? [] : null));
});

const NOTE = "Autre saisie de cette vérification (import d'une sauvegarde) — Organisme : Socotec";
const appareil = { id: 1, designation: 'Arceau', lieu_utilisation: 'Bloc', date_mise_en_service: '2020-01-01' } as unknown as Appareil;
const verification = {
  id: 1, appareil_id: 1, type_: 'annuelle_interne', date_realisation: '2025-01-10', realise_par: 'PCR', organisme: null,
  observations: `RAS\n\n${NOTE}`, created_at: '2025-01-10 08:00:00',
} as VerificationTechnique;
const grille = {
  verification_id: 1, appareil_id: 1, date_realisation: '2025-01-10', intervenant: 'PCR', salle: 'Bloc',
  detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: '2024-01-01',
  reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 2, reglage_mode: 'Graphie',
  dose_1m: 0, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
  items: VT_ITEMS.map((it, k) => ({ id: 10 + k, code: it.code, cotation: 'C', ar_fait_le: null, ar_commentaire: null })),
} as unknown as VtInterneGrille;

function ouvrirModification() {
  renderWithProviders(
    <VerificationTechniqueCard appareil={appareil} type="annuelle_interne" echeances={[]} verifications={[verification]} grilles={[grille]} documents={[]} />,
  );
  return userEvent.setup();
}

describe('VtGrilleModal — observations', () => {
  it('modifier_VTAGrille_observationsPreRemplies', async () => {
    const user = ouvrirModification();

    await user.click(screen.getByRole('button', { name: /^Modifier :/ }));

    expect(screen.getByLabelText('Observations')).toHaveValue(`RAS\n\n${NOTE}`);
  });

  it('modifier_noteRetiree_observationsEnvoyees', async () => {
    const user = ouvrirModification();
    await user.click(screen.getByRole('button', { name: /^Modifier :/ }));
    await user.clear(screen.getByLabelText('Observations'));
    await user.type(screen.getByLabelText('Observations'), 'RAS');

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await waitFor(() => expect(invoke).toHaveBeenCalledWith('vt_interne_grille_update', expect.objectContaining({ verificationId: 1, observations: 'RAS' })));
  });

  it('modifier_observationsTropLongues_erreurEtRienEnvoye', async () => {
    const user = ouvrirModification();
    await user.click(screen.getByRole('button', { name: /^Modifier :/ }));
    await user.clear(screen.getByLabelText('Observations'));
    await user.click(screen.getByLabelText('Observations'));
    await user.paste('x'.repeat(2001));

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    expect(await screen.findByText('Les observations : 2000 caractères au maximum.')).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith('vt_interne_grille_update', expect.anything());
  });
});

// Revue data-integrity cycle 5 : longueur comptée en caractères (points de code), comme Rust.
describe('VtGrilleModal — observations (cycle 5)', () => {
  it('modifier_observationsAvecEmojiSousLimiteEnPointsDeCode_envoyees', async () => {
    const user = ouvrirModification();
    await user.click(screen.getByRole('button', { name: /^Modifier :/ }));
    await user.clear(screen.getByLabelText('Observations'));
    await user.click(screen.getByLabelText('Observations'));
    await user.paste(`${'x'.repeat(1990)}😀😀😀😀😀😀`);

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await waitFor(() => expect(invoke).toHaveBeenCalledWith('vt_interne_grille_update', expect.objectContaining({ verificationId: 1 })));
    expect(screen.queryByText('Les observations : 2000 caractères au maximum.')).not.toBeInTheDocument();
  });
});
