import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import LoginPage from '../LoginPage';
import TotpSetupPage from '../TotpSetupPage';
import { macAuthErrorMessage, sanitizeTotp, totpErrorMessage } from '../authErrors';

// jsdom n'implémente pas <canvas> : on remplace le QR code par un simple élément.
vi.mock('../../../components/ui/QrCode', () => ({
  QrCode: () => <div data-testid="qr" />,
}));

describe('authErrors', () => {
  it('sanitizeTotp ne garde que 6 chiffres', () => {
    expect(sanitizeTotp('12 34-56')).toBe('123456');
    expect(sanitizeTotp('abc1234567')).toBe('123456');
  });

  it('reformule « Code TOTP invalide » de façon actionnable', () => {
    const msg = totpErrorMessage('Code TOTP invalide');
    expect(msg).toMatch(/Code incorrect ou expiré/);
    expect(msg).toMatch(/30 secondes/);
    expect(totpErrorMessage('Code TOTP invalide', 'setup')).toMatch(/QR code/);
  });

  it('reformule les erreurs Keychain', () => {
    expect(macAuthErrorMessage('Déchiffrement ECIES échoué')).toMatch(/Déverrouillage annulé ou refusé/);
    expect(macAuthErrorMessage('boom')).toMatch(/^Le déverrouillage a échoué : boom/);
  });
});

describe('LoginPage (TOTP)', () => {
  const setup = (login: (code: string) => unknown) => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      switch (cmd) {
        case 'mac_auth_available': return false;
        case 'totp_available': return true;
        case 'totp_login': return login((args as { code: string }).code);
        case 'session_check': return { authenticated: false };
        default: return undefined;
      }
    });
  };

  it('filtre les caractères non numériques et accepte le collage avec espaces', async () => {
    setup(() => { throw 'Code TOTP invalide'; });
    renderWithProviders(<LoginPage />, { route: '/login' });
    const input = await screen.findByLabelText('Code à 6 chiffres');
    expect(input).toHaveAttribute('inputMode', 'numeric');
    expect(document.activeElement).toBe(input);
    fireEvent.change(input, { target: { value: '12a3' } });
    expect(input).toHaveValue('123');
    expect(screen.getByText(/3\/6 chiffres/)).toBeInTheDocument();
  });

  it('affiche un message clair si le code est faux, puis vide le champ', async () => {
    setup(() => { throw 'Code TOTP invalide'; });
    renderWithProviders(<LoginPage />, { route: '/login' });
    const input = await screen.findByLabelText('Code à 6 chiffres');
    fireEvent.change(input, { target: { value: '123 456' } });
    expect(await screen.findByText(/Code incorrect ou expiré/)).toBeInTheDocument();
    await waitFor(() => expect(input).toHaveValue(''));
    const loginCall = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'totp_login');
    expect(loginCall?.[1]).toEqual({ code: '123456' });
  });

  it('Entrée avec un code incomplet explique le format attendu', async () => {
    setup(() => undefined);
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    const input = await screen.findByLabelText('Code à 6 chiffres');
    await user.type(input, '12{Enter}');
    expect(screen.getByText(/Le code doit comporter 6 chiffres/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'totp_login')).toBe(false);
  });
});

describe('LoginPage — autres cas', () => {
  it('TOTP : trop de tentatives → message actionnable', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'mac_auth_available') return false;
      if (cmd === 'totp_available') return true;
      if (cmd === 'totp_login') throw 'Trop de tentatives, réessayez plus tard';
      return undefined;
    });
    renderWithProviders(<LoginPage />, { route: '/login' });
    fireEvent.change(await screen.findByLabelText('Code à 6 chiffres'), { target: { value: '111111' } });
    expect(await screen.findByText(/Patientez environ une minute/)).toBeInTheDocument();
  });

  it('TOTP : Entrée pendant la vérification automatique ne relance pas une 2e tentative', async () => {
    let release: () => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'mac_auth_available') return false;
      if (cmd === 'totp_available') return true;
      if (cmd === 'totp_login') return new Promise<void>(r => { release = r; });
      if (cmd === 'session_check') return { authenticated: true };
      return undefined;
    });
    renderWithProviders(<LoginPage />, { route: '/login' });
    const input = await screen.findByLabelText('Code à 6 chiffres');
    fireEvent.change(input, { target: { value: '482913' } });
    // Entrée immédiatement après le 6e chiffre, avant que le champ ne soit désactivé.
    fireEvent.keyDown(input, { key: 'Enter' });
    const logins = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'totp_login');
    expect(logins()).toEqual([['totp_login', { code: '482913' }]]);
    release();
    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('session_check'));
    expect(logins()).toHaveLength(1);
  });

  it('Keychain : déverrouillage annulé → message expliquant quoi faire, bouton à nouveau disponible', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'mac_auth_available') return true;
      if (cmd === 'totp_available') return false;
      if (cmd === 'mac_auth_start') throw 'User canceled the operation';
      return undefined;
    });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: /Déverrouiller PCR Manager/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/Déverrouillage annulé ou refusé/);
    expect(screen.getByRole('button', { name: /Déverrouiller PCR Manager/ })).toBeInTheDocument();
  });
});

describe('TotpSetupPage', () => {
  it('reformule une erreur de confirmation', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'totp_setup_start') return 'otpauth://totp/PCR?secret=ABC';
      if (cmd === 'totp_setup_confirm') throw 'Code TOTP invalide';
      return undefined;
    });
    renderWithProviders(<TotpSetupPage />, { route: '/totp-setup' });
    const input = await screen.findByLabelText('Code à 6 chiffres');
    fireEvent.change(input, { target: { value: '654321' } });
    expect(await screen.findByText(/Code incorrect ou expiré.*QR code/)).toBeInTheDocument();
  });
});
