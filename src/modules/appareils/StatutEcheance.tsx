// Ligne « Dernier / Échéance / statut » d'un suivi périodique de la fiche appareil (lot H).
import type { ReactNode } from 'react';
import { Badge } from '../../components/ui/Badge';
import { formatDateFr } from '../../lib/dates';
import { statusToBadgeVariant, type StatusColor } from '../../lib/status';

export function StatutBadge({ status, nonSaisi = 'Non renseignée' }: { status: StatusColor; nonSaisi?: string }) {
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
      <StatutBadge status={status} />
    </div>
  );
}
