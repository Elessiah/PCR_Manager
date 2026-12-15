import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import App from '../../App';
import { SLOW_HINT_DELAY_MS } from '../StartupScreen';

const mockInvoke = vi.mocked(invoke);
const IDENTIFIANTS_REFUSES = "Accès au Gestionnaire d'identifiants Windows refusé : la base reste fermée et rien n'a été modifié.";

function baseCommands(command: string): Promise<unknown> {
  if (command === 'session_check') return Promise.resolve({ authenticated: false });
  if (command === 'methodes_connexion') {
    return Promise.resolve({ hello: false, totp: false, hello_disponible: true, tpm_disponible: true });
  }
  return Promise.resolve(undefined);
}

describe('Écran de démarrage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('ouvre la base avant de vérifier la session', async () => {
    mockInvoke.mockImplementation(baseCommands);
    renderWithProviders(<App />, { route: '/login' });

    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('session_check'));
    const calls = mockInvoke.mock.calls.map(c => c[0]);
    expect(calls.indexOf('startup_open_db')).toBeGreaterThanOrEqual(0);
    expect(calls.indexOf('startup_open_db')).toBeLessThan(calls.indexOf('session_check'));
  });

  it("n'affiche pas la page de connexion tant que la base n'est pas ouverte", async () => {
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? new Promise(() => {}) : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByText('Ouverture de la base de données…')).toBeInTheDocument();
    expect(mockInvoke).not.toHaveBeenCalledWith('methodes_connexion');
    expect(mockInvoke).not.toHaveBeenCalledWith('session_check');
  });

  it("explique la lenteur si l'ouverture tarde (sans aide propre à macOS)", async () => {
    vi.useFakeTimers();
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? new Promise(() => {}) : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    expect(screen.queryByText(/plus de temps que d'habitude/)).not.toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(SLOW_HINT_DELAY_MS);
    });
    expect(screen.getByText(/plus de temps que d'habitude/)).toBeInTheDocument();
    expect(screen.queryByText(/trousseau|macOS|Cmd\+Tab/)).not.toBeInTheDocument();
  });

  it("affiche l'erreur d'ouverture et permet de réessayer", async () => {
    let echecs = 1;
    mockInvoke.mockImplementation((command: string) => {
      if (command === 'startup_open_db') {
        if (echecs > 0) {
          echecs -= 1;
          return Promise.reject(IDENTIFIANTS_REFUSES);
        }
        return Promise.resolve(undefined);
      }
      return baseCommands(command);
    });
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(IDENTIFIANTS_REFUSES);
    expect(mockInvoke).not.toHaveBeenCalledWith('session_check');

    await userEvent.click(screen.getByRole('button', { name: 'Réessayer' }));

    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('session_check'));
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
    expect(mockInvoke.mock.calls.filter(c => c[0] === 'startup_open_db')).toHaveLength(2);
  });

  it("démarrage bloqué : propose la réinitialisation complète (seule issue vers une base vide)", async () => {
    const INACHEVEE = "Une réinitialisation de PCR Manager a été commencée mais n'est pas terminée.";
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? Promise.reject(INACHEVEE) : baseCommands(command));
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(INACHEVEE);
    await userEvent.click(screen.getByRole('button', { name: "Code perdu ? Réinitialiser l'application" }));
    expect(screen.getByRole('alertdialog')).toHaveTextContent(/effacées définitivement/);
    expect(screen.getByRole('button', { name: 'Tout effacer définitivement' })).toBeDisabled();
    expect(mockInvoke).not.toHaveBeenCalledWith('reinitialiser_application', expect.anything());
  });

  it("erreur passagère (Gestionnaire d'identifiants refusé) : conseille de réessayer avant de réinitialiser", async () => {
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? Promise.reject(IDENTIFIANTS_REFUSES) : baseCommands(command));
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(IDENTIFIANTS_REFUSES);
    expect(screen.getByText(/Essayez d'abord « Réessayer »/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: "Code perdu ? Réinitialiser l'application" })).toBeInTheDocument();
  });

  it("dossier copié d'un Mac : message en étapes, pas de « Réessayer » (échec certain), réinitialisation proposée", async () => {
    const MAC = "Ce dossier de données vient de l'ancienne version macOS de PCR Manager : sa base ne peut pas être ouverte sous Windows. Rien n'a été modifié.\n1. Sur le Mac, faites une sauvegarde chiffrée (.pcrexp).";
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? Promise.reject(MAC) : baseCommands(command));
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(/ancienne version macOS/);
    expect(screen.queryByRole('button', { name: 'Réessayer' })).not.toBeInTheDocument();
    expect(screen.queryByText(/Essayez d'abord « Réessayer »/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: "Code perdu ? Réinitialiser l'application" })).toBeInTheDocument();
  });

  it("réinitialisation inachevée : pas de conseil de réessayer (seule la relance termine)", async () => {
    const INACHEVEE = "Une réinitialisation de PCR Manager a été commencée mais n'est pas terminée.";
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? Promise.reject(INACHEVEE) : baseCommands(command));
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(INACHEVEE);
    expect(screen.queryByText(/Essayez d'abord « Réessayer »/)).not.toBeInTheDocument();
  });

  it("affiche un compteur de temps écoulé qui avance pendant l'ouverture", async () => {
    vi.useFakeTimers();
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? new Promise(() => {}) : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    expect(screen.getByText('Temps écoulé : 0 s')).toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(3000);
    });
    expect(screen.getByText('Temps écoulé : 3 s')).toBeInTheDocument();
  });
});

describe("Étapes signalées à l'écran de démarrage (index.html)", () => {
  const splash = { step: vi.fn(), finish: vi.fn(), fail: vi.fn() };

  beforeEach(() => {
    vi.clearAllMocks();
    window.PCRSplash = splash;
  });

  afterEach(() => {
    delete window.PCRSplash;
  });

  it('signale la base, puis la session, puis retire l’écran une fois connecté', async () => {
    let ouvrirBase: () => void = () => {};
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db'
        ? new Promise<void>(resolve => { ouvrirBase = resolve; })
        : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    await waitFor(() => expect(splash.step).toHaveBeenCalledWith('db'));
    expect(splash.step).not.toHaveBeenCalledWith('session');
    expect(splash.finish).not.toHaveBeenCalled();

    await act(async () => ouvrirBase());
    await waitFor(() => expect(splash.finish).toHaveBeenCalledTimes(1));
    expect(splash.step.mock.calls.map(c => c[0])).toEqual(['db', 'session']);
    expect(splash.fail).not.toHaveBeenCalled();
  });

  it("retire l'écran si l'ouverture échoue, pour laisser voir l'erreur et « Réessayer »", async () => {
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? Promise.reject(IDENTIFIANTS_REFUSES) : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(IDENTIFIANTS_REFUSES);
    expect(splash.finish).toHaveBeenCalledTimes(1);
    expect(splash.step).not.toHaveBeenCalledWith('session');
  });
});
