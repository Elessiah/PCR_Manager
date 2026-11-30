// Pastille « Date à compléter » / « Date à vérifier » et bouton de saisie de la date, pour les CQ
// « Réalisé » hérités sans date de réalisation, ou dont la date est dans le futur. Non alarmant :
// ces lignes ne sont jamais « en retard » et ne comptent pas dans les compteurs d'actions.
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { formatDateFr, todayIso } from '../../lib/dates';
import { dateACompleter, dateAVerifier } from '../../lib/cqCycles';
import type { ControleQualite } from '../../types/domain';

export type CqDateEtat = 'completer' | 'verifier' | null;

export function cqDateEtat(c: ControleQualite): CqDateEtat {
  if (dateACompleter(c)) return 'completer';
  if (dateAVerifier(c, todayIso())) return 'verifier';
  return null;
}

export function CqDateBadge({ controle }: { controle: ControleQualite }) {
  const etat = cqDateEtat(controle);
  if (!etat) return null;
  return etat === 'completer' ? (
    <Badge variant="warn" title="Ce contrôle est noté « Réalisé » sans date de réalisation (ancienne saisie).">
      Date à compléter
    </Badge>
  ) : (
    <Badge variant="warn" title={`La date de réalisation (${formatDateFr(controle.date_realisation)}) est dans le futur.`}>
      Date à vérifier
    </Badge>
  );
}

/** Bouton qui ouvre la modale de saisie de la date ; absent si la date est correcte. */
export function CqDateButton({ controle, libelle, onClick }: {
  controle: ControleQualite;
  libelle: string;
  onClick: (c: ControleQualite) => void;
}) {
  const etat = cqDateEtat(controle);
  if (!etat) return null;
  return (
    <Button
      variant="ghost"
      size="sm"
      id={`cq-date-btn-${controle.id}`}
      onClick={() => onClick(controle)}
      aria-label={`${etat === 'completer' ? 'Compléter la date' : 'Corriger la date'} : ${libelle}`}
    >
      {etat === 'completer' ? 'Compléter la date' : 'Corriger la date'}
    </Button>
  );
}
