import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, fireEvent } from '../../../test/test-utils';
import Actions from '../Actions';
import { invoke } from '@tauri-apps/api/core';

vi.mock('@tauri-apps/api/core');

// Aujourd'hui : 15/05/2026.
function setup(evaluation?: { ok: boolean; derniere: boolean }, aFormer = [{ travailleur_id: 1, appareil_id: 7 }]) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'habilitation_compute':
        return evaluation
          ? { statut: 'partielle', details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true,
              competences_ok: evaluation.ok, visite_med_ok: true, evaluation_ok: evaluation.ok, formations_ok: aFormer.length === 0 } }
          : null;
      case 'evaluation_dernieres':
        return evaluation?.derniere ? [{ travailleur_id: 1, evaluation_id: 3, date_evaluation: '2026-05-01', non_acquis: ['Item'] }] : [];
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'appareil_list': return [{ id: 7, designation: 'Arceau', etablissement_id: 1 }];
      case 'formation_a_former': return aFormer;
      case 'verification_list':
      case 'controle_qualite_list':
        return [];
      default: return null;
    }
  });
}

describe('Actions — formation aux appareils (lot G) et évaluations (lot F)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('actions_appareilAFormer_afficheUneLigneAFormerSansEcheance', async () => {
    setup();
    renderWithProviders(<Actions />, { route: '/actions' });
    const ligne = (await screen.findByText('À former : Arceau')).closest('tr')!;
    expect(ligne).toHaveTextContent('Jean Dupont');
    expect(ligne).toHaveTextContent('Formation appareil');
    expect(ligne).not.toHaveTextContent('En retard');
    expect(ligne).not.toHaveTextContent('À prévoir');
  });

  it('actions_appareilAFormerInconnu_libelleParDefaut', async () => {
    setup(undefined, [{ travailleur_id: 1, appareil_id: 99 }]);
    renderWithProviders(<Actions />, { route: '/actions' });
    expect(await screen.findByText('À former : (sans désignation)')).toBeInTheDocument();
  });

  it('actions_filtreFormationAppareils_neGardeQueLesFormations', async () => {
    setup({ ok: false, derniere: false });
    renderWithProviders(<Actions />, { route: '/actions' });
    await screen.findByText('À former : Arceau');
    await screen.findByText('Non évalué');
    fireEvent.click(screen.getByRole('button', { name: /Formation appareils/ }));
    expect(screen.getByText('À former : Arceau')).toBeInTheDocument();
    expect(screen.queryByText('Non évalué')).not.toBeInTheDocument();
  });

  it('actions_filtreEvaluations_neGardeQueLesEvaluations', async () => {
    setup({ ok: false, derniere: false });
    renderWithProviders(<Actions />, { route: '/actions' });
    await screen.findByText('À former : Arceau');
    fireEvent.click(screen.getByRole('button', { name: /^Évaluations/ }));
    expect(await screen.findByText('Non évalué')).toBeInTheDocument();
    expect(screen.queryByText('À former : Arceau')).not.toBeInTheDocument();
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
    await screen.findByText('À former : Arceau');
    expect(screen.queryByText('Non évalué')).not.toBeInTheDocument();
    expect(screen.queryByText('Évaluation à compléter')).not.toBeInTheDocument();
  });
});
