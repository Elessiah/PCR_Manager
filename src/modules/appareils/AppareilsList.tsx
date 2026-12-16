import { useState, useEffect } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { api } from '../../lib/api';
import { statusToBadgeVariant, type StatusColor } from '../../lib/status';
import { LIBELLE_STATUT_GLOBAL, prioriteEcheances, useAppareilsEcheances, type AppareilGlobalStatus, type EcheanceKind } from '../../lib/appareilEcheances';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Card } from '../../components/ui/Card';
import { formatDateFr } from '../../lib/dates';
import { Plus, Search, ChevronRight } from 'lucide-react';
import { AppareilFormModal } from './AppareilModals';
import { useEtablissementId } from '../../context/EtablissementActifContext';

export default function AppareilsList() {
  const etablissementId = useEtablissementId();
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
    queryKey: ['appareils', etablissementId],
    queryFn: () => api.appareil.list(etablissementId),
  });

  // Échéances de chaque appareil (lot H) : mêmes calculs que la fiche, le tableau de bord et Actions.
  const jour = useTodayIso();
  const echeancesAppareils = useAppareilsEcheances(appareils, jour);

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

  /** Pire statut et plus proche échéance d'un groupe d'échéances (VT, ou CQ). */
  const resume = (appareilId: number, kinds: EcheanceKind[]): { status: string; deadline: string | null } => {
    const liste = (echeancesAppareils.get(appareilId) ?? []).filter(e => kinds.includes(e.kind));
    const deadline = liste.map(e => e.deadline).filter((d): d is string => Boolean(d)).sort()[0] ?? null;
    if (liste.length === 0) return { status: 'non_applicable', deadline };
    // Même priorité que le statut global (décision du 07/12/2026) : une échéance jamais
    // renseignée empêche « À jour » ; un élément jamais réalisé donne « À venir ».
    const p = prioriteEcheances(liste, e => e.status === 'non_applicable');
    if (p === 'non_renseigne') return { status: liste.every(e => e.status === 'non_applicable') ? 'non_applicable' : 'incomplet', deadline };
    return { status: p, deadline };
  };
  const nombreAr = (appareilId: number) => (echeancesAppareils.get(appareilId) ?? []).filter(e => e.kind === 'ar').length;

  const statusLabel = (status: string) => {
    switch (status) {
      case 'non_applicable':
        return 'Non saisi';
      default:
        // Mêmes libellés que l'en-tête de la fiche (À jour, À venir, À prévoir, En retard, À compléter).
        return LIBELLE_STATUT_GLOBAL[status as AppareilGlobalStatus] ?? status;
    }
  };

  return (
    <div className="espace-y-4">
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
            autoComplete="off"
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
              const verif = resume(a.id, ['vt_interne', 'vt_externe']);
              const cq = resume(a.id, ['cq_interne', 'cq_externe']);
              const variante = (st: string) => (st === 'incomplet' ? 'neutral' : st === 'a_venir' ? 'accent' : statusToBadgeVariant[st as StatusColor]);
              const ar = nombreAr(a.id);

              return (
                <TR
                  key={a.id}
                  className="cursor-pointer"
                  onClick={() => navigate(`/appareils/${a.id}`)}
                >
                  <TD>
                    <div className="font-semibold inline-flex items-center gap-1.5">
                      {a.designation}
                      {ar > 0 && (
                        <Badge variant="warn" icon={null} title={`${ar} élément${ar > 1 ? 's' : ''} « À réaliser » de la vérification technique interne`} data-testid={`badge-ar-${a.id}`}>
                          AR
                        </Badge>
                      )}
                    </div>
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
                    <Badge variant={variante(verif.status)} icon={verif.status === 'a_venir' ? null : undefined}>{statusLabel(verif.status)}</Badge>
                    <div className="text-textSoft font-mono text-[11.5px] mt-1">
                      Échéance {formatDateFr(verif.deadline)}
                    </div>
                  </TD>
                  <TD>
                    <Badge variant={variante(cq.status)} icon={cq.status === 'a_venir' ? null : undefined}>{statusLabel(cq.status)}</Badge>
                    <div className="text-textSoft font-mono text-[11.5px] mt-1">
                      Prochain {formatDateFr(cq.deadline)}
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
