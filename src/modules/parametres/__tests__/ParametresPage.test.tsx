import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import ParametresPage, { texteDerniereSauvegarde } from '../ParametresPage';
import type { EtatSauvegarde, MethodesConnexion } from '../../../lib/api';

const SAUVEGARDE_RECENTE: EtatSauvegarde = { derniere_sauvegarde: '2026-12-10', jours: 5, modifications: 3, rappel: false };

const preparer = (methodes: Partial<MethodesConnexion>, sauvegarde: EtatSauvegarde = SAUVEGARDE_RECENTE) => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === 'methodes_connexion') return { hello: false, totp: false, hello_disponible: true, tpm_disponible: true, ...methodes };
    if (cmd === 'sauvegarde_etat') return sauvegarde;
    if (cmd === 'session_check') return { authenticated: true };
    return undefined;
  });
};
const appels = (nom: string) => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === nom);

describe('texteDerniereSauvegarde', () => {
  it('texteDerniereSauvegarde_aucune_afficheAucune', () => {
    expect(texteDerniereSauvegarde({ derniere_sauvegarde: null, jours: null, modifications: 0, rappel: true }))
      .toBe('Dernière sauvegarde : aucune');
  });
  it('texteDerniereSauvegarde_aujourdhui_afficheAujourdhui', () => {
    expect(texteDerniereSauvegarde({ ...SAUVEGARDE_RECENTE, jours: 0 }))
      .toBe("Dernière sauvegarde : aujourd'hui (10/12/2026)");
  });
  it('texteDerniereSauvegarde_unJour_singulier', () => {
    expect(texteDerniereSauvegarde({ ...SAUVEGARDE_RECENTE, jours: 1 }))
      .toBe('Dernière sauvegarde : il y a 1 jour (10/12/2026)');
  });
  it('texteDerniereSauvegarde_plusieursJours_pluriel', () => {
    expect(texteDerniereSauvegarde(SAUVEGARDE_RECENTE))
      .toBe('Dernière sauvegarde : il y a 5 jours (10/12/2026)');
  });
});

describe('ParametresPage', () => {
  it('ParametresPage_seuleMethodeHello_retirerDesactive', async () => {
    preparer({ hello: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByRole('button', { name: 'Retirer' })).toBeDisabled();
    expect(screen.getByText(/La dernière méthode active ne peut pas être retirée/)).toBeInTheDocument();
  });

  it('ParametresPage_retirerTotp_confirmeParHelloPuisRetire', async () => {
    preparer({ hello: true, totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    const retirer = await screen.findAllByRole('button', { name: 'Retirer' });
    await user.click(retirer[1]);
    await user.click(screen.getByRole('button', { name: 'Confirmer avec Windows Hello' }));
    await waitFor(() => expect(appels('totp_revoke')).toHaveLength(1));
    expect(appels('connexion_confirmer')[0][1]).toEqual({ methode: 'hello', code: null });
  });

  it('ParametresPage_confirmationTotpRefusee_afficheErreurSansRetirer', async () => {
    preparer({ hello: true, totp: true });
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'methodes_connexion') return { hello: true, totp: true, hello_disponible: true, tpm_disponible: true };
      if (cmd === 'sauvegarde_etat') return SAUVEGARDE_RECENTE;
      if (cmd === 'connexion_confirmer') throw 'Code TOTP invalide';
      return undefined;
    });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click((await screen.findAllByRole('button', { name: 'Retirer' }))[0]);
    fireEvent.change(screen.getByLabelText('Code TOTP à 6 chiffres'), { target: { value: '123456' } });
    expect(await screen.findByRole('alert')).toHaveTextContent(/Code incorrect ou expiré/);
    expect(appels('hello_retirer')).toHaveLength(0);
  });

  it('ParametresPage_ajouterHelloDepuisTotp_confirmeParCodePuisActive', async () => {
    preparer({ totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Activer' }));
    fireEvent.change(screen.getByLabelText('Code TOTP à 6 chiffres'), { target: { value: '654321' } });
    await waitFor(() => expect(appels('hello_activer')).toHaveLength(1));
    expect(appels('connexion_confirmer')[0][1]).toEqual({ methode: 'totp', code: '654321' });
  });

  it('ParametresPage_rappelNecessaire_afficheAvertissement', async () => {
    preparer({ hello: true }, { derniere_sauvegarde: null, jours: null, modifications: 0, rappel: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText('Dernière sauvegarde : aucune')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/Pensez à faire une sauvegarde chiffrée/);
  });

  it('ParametresPage_sauvegardeRecente_sansAvertissement', async () => {
    preparer({ hello: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText(/il y a 5 jours/)).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});
