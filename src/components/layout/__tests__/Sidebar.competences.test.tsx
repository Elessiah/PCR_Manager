import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import Sidebar from '../Sidebar';
import { invoke } from '@tauri-apps/api/core';

// Aujourd'hui : 15/05/2026.
/** Appareils assignés sans date de formation (lot G) : « À former », sans échéance. */
function setup(aFormer: { travailleur_id: number; appareil_id: number }[]) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'formation_a_former': return aFormer;
      case 'appareil_list':
      case 'verification_list':
      case 'controle_qualite_list':
        return [];
      default: return null;
    }
  });
}

/** Statut d'habilitation et dernières évaluations (lot F) : actions sans échéance (« non renseigné »). */
function setupEvaluation(evaluationOk: boolean, derniere: boolean) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'habilitation_compute':
        return {
          statut: evaluationOk ? 'complete' : 'partielle',
          details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true, competences_ok: evaluationOk,
            visite_med_ok: true, evaluation_ok: evaluationOk, formations_ok: true },
        };
      case 'evaluation_dernieres':
        return derniere ? [{ travailleur_id: 1, evaluation_id: 3, date_evaluation: '2026-05-01', non_acquis: ['Item'] }] : [];
      case 'appareil_list':
      case 'verification_list':
      case 'controle_qualite_list':
      case 'formation_a_former':
        return [];
      default: return null;
    }
  });
}

const actionsLink = () => screen.getByRole('link', { name: /actions/i });

describe('Sidebar — compteur Actions et compétences', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('compteur_appareilAFormer_compteNonRenseigneSansAlerte', async () => {
    setup([{ travailleur_id: 1, appareil_id: 7 }, { travailleur_id: 1, appareil_id: 8 }]);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(actionsLink().textContent).toBe('Actions2'));
    expect(actionsLink().querySelector('span[class*="text-danger"]')).not.toBeInTheDocument();
    expect(actionsLink().querySelector('span[class*="text-warn"]')).not.toBeInTheDocument();
  });

  it('compteur_appareilAFormerTravailleurInconnu_nonCompte', async () => {
    setup([{ travailleur_id: 99, appareil_id: 7 }]);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(screen.getByRole('link', { name: /travailleurs/i }).textContent).toBe('Travailleurs1'));
    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_a_former', { etablissementId: 1 }));
    expect(actionsLink().textContent).toBe('Actions0');
  });

  it('compteur_evaluationManquante_compteeNonRenseignee', async () => {
    setupEvaluation(false, false);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(actionsLink().textContent).toBe('Actions1'));
    expect(actionsLink().querySelector('span[class*="text-danger"]')).not.toBeInTheDocument();
  });

  it('compteur_evaluationAJour_nAjouteRien', async () => {
    setupEvaluation(true, true);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(screen.getByRole('link', { name: /travailleurs/i }).textContent).toBe('Travailleurs1'));
    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_compute', { travailleurId: 1 }));
    expect(actionsLink().textContent).toBe('Actions0');
  });

  it('libelle_entreeCompetences_estEvaluations', async () => {
    setup([]);
    renderWithProviders(<Sidebar />, { route: '/' });
    expect(await screen.findByRole('link', { name: /Évaluations/ })).toHaveAttribute('href', '/evaluations');
  });

  it('compteur_toutFormeSansEvaluationLue_nAjouteRien', async () => {
    setup([]);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(screen.getByRole('link', { name: /travailleurs/i }).textContent).toBe('Travailleurs1'));
    expect(actionsLink().textContent).toBe('Actions0');
  });
});
