import { useEffect, useState } from 'react';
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

  useEffect(() => {
    api.connexion.methodes()
      .then(setMethodes)
      .catch(() => setErreur('Impossible de connaître les méthodes de connexion. Relancez PCR Manager.'));
  }, []);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="verrouillage-titre"
      className="fixed top-0 right-0 bottom-0 left-0 z-[1000] bg-bg flex items-center justify-center p-4"
    >
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 space-y-6">
        <div className="text-center space-y-1">
          <h1 id="verrouillage-titre" className="text-xl font-bold text-text">Session verrouillée</h1>
          <p className="text-textSoft text-sm">
            Reconnectez-vous pour reprendre : une saisie en cours est conservée.
          </p>
        </div>
        {erreur && <p role="alert" className="text-danger text-sm text-center">{erreur}</p>}
        {methodes && <ConnexionMethodes methodes={methodes} onSucces={unlock} />}
      </div>
    </div>
  );
}
