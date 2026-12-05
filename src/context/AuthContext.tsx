import { createContext, useContext, useState, useCallback, useEffect, type ReactNode } from 'react';
import { api } from '../lib/api';
import { useAutoLogout } from '../hooks/useAutoLogout';
import { splashFinish, splashStep } from '../lib/splash';

interface AuthContextValue {
  isAuthenticated: boolean;
  isAuthLoading: boolean;
  /** Échec de l'ouverture de la base au démarrage (ex. accès au trousseau refusé). */
  startupError: string | null;
  retryStartup: () => void;
  confirmAuth: () => Promise<boolean>;
  logout: () => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

function errorText(e: unknown): string {
  if (typeof e === 'string' && e.trim()) return e;
  if (e instanceof Error && e.message) return e.message;
  return "Impossible d'ouvrir la base de données.";
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [isAuthenticated, setIsAuthenticated] = useState(false);
  const [isAuthLoading, setIsAuthLoading] = useState(true);
  const [startupError, setStartupError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setIsAuthLoading(true);
    setStartupError(null);
    (async () => {
      // Ouverture de la base hors du démarrage natif : une demande d'accès au trousseau
      // n'empêche plus la fenêtre de s'afficher, et un refus est montré à l'utilisateur.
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

  const logout = useCallback(() => {
    api.totpAuth.logout().catch(() => {});
    setIsAuthenticated(false);
  }, []);

  useAutoLogout(logout, isAuthenticated);

  return (
    <AuthContext.Provider
      value={{ isAuthenticated, isAuthLoading, startupError, retryStartup, confirmAuth, logout }}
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
