import { useCallback, useEffect, useRef, useState } from 'react';
import { api, type MethodesConnexion } from '../../lib/api';
import { useAuth } from '../../context/AuthContext';
import ConnexionMethodes from './ConnexionMethodes';

/**
 * Écran de verrouillage (lot W2) : affiché par-dessus l'application verrouillée (veille, Win+L,
 * inactivité, application réduite). Le contenu reste monté mais caché (`display: none`,
 * `inert`) : une saisie non enregistrée est gardée en mémoire seulement, jamais sur disque, et
 * retrouvée après la reconnexion. Fermer l'application la perd.
 */
export default function EcranVerrouillage() {
  const { unlock } = useAuth();
  const [methodes, setMethodes] = useState<MethodesConnexion | null>(null);
  const [erreur, setErreur] = useState<string | null>(null);

  const dialogRef = useRef<HTMLDivElement>(null);

  const charger = useCallback(() => {
    setErreur(null);
    api.connexion.methodes()
      .then(setMethodes)
      .catch(() => setErreur('Impossible de connaître les méthodes de connexion. Réessayez ; si l\'erreur persiste, relancez PCR Manager (la saisie non enregistrée sera perdue).'));
  }, []);

  useEffect(() => {
    dialogRef.current?.focus();
    charger();
  }, [charger]);

  return (
    <div
      ref={dialogRef}
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-labelledby="verrouillage-titre"
      className="fixed top-0 right-0 bottom-0 left-0 z-1000 bg-bg flex items-center justify-center p-4 focus:outline-hidden"
    >
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 espace-y-6">
        <div className="text-center espace-y-1">
          <h1 id="verrouillage-titre" className="text-xl font-bold text-text">Session verrouillée</h1>
          <p className="text-textSoft text-sm">
            Reconnectez-vous pour reprendre : une saisie en cours est conservée en mémoire. Fermer l'application la perd.
          </p>
        </div>
        {erreur && (
          <div className="espace-y-2 text-center">
            <p role="alert" className="text-danger text-sm">{erreur}</p>
            <button
              type="button"
              onClick={charger}
              className="px-4 py-2 text-sm border border-border rounded-lg hover:bg-surface2"
            >
              Réessayer
            </button>
          </div>
        )}
        {methodes && <ConnexionMethodes methodes={methodes} onSucces={unlock} />}
      </div>
    </div>
  );
}
