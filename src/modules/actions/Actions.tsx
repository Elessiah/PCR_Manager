import { useState } from 'react';
import { useQuery, useQueries } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { ChevronRight } from 'lucide-react';
import { api } from '../../lib/api';
import { statusFromDate, statusToBadgeVariant } from '../../lib/status';
import { ETAB_STATUS_LABELS, etablissementEcheances, etablissementLabel } from '../../lib/etablissementEcheances';
import { useEtablissement } from '../../hooks/useEtablissement';
import type { Habilitation, HabilitationStatus } from '../../types/domain';
import { PageHead } from '../../components/ui/PageHead';
import { Card } from '../../components/ui/Card';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Badge } from '../../components/ui/Badge';
import { Dot } from '../../components/ui/Dot';
import { formatDateFr } from '../../lib/dates';
import { habilitationItemStatuses, useAlertDelayConfig } from '../../lib/alertDelays';
import { relativeDayLabel } from '../../lib/relativeDays';
import { urlFicheAppareil, useAppareilsEcheances } from '../../lib/appareilEcheances';
import { competenceActions, formationActions } from '../../lib/evaluationActions';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import { Button } from '../../components/ui/Button';
import { ArFaitModal } from '../appareils/ArFaitModal';
import type { StatusColor } from '../../lib/status';

/** Délai d'alerte « À prévoir » des items sans délai (non renseignés : sans effet). */
const SANS_DELAI = 3;

type FilterValue = 'tout' | 'en_retard' | 'a_venir' | 'non_renseigne' | 'verification' | 'formation' | 'controle' | 'visite_med' | 'dosimetrie' | 'formation_appareil' | 'evaluation' | 'etablissement' | 'rapport';
type ActionCategory = 'verification' | 'controle' | 'formation' | 'visite_med' | 'dosimetrie' | 'formation_appareil' | 'evaluation' | 'etablissement' | 'rapport';

interface Action {
  id: string;
  categorie: ActionCategory;
  libelle: string;
  deadline: string | null;
  /** Délai d'alerte « À prévoir » (mois) : par item pour les habilitations, réglable pour les appareils. */
  alertMonths: number;
  /** Statut imposé : élément « À réaliser » (« À prévoir ») ou rapport manquant. */
  statut?: StatusColor;
  /** Élément « À réaliser » d'une VT interne : « Marquer comme fait ». */
  ar?: { itemId: number; depuis: string };
  cible: {
    type: 'appareil' | 'travailleur' | 'etablissement';
    id: number;
    label: string;
  };
}

