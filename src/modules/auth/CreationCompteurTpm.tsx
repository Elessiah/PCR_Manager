import { useCallback, useState } from 'react';
import { api } from '../../lib/api';
import { compteurErrorMessage } from './authErrors';

interface Props {
  /** Appelé une fois le compteur créé et vérifié côté Rust. */
  onCree: () => void;
  /** Bouton « Annuler » (configuration du code) ; absent à la connexion. */
  onAnnuler?: () => void;
}

/**
 * Création du compteur de tentatives du code TOTP dans la puce de sécurité (lot W2, décision
 * utilisateur du 16/12/2026) : Windows demande une confirmation (droits d'administrateur), une
 * seule fois par poste. Aucune donnée n'est transmise.
 */
export default function CreationCompteurTpm({ onCree, onAnnuler }: Props) {
  const [enCours, setEnCours] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const creer = useCallback(async () => {
    setEnCours(true);
    setError(null);
    try {
      await api.connexion.compteurTotpCreer();
      onCree();
    } catch (e) {
      setError(compteurErrorMessage(e));
    } finally {
      setEnCours(false);
    }
  }, [onCree]);

  return (
    <div className="espace-y-3 rounded-lg border border-border bg-surface2 p-4" aria-busy={enCours || undefined}>
      <p className="text-sm font-semibold text-text">Compteur de tentatives à créer</p>
      <p className="text-sm text-textSoft">
        Pour limiter les essais de code, PCR Manager compte les tentatives dans la puce de sécurité (TPM)
        de ce poste. Ce compteur doit être créé une seule fois : <strong>Windows va vous demander une
        confirmation</strong> (droits d'administrateur). Rien d'autre n'est modifié et aucune donnée n'est transmise.
      </p>
      {error && <p role="alert" className="text-danger text-sm">{error}</p>}
      <button
        type="button"
        onClick={creer}
        disabled={enCours}
        className="w-full py-2 rounded-lg bg-accent text-white font-semibold text-sm hover:bg-accent/90 disabled:opacity-60 transition-colors"
      >
        {enCours ? 'En attente de la confirmation de Windows…' : 'Créer le compteur'}
      </button>
      {onAnnuler && (
        <button
          type="button"
          onClick={onAnnuler}
          disabled={enCours}
          className="w-full py-2 text-xs text-textSoft hover:text-text transition-colors disabled:opacity-60"
        >
          Annuler
        </button>
      )}
    </div>
  );
}
