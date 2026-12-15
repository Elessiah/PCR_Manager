import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useState } from 'react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, act } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import { RequireAuth } from '../../../App';

// Événement « session-verrouillee » envoyé par le backend (veille, Win+L) : capturé pour le test.
let emettreVerrouillage: (() => void) | null = null;
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (_nom: string, cb: () => void) => {
    emettreVerrouillage = cb;
    return () => {};
  }),
}));

function Formulaire() {
  const [nom, setNom] = useState('');
  return <input aria-label="Nom du travailleur" value={nom} onChange={e => setNom(e.target.value)} />;
}

const appels = (nom: string) => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === nom);

describe('Verrouillage de la session (lot W2)', () => {
  beforeEach(() => {
    emettreVerrouillage = null;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
  });

  const rendre = async () => {
    renderWithProviders(<RequireAuth><Formulaire /></RequireAuth>, { route: '/' });
    const champ = await screen.findByLabelText('Nom du travailleur');
    await waitFor(() => expect(emettreVerrouillage).not.toBeNull());
    return champ;
  };

  it('RequireAuth_evenementSessionVerrouillee_afficheEcranEtCacheLeContenu', async () => {
    const user = userEvent.setup();
    const champ = await rendre();
    await user.type(champ, 'Dupont');
    act(() => emettreVerrouillage!());
    expect(await screen.findByRole('dialog', { name: 'Session verrouillée' })).toBeInTheDocument();
    expect(screen.getByTestId('contenu-application')).toHaveStyle({ display: 'none' });
    expect(screen.getByTestId('contenu-application')).toHaveAttribute('inert');
    await waitFor(() => expect(appels('logout')).toHaveLength(1));
  });

  it('RequireAuth_reconnexionApresVerrouillage_saisieEnCoursRetrouvee', async () => {
    const user = userEvent.setup();
    const champ = await rendre();
    await user.type(champ, 'Dupont');
    act(() => emettreVerrouillage!());
    await user.click(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Session verrouillée' })).not.toBeInTheDocument());
    expect(appels('hello_login')).toHaveLength(1);
    expect(screen.getByLabelText('Nom du travailleur')).toHaveValue('Dupont');
    expect(screen.getByTestId('contenu-application')).not.toHaveAttribute('inert');
  });

  it('RequireAuth_aucuneMethodeActive_neVerrouillePas', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return { hello: false, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
    await rendre();
    act(() => emettreVerrouillage!());
    await waitFor(() => expect(appels('methodes_connexion').length).toBeGreaterThan(0));
    expect(screen.queryByRole('dialog', { name: 'Session verrouillée' })).not.toBeInTheDocument();
  });
});
