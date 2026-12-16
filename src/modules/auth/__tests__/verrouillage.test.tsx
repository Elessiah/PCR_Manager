import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useState } from 'react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, act } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import { ZoneVerrouillable } from '../../../App';
import { DELAI_METHODES_MS } from '../../../context/AuthContext';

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

const METHODES_HELLO = { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };

describe('Verrouillage de la session (lot W2)', () => {
  beforeEach(() => {
    emettreVerrouillage = null;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  /** Démontage du dernier rendu (remontage, rechargement à chaud). */
  let demonter: () => void = () => {};

  const rendre = async () => {
    ({ unmount: demonter } = renderWithProviders(<ZoneVerrouillable><Formulaire /></ZoneVerrouillable>, { route: '/' }));
    const champ = await screen.findByLabelText('Nom du travailleur');
    await waitFor(() => expect(emettreVerrouillage).not.toBeNull());
    // Session ouverte (vérifiée au démarrage) avant tout verrouillage.
    await waitFor(() => expect(appels('session_check').length).toBeGreaterThan(0));
    return champ;
  };

  it('ZoneVerrouillable_avantConnexion_ignoreLeVerrouillage', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: false };
      if (cmd === 'methodes_connexion') return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
    await rendre();
    act(() => emettreVerrouillage!());
    expect(screen.queryByRole('dialog', { name: 'Session verrouillée' })).not.toBeInTheDocument();
    expect(appels('logout')).toHaveLength(0);
  });

  it('ZoneVerrouillable_evenementSessionVerrouillee_afficheEcranEtCacheLeContenu', async () => {
    const user = userEvent.setup();
    const champ = await rendre();
    await user.type(champ, 'Dupont');
    act(() => emettreVerrouillage!());
    expect(await screen.findByRole('dialog', { name: 'Session verrouillée' })).toBeInTheDocument();
    expect(screen.getByTestId('contenu-application')).toHaveStyle({ display: 'none' });
    expect(screen.getByTestId('contenu-application')).toHaveAttribute('inert');
    await waitFor(() => expect(appels('logout')).toHaveLength(1));
  });

  it('ZoneVerrouillable_reconnexionApresVerrouillage_saisieEnCoursRetrouvee', async () => {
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

  it('ZoneVerrouillable_aucuneMethodeActive_neVerrouillePas', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return { hello: false, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
    await rendre();
    await waitFor(() => expect(appels('session_check').length).toBeGreaterThan(0));
    act(() => emettreVerrouillage!());
    await waitFor(() => expect(appels('methodes_connexion').length).toBeGreaterThan(0));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Session verrouillée' })).not.toBeInTheDocument());
    expect(screen.getByTestId('contenu-application')).not.toHaveAttribute('inert');
    expect(appels('logout')).toHaveLength(0);
  });

  it('lock_methodesLentes_cacheImmediatementAvantLaReponse', async () => {
    // Le verrouillage et l'écran de verrouillage lisent tous deux les méthodes : on garde chaque réponse en attente.
    const repondre: ((v: unknown) => void)[] = [];
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return new Promise(resolve => { repondre.push(resolve); });
      return undefined;
    });
    await rendre();
    act(() => emettreVerrouillage!());

    expect(screen.getByTestId('contenu-application')).toHaveStyle({ display: 'none' });
    expect(screen.getByTestId('contenu-application')).toHaveAttribute('inert');
    expect(repondre.length).toBeGreaterThan(0);
    // Répondre avant la fin du test : sinon le délai de 3 s de ce verrouillage expire pendant le
    // test suivant et y ajoute un `logout` (échec intermittent constaté au lot W4b).
    act(() => repondre.forEach(r => r({ hello: true, totp: false, hello_disponible: true, tpm_disponible: true })));
    await waitFor(() => expect(appels('logout')).toHaveLength(1));
  });

  it('lock_methodesSansReponse_deconnexionApresDelai', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return new Promise(() => {});
      return undefined;
    });
    await rendre();
    // Horloge simulée seulement après le rendu (waitFor s'appuie sur les vrais délais).
    vi.useFakeTimers();
    act(() => emettreVerrouillage!());

    await act(async () => { await vi.advanceTimersByTimeAsync(DELAI_METHODES_MS - 1); });
    expect(appels('logout')).toHaveLength(0);

    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(appels('logout')).toHaveLength(1);
    expect(screen.getByTestId('contenu-application')).toHaveAttribute('inert');
  });

  it('lock_methodesRepondent_minuterieAnnulee', async () => {
    await rendre();
    vi.useFakeTimers();
    const programmer = vi.spyOn(globalThis, 'setTimeout');
    const annuler = vi.spyOn(globalThis, 'clearTimeout');
    act(() => emettreVerrouillage!());
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(appels('logout')).toHaveLength(1);

    // Le délai d'attente des méthodes est annulé dès la réponse (il ne reste pas en mémoire).
    const delai = programmer.mock.results[programmer.mock.calls.findIndex(([, ms]) => ms === DELAI_METHODES_MS)];
    expect(annuler).toHaveBeenCalledWith(delai.value);
    await act(async () => { await vi.advanceTimersByTimeAsync(DELAI_METHODES_MS * 2); });
    expect(appels('logout')).toHaveLength(1);
  });

  it('lock_demontageAvantReponse_deconnexionImmediateSansDeconnexionTardive', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return new Promise(() => {});
      return undefined;
    });
    await rendre();
    vi.useFakeTimers();
    act(() => emettreVerrouillage!());

    demonter();
    expect(appels('logout')).toHaveLength(1);

    await vi.advanceTimersByTimeAsync(DELAI_METHODES_MS * 2);
    expect(appels('logout')).toHaveLength(1);
  });

  it('lock_demontageApresDeconnexion_aucunLogoutSupplementaire', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') return METHODES_HELLO;
      return undefined;
    });
    await rendre();
    act(() => emettreVerrouillage!());
    await waitFor(() => expect(appels('logout')).toHaveLength(1));

    demonter();

    expect(appels('logout')).toHaveLength(1);
  });

  it('EcranVerrouillage_methodesIndisponibles_boutonReessayerPuisConnexion', async () => {
    const user = userEvent.setup();
    await rendre();
    // Le verrouillage lit d'abord les méthodes (réussi), l'écran les relit ensuite (échoue).
    let n = 0;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: true };
      if (cmd === 'methodes_connexion') {
        n += 1;
        if (n === 2) throw 'boom';
        return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      }
      return undefined;
    });
    act(() => emettreVerrouillage!());
    expect(await screen.findByRole('alert')).toHaveTextContent(/Impossible de connaître les méthodes/);
    await user.click(screen.getByRole('button', { name: 'Réessayer' }));
    expect(await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' })).toBeInTheDocument();
  });

  it('EcranVerrouillage_helloOkMaisSessionFermee_afficheUnMessageEtResteVerrouille', async () => {
    const user = userEvent.setup();
    await rendre();
    act(() => emettreVerrouillage!());
    const bouton = await screen.findByRole('button', { name: 'Se connecter avec Windows Hello' });
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'session_check') return { authenticated: false };
      if (cmd === 'methodes_connexion') return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      return undefined;
    });
    await user.click(bouton);
    expect(await screen.findByRole('alert')).toHaveTextContent(/La session n'a pas pu être ouverte/);
    expect(screen.getByRole('dialog', { name: 'Session verrouillée' })).toBeInTheDocument();
  });

  it('EcranVerrouillage_texte_precisePerteALaFermeture', async () => {
    await rendre();
    act(() => emettreVerrouillage!());
    expect(await screen.findByText(/Fermer l'application la perd/)).toBeInTheDocument();
  });
});
