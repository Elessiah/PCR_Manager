import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { useQuery } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { VerificationFormModal, ControleInterneRealisationModal } from '../AppareilModals';
import { VtGrilleModal } from '../VtGrilleModal';
import { PanneModal, PreventiveModal } from '../MaintenanceModals';
import { VT_ITEMS } from '../../../lib/vtInterne';
import type { Appareil, ControleQualite, MaintenancePreventive, Panne, VerificationTechnique, VtInterneGrille } from '../../../types/domain';

// Revue data-integrity (hors lot, 08/12/2026) : comme l'habilitation, chaque fenêtre de saisie
// renvoie toute la ligne. Fermée avant la relecture de la liste, elle pouvait être rouverte sur la
// ligne en cache (périmée) et l'enregistrer telle quelle, effaçant la saisie précédente. Elle ne
// se ferme plus qu'une fois la liste relue.

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

/** Relecture de la liste : la première (montage) répond tout de suite, les suivantes attendent. */
let relectures: Array<() => void>;
let lectures: number;
/** Commande de lecture de la liste observée (celle de l'écran, ou de la fenêtre si elle la lit aussi). */
let observee: string;

beforeEach(() => {
  vi.clearAllMocks();
  relectures = [];
  lectures = 0;
  observee = 'liste_observee';
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    if (cmd === observee) {
      lectures += 1;
      if (lectures === 1) return [];
      return new Promise(resolve => relectures.push(() => resolve([])));
    }
    if (cmd.endsWith('_list')) return [];
    return null;
  });
});

/** Liste affichée par l'écran (ex. ['verifications']) : un observateur actif est relu à l'invalidation. */
function Liste({ cle }: { cle: string }) {
  const commande = observee;
  useQuery({ queryKey: [cle, 1], queryFn: () => invoke(commande) });
  return null;
}

async function attendreFermetureApresRelecture(onClose: ReturnType<typeof vi.fn>, commande: string) {
  await waitFor(() => expect(invoke).toHaveBeenCalledWith(commande, expect.anything()));
  await waitFor(() => expect(relectures.length).toBeGreaterThan(0));
  expect(onClose).not.toHaveBeenCalled();
  relectures.forEach(r => r());
  await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
}

const appareil = { id: 1, designation: 'Arceau', lieu_utilisation: 'Bloc', date_mise_en_service: '2020-01-01' } as unknown as Appareil;

describe('Fenêtres de saisie des appareils — fermeture après relecture', () => {
  it('verificationModifiee_fermeeSeulementApresRelectureDesVerifications', async () => {
    const onClose = vi.fn();
    const verification = {
      id: 1, appareil_id: 1, type_: 'triennale_externe', date_realisation: '2025-01-10', realise_par: null,
      organisme: 'Socotec', observations: 'RAS', created_at: '2025-01-10 08:00:00',
    } as VerificationTechnique;
    const user = userEvent.setup();
    renderWithProviders(<><Liste cle="verifications" /><VerificationFormModal appareilId={1} type="triennale_externe" verification={verification} onClose={onClose} /></>);
    await waitFor(() => expect(lectures).toBe(1));

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await attendreFermetureApresRelecture(onClose, 'verification_update');
  });

  it('grilleVtModifiee_fermeeSeulementApresRelectureDesVerifications', async () => {
    observee = 'verification_list';
    const onClose = vi.fn();
    const grille = {
      verification_id: 1, appareil_id: 1, date_realisation: '2025-01-10', intervenant: 'PCR', salle: 'Bloc',
      detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: '2024-01-01',
      reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 2, reglage_mode: 'Graphie',
      dose_1m: 0, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
      items: VT_ITEMS.map((it, k) => ({ id: 10 + k, code: it.code, cotation: 'C', ar_fait_le: null, ar_commentaire: null })),
    } as unknown as VtInterneGrille;
    const user = userEvent.setup();
    renderWithProviders(<><Liste cle="verifications" /><VtGrilleModal appareil={appareil} grille={grille} observations="RAS" onClose={onClose} /></>);
    await waitFor(() => expect(lectures).toBe(1));

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await attendreFermetureApresRelecture(onClose, 'vt_interne_grille_update');
  });

  it('panneModifiee_fermeeSeulementApresRelectureDesPannes', async () => {
    const onClose = vi.fn();
    const panne = { id: 1, appareil_id: 1, type_panne: 'Tube', date_panne: '2025-01-10', constat: 'Arrêt' } as unknown as Panne;
    const user = userEvent.setup();
    renderWithProviders(<><Liste cle="documents" /><PanneModal appareilId={1} panne={panne} onClose={onClose} /></>);
    await waitFor(() => expect(lectures).toBe(1));

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await attendreFermetureApresRelecture(onClose, 'panne_update');
  });

  it('maintenanceModifiee_fermeeSeulementApresRelectureDesMaintenances', async () => {
    const onClose = vi.fn();
    const preventive = { id: 1, appareil_id: 1, date_maintenance: '2025-01-10', constat: 'OK', intervenant: 'GE' } as unknown as MaintenancePreventive;
    const user = userEvent.setup();
    renderWithProviders(<><Liste cle="documents" /><PreventiveModal appareilId={1} preventive={preventive} onClose={onClose} /></>);
    await waitFor(() => expect(lectures).toBe(1));

    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await attendreFermetureApresRelecture(onClose, 'preventive_update');
  });

  it('controleInterneRealise_fermeeSeulementApresRelectureDesControles', async () => {
    observee = 'controle_qualite_list';
    const onClose = vi.fn();
    const controle = {
      id: 5, appareil_id: 1, type_: 'partiel_interne', date_realisation: null, date_echeance: '2025-04-10',
      controle_externe_id: null, organisme: null, realise_par: null, statut: 'planifie', observations: null,
    } as unknown as ControleQualite;
    const user = userEvent.setup();
    renderWithProviders(<><Liste cle="controles" /><ControleInterneRealisationModal controle={controle} libelle="Contrôle qualité partiel interne" onClose={onClose} /></>);
    await waitFor(() => expect(lectures).toBe(1));

    const date = screen.getByLabelText(/Date de réalisation/);
    await user.clear(date);
    await user.type(date, '10/04/2025');
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));

    await attendreFermetureApresRelecture(onClose, 'controle_qualite_update');
  });
});
