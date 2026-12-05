import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import App from '../../App';
import { KEYCHAIN_HINT_DELAY_MS } from '../StartupScreen';

const mockInvoke = vi.mocked(invoke);
const KEYCHAIN_DENIED = 'Accès au trousseau macOS refusé.';

function baseCommands(command: string): Promise<unknown> {
  if (command === 'session_check') return Promise.resolve({ authenticated: false });
  if (command === 'mac_auth_available') return Promise.resolve(false);
  if (command === 'totp_available') return Promise.resolve(false);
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
    expect(mockInvoke).not.toHaveBeenCalledWith('mac_auth_available');
    expect(mockInvoke).not.toHaveBeenCalledWith('session_check');
  });

  it("indique la demande d'accès au trousseau si l'ouverture tarde", async () => {
    vi.useFakeTimers();
    mockInvoke.mockImplementation((command: string) =>
      command === 'startup_open_db' ? new Promise(() => {}) : baseCommands(command),
    );
    renderWithProviders(<App />, { route: '/login' });

    expect(screen.queryByText(/Toujours autoriser/)).not.toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(KEYCHAIN_HINT_DELAY_MS);
    });
    expect(screen.getByText(/Toujours autoriser/)).toBeInTheDocument();
  });

  it("affiche l'erreur d'ouverture et permet de réessayer", async () => {
    let echecs = 1;
    mockInvoke.mockImplementation((command: string) => {
      if (command === 'startup_open_db') {
        if (echecs > 0) {
          echecs -= 1;
          return Promise.reject(KEYCHAIN_DENIED);
        }
        return Promise.resolve(undefined);
      }
      return baseCommands(command);
    });
    renderWithProviders(<App />, { route: '/login' });

    expect(await screen.findByRole('alert')).toHaveTextContent(KEYCHAIN_DENIED);
    expect(mockInvoke).not.toHaveBeenCalledWith('session_check');

    await userEvent.click(screen.getByRole('button', { name: 'Réessayer' }));

    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('session_check'));
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
    expect(mockInvoke.mock.calls.filter(c => c[0] === 'startup_open_db')).toHaveLength(2);
  });
});
