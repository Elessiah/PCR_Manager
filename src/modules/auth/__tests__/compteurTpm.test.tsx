import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import TotpSetupPage from '../TotpSetupPage';
import ConnexionMethodes from '../ConnexionMethodes';
import type { MethodesConnexion } from '../../../lib/api';
import { compteurErrorMessage, totpErrorMessage } from '../authErrors';

// Compteur de tentatives du TPM créé avec la confirmation de Windows (lot W2, décision du 16/12/2026).

vi.mock('../../../components/ui/QrCode', () => ({
  QrCode: () => <div data-testid="qr" />,
}));

const MESSAGE_UAC_REFUSE =
  "La demande de confirmation de Windows a été refusée ou annulée : le compteur n'a pas été créé et le code TOTP n'est pas configuré.";
const MESSAGE_TPM =
  "Le compteur de tentatives de la puce de sécurité (TPM) n'est pas encore créé sur ce poste : le code TOTP ne peut pas être vérifié.";

const methodes = (compteur_totp: MethodesConnexion['compteur_totp'], totp = false, hello = true): MethodesConnexion =>
  ({ hello, totp, hello_disponible: true, tpm_disponible: true, compteur_totp });

const appels = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd).length;

describe('compteurErrorMessage', () => {
  it('compteurErrorMessage_tpmMessage_returnedAsIs', () => {
    expect(compteurErrorMessage(MESSAGE_TPM)).toBe(MESSAGE_TPM);
  });

  it('compteurErrorMessage_otherError_prefixed', () => {
    expect(compteurErrorMessage('boom')).toBe('La création du compteur a échoué : boom');
  });

  it('totpErrorMessage_tpmMessage_returnedAsIs', () => {
    expect(totpErrorMessage(MESSAGE_TPM, 'setup')).toBe(MESSAGE_TPM);
  });
});

describe('TotpSetupPage — compteur du TPM', () => {
  const setup = (compteur: MethodesConnexion['compteur_totp'], creer: () => unknown = () => undefined) => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      switch (cmd) {
        case 'methodes_connexion': return methodes(compteur);
        case 'compteur_totp_creer': return creer();
        case 'totp_setup_start': return 'otpauth://totp/PCR?secret=ABC';
        case 'session_check': return { authenticated: false };
        default: return undefined;
      }
    });
  };

  it('TotpSetupPage_compteurACreer_showsExplanationWithoutCallingSetupStart', async () => {
    setup('a_creer');
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });

    expect(await screen.findByText(/Windows va vous demander une\s+confirmation/)).toBeInTheDocument();
    expect(appels('totp_setup_start')).toBe(0);
  });

  it('TotpSetupPage_creationAccepted_showsQrCode', async () => {
    setup('a_creer');
    const user = userEvent.setup();
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });

    await user.click(await screen.findByRole('button', { name: 'Créer le compteur' }));

    expect(await screen.findByTestId('qr')).toBeInTheDocument();
    expect(appels('compteur_totp_creer')).toBe(1);
  });

  it('TotpSetupPage_creationRefused_showsRustMessageAndNoQr', async () => {
    setup('a_creer', () => { throw MESSAGE_UAC_REFUSE; });
    const user = userEvent.setup();
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });

    await user.click(await screen.findByRole('button', { name: 'Créer le compteur' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(MESSAGE_UAC_REFUSE);
    expect(screen.queryByTestId('qr')).not.toBeInTheDocument();
    expect(appels('totp_setup_start')).toBe(0);
    expect(screen.getByRole('button', { name: 'Créer le compteur' })).toBeEnabled();
  });

  it('TotpSetupPage_compteurPret_goesStraightToQr', async () => {
    setup('pret');
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });

    expect(await screen.findByTestId('qr')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Créer le compteur' })).not.toBeInTheDocument();
  });

  it('TotpSetupPage_setupStartCompteurAbsent_showsCreationBox', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'methodes_connexion') throw 'TBS indisponible';
      if (cmd === 'totp_setup_start') throw MESSAGE_TPM;
      return undefined;
    });
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });

    expect(await screen.findByRole('button', { name: 'Créer le compteur' })).toBeInTheDocument();
    expect(screen.queryByText(MESSAGE_TPM)).not.toBeInTheDocument();
  });

  it('TotpSetupPage_annuler_navigatesBack', async () => {
    setup('a_creer');
    const user = userEvent.setup();
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup', path: '/totp-setup' });

    await user.click(await screen.findByRole('button', { name: 'Annuler' }));

    await waitFor(() => expect(screen.queryByText('Configuration TOTP')).not.toBeInTheDocument());
    expect(appels('compteur_totp_creer')).toBe(0);
  });
});

describe('ConnexionMethodes — compteur du TPM', () => {
  it('ConnexionMethodes_totpEtCompteurACreer_showsCreationBoxThenHidesIt', async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    const user = userEvent.setup();
    renderWithProviders(<ConnexionMethodes methodes={methodes('a_creer', true, false)} onSucces={() => true} />);

    await user.click(screen.getByRole('button', { name: 'Créer le compteur' }));

    await waitFor(() => expect(screen.queryByRole('button', { name: 'Créer le compteur' })).not.toBeInTheDocument());
    expect(appels('compteur_totp_creer')).toBe(1);
    expect(screen.getByLabelText('Code à 6 chiffres')).toBeInTheDocument();
  });

  it('ConnexionMethodes_helloSeulCompteurACreer_noBox', () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    renderWithProviders(<ConnexionMethodes methodes={methodes('a_creer', false, true)} onSucces={() => true} />);

    expect(screen.queryByRole('button', { name: 'Créer le compteur' })).not.toBeInTheDocument();
  });
});
