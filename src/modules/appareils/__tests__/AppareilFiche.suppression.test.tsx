import { describe, it, expect, vi, afterEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import AppareilFiche from '../AppareilFiche';
import { renderWithProviders } from '../../../test/test-utils';
import type { Appareil } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');

const appareil: Appareil = {
  id: 1, etablissement_id: 1, designation: 'Arceau', marque: null, modele: null, numero_serie: null,
  type_: null, annee_mise_en_service: null, lieu_utilisation: null, utilisation_partagee: 0,
  tension_nominale_kv: null, intensite_maximale_ma: null,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z',
};

describe('AppareilFiche — suppression', () => {
  afterEach(() => { vi.restoreAllMocks(); });

  it('deleteAppareil_succes_invalide_les_caches_competences_habilitation_verifications_et_controles', async () => {
    // La base supprime en cascade liens, affectations et validations : leurs caches doivent suivre.
    vi.mocked(invoke).mockImplementation((command: string) => {
      switch (command) {
        case 'appareil_get': return Promise.resolve(appareil);
        case 'appareil_list': return Promise.resolve([appareil]);
        case 'verification_list':
        case 'controle_qualite_list':
        case 'competence_list':
        case 'appareil_competence_list': return Promise.resolve([]);
        default: return Promise.resolve(null);
      }
    });
    const invalidate = vi.spyOn(QueryClient.prototype, 'invalidateQueries');
    const user = userEvent.setup();
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });

    await user.click(await screen.findByRole('button', { name: /Supprimer/ }));
    const dialog = screen.getByText(/Cette action est irréversible/).parentElement!;
    await user.click(within(dialog).getByRole('button', { name: 'Supprimer' }));

    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('appareil_delete', { id: 1 }));
    await waitFor(() => {
      const keys = invalidate.mock.calls.map(([filters]) => filters?.queryKey?.[0]);
      expect(keys).toEqual(expect.arrayContaining([
        'appareils', 'verifications', 'controles', 'appareilCompetenceLinks', 'appareilCompetences', 'travailleurAppareils',
        'competence', 'competenceGeneral', 'habilitation', 'habilitationRaw',
      ]));
    });
  });
});
