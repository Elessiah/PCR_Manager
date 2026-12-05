import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import Sidebar from '../Sidebar';
import { invoke } from '@tauri-apps/api/core';

// Aujourd'hui : 15/05/2026.
function setup(peremption: string, validated: number) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'competence_list':
        return [{ id: 1, libelle: 'Mise sous tension', ordre: 1, description: null, propre_appareil: 1, duree_validite_mois: 36, duree_alerte_mois: 3 }];
      case 'competence_get_for_travailleur':
        return [{ id: 1, travailleur_id: 1, appareil_id: 7, competence_ref_id: 1, date_validation: '2023-01-01', date_peremption: peremption, validated }];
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
            visite_med_ok: true, evaluation_ok: evaluationOk, competences_appareils_ok: true },
        };
      case 'evaluation_dernieres':
        return derniere ? [{ travailleur_id: 1, evaluation_id: 3, date_evaluation: '2026-05-01', non_acquis: ['Item'] }] : [];
      case 'appareil_list':
      case 'verification_list':
      case 'controle_qualite_list':
      case 'competence_list':
      case 'competence_get_for_travailleur':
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

  it('compteur_competenceARenouveler_estComptee', async () => {
    setup('2026-06-01', 1);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(actionsLink().textContent).toBe('Actions1'));
    expect(actionsLink().querySelector('span[class*="text-warn"]')).toBeInTheDocument();
  });

  it('compteur_competenceExpiree_estComptee', async () => {
    setup('2026-01-10', 0);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(actionsLink().textContent).toBe('Actions1'));
    expect(actionsLink().querySelector('span[class*="text-danger"]')).toBeInTheDocument();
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
    setup('2028-01-01', 1);
    renderWithProviders(<Sidebar />, { route: '/' });
    expect(await screen.findByRole('link', { name: /Évaluations/ })).toHaveAttribute('href', '/competences');
  });

  it('compteur_competenceValideLoinDeLEcheance_nAjouteRien', async () => {
    setup('2028-01-01', 1);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(screen.getByRole('link', { name: /travailleurs/i }).textContent).toBe('Travailleurs1'));
    expect(actionsLink().textContent).toBe('Actions0');
  });
});
