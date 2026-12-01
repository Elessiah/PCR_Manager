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
        return [{ id: 1, libelle: 'Culture RP', ordre: 1, description: null, propre_appareil: 0, duree_validite_mois: 36, duree_alerte_mois: 3 }];
      case 'competence_general_get_for_travailleur':
        return [{ id: 1, travailleur_id: 1, competence_ref_id: 1, date_validation: '2023-01-01', date_peremption: peremption, validated }];
      case 'appareil_list':
      case 'verification_list':
      case 'controle_qualite_list':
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

  it('compteur_competenceValideLoinDeLEcheance_nAjouteRien', async () => {
    setup('2028-01-01', 1);
    renderWithProviders(<Sidebar />, { route: '/' });
    await waitFor(() => expect(screen.getByRole('link', { name: /travailleurs/i }).textContent).toBe('Travailleurs1'));
    expect(actionsLink().textContent).toBe('Actions0');
  });
});
