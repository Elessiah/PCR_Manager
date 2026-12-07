// Lien « Voir tout l'historique » des cartes de la fiche appareil (décision du 07/12/2026) :
// les cartes ne montrent que les dernières entrées, l'onglet « Historique » montre tout.
// Lien interne : le garde des sections en cours de modification (lot O2) l'intercepte.
import { Link } from 'react-router';

export default function LienHistorique({ appareilId, plus, quoi }: {
  appareilId: number;
  /** Nombre d'entrées plus anciennes, non montrées sur la carte. */
  plus: number;
  /** Ce que la carte montre (« vérification technique interne »…), pour le libellé accessible. */
  quoi: string;
}) {
  return (
    <div className="pt-1">
      <Link
        to={`/appareils/${appareilId}?onglet=historique`}
        className="text-[12.5px] text-accent hover:underline"
        aria-label={`Voir tout l'historique (${quoi})${plus > 0 ? `, ${plus} ${plus > 1 ? 'entrées plus anciennes' : 'entrée plus ancienne'}` : ''}`}
        data-testid="lien-historique"
      >
        Voir tout l'historique{plus > 0 ? ` (${plus} plus ${plus > 1 ? 'anciennes' : 'ancienne'})` : ''}
      </Link>
    </div>
  );
}
