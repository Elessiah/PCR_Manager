import { describe, it, expect, vi } from 'vitest';
import { toast } from 'sonner';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import LoginPage from '../LoginPage';
import TotpSetupPage from '../TotpSetupPage';
import { helloErrorMessage, macAuthErrorMessage, sanitizeTotp, totpErrorMessage } from '../authErrors';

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

const METHODES_TOTP = { hello: false, totp: true, hello_disponible: true, tpm_disponible: true };

describe('LoginPage (TOTP)', () => {
  const setup = (login: (code: string) => unknown) => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      switch (cmd) {
        case 'methodes_connexion': return METHODES_TOTP;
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
    // Focus posé par un effet après l'affichage du champ : attendu, pas supposé immédiat.
    await waitFor(() => expect(document.activeElement).toBe(input));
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
      if (cmd === 'methodes_connexion') return METHODES_TOTP;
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
      if (cmd === 'methodes_connexion') return METHODES_TOTP;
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

});

describe('LoginPage — Windows Hello et premier lancement (lot W2)', () => {
  const methodes = (m: Partial<typeof METHODES_TOTP>) => ({ ...METHODES_TOTP, totp: false, ...m });
  const setupCmds = (m: Partial<typeof METHODES_TOTP>, autres: Record<string, () => unknown> = {}) => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'methodes_connexion') return methodes(m);
      if (cmd in autres) return autres[cmd]();
      if (cmd === 'session_check') return { authenticated: true };
      return undefined;
    });
  };
  const appels = (nom: string) => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === nom);

  it('LoginPage_premierLancementHelloDisponible_proposeHelloRecommandePuisTotp', async () => {
    setupCmds({});
    renderWithProviders(<LoginPage />, { route: '/login' });
    const boutons = await screen.findAllByRole('button', { name: /Windows Hello \(recommandé\)|Code TOTP/ });
    expect(boutons.map(b => b.textContent)).toEqual([
      'Windows Hello (recommandé)',
      'Code TOTP (Google Authenticator / Authy)',
    ]);
  });

  it('LoginPage_premierLancementHelloIndisponible_expliqueEtProposeTotpSeul', async () => {
    setupCmds({ hello_disponible: false });
    renderWithProviders(<LoginPage />, { route: '/login' });
    expect(await screen.findByText(/Windows Hello n'est pas configuré sur ce poste/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Windows Hello \(recommandé\)/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Code TOTP/ })).toBeInTheDocument();
  });

  it('LoginPage_premierLancementSansTpm_aucuneMethodeProposee', async () => {
    setupCmds({ tpm_disponible: false });
    renderWithProviders(<LoginPage />, { route: '/login' });
    expect(await screen.findByText(/pas de puce de sécurité \(TPM\)/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Code TOTP/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Windows Hello/ })).not.toBeInTheDocument();
  });

  it('LoginPage_activationHello_appelleHelloActiverPuisVerifieLaSession', async () => {
    setupCmds({}, { hello_activer: () => false });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Windows Hello (recommandé)' }));
    await waitFor(() => expect(appels('session_check').length).toBeGreaterThan(0));
    expect(appels('hello_activer')).toHaveLength(1);
  });

  it('LoginPage_activationHelloCleLogicielle_afficheLeRefus', async () => {
    setupCmds({}, { hello_activer: () => { throw 'Windows Hello utilise ici une clé logicielle : refusée.'; } });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Windows Hello (recommandé)' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/clé logicielle/);
  });

  it('LoginPage_helloActif_boutonAppelleHelloLogin', async () => {
    setupCmds({ hello: true });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' }));
    await waitFor(() => expect(appels('hello_login')).toHaveLength(1));
    expect(screen.queryByLabelText('Code à 6 chiffres')).not.toBeInTheDocument();
  });

  it('LoginPage_helloAnnule_messageClairEtBoutonDisponible', async () => {
    setupCmds({ hello: true }, { hello_login: () => { throw 'Windows Hello annulé'; } });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/Windows Hello a été annulé/);
    expect(screen.getByRole('button', { name: 'Se connecter avec Windows Hello' })).toBeEnabled();
  });

  it('LoginPage_deuxMethodesActives_afficheHelloEtCodeTotp', async () => {
    setupCmds({ hello: true, totp: true });
    renderWithProviders(<LoginPage />, { route: '/login' });
    expect(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' })).toBeInTheDocument();
    expect(screen.getByLabelText('Code à 6 chiffres')).toBeInTheDocument();
  });

  it('LoginPage_activationHelloNonAttestee_afficheUnToastAvertissement', async () => {
    const warning = vi.spyOn(toast, 'warning').mockImplementation(() => 1);
    setupCmds({}, { hello_activer: () => true });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Windows Hello (recommandé)' }));
    await waitFor(() => expect(warning).toHaveBeenCalledWith(expect.stringMatching(/attestation/)));
    warning.mockRestore();
  });

  it('LoginPage_activationHelloPuisSessionKo_neDitPasQueHelloAEchoue', async () => {
    setupCmds({}, { hello_activer: () => false, session_check: () => { throw 'boom'; } });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Windows Hello (recommandé)' }));
    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent(/Windows Hello est activé, mais la session n'a pas pu être ouverte/);
    expect(alerte).not.toHaveTextContent(/a échoué/);
  });

  it('LoginPage_helloOkMaisSessionFermee_afficheUnMessage', async () => {
    setupCmds({ hello: true }, { session_check: () => ({ authenticated: false }) });
    const user = userEvent.setup();
    renderWithProviders(<LoginPage />, { route: '/login' });
    await user.click(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/La session n'a pas pu être ouverte/);
  });

  it('LoginPage_helloActif_focusSurLeBoutonHello', async () => {
    setupCmds({ hello: true, totp: true });
    renderWithProviders(<LoginPage />, { route: '/login' });
    expect(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' })).toHaveFocus();
  });

  it('LoginPage_deuxMethodesCodeFaux_refocusLeChampDuCode', async () => {
    setupCmds({ hello: true, totp: true }, { totp_login: () => { throw 'Code TOTP invalide'; } });
    renderWithProviders(<LoginPage />, { route: '/login' });
    const champ = await screen.findByLabelText('Code à 6 chiffres');
    fireEvent.change(champ, { target: { value: '123456' } });
    await screen.findByRole('alert');
    await waitFor(() => expect(screen.getByLabelText('Code à 6 chiffres')).toHaveFocus());
  });

  it('authErrors_messagesTotp_neParlentPlusDuMac', () => {
    expect(totpErrorMessage('Code TOTP invalide')).not.toMatch(/\bMac\b/);
    expect(totpErrorMessage('Protection déjà configuré')).not.toMatch(/\bMac\b/);
    expect(totpErrorMessage('Protection déjà configuré')).toMatch(/ce poste/);
  });

  it('helloErrorMessage_erreurInconnue_prefixeGenerique', () => {
    expect(helloErrorMessage('boom')).toMatch(/Windows Hello a échoué/);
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
