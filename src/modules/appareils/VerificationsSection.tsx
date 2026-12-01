import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { statusFromDate, statusToBadgeVariant } from '../../lib/status';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Plus } from 'lucide-react';
import { formatDateFr } from '../../lib/dates';
import { jourDeTri } from '../../lib/deadlines';
import { VerificationFormModal } from './AppareilModals';
import { nextVerificationDue } from './labels';

interface VerificationsSectionProps {
  appareilId: number;
}

export default function VerificationsSection({ appareilId }: VerificationsSectionProps) {
  const [showModal, setShowModal] = useState(false);
  const { data: verifications = [] } = useQuery({
    queryKey: ['verifications'],
    queryFn: () => api.verification.list(),
  });

  const appareilVerifications = verifications.filter(v => v.appareil_id === appareilId);

  const getLatest = (type: string) => {
    return appareilVerifications
      .filter(v => v.type_ === type)
      .sort((a, b) => jourDeTri(b.date_realisation).localeCompare(jourDeTri(a.date_realisation)))[0];
  };

  const getNextDue = (type: string) => {
    const latest = getLatest(type);
    if (!latest) return null;
    return nextVerificationDue(type, latest.date_realisation);
  };

  const annuelleLatest = getLatest('annuelle_interne');
  const annuelleNext = getNextDue('annuelle_interne');
  const annuelleStatus = statusFromDate(annuelleNext, 3);

  const triennaleLatest = getLatest('triennale_externe');
  const triennaleNext = getNextDue('triennale_externe');
  const triennaleStatus = statusFromDate(triennaleNext, 3);

  return (
    <Card>
      <CardHead>
        <CardTitle>Vérification technique</CardTitle>
        <Button
          variant="primary"
          size="sm"
          className="inline-flex items-center gap-2"
          onClick={() => setShowModal(true)}
        >
          <Plus size={14} />
          Saisir
        </Button>
      </CardHead>
      <CardBody className="space-y-0">
        <div className="py-3 px-4 border-b border-border flex items-center gap-6">
          <div className="flex-1">
            <div className="font-medium text-sm">Vérification annuelle interne</div>
            <div className="text-xs text-textMuted mt-0.5">Réalisée par la PCR ou un organisme agréé · échéance 1 an</div>
          </div>
          <div className="min-w-32 text-right">
            <div className="text-xs text-textMuted uppercase tracking-wide mb-1">Dernier</div>
            <div className="text-sm font-mono">{formatDateFr(annuelleLatest?.date_realisation)}</div>
          </div>
          <div className="min-w-32 text-right">
            <div className="text-xs text-textMuted uppercase tracking-wide mb-1">Échéance</div>
            <div className="text-sm font-mono">{formatDateFr(annuelleNext)}</div>
          </div>
          <Badge variant={statusToBadgeVariant[annuelleStatus]}>
            {annuelleStatus === 'valide' && 'Valide'}
            {annuelleStatus === 'a_prevoir' && 'À prévoir'}
            {annuelleStatus === 'en_retard' && 'En retard'}
            {annuelleStatus === 'non_applicable' && 'N/A'}
          </Badge>
        </div>

        <div className="py-3 px-4 flex items-center gap-6">
          <div className="flex-1">
            <div className="font-medium text-sm">Vérification triennale externe</div>
            <div className="text-xs text-textMuted mt-0.5">Réalisée par un organisme agréé · échéance 3 ans</div>
          </div>
          <div className="min-w-32 text-right">
            <div className="text-xs text-textMuted uppercase tracking-wide mb-1">Dernier</div>
            <div className="text-sm font-mono">{formatDateFr(triennaleLatest?.date_realisation)}</div>
          </div>
          <div className="min-w-32 text-right">
            <div className="text-xs text-textMuted uppercase tracking-wide mb-1">Échéance</div>
            <div className="text-sm font-mono">{formatDateFr(triennaleNext)}</div>
          </div>
          <Badge variant={statusToBadgeVariant[triennaleStatus]}>
            {triennaleStatus === 'valide' && 'Valide'}
            {triennaleStatus === 'a_prevoir' && 'À prévoir'}
            {triennaleStatus === 'en_retard' && 'En retard'}
            {triennaleStatus === 'non_applicable' && 'N/A'}
          </Badge>
        </div>
      </CardBody>

      {showModal && <VerificationFormModal appareilId={appareilId} onClose={() => setShowModal(false)} />}
    </Card>
  );
}
