// Pastille d'un CQ interne de l'historique (cycle clos ou détaché) : réalisé, manqué ou non
// réalisé (cycle clos). Purement informative : n'entre jamais dans le statut de l'appareil.
// (Lot R : l'ancien bloc « Historique » de la carte CQ est remplacé par l'onglet « Historique ».)
import { Badge } from '../../components/ui/Badge';
import { formatDateFr } from '../../lib/dates';
import type { CqEtatHistorique } from '../../lib/cqCycles';

export function EtatBadge({ controle, closDate }: { controle: { etat: CqEtatHistorique; echeance: string }; closDate?: string }) {
  if (controle.etat === 'realise') {
    return <Badge variant="ok">Réalisé</Badge>;
  }
  if (controle.etat === 'manque') {
    return (
      <Badge
        variant="danger"
        className="opacity-70"
        title={`Échéance du ${formatDateFr(controle.echeance)} dépassée avant le contrôle externe suivant du ${formatDateFr(closDate)}`}
      >
        Manqué
      </Badge>
    );
  }
  return <Badge variant="neutral" icon={null}>Non réalisé (cycle clos)</Badge>;
}
