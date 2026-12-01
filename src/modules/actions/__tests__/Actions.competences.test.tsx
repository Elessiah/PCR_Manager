import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import Actions from '../Actions';
import { invoke } from '@tauri-apps/api/core';

vi.mock('@tauri-apps/api/core');

// Aujourd'hui : 15/05/2026.
const REFS = [
  { id: 1, libelle: 'Culture RP', ordre: 1, description: null, propre_appareil: 0, duree_validite_mois: 36, duree_alerte_mois: 3 },
  { id: 2, libelle: 'Mise sous tension', ordre: 2, description: null, propre_appareil: 1, duree_validite_mois: 12, duree_alerte_mois: 3 },
];

function setup() {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'travailleur_list': return [{ id: 1, nom: 'Dupont', prenom: 'Jean', etablissement_id: 1 }];
      case 'appareil_list': return [{ id: 7, designation: 'Arceau', etablissement_id: 1 }];
      case 'competence_list': return REFS;
      case 'competence_general_get_for_travailleur':
        return [{ id: 1, travailleur_id: 1, competence_ref_id: 1, date_validation: '2023-06-01', date_peremption: '2026-06-01', validated: 1 }];
      case 'competence_get_for_travailleur':
        return [{ id: 2, travailleur_id: 1, appareil_id: 7, competence_ref_id: 2, date_validation: '2025-01-10', date_peremption: '2026-01-10', validated: 0 }];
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
    const ligne = (await screen.findByText('Compétence à renouveler : Culture RP')).closest('tr')!;
    expect(ligne).toHaveTextContent('Jean Dupont');
    expect(ligne).toHaveTextContent('À prévoir');
  });

  it('actions_competenceExpireeParAppareil_afficheUneLigneEnRetardAvecLAppareil', async () => {
    setup();
    renderWithProviders(<Actions />, { route: '/actions' });
    const ligne = (await screen.findByText('Compétence expirée : Mise sous tension (Arceau)')).closest('tr')!;
    await waitFor(() => expect(ligne).toHaveTextContent('En retard'));
  });
});
