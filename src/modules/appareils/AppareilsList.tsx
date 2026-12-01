import { useState, useEffect } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { api } from '../../lib/api';
import { statusFromDate, statusToBadgeVariant } from '../../lib/status';
import { isRealise, splitCqCycles } from '../../lib/cqCycles';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Card } from '../../components/ui/Card';
import { formatDateFr, jourIso } from '../../lib/dates';
import { jourDeTri } from '../../lib/deadlines';
import { Plus, Search, ChevronRight } from 'lucide-react';
import { AppareilFormModal } from './AppareilModals';
import { nextVerificationDue } from './labels';

export default function AppareilsList() {
  const navigate = useNavigate();
  const [searchQuery, setSearchQuery] = useState('');
  const [showAdd, setShowAdd] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key === 'n') { e.preventDefault(); setShowAdd(true); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const { data: appareils = [] } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
  });

  const { data: verifications = [] } = useQuery({
    queryKey: ['verifications'],
    queryFn: () => api.verification.list(),
  });

  const { data: controles = [] } = useQuery({
    queryKey: ['controles'],
    queryFn: () => api.controleQualite.list(),
  });

  const filtered = appareils.filter(a => {
    const query = searchQuery.toLowerCase();
    return (
      a.designation.toLowerCase().includes(query) ||
      (a.marque?.toLowerCase().includes(query) ?? false) ||
      (a.modele?.toLowerCase().includes(query) ?? false) ||
      (a.numero_serie?.toLowerCase().includes(query) ?? false) ||
      (a.lieu_utilisation?.toLowerCase().includes(query) ?? false)
    );
  });

  const getLatestVerification = (appareilId: number, type: string) => {
    return verifications
      .filter(v => v.appareil_id === appareilId && v.type_ === type)
      .sort((a, b) => jourDeTri(b.date_realisation).localeCompare(jourDeTri(a.date_realisation)))[0];
  };

  const getNextVerificationDue = (appareilId: number, type: string) => {
    const latest = getLatestVerification(appareilId, type);
    if (!latest) return null;
    return nextVerificationDue(type, latest.date_realisation);
  };

  const getVerificationStatus = (appareilId: number) => {
    const annual = getNextVerificationDue(appareilId, 'annuelle_interne');
    const triennial = getNextVerificationDue(appareilId, 'triennale_externe');
    const earliest = [annual, triennial].filter(Boolean).sort()[0];
    const status = statusFromDate(earliest, 3);
    // Même règle que la fiche : une vérification jamais saisie empêche d'afficher « À jour ».
    if (status === 'valide' && (!annual || !triennial)) return 'incomplet';
    return status;
  };

  const getNextControleQualite = (appareilId: number) => {
    // Cycle courant uniquement : les internes des anciens cycles et les orphelins sont ignorés.
    // Ses internes et son externe s'il n'est pas réalisé (ancienne saisie), comme la fiche.
    const cycle = splitCqCycles(controles.filter(c => c.appareil_id === appareilId)).current;
    const nonRealises = (cycle ? [cycle.externe, ...cycle.internes] : [])
      .filter(c => !isRealise(c))
      .sort((a, b) => jourIso(a.date_echeance).localeCompare(jourIso(b.date_echeance)));
    // Un CQ en retard l'emporte sur le prochain à venir (sinon la colonne paraîtrait à jour).
    return nonRealises[0] ? jourIso(nonRealises[0].date_echeance) : null;
  };

  const getControleQualiteStatus = (appareilId: number) => {
    const next = getNextControleQualite(appareilId);
    return statusFromDate(next, 3);
  };

  const statusLabel = (status: string) => {
    switch (status) {
      case 'valide':
        return 'À jour';
      case 'a_prevoir':
        return 'À prévoir';
      case 'en_retard':
        return 'En retard';
      case 'non_applicable':
        return 'Non saisi';
      case 'incomplet':
        return 'À compléter';
      default:
        return status;
    }
  };

  return (
    <div className="space-y-4">
      <PageHead
        title="Appareils"
        sub={`${appareils.length} appareils radiologiques sous contrôle réglementaire`}
        actions={
          <Button
            variant="primary"
            className="inline-flex items-center gap-2"
            onClick={() => setShowAdd(true)}
            title="Ajouter un appareil (CTRL+N)"
          >
            <Plus size={14} />
            Ajouter un appareil
          </Button>
        }
      />

      <div className="flex items-center gap-2.5">
        <div className="flex items-center gap-2 bg-surface border border-border rounded px-2.5 py-1.5 w-[340px]">
          <Search size={14} className="text-textSoft" />
          <input
            value={searchQuery}
            onChange={e => setSearchQuery(e.target.value)}
            placeholder="Rechercher un appareil"
            className="bg-transparent border-0 outline-0 flex-1 text-[13px] placeholder:text-textSoft"
          />
        </div>
        <div className="flex-1" />
        <span className="text-textSoft font-mono text-[12.5px]">{filtered.length} résultats</span>
      </div>

      <Card className="p-0 overflow-hidden">
        <Table>
          <THead>
            <TR>
              <TH>Désignation</TH>
              <TH>Numéro de série</TH>
              <TH>Lieu</TH>
              <TH>Vérification technique</TH>
              <TH>Contrôle qualité</TH>
              <TH className="w-12" />
            </TR>
          </THead>
          <TBody>
            {filtered.map(a => {
              const verifStatus = getVerificationStatus(a.id);
              const cqStatus = getControleQualiteStatus(a.id);
              const verifVariant = verifStatus === 'incomplet' ? 'neutral' : statusToBadgeVariant[verifStatus];
              const cqVariant = statusToBadgeVariant[cqStatus];
              const nextVerifDate = getNextVerificationDue(a.id, 'annuelle_interne') || getNextVerificationDue(a.id, 'triennale_externe');
              const nextCqDate = getNextControleQualite(a.id);

              return (
                <TR
                  key={a.id}
                  className="cursor-pointer"
                  onClick={() => navigate(`/appareils/${a.id}`)}
                >
                  <TD>
                    <div className="font-semibold">{a.designation}</div>
                    <div className="text-textSoft text-[12px] mt-px">
                      {[a.marque, a.modele].filter(Boolean).join(' · ')}
                    </div>
                  </TD>
                  <TD>
                    <span className="font-mono tabular-nums text-[12.5px] text-textMuted">
                      {a.numero_serie ?? '—'}
                    </span>
                  </TD>
                  <TD className="text-textMuted">
                    <span>{a.lieu_utilisation}</span>
                    {Boolean(a.utilisation_partagee) && (
                      <Badge variant="neutral" icon={null} className="ml-1.5">
                        partagé
                      </Badge>
                    )}
                  </TD>
                  <TD>
                    <Badge variant={verifVariant}>{statusLabel(verifStatus)}</Badge>
                    <div className="text-textSoft font-mono text-[11.5px] mt-1">
                      Échéance {formatDateFr(nextVerifDate)}
                    </div>
                  </TD>
                  <TD>
                    <Badge variant={cqVariant}>{statusLabel(cqStatus)}</Badge>
                    <div className="text-textSoft font-mono text-[11.5px] mt-1">
                      Prochain {formatDateFr(nextCqDate)}
                    </div>
                  </TD>
                  <TD className="text-right">
                    <ChevronRight size={14} className="text-textSoft" />
                  </TD>
                </TR>
              );
            })}
          </TBody>
        </Table>
      </Card>

      {showAdd && <AppareilFormModal onClose={() => setShowAdd(false)} />}
    </div>
  );
}
