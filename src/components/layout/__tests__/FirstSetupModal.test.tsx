import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import FirstSetupModal from '../FirstSetupModal';
import { invoke } from '@tauri-apps/api/core';

const emptyEtab = {
  id: 1,
  denomination: '',
  statut_juridique: null,
  siret: null,
  adresse: null,
  code_postal: null,
  ville: null,
  telephone: null,
  email: null,
  site_internet: null,
  kbis_chemin: null,
  created_at: '2020-01-01',
  updated_at: '2024-01-01',
};

function mockBackend(update: () => unknown = () => undefined) {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === 'etablissement_get') return emptyEtab;
    if (cmd === 'etablissement_update') return update();
    return undefined;
  });
}

const updateCalls = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'etablissement_update');

describe('FirstSetupModal', () => {
  it('affiche des exemples pour guider la saisie et place le focus sur la dénomination', async () => {
    mockBackend();
    renderWithProviders(<FirstSetupModal />);
    const denom = await screen.findByLabelText(/Dénomination/);
    expect(document.activeElement).toBe(denom);
    expect(screen.getByText(/Ex\. 732 829 320 00074/)).toBeInTheDocument();
    expect(screen.getByText(/Ex\. 75015/)).toBeInTheDocument();
    expect(screen.getByText(/Ex\. 04 72 12 34 56/)).toBeInTheDocument();
    expect(screen.getByText(/Ex\. contact@clinique-saint-louis\.fr/)).toBeInTheDocument();
  });

  it('refuse un envoi sans dénomination avec un message explicite', async () => {
    mockBackend();
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.click(await screen.findByRole('button', { name: 'Enregistrer et continuer' }));
    expect(await screen.findByText(/La dénomination est obligatoire/)).toBeInTheDocument();
    expect(updateCalls()).toHaveLength(0);
  });

  it('signale un SIRET et un téléphone invalides sous les champs concernés', async () => {
    mockBackend();
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.type(await screen.findByLabelText(/Dénomination/), 'Clinique du Parc');
    await user.type(screen.getByLabelText('Numéro SIRET'), '12345678901234');
    await user.type(screen.getByLabelText('Téléphone'), '06 12');
    await user.click(screen.getByRole('button', { name: 'Enregistrer et continuer' }));

    expect(await screen.findByText(/clé de contrôle incorrecte/)).toBeInTheDocument();
    expect(screen.getByText(/10 chiffres attendus/)).toBeInTheDocument();
    expect(updateCalls()).toHaveLength(0);
    expect(document.activeElement).toBe(screen.getByLabelText('Numéro SIRET'));
  });

  it('SIRET à 11 chiffres : nombre de chiffres saisis indiqué, aucun envoi', async () => {
    mockBackend();
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.type(await screen.findByLabelText(/Dénomination/), 'Clinique du Parc');
    await user.type(screen.getByLabelText('Numéro SIRET'), '732 829 320 00');
    await user.click(screen.getByRole('button', { name: 'Enregistrer et continuer' }));
    expect(await screen.findByText(/exactement 14 chiffres .* — 11 saisis\./)).toBeInTheDocument();
    expect(updateCalls()).toHaveLength(0);
  });

  it('normalise les valeurs avant envoi', async () => {
    mockBackend();
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.type(await screen.findByLabelText(/Dénomination/), '  Clinique du Parc ');
    await user.type(screen.getByLabelText('Numéro SIRET'), '732 829 320 00074');
    await user.type(screen.getByLabelText('Code postal'), '69003');
    await user.type(screen.getByLabelText('Téléphone'), '+33472123456');
    await user.type(screen.getByLabelText('Email'), 'Contact@Clinique.fr');
    await user.click(screen.getByRole('button', { name: 'Enregistrer et continuer' }));

    await waitFor(() => expect(updateCalls()).toHaveLength(1));
    expect(updateCalls()[0][1]).toMatchObject({
      denomination: 'Clinique du Parc',
      siret: '73282932000074',
      codePostal: '69003',
      telephone: '04 72 12 34 56',
      email: 'contact@clinique.fr',
    });
  });

  it("affiche l'erreur backend reformulée dans le formulaire", async () => {
    mockBackend(() => { throw 'SIRET invalide'; });
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.type(await screen.findByLabelText(/Dénomination/), 'Clinique du Parc');
    await user.click(screen.getByRole('button', { name: 'Enregistrer et continuer' }));
    expect(await screen.findByText(/Impossible d'enregistrer l'établissement : le SIRET doit comporter exactement 14 chiffres/)).toBeInTheDocument();
  });
});

// Revue data-integrity (hors lot, 08/12/2026) : `etablissement_update` réécrit toute l'identité ;
// le site internet, absent de cette fenêtre, était envoyé vide et effacé.
describe('FirstSetupModal — site internet conservé', () => {
  it('siteDejaEnregistre_envoiDeLaFenetre_siteRenvoyeTelQuel', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'etablissement_get') return { ...emptyEtab, site_internet: 'https://clinique.example' };
      return undefined;
    });
    const user = userEvent.setup();
    renderWithProviders(<FirstSetupModal />);
    await user.type(await screen.findByLabelText(/Dénomination/), 'Clinique du Parc');
    await user.click(screen.getByRole('button', { name: 'Enregistrer et continuer' }));

    await waitFor(() => expect(updateCalls()).toHaveLength(1));
    expect(updateCalls()[0][1]).toMatchObject({ siteInternet: 'https://clinique.example' });
  });
});
