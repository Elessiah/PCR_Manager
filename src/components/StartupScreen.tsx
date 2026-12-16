import { useEffect, useState } from 'react';
import { useAuth } from '../context/AuthContext';
import ReinitialisationApplication from '../modules/auth/ReinitialisationApplication';
import { estDossierMac, estReinitialisationInachevee } from '../modules/auth/reinitialisation';

/** Délai avant d'afficher l'aide sur une ouverture lente (ms). */
export const SLOW_HINT_DELAY_MS = 3000;

/**
 * Écran affiché tant que la base n'est pas ouverte au démarrage, ou si son ouverture a échoué.
 * Après quelques secondes d'attente, on explique la lenteur plutôt que de laisser un écran de
 * chargement muet.
 */
export default function StartupScreen() {
  const { startupError, retryStartup } = useAuth();
  const [showHint, setShowHint] = useState(false);
  const [elapsedS, setElapsedS] = useState(0);
  // Refus déterministe : « Réessayer » donnerait toujours la même erreur.
  const refusDefinitif = startupError ? estDossierMac(startupError) : false;

  useEffect(() => {
    if (startupError) return;
    setShowHint(false);
    setElapsedS(0);
    const t = setTimeout(() => setShowHint(true), SLOW_HINT_DELAY_MS);
    // Compteur visible : s'il avance, l'application n'est pas bloquée, seulement lente.
    const tick = setInterval(() => setElapsedS(s => s + 1), 1000);
    return () => {
      clearTimeout(t);
      clearInterval(tick);
    };
  }, [startupError]);

  return (
    <div className="min-h-screen bg-bg flex items-center justify-center p-4">
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-md p-8 espace-y-4 text-center">
        {startupError ? (
          <>
            <h1 className="text-lg font-semibold text-text">Démarrage impossible</h1>
            <p role="alert" className="text-sm text-danger whitespace-pre-line">{startupError}</p>
            {!refusDefinitif && (
              <button
                type="button"
                onClick={retryStartup}
                className="px-4 py-2 rounded-lg bg-accent text-white text-sm font-semibold hover:bg-accent/90 transition-colors"
              >
                Réessayer
              </button>
            )}
            {/* Démarrage bloqué (clé refusée, réinitialisation inachevée…) : seule issue pour
                repartir d'une installation vide, sur décision explicite de l'utilisateur. */}
            <div className="pt-2 espace-y-2">
              {/* Erreur souvent passagère (accès au Gestionnaire d'identifiants refusé, base
                  occupée) : réessayer d'abord, la réinitialisation efface tout. */}
              {!estReinitialisationInachevee(startupError) && !refusDefinitif && (
                <p className="text-textSoft text-xs">
                  Essayez d'abord « Réessayer » (après avoir fermé les autres programmes) : la
                  réinitialisation efface définitivement toutes les données de ce PC.
                </p>
              )}
              <ReinitialisationApplication />
            </div>
          </>
        ) : (
          <>
            <div
              aria-hidden="true"
              className="mx-auto h-8 w-8 rounded-full border-4 border-border border-t-accent animate-spin"
            />
            <p className="text-textSoft text-sm">Ouverture de la base de données…</p>
            <p className="text-textSoft text-xs font-mono">Temps écoulé : {elapsedS} s</p>
            {showHint && (
              <p className="text-textSoft text-xs">
                L'ouverture prend plus de temps que d'habitude (base volumineuse, disque occupé ou
                analyse antivirus). Patientez : tant que le compteur avance, PCR Manager
                fonctionne.
              </p>
            )}
          </>
        )}
      </div>
    </div>
  );
}
