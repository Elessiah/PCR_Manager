import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import Actions from '../Actions';
import { invoke } from '@tauri-apps/api/core';

vi.mock('@tauri-apps/api/core');

// Aujourd'hui : 15/05/2026.
const REFS = [
  { id: 1, libelle: 'Culture RP', ordre: 1, description: null, propre_appareil: 1, duree_validite_mois: 36, duree_alerte_mois: 3 },
  { id: 2, libelle: 'Mise sous tension', ordre: 2, description: null, propre_appareil: 1, duree_validite_mois: 12, duree_alerte_mois: 3 },
];

function setup(evaluation?: { ok: boolean; derniere: boolean }) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'habilitation_compute':
        return evaluation
          ? { statut: 'partielle', details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true,
              competences_ok: evaluation.ok, visite_med_ok: true, evaluation_ok: evaluation.ok, competences_appareils_ok: true } }
          : null;
      case 'evaluation_dernieres':
        return evaluation?.derniere ? [{ travailleur_id: 1, evaluation_id: 3, date_evaluation: '2026-05-01', non_acquis: ['Item'] }] : [];
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'appareil_list': return [{ id: 7, designation: 'Arceau', etablissement_id: 1 }];
      case 'competence_list': return REFS;
      case 'competence_get_for_travailleur':
        return [
          { id: 1, travailleur_id: 1, appareil_id: 7, competence_ref_id: 1, date_validation: '2023-06-01', date_peremption: '2026-06-01', validated: 1 },
          { id: 2, travailleur_id: 1, appareil_id: 7, competence_ref_id: 2, date_validation: '2025-01-10', date_peremption: '2026-01-10', validated: 0 },
        ];
      case 'verification_list':
      case 'controle_qualite_list':
        return [];
      default: return null;
    }
  });
}

describe('Actions — échéances des compétences', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('actions_competenceARenouveler_afficheUneLigneAPrevoir', async () => {
    setup();
    renderWithProviders(<Actions />, { route: '/actions' });
    const ligne = (await screen.findByText('Compétence à renouveler : Culture RP (Arceau)')).closest('tr')!;
    expect(ligne).toHaveTextContent('Jean Dupont');
    expect(ligne).toHaveTextContent('À prévoir');
  });

  it('actions_competenceExpireeParAppareil_afficheUneLigneEnRetardAvecLAppareil', async () => {
    setup();
    renderWithProviders(<Actions />, { route: '/actions' });
    const ligne = (await screen.findByText('Compétence expirée : Mise sous tension (Arceau)')).closest('tr')!;
    await waitFor(() => expect(ligne).toHaveTextContent('En retard'));
  });

  it('actions_sansEvaluation_afficheNonEvalueSansEcheance', async () => {
    setup({ ok: false, derniere: false });
    renderWithProviders(<Actions />, { route: '/actions' });
    const ligne = (await screen.findByText('Non évalué')).closest('tr')!;
    expect(ligne).toHaveTextContent('Jean Dupont');
    expect(screen.queryByText('Évaluation à compléter')).not.toBeInTheDocument();
  });

  it('actions_evaluationAvecItemsNonAcquis_afficheEvaluationACompleter', async () => {
    setup({ ok: false, derniere: true });
    renderWithProviders(<Actions />, { route: '/actions' });
    expect(await screen.findByText('Évaluation à compléter')).toBeInTheDocument();
  });

  it('actions_evaluationOk_aucuneLigneEvaluation', async () => {
    setup({ ok: true, derniere: true });
    renderWithProviders(<Actions />, { route: '/actions' });
    await screen.findByText('Compétence expirée : Mise sous tension (Arceau)');
    expect(screen.queryByText('Non évalué')).not.toBeInTheDocument();
    expect(screen.queryByText('Évaluation à compléter')).not.toBeInTheDocument();
  });
});
