// Ligne « Dernier / Échéance / statut » d'un suivi périodique de la fiche appareil (lot H).
import type { ReactNode } from 'react';
import { Badge } from '../../components/ui/Badge';
import { formatDateFr } from '../../lib/dates';
import { statusToBadgeVariant, type StatusColor } from '../../lib/status';

/**
 * Pastille d'une échéance. `fait` (décision du 07/12/2026) : un élément PAS ENCORE FAIT dont
 * l'échéance est hors de la fenêtre d'alerte (CQ interne planifié, VT jamais faite comptée
 * depuis la mise en service…) s'affiche « À venir » (pastille d'information), et non « Valide »
 * (vert) : « Valide » est réservé à un élément fait dont l'échéance suivante est lointaine.
 * Affichage seulement : le statut calculé (compteurs, statut de l'appareil, Actions) ne change pas.
 */
export function StatutBadge({ status, nonSaisi = 'Non renseignée', fait = true }: { status: StatusColor; nonSaisi?: string; fait?: boolean }) {
  if (status === 'valide' && !fait) {
    return <Badge variant="accent" icon={null}>À venir</Badge>;
  }
  return (
    <Badge variant={statusToBadgeVariant[status]}>
      {status === 'valide' && 'Valide'}
      {status === 'a_prevoir' && 'À prévoir'}
      {status === 'en_retard' && 'En retard'}
      {status === 'non_applicable' && nonSaisi}
    </Badge>
  );
}

export default function StatutEcheance({ label, sub, derniere, deadline, status, derniereLabel = 'Dernière', children }: {
  label: string;
  sub: ReactNode;
  derniere: string | null | undefined;
  deadline: string | null | undefined;
  status: StatusColor;
  derniereLabel?: string;
  children?: ReactNode;
}) {
  return (
    <div className="grid items-center gap-6 py-3.5" style={{ gridTemplateColumns: '1fr auto auto auto' }}>
      <div>
        <div className="font-semibold text-[14px]">{label}</div>
        <div className="text-textSoft text-[12.5px] mt-px">{sub}</div>
        {children}
      </div>
      <div>
        <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.05em]">{derniereLabel}</div>
        <div className="font-mono text-[13px]">{formatDateFr(derniere)}</div>
      </div>
      <div>
        <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.05em]">Échéance</div>
        <div className="font-mono text-[13px]">{formatDateFr(deadline)}</div>
      </div>
      {/* Sans réalisation précédente, l'élément n'a jamais été fait : « À venir », pas « Valide ». */}
      <StatutBadge status={status} fait={Boolean(derniere)} />
    </div>
  );
}
