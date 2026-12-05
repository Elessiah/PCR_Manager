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

  it('deleteAppareil_succes_invalide_les_caches_formations_habilitation_verifications_et_controles', async () => {
    // La base supprime en cascade affectations et formations : leurs caches doivent suivre.
    vi.mocked(invoke).mockImplementation((command: string) => {
      switch (command) {
        case 'appareil_get': return Promise.resolve(appareil);
        case 'appareil_list': return Promise.resolve([appareil]);
        case 'verification_list':
        case 'controle_qualite_list':
        case 'travailleur_list':
        case 'formation_list_for_appareil': return Promise.resolve([]);
        case 'formation_count_for_appareil': return Promise.resolve(0);
        default: return Promise.resolve(null);
      }
    });
    const invalidate = vi.spyOn(QueryClient.prototype, 'invalidateQueries');
    const user = userEvent.setup();
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });

    await user.click(await screen.findByRole('button', { name: /Supprimer/ }));
    const dialog = screen.getByText(/Cette action est irréversible/).parentElement!;
    await waitFor(() => expect(within(dialog).getByRole('button', { name: 'Supprimer' })).toBeEnabled());
    await user.click(within(dialog).getByRole('button', { name: 'Supprimer' }));

    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('appareil_delete', { id: 1 }));
    await waitFor(() => {
      const keys = invalidate.mock.calls.map(([filters]) => filters?.queryKey?.[0]);
      expect(keys).toEqual(expect.arrayContaining([
        'appareils', 'verifications', 'controles', 'travailleurAppareils', 'formations', 'habilitation', 'habilitationRaw',
      ]));
    });
  });

  describe("confirmation : formations supprimées avec l'appareil (lot G)", () => {
    function mockCompte(compte: () => Promise<unknown>) {
      vi.mocked(invoke).mockImplementation((command: string) => {
        switch (command) {
          case 'appareil_get': return Promise.resolve(appareil);
          case 'appareil_list': return Promise.resolve([appareil]);
          case 'formation_count_for_appareil': return compte();
          case 'verification_list':
          case 'controle_qualite_list':
          case 'travailleur_list':
          case 'formation_list_for_appareil': return Promise.resolve([]);
          default: return Promise.resolve(null);
        }
      });
    }

    async function ouvrirConfirmation() {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await user.click(await screen.findByRole('button', { name: /Supprimer/ }));
      return screen.getByTestId('suppression-formations');
    }

    it('suppression_plusieursFormations_annonceLePluriel', async () => {
      mockCompte(() => Promise.resolve(3));
      const message = await ouvrirConfirmation();
      await waitFor(() => expect(message).toHaveTextContent('3 formations de travailleurs à cet appareil seront aussi supprimées.'));
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_count_for_appareil', { appareilId: 1 });
    });

    it('suppression_uneFormation_annonceLeSingulier', async () => {
      mockCompte(() => Promise.resolve(1));
      const message = await ouvrirConfirmation();
      await waitFor(() => expect(message).toHaveTextContent('1 formation de travailleur à cet appareil sera aussi supprimée.'));
    });

    it('suppression_aucuneFormation_messageAucune', async () => {
      mockCompte(() => Promise.resolve(0));
      const message = await ouvrirConfirmation();
      await waitFor(() => expect(message).toHaveTextContent("Aucune formation de travailleur à cet appareil n'est enregistrée."));
    });

    const boutonConfirmer = () =>
      within(screen.getByText(/Cette action est irréversible/).parentElement!).getByRole('button', { name: 'Supprimer' });

    it('suppression_comptageEnCours_confirmationDesactivee', async () => {
      mockCompte(() => new Promise(() => {}));
      const message = await ouvrirConfirmation();
      expect(message).toHaveTextContent('Calcul des formations concernées…');
      expect(boutonConfirmer()).toBeDisabled();
    });

    it('suppression_comptageConnu_confirmationActivee', async () => {
      mockCompte(() => Promise.resolve(2));
      await ouvrirConfirmation();
      await waitFor(() => expect(boutonConfirmer()).toBeEnabled());
    });

    it('suppression_comptageEnErreur_confirmationActivee', async () => {
      mockCompte(() => Promise.reject('erreur'));
      await ouvrirConfirmation();
      await waitFor(() => expect(boutonConfirmer()).toBeEnabled());
    });

    it('suppression_comptageEnErreur_messageGenerique', async () => {
      mockCompte(() => Promise.reject('erreur'));
      const message = await ouvrirConfirmation();
      await waitFor(() => expect(message).toHaveTextContent('Les formations des travailleurs à cet appareil seront aussi supprimées.'));
    });

    it('suppression_reouverture_nAffichePasLAncienComptage', async () => {
      let appels = 0;
      mockCompte(() => (++appels === 1 ? Promise.resolve(3) : new Promise(() => {})));
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await user.click(await screen.findByRole('button', { name: /Supprimer/ }));
      await waitFor(() => expect(screen.getByTestId('suppression-formations')).toHaveTextContent('3 formations'));
      await user.keyboard('{Escape}');
      await user.click(screen.getByRole('button', { name: /Supprimer/ }));

      expect(screen.getByTestId('suppression-formations')).toHaveTextContent('Calcul des formations concernées…');
      expect(boutonConfirmer()).toBeDisabled();
    });
  });
});
