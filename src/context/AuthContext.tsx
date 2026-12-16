import { createContext, useContext, useState, useCallback, useEffect, useRef, type ReactNode } from 'react';
import { focusManager, useQueryClient } from '@tanstack/react-query';
import { api } from '../lib/api';
import { useVerrouillageAuto } from '../hooks/useAutoLogout';
import { splashFinish, splashStep } from '../lib/splash';

interface AuthContextValue {
  isAuthenticated: boolean;
  isAuthLoading: boolean;
  /**
   * Session verrouillée (lot W2 : veille, Win+L, inactivité, application réduite) : l'application
   * reste montée mais cachée derrière l'écran de verrouillage, une saisie en cours est gardée en
   * mémoire et retrouvée après la reconnexion.
   */
  isLocked: boolean;
  /** Échec de l'ouverture de la base au démarrage (ex. accès au Gestionnaire d'identifiants refusé). */
  startupError: string | null;
  retryStartup: () => void;
  confirmAuth: () => Promise<boolean>;
  logout: () => void;
  /** Verrouille la session (base fermée et secrets effacés côté Rust). */
  lock: () => void;
  /** Après une reconnexion réussie sur l'écran de verrouillage. */
  unlock: () => Promise<boolean>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

/** Attente maximale de la liste des méthodes au verrouillage (ms) ; au-delà, base fermée. */
export const DELAI_METHODES_MS = 3000;

function errorText(e: unknown): string {
  if (typeof e === 'string' && e.trim()) return e;
  if (e instanceof Error && e.message) return e.message;
  return "Impossible d'ouvrir la base de données.";
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const [isAuthenticated, setIsAuthenticated] = useState(false);
  const [isAuthLoading, setIsAuthLoading] = useState(true);
  const [isLocked, setIsLocked] = useState(false);
  const [startupError, setStartupError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const lockedRef = useRef(false);
  const authentifieRef = useRef(false);
  /** Numéro du dernier verrouillage (une réponse tardive d'un verrouillage précédent est ignorée). */
  const verrouRef = useRef(0);
  /** Délai d'attente des méthodes du verrouillage en cours (annulé dès la réponse ou au démontage). */
  const minuterieRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** Un verrouillage attend encore la liste des méthodes (sa déconnexion n'est pas encore décidée). */
  const verrouEnAttenteRef = useRef(false);
  authentifieRef.current = isAuthenticated;

  const arreterMinuterie = useCallback(() => {
    if (minuterieRef.current !== null) {
      clearTimeout(minuterieRef.current);
      minuterieRef.current = null;
    }
  }, []);

  // Démontage (rechargement à chaud, remontage) : le délai d'un verrouillage en cours ne doit pas
  // expirer plus tard et déconnecter la session d'une nouvelle instance. On l'annule, et si la
  // déconnexion n'était pas encore décidée on la fait tout de suite (choix sûr : base fermée).
  useEffect(() => () => {
    arreterMinuterie();
    verrouRef.current += 1;
    if (verrouEnAttenteRef.current) {
      verrouEnAttenteRef.current = false;
      api.totpAuth.logout().catch(() => {});
    }
  }, [arreterMinuterie]);

  useEffect(() => {
    let cancelled = false;
    setIsAuthLoading(true);
    setStartupError(null);
    (async () => {
      // Ouverture de la base hors du démarrage natif : une lecture lente des secrets
      // n'empêche pas la fenêtre de s'afficher, et un refus est montré à l'utilisateur.
      // L'écran de démarrage (index.html) suit ces étapes ; il est retiré une fois l'issue
      // connue, l'erreur éventuelle étant alors affichée par StartupScreen (avec « Réessayer »).
      splashStep('db');
      try {
        await api.startup.openDb();
      } catch (e) {
        if (!cancelled) {
          setStartupError(errorText(e));
          setIsAuthLoading(false);
          splashFinish();
        }
        return;
      }
      splashStep('session');
      let authenticated: boolean;
      try {
        const result = await api.totpAuth.sessionCheck();
        authenticated = result?.authenticated ?? false;
      } catch {
        authenticated = false;
      }
      if (!cancelled) {
        setIsAuthenticated(authenticated);
        setIsAuthLoading(false);
        splashFinish();
      }
    })();
    return () => { cancelled = true; };
  }, [attempt]);

  const retryStartup = useCallback(() => setAttempt(n => n + 1), []);

  const confirmAuth = useCallback(async (): Promise<boolean> => {
    const result = await api.totpAuth.sessionCheck();
    const authenticated = result?.authenticated ?? false;
    setIsAuthenticated(authenticated);
    return authenticated;
  }, []);

  /** Abandonne le verrouillage en attente (sa réponse tardive sera ignorée). */
  const abandonnerVerrouillage = useCallback(() => {
    arreterMinuterie();
    verrouEnAttenteRef.current = false;
    verrouRef.current += 1;
  }, [arreterMinuterie]);

  const logout = useCallback(() => {
    abandonnerVerrouillage();
    api.totpAuth.logout().catch(() => {});
    lockedRef.current = false;
    setIsLocked(false);
    focusManager.setFocused(undefined);
    setIsAuthenticated(false);
  }, [abandonnerVerrouillage]);

  const lock = useCallback(() => {
    // Rien à verrouiller avant la connexion (écran de connexion, premier lancement).
    if (lockedRef.current || !authentifieRef.current) return;
    // Application cachée tout de suite, avant toute réponse du backend : une réponse lente
    // (TPM, Windows Hello) ne laisse jamais les données affichées.
    lockedRef.current = true;
    const verrou = ++verrouRef.current;
    // Plus aucun rechargement des données pendant le verrouillage (base fermée).
    focusManager.setFocused(false);
    void queryClient.cancelQueries();
    setIsLocked(true);
    verrouEnAttenteRef.current = true;
    (async () => {
      // Sans méthode de connexion active (premier lancement), rien à protéger ni à reconnecter.
      // Sans réponse à temps, on considère l'installation protégée (base fermée).
      arreterMinuterie();
      const m = await Promise.race([
        api.connexion.methodes().catch(() => null),
        new Promise<null>(resolve => {
          minuterieRef.current = setTimeout(() => {
            minuterieRef.current = null;
            resolve(null);
          }, DELAI_METHODES_MS);
        }),
      ]);
      // Déverrouillé, reverrouillé ou démonté entre-temps : ce verrouillage n'a plus rien à faire
      // (la minuterie appartient alors au verrouillage suivant, ou a déjà été annulée).
      if (verrouRef.current !== verrou) return;
      arreterMinuterie();
      verrouEnAttenteRef.current = false;
      if (!lockedRef.current) return;
      if (m && !m.hello && !m.totp) {
        lockedRef.current = false;
        setIsLocked(false);
        focusManager.setFocused(undefined);
        return;
      }
      setIsAuthenticated(false);
      api.totpAuth.logout().catch(() => {});
    })();
  }, [queryClient, arreterMinuterie]);

  const unlock = useCallback(async (): Promise<boolean> => {
    const ok = await confirmAuth();
    if (!ok) return false;
    abandonnerVerrouillage();
    lockedRef.current = false;
    setIsLocked(false);
    focusManager.setFocused(undefined);
    void queryClient.invalidateQueries();
    return true;
  }, [confirmAuth, queryClient, abandonnerVerrouillage]);

  // Verrouillage par le système (veille, Win+L) : événement envoyé par le backend.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let actif = true;
    import('@tauri-apps/api/event')
      .then(({ listen }) => listen('session-verrouillee', () => lock()))
      .then(fn => { if (actif) unlisten = fn; else fn(); })
      .catch(() => { /* Mode navigateur (aperçu) : pas d'événement natif. */ });
    return () => { actif = false; unlisten?.(); };
  }, [lock]);

  useVerrouillageAuto(lock, isAuthenticated && !isLocked);

  return (
    <AuthContext.Provider
      value={{ isAuthenticated, isAuthLoading, isLocked, startupError, retryStartup, confirmAuth, logout, lock, unlock }}
    >
      {children}
    </AuthContext.Provider>
  );
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error('useAuth must be used inside <AuthProvider>');
  return ctx;
}
