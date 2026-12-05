import { useEffect, useState } from 'react';
import { useAuth } from '../context/AuthContext';

/** Délai avant d'afficher l'aide sur la demande d'accès au trousseau (ms). */
export const KEYCHAIN_HINT_DELAY_MS = 3000;

/**
 * Écran affiché tant que la base n'est pas ouverte au démarrage, ou si son ouverture a échoué.
 * Une demande d'accès au trousseau macOS peut être cachée derrière la fenêtre : après quelques
 * secondes d'attente, on l'indique plutôt que de laisser un écran de chargement muet.
 */
export default function StartupScreen() {
  const { startupError, retryStartup } = useAuth();
  const [showHint, setShowHint] = useState(false);

  useEffect(() => {
    if (startupError) return;
    setShowHint(false);
    const t = setTimeout(() => setShowHint(true), KEYCHAIN_HINT_DELAY_MS);
    return () => clearTimeout(t);
  }, [startupError]);

  return (
    <div className="min-h-screen bg-bg flex items-center justify-center p-4">
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-md p-8 space-y-4 text-center">
        {startupError ? (
          <>
            <h1 className="text-lg font-semibold text-text">Démarrage impossible</h1>
            <p role="alert" className="text-sm text-danger whitespace-pre-line">{startupError}</p>
            <button
              type="button"
              onClick={retryStartup}
              className="px-4 py-2 rounded-lg bg-accent text-white text-sm font-semibold hover:bg-accent/90 transition-colors"
            >
              Réessayer
            </button>
          </>
        ) : (
          <>
            <p className="text-textSoft text-sm">Ouverture de la base de données…</p>
            {showHint && (
              <p className="text-textSoft text-xs">
                macOS demande peut-être l'accès au trousseau : la fenêtre de mot de passe peut
                être cachée derrière PCR Manager (Cmd+Tab ou Mission Control). Saisissez le mot
                de passe de la session puis cliquez « Toujours autoriser ».
              </p>
            )}
          </>
        )}
      </div>
    </div>
  );
}