export default function Actions() {
  const navigate = useNavigate();
  const [filter, setFilter] = useState<FilterValue>('tout');
  const [arEnCours, setArEnCours] = useState<{ itemId: number; depuis: string; libelle: string } | null>(null);
  const jour = useTodayIso();

  const { data: appareils = [] } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
  });

  // VT interne / externe, CQ en chaîne, éléments « À réaliser » et rapports manquants (lot H).
  const echeancesAppareils = useAppareilsEcheances(appareils, jour);

  const { data: travailleurs = [] } = useQuery({
    queryKey: ['travailleurs'],
    queryFn: () => api.travailleur.list(),
  });

  const alertConfig = useAlertDelayConfig();
  const etablissement = useEtablissement();

  const habilitationQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', 'raw', t.id],
      queryFn: () => api.habilitation.getForTravailleur(t.id),
    })),
  });

  const habilitations = new Map<number, Habilitation>();
  habilitationQueries.forEach((q, idx) => {
    if (q.data && travailleurs[idx]) {
      habilitations.set(travailleurs[idx].id, q.data);
    }
  });

  // Statut calculé par le backend (inclut competences_ok) — même cache que TravailleursList
  const habStatusQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', t.id],
      queryFn: () => api.habilitation.compute(t.id),
    })),
  });

  const habStatuses = new Map<number, HabilitationStatus>();
  habStatusQueries.forEach((q, idx) => {
    if (q.data && travailleurs[idx]) {
      habStatuses.set(travailleurs[idx].id, q.data as HabilitationStatus);
    }
  });

  // Appareils assignés sans date de formation (lot G), même cache que le tableau de bord.
  const { data: aFormer = [] } = useQuery({
    queryKey: ['formations', 'aFormer'],
    queryFn: () => api.formation.aFormer(),
  });
  // Dernière évaluation terminée de chaque travailleur (lot F).
  const { data: dernieresEvaluations = [], isSuccess: dernieresConnues } = useQuery({
    queryKey: ['evaluations', 'dernieres'],
    queryFn: () => api.evaluation.dernieres(),
  });
  const buildActions = (): Action[] => {
    const actions: Action[] = [];
    const appareilMap = new Map(appareils.map(a => [a.id, a]));

    // Appareils : une action par échéance (VT, CQ), élément « À réaliser » ou rapport manquant.
    appareils.forEach((appareil) => {
      (echeancesAppareils.get(appareil.id) ?? []).forEach((e) => {
        actions.push({
          id: e.id,
          categorie: e.categorie,
          libelle: e.libelle,
          deadline: e.deadline,
          alertMonths: e.alertMonths,
          statut: e.kind === 'ar' || e.kind === 'rapport_manquant' ? e.status : undefined,
          ar: e.kind === 'ar' && e.itemId !== undefined ? { itemId: e.itemId, depuis: e.depuis ?? '' } : undefined,
          cible: { type: 'appareil', id: appareil.id, label: appareil.designation },
        });
      });
    });

    // Actions Formation et Visite médicale à partir des habilitations
    travailleurs.forEach((travailleur) => {
      const hab = habilitations.get(travailleur.id);
      if (!hab) return;

      const cibleTravailleur = {
        type: 'travailleur' as const,
        id: travailleur.id,
        label: `${travailleur.prenom} ${travailleur.nom}`,
      };

      // Échéances (null = non renseigné) : formation RP travailleurs 3 ans (CDC §5),
      // patients 7 ans, visite médicale péremption > durée > 1 an.
      // Délai d'alerte par item, comme la fiche travailleur : travailleur > établissement > défaut.
      // Dosimétrie (lot E) : sans échéance ; seule une dosimétrie non inscrite est signalée.
      const it = habilitationItemStatuses(hab, alertConfig);
      const item = (id: string, categorie: ActionCategory, libelle: string, x: { deadline: string | null; alertMonths: number | null }): Action =>
        ({ id: `${id}-${travailleur.id}`, categorie, libelle, deadline: x.deadline, alertMonths: x.alertMonths ?? SANS_DELAI, cible: cibleTravailleur });
      if (it.dosimetrie_passive.status === 'non_applicable') {
        actions.push(item('dosimetrie_passive', 'dosimetrie', 'Dosimétrie passive', it.dosimetrie_passive));
      }
      if (it.dosimetrie_operationnelle.status === 'non_applicable') {
        actions.push(item('dosimetrie_op', 'dosimetrie', 'Dosimétrie opérationnelle', it.dosimetrie_operationnelle));
      }
      actions.push(item('formation', 'formation', 'Formation radioprotection travailleurs', it.formation_rp_travailleur));
      actions.push(item('formation_patients', 'formation', 'Formation radioprotection patients', it.formation_rp_patient));
      actions.push(item('visite_med', 'visite_med', 'Visite médicale', it.visite_medicale));
    });

    // Formation aux appareils (lot G) : « À former : <appareil> », une action par appareil
    // assigné sans date de formation, sans échéance.
    travailleurs.forEach((travailleur) => {
      formationActions(aFormer, travailleur.id, (appareilId) => appareilMap.get(appareilId)?.designation).forEach((f) => {
        actions.push({
          id: `${f.id}-${travailleur.id}`,
          categorie: 'formation_appareil',
          libelle: f.libelle,
          deadline: null,
          alertMonths: SANS_DELAI,
          cible: { type: 'travailleur', id: travailleur.id, label: `${travailleur.prenom} ${travailleur.nom}` },
        });
      });
    });

    // Évaluation des compétences « Non évalué » ou « Évaluation à compléter » (lot F) : une
    // action par travailleur concerné, sans échéance.
    travailleurs.forEach((travailleur) => {
      const status = habStatuses.get(travailleur.id);
      const derniere = dernieresEvaluations.find((e) => e.travailleur_id === travailleur.id);
      competenceActions(status?.details, derniere, dernieresConnues).forEach((c) => {
        actions.push({
          id: `${c.id}-${travailleur.id}`,
          categorie: 'evaluation',
          libelle: c.libelle,
          deadline: null,
          alertMonths: SANS_DELAI,
          cible: {
            type: 'travailleur',
            id: travailleur.id,
            label: `${travailleur.prenom} ${travailleur.nom}`,
          },
        });
      });
    });

    // Établissement : numéro d'enregistrement (rappel 6 mois) et inventaire IRSN (rappel 1 mois).
    etablissementEcheances(etablissement).forEach((e) => {
      actions.push({
        id: `etablissement-${e.type}`,
        categorie: 'etablissement',
        libelle: e.libelle,
        deadline: e.deadline,
        alertMonths: e.alertMonths,
        cible: { type: 'etablissement', id: etablissement?.id ?? 1, label: etablissementLabel(etablissement) },
      });
    });

    return actions;
  };

  const actionStatus = (a: Action): StatusColor => a.statut ?? statusFromDate(a.deadline, a.alertMonths);

  const allActions = buildActions().filter((a) => {
    const s = actionStatus(a);
    return s === 'en_retard' || s === 'a_prevoir' || s === 'non_applicable';
  });

  const countByStatus = (status: string): number => {
    return allActions.filter(a => actionStatus(a) === status).length;
  };

  const countByCategorie = (categorie: ActionCategory): number => {
    return allActions.filter(a => a.categorie === categorie).length;
  };

  const countNonRenseigne = (): number => {
    return allActions.filter(a => actionStatus(a) === 'non_applicable').length;
  };

  const typeLabel = (categorie: ActionCategory): string => {
    const labels: Record<ActionCategory, string> = {
      verification: 'Vérification',
      controle: 'Contrôle',
      formation: 'Formation RP',
      visite_med: 'Visite médicale',
      dosimetrie: 'Dosimétrie',
      formation_appareil: 'Formation appareil',
      evaluation: 'Évaluation',
      etablissement: 'Établissement',
      rapport: 'Rapport',
    };
    return labels[categorie];
  };

  const statusLabel = (action: Action): string => {
    const status = actionStatus(action);
    // Numéro d'enregistrement / inventaire IRSN : « Échu » plutôt que « En retard ».
    if (action.categorie === 'etablissement') return ETAB_STATUS_LABELS[status];
    // Dosimétrie (lot E) : inscrit / non inscrit, sans échéance.
    if (action.categorie === 'dosimetrie') return 'Non inscrit';
    // Formation aux appareils (lot G) : sans échéance.
    if (action.categorie === 'formation_appareil') return 'À former';
    // Rapport PDF non joint (lot H).
    if (action.categorie === 'rapport') return 'Rapport manquant';
    const labels: Record<string, string> = {
      en_retard: 'En retard',
      a_prevoir: 'À prévoir',
      valide: 'À jour',
      non_applicable: 'Non renseigné',
    };
    return labels[status] || 'Non renseigné';
  };

  const relDay = (deadline: string | null): string => relativeDayLabel(deadline);

  const filters = [
    { value: 'tout' as FilterValue, label: 'Tout', count: allActions.length },
    { value: 'en_retard' as FilterValue, label: 'En retard', count: countByStatus('en_retard') },
    { value: 'a_venir' as FilterValue, label: 'À venir', count: countByStatus('a_prevoir') },
    { value: 'non_renseigne' as FilterValue, label: 'Non renseigné', count: countNonRenseigne() },
    { value: 'verification' as FilterValue, label: 'Vérifications', count: countByCategorie('verification') },
    { value: 'formation' as FilterValue, label: 'Formation RP', count: countByCategorie('formation') },
    { value: 'controle' as FilterValue, label: 'Contrôle', count: countByCategorie('controle') },
    { value: 'visite_med' as FilterValue, label: 'Visite méd.', count: countByCategorie('visite_med') },
    { value: 'dosimetrie' as FilterValue, label: 'Dosimétrie', count: countByCategorie('dosimetrie') },
    { value: 'formation_appareil' as FilterValue, label: 'Formation appareils', count: countByCategorie('formation_appareil') },
    { value: 'evaluation' as FilterValue, label: 'Évaluations', count: countByCategorie('evaluation') },
    { value: 'etablissement' as FilterValue, label: 'Établissement', count: countByCategorie('etablissement') },
    { value: 'rapport' as FilterValue, label: 'Rapports', count: countByCategorie('rapport') },
  ];

  const filtered = allActions.filter((action) => {
    if (filter === 'tout') return true;

    const status = actionStatus(action);
    if (filter === 'en_retard') return status === 'en_retard';
    if (filter === 'a_venir') return status === 'a_prevoir';
    if (filter === 'non_renseigne') return status === 'non_applicable';
    if (filter === 'controle') return action.categorie === 'controle';
    if (filter === 'verification') return action.categorie === 'verification';
    if (filter === 'rapport') return action.categorie === 'rapport';
    if (filter === 'formation') return action.categorie === 'formation';
    if (filter === 'visite_med') return action.categorie === 'visite_med';
    if (filter === 'dosimetrie') return action.categorie === 'dosimetrie';
    if (filter === 'formation_appareil') return action.categorie === 'formation_appareil';
    if (filter === 'evaluation') return action.categorie === 'evaluation';
    if (filter === 'etablissement') return action.categorie === 'etablissement';

    return true;
  });

  // Tri :
  // 1. En retard → À prévoir
  // 2. Dans "En retard" : deadline croissante (la plus en retard d'abord)
  // 3. Dans "À prévoir" : deadline croissante (la plus proche d'abord)
  // 4. Égalité de deadline : ordre alphabétique par label
  filtered.sort((a, b) => {
    const statusA = actionStatus(a);
    const statusB = actionStatus(b);

    const statusOrder: Record<string, number> = {
      en_retard: 0,
      a_prevoir: 1,
      valide: 2,
      non_applicable: 3,
    };

    const orderDiff = (statusOrder[statusA] ?? 99) - (statusOrder[statusB] ?? 99);
    if (orderDiff !== 0) return orderDiff;

    // Même statut : deadline croissante (plus ancienne = plus urgente d'abord)
    const deadlineA = a.deadline ?? '9999-99-99';
    const deadlineB = b.deadline ?? '9999-99-99';
    if (deadlineA !== deadlineB) return deadlineA.localeCompare(deadlineB);

    // Égalité de deadline : ordre alphabétique par label
    return a.cible.label.localeCompare(b.cible.label, 'fr');
  });

  const targetUrl = (action: Action): string => {
    if (action.cible.type === 'etablissement') return '/etablissement';
    if (action.cible.type === 'appareil') {
      return urlFicheAppareil(action.cible.id, action.id);
    }
    return `/travailleurs/${action.cible.id}?tab=hab`;
  };

  return (
    <div className="space-y-4">
      <PageHead
        title="Actions"
        sub="Toutes les échéances réglementaires à effectuer"
      />

      <div className="inline-flex bg-surface2 border border-border rounded p-[3px] gap-[2px]">
        {filters.map((f) => (
          <button
            key={f.value}
            onClick={() => setFilter(f.value)}
            className={`border-0 px-[11px] py-[5px] font-semibold text-[12.5px] rounded-sm ${
              filter === f.value ? 'bg-surface text-text shadow-sm' : 'bg-transparent text-textMuted'
            }`}
          >
            {f.label} <span className="font-mono text-[11.5px] opacity-60 ml-1.5">{f.count}</span>
          </button>
        ))}
      </div>

      <Card className="p-0 overflow-hidden">
        <Table>
          <THead>
            <TR>
              <TH className="w-9" />
              <TH>Sujet</TH>
              <TH>Action</TH>
              <TH>Type</TH>
              <TH>Échéance</TH>
              <TH className="text-right">Statut</TH>
              <TH className="w-12" />
            </TR>
          </THead>
          <TBody>
            {filtered.length === 0 ? (
              <TR>
                <TD colSpan={7} className="text-center text-textSoft py-10">
                  Aucune action
                </TD>
              </TR>
            ) : (
              filtered.map((action) => {
                const status = actionStatus(action);
                const statusVariant = statusToBadgeVariant[status];
                return (
                  <TR
                    key={action.id}
                    className="cursor-pointer"
                    onClick={() => navigate(targetUrl(action))}
                  >
                    <TD>
                      <Dot variant={statusVariant} />
                    </TD>
                    <TD className="font-semibold">{action.cible.label}</TD>
                    <TD className="text-textMuted">{action.libelle}</TD>
                    <TD>
                      <Badge variant="neutral" icon={null}>
                        {typeLabel(action.categorie)}
                      </Badge>
                    </TD>
                    <TD>
                      <div className="font-mono tabular-nums text-[12.5px]">{formatDateFr(action.deadline)}</div>
                      <div className="text-textSoft text-[11.5px] mt-px">{relDay(action.deadline)}</div>
                    </TD>
                    <TD className="text-right">
                      <Badge variant={statusVariant}>{statusLabel(action)}</Badge>
                    </TD>
                    <TD className="text-right">
                      {action.ar ? (
                        <Button
                          size="sm"
                          variant="ghost"
                          id={`ar-fait-actions-${action.ar.itemId}`}
                          aria-label={`Marquer comme fait : ${action.libelle}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            setArEnCours({ itemId: action.ar!.itemId, depuis: action.ar!.depuis, libelle: action.libelle });
                          }}
                        >
                          Marquer comme fait
                        </Button>
                      ) : (
                        <ChevronRight size={14} className="text-textSoft" />
                      )}
                    </TD>
                  </TR>
                );
              })
            )}
          </TBody>
        </Table>
      </Card>

      {arEnCours && (
        <ArFaitModal
          itemId={arEnCours.itemId}
          depuis={arEnCours.depuis}
          libelle={arEnCours.libelle}
          onClose={() => setArEnCours(null)}
        />
      )}
    </div>
  );
}
