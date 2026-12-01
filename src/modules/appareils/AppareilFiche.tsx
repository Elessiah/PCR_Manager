import { useCallback, useState } from 'react';
import { useParams, useNavigate } from 'react-router';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { statusFromDate, statusToBadgeVariant } from '../../lib/status';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Badge';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { PageHead } from '../../components/ui/PageHead';
import { ReadField } from '../../components/ui/ReadField';
import { FormError } from '../../components/ui/FormField';
import { ChevronLeft, Pencil, Plus, Calendar, Check, Trash2 } from 'lucide-react';
import type { StatusColor } from '../../lib/status';
import { formatDateFr, todayIso } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { CqDateBadge, CqDateButton, cqDateEtat } from './CqDateAction';
import { AppareilFormModal, ControleExterneModal, ControleInterneRealisationModal, VerificationFormModal } from './AppareilModals';
import type { ControleQualite } from '../../types/domain';
import { appareilTypeLabel, nextVerificationDue, useEscapeKey } from './labels';
import { cycleMilestoneMonths, dateACompleter, dateSaisie, externeDate, interneLabel, isRealise, splitCqCycles } from '../../lib/cqCycles';
import CqHistorique from './CqHistorique';
import CqExterneSuppression from './CqExterneSuppression';

/** Nombre de jours entre aujourd'hui et une date ISO (négatif si passée), sans effet de fuseau horaire. */
function daysFromToday(iso: string): number {
  const toUtc = (d: string) => {
    const [y, m, j] = d.slice(0, 10).split('-').map(Number);
    return Date.UTC(y, m - 1, j);
  };
  return Math.round((toUtc(iso) - toUtc(todayIso())) / 86_400_000);
}

function VerifRow({ label, sub, last, dateLast, dateDeadline, status }: {
  label: string; sub: string; last: boolean;
  dateLast: string | null | undefined; dateDeadline: string | null | undefined;
  status: StatusColor;
}) {
  return (
    <div className="grid items-center gap-6 py-3.5" style={{ gridTemplateColumns: '1fr auto auto auto', borderBottom: last ? '0' : '1px solid var(--border)' }}>
      <div>
        <div className="font-semibold text-[14px]">{label}</div>
        <div className="text-textSoft text-[12.5px] mt-px">{sub}</div>
      </div>
      <div>
        <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.05em]">Dernier</div>
        <div className="font-mono text-[13px]">{formatDateFr(dateLast)}</div>
      </div>
      <div>
        <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.05em]">Échéance</div>
        <div className="font-mono text-[13px]">{formatDateFr(dateDeadline)}</div>
      </div>
      <Badge variant={statusToBadgeVariant[status]}>
        {status === 'valide' && 'Valide'}
        {status === 'a_prevoir' && 'À prévoir'}
        {status === 'en_retard' && 'En retard'}
        {status === 'non_applicable' && 'Non saisie'}
      </Badge>
    </div>
  );
}

export default function AppareilFiche() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const [showVerifModal, setShowVerifModal] = useState(false);
  const [showCQModal, setShowCQModal] = useState(false);
  const [showDeleteModal, setShowDeleteModal] = useState(false);
  const [showEditModal, setShowEditModal] = useState(false);
  const [cqEnSaisie, setCqEnSaisie] = useState<ControleQualite | null>(null);

  const { data: appareil } = useQuery({
    queryKey: ['appareil', id],
    queryFn: () => api.appareil.get(Number(id!)),
    enabled: !!id,
  });

  const { data: verifications = [] } = useQuery({
    queryKey: ['verifications'],
    queryFn: () => api.verification.list(),
  });

  const { data: controles = [] } = useQuery({
    queryKey: ['controles'],
    queryFn: () => api.controleQualite.list(),
  });

  const deleteAppareilMutation = useMutation({
    mutationFn: () => api.appareil.delete(Number(id!)),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['appareils'] });
      navigate('/appareils');
    },
  });

  const closeDelete = useCallback(() => setShowDeleteModal(false), []);
  // Après la suppression d'un CQ externe, son bouton disparaît : le focus va à « Saisir CQ externe ».
  const focusSaisirExterne = useCallback(() => {
    setTimeout(() => document.getElementById('cq-saisir-externe-btn')?.focus(), 0);
  }, []);
  useEscapeKey(closeDelete, showDeleteModal);

  if (!appareil) return null;

  const appareilVerifications = verifications.filter(v => v.appareil_id === Number(id!));
  const appareilControles = controles.filter(c => c.appareil_id === Number(id!));

  const getLatestVerif = (type: string) => {
    return appareilVerifications
      .filter(v => v.type_ === type)
      .sort((a, b) => b.date_realisation.localeCompare(a.date_realisation))[0];
  };

  const getNextDue = (type: string) => {
    const latest = getLatestVerif(type);
    if (!latest) return null;
    return nextVerificationDue(type, latest.date_realisation);
  };

  const annuelleLatest = getLatestVerif('annuelle_interne');
  const annuelleNext = getNextDue('annuelle_interne');
  const annuelleStatus = statusFromDate(annuelleNext, 3);

  const triennaleLatest = getLatestVerif('triennale_externe');
  const triennaleNext = getNextDue('triennale_externe');
  const triennaleStatus = statusFromDate(triennaleNext, 3);

  // Cycle courant = CQ externe le plus récent + ses internes : seul ce cycle compte dans le statut.
  // Les anciens cycles et les internes détachés vont dans l'historique (replié).
  const cqCycles = splitCqCycles(appareilControles);
  const externe = cqCycles.current?.externe;
  const internes = cqCycles.current?.internes ?? [];

  // CQ non réalisés du cycle courant : ses internes, et son externe s'il n'est pas réalisé
  // (ancienne saisie) — même règle que appareilGlobalStatus (tableau de bord) et les compteurs.
  const pendingCq = (externe ? [externe, ...internes] : internes).filter(c => !isRealise(c));
  const pendingStatuses = [annuelleStatus, triennaleStatus, ...pendingCq.map(c => statusFromDate(c.date_echeance, 3))];
  const statutGlobalStatus = pendingStatuses.includes('en_retard')
    ? 'en_retard'
    : pendingStatuses.includes('a_prevoir')
    ? 'a_prevoir'
    : 'valide';
  // Tant qu'une vérification ou le CQ externe n'a jamais été saisi, l'appareil n'est pas « à jour ».
  const donneesManquantes = [
    annuelleStatus === 'non_applicable' && 'vérification annuelle',
    triennaleStatus === 'non_applicable' && 'vérification triennale',
    !externe && 'contrôle qualité externe',
  ].filter(Boolean) as string[];
  // Cycle (courant ou historique) d'un interne, et date de son CQ externe : la modale de saisie sert
  // aussi aux contrôles de l'historique et aux internes d'anciens cycles.
  const cycleDe = (c: ControleQualite) => [cqCycles.current, ...cqCycles.history].find(cy => cy && cy.externe.id === c.controle_externe_id) ?? undefined;
  const externeDeLInterne = (c: ControleQualite) => {
    const cycle = c.type_ === 'externe' ? null : cycleDe(c);
    return cycle ? externeDate(cycle.externe) : null;
  };
  const libelleDate = (c: ControleQualite) => { const e = cqDateEtat(c); return e === 'completer' ? 'Compléter la date' : e === 'verifier' ? 'Corriger la date' : null; };
  const incomplet = statutGlobalStatus === 'valide' && donneesManquantes.length > 0;

  return (
    <div className="space-y-4">
      <button onClick={() => navigate('/appareils')} className="inline-flex items-center gap-1.5 text-textSoft text-[13px] hover:text-text">
        <ChevronLeft size={14} /> Appareils
      </button>

      <PageHead
        title={appareil.designation}
        sub={<span className="font-mono text-[13px]">{[appareil.marque, appareil.modele, appareil.numero_serie].filter(Boolean).join(' · ') || 'Marque, modèle et n° de série non renseignés'}</span>}
        actions={
          <>
            <Badge
              variant={incomplet ? 'neutral' : statusToBadgeVariant[statutGlobalStatus]}
              title={incomplet ? `Jamais saisi : ${donneesManquantes.join(', ')}` : undefined}
            >
              {incomplet && 'À compléter'}
              {!incomplet && statutGlobalStatus === 'valide' && 'À jour'}
              {statutGlobalStatus === 'a_prevoir' && 'À prévoir'}
              {statutGlobalStatus === 'en_retard' && 'En retard'}
            </Badge>
            <Button className="inline-flex items-center gap-1.5" onClick={() => setShowEditModal(true)}>
              <Pencil size={14} /> Modifier
            </Button>
            <Button variant="dangerGhost" className="inline-flex items-center gap-1.5" onClick={() => setShowDeleteModal(true)}>
              <Trash2 size={14} /> Supprimer
            </Button>
          </>
        }
      />

      <div className="grid grid-cols-2 gap-3.5">
        <Card>
          <CardHead>
            <CardTitle>Informations générales</CardTitle>
          </CardHead>
          <CardBody className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            <ReadField label="Marque" value={appareil.marque} />
            <ReadField label="Modèle" value={appareil.modele} />
            <div className="col-span-2">
              <ReadField label="Numéro de série" value={appareil.numero_serie} mono />
            </div>
            <ReadField label="Type" value={appareilTypeLabel(appareil.type_)} />
            <ReadField label="Année de mise en service" value={appareil.annee_mise_en_service?.toString()} />
            <div className="col-span-2">
              <ReadField label="Lieu d'utilisation" value={appareil.lieu_utilisation} />
            </div>
            <ReadField label="Utilisation partagée" value={appareil.utilisation_partagee ? 'Oui' : 'Non'} />
          </CardBody>
        </Card>

        <Card>
          <CardHead>
            <CardTitle>Caractéristiques techniques</CardTitle>
          </CardHead>
          <CardBody className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            <ReadField mono label="Tension nominale (kV)" value={appareil.tension_nominale_kv ? `${appareil.tension_nominale_kv} kV` : null} />
            <ReadField mono label="Intensité maximale (mA)" value={appareil.intensite_maximale_ma ? `${appareil.intensite_maximale_ma} mA` : null} />
          </CardBody>
        </Card>

        <Card className="col-span-2">
          <CardHead>
            <CardTitle>Vérification technique</CardTitle>
            <Button variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setShowVerifModal(true)}>
              <Plus size={12} /> Saisir
            </Button>
          </CardHead>
          <CardBody className="divide-y divide-border">
            <VerifRow label="Vérification annuelle interne" sub="Périodicité : 1 an" last={false} dateLast={annuelleLatest?.date_realisation} dateDeadline={annuelleNext} status={annuelleStatus} />
            <VerifRow label="Vérification triennale externe" sub="Périodicité : 3 ans" last={true} dateLast={triennaleLatest?.date_realisation} dateDeadline={triennaleNext} status={triennaleStatus} />
          </CardBody>
        </Card>

        <Card className="col-span-2">
          <CardHead>
            <CardTitle>Contrôle qualité</CardTitle>
            <Button id="cq-saisir-externe-btn" variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setShowCQModal(true)}>
              <Plus size={12} /> Saisir CQ externe
            </Button>
          </CardHead>
          <CardBody className="space-y-3.5">
            {!externe && cqCycles.orphans.length === 0 && (
              <p className="text-[13px] text-textSoft leading-relaxed">
                Aucun contrôle qualité enregistré. Cliquez sur « Saisir CQ externe » et indiquez la date du dernier
                contrôle réalisé par l'organisme agréé : les contrôles internes (partiel à 3 mois, complet à 6 mois,
                partiel à 9 mois) seront planifiés automatiquement.
              </p>
            )}
            {externe && (
              <CqExterneSuppression
                key={externe.id}
                externe={externe}
                internes={internes}
                referenceSuivanteDate={cqCycles.history[0] ? externeDate(cqCycles.history[0].externe) : null}
                onDeleted={focusSaisirExterne}
              >
                {boutonSupprimer => (
                  <div className="flex items-center gap-3.5 px-3.5 py-3 bg-accentSoft border border-accentSoftBorder rounded-lg">
                    <div className="w-9 h-9 rounded bg-white border border-accentSoftBorder grid place-items-center text-accent">
                      <Calendar size={16} />
                    </div>
                    <div className="flex-1">
                      <div className="font-semibold text-[14px]">Contrôle qualité externe — point de départ du cycle</div>
                      <div className="text-textSoft text-[12.5px] mt-px">
                        {dateACompleter(externe)
                          ? `Contrôle externe réalisé, date non saisie (échéance le ${formatDateFr(externe.date_echeance)})`
                          : isRealise(externe)
                          ? `Dernier contrôle externe : ${formatDateFr(externe.date_realisation)}`
                          : `Contrôle externe non réalisé (ancienne saisie), échéance le ${formatDateFr(externe.date_echeance)}`}
                        {' '}· les contrôles internes sont calculés automatiquement
                      </div>
                    </div>
                    <Badge variant="accent" icon={null}>
                      Référence cycle
                    </Badge>
                    <CqDateBadge controle={externe} />
                    <CqDateButton controle={externe} libelle="contrôle qualité externe" onClick={setCqEnSaisie} />
                    {boutonSupprimer}
                  </div>
                )}
              </CqExterneSuppression>
            )}

            {internes.length > 0 && (
              <div className="space-y-2">
                {internes.map((controle, idx) => {
                  const realise = isRealise(controle);
                  const status = statusFromDate(controle.date_echeance, 3);
                  const isLast = idx === internes.length - 1;
                  const typeLabel = interneLabel(controle, cqCycles.current);
                  const months = cycleMilestoneMonths(controle, cqCycles.current);
                  const alertLabel = months ? `À effectuer ${months} mois après l'externe` : 'Contrôle interne du cycle';

                  return (
                    <div key={controle.id} className={`py-3 px-4 flex items-center gap-6 ${isLast ? '' : 'border-b border-border'}`}>
                      <div className="flex-1">
                        <div className="font-medium text-sm">{typeLabel}</div>
                        <div className="text-xs text-textMuted mt-0.5">{alertLabel}</div>
                      </div>
                      <div className="min-w-32 text-right">
                        <div className="text-sm font-mono">{formatDateFr(controle.date_echeance)}</div>
                        <div className="text-xs text-textMuted mt-0.5">
                          {realise ? (dateSaisie(controle.date_realisation) ? `Réalisé le ${formatDateFr(dateSaisie(controle.date_realisation))}` : 'Date de réalisation non saisie') : (() => {
                            const diff = daysFromToday(controle.date_echeance);
                            if (diff < 0) return `${Math.abs(diff)} jour(s) passé(s)`;
                            if (diff === 0) return 'Aujourd\'hui';
                            if (diff === 1) return 'Demain';
                            return `${diff} jour(s)`;
                          })()}
                        </div>
                      </div>
                      {realise ? (
                        <>
                          <Badge variant="ok">Réalisé</Badge>
                          <CqDateBadge controle={controle} />
                        </>
                      ) : (
                        <Badge variant={statusToBadgeVariant[status]}>
                          {status === 'valide' && 'Valide'}
                          {status === 'a_prevoir' && 'À prévoir'}
                          {status === 'en_retard' && 'En retard'}
                          {status === 'non_applicable' && 'Non saisi'}
                        </Badge>
                      )}
                      <Button
                        variant="ghost"
                        size="sm"
                        id={`cq-interne-btn-${controle.id}`}
                        onClick={() => setCqEnSaisie(controle)}
                        aria-label={`${libelleDate(controle) ?? (realise ? 'Modifier la réalisation' : 'Saisir la réalisation')} : ${typeLabel}, échéance le ${formatDateFr(controle.date_echeance)}`}
                      >
                        {libelleDate(controle) ?? (realise ? 'Modifier' : 'Saisir la réalisation')}
                      </Button>
                    </div>
                  );
                })}
              </div>
            )}
            <CqHistorique history={cqCycles.history} orphans={cqCycles.orphans} onExterneDeleted={focusSaisirExterne} onCompleterDate={setCqEnSaisie} />
          </CardBody>
        </Card>

        <div className="col-span-2">
          <CompetencesRequises appareilId={appareil.id} />
        </div>
      </div>

      {showVerifModal && <VerificationFormModal appareilId={appareil.id} onClose={() => setShowVerifModal(false)} />}

      {showCQModal && <ControleExterneModal appareilId={appareil.id} onClose={() => setShowCQModal(false)} />}

      {cqEnSaisie && (
        <ControleInterneRealisationModal
          controle={cqEnSaisie}
          libelle={cqEnSaisie.type_ === 'externe' ? 'Contrôle qualité externe' : interneLabel(cqEnSaisie, cycleDe(cqEnSaisie))}
          externeDate={externeDeLInterne(cqEnSaisie)}
          onClose={() => {
            const id = cqEnSaisie.id;
            setCqEnSaisie(null);
            // Rend le focus au bouton de la ligne (la modale démonte son propre focus).
            setTimeout(() => (document.getElementById(`cq-interne-btn-${id}`) ?? document.getElementById(`cq-date-btn-${id}`) ?? document.getElementById('cq-saisir-externe-btn'))?.focus(), 0);
          }}
        />
      )}

      {showEditModal && <AppareilFormModal appareil={appareil} onClose={() => setShowEditModal(false)} />}

      {showDeleteModal && (
        <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={() => setShowDeleteModal(false)}>
          <div className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-sm p-6" onClick={e => e.stopPropagation()}>
            <h2 className="text-lg font-semibold mb-2">Supprimer l'appareil</h2>
            <p className="text-sm text-textMuted mb-6">
              Êtes-vous sûr de vouloir supprimer <strong>{appareil.designation}</strong> ? Cette action est irréversible.
            </p>
            {deleteAppareilMutation.isError && (
              <FormError className="mb-4">
                {getErrorMessage(deleteAppareilMutation.error, "Impossible de supprimer l'appareil")}
              </FormError>
            )}
            <div className="flex gap-3 justify-end">
              <Button variant="ghost" onClick={() => setShowDeleteModal(false)}>Annuler</Button>
              <Button
                variant="primary"
                className="bg-danger hover:bg-danger/90"
                onClick={() => deleteAppareilMutation.mutate()}
                disabled={deleteAppareilMutation.isPending}
              >
                {deleteAppareilMutation.isPending ? 'Suppression...' : 'Supprimer'}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Sous-composant : compétences requises par appareil
// ─────────────────────────────────────────────────────────────────────────────

function CompetencesRequises({ appareilId }: { appareilId: number }) {
  const qc = useQueryClient();

  const { data: allCompetences = [] } = useQuery({
    queryKey: ['competences'],
    queryFn: () => api.competence.list(),
    staleTime: 60_000,
  });

  const { data: linkedIds = [] } = useQuery({
    queryKey: ['appareilCompetences', appareilId],
    queryFn: () => api.appareil.competenceList(appareilId),
    staleTime: 0,
  });

  const linkedSet = new Set(linkedIds);

  const invalidateAfterCompetenceChange = () => {
    qc.invalidateQueries({ queryKey: ['appareilCompetences', appareilId] });
    qc.invalidateQueries({ queryKey: ['habilitation'] });
    qc.invalidateQueries({ queryKey: ['habilitationRaw'] });
  };

  const addMut = useMutation({
    mutationFn: (competenceRefId: number) =>
      api.appareil.competenceAdd(appareilId, competenceRefId),
    onSuccess: invalidateAfterCompetenceChange,
  });

  const removeMut = useMutation({
    mutationFn: (competenceRefId: number) =>
      api.appareil.competenceRemove(appareilId, competenceRefId),
    onSuccess: invalidateAfterCompetenceChange,
  });

  const toggle = (competenceRefId: number, isLinked: boolean) => {
    if (isLinked) removeMut.mutate(competenceRefId);
    else addMut.mutate(competenceRefId);
  };

  if (!allCompetences || allCompetences.length === 0) return null;

  const linkedCount = linkedIds.length;

  return (
    <Card>
      <CardHead>
        <CardTitle>Compétences requises</CardTitle>
        {linkedCount > 0 && (
          <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-accentSoft text-accent border border-accentSoftBorder">
            {linkedCount} sélectionnée{linkedCount > 1 ? 's' : ''}
          </span>
        )}
      </CardHead>
      <CardBody className="p-3">
        <p className="text-[12.5px] text-textSoft px-1 pb-2.5 leading-relaxed">
          Cochez les compétences qu'un travailleur doit avoir validées pour utiliser cet appareil. Elles
          apparaîtront dans l'onglet « Habilitation » de chaque travailleur assigné à l'appareil.
        </p>
        <div className="grid gap-2">
          {allCompetences.map(c => {
            const linked = linkedSet.has(c.id);
            const isPending =
              (addMut.isPending && addMut.variables === c.id) ||
              (removeMut.isPending && removeMut.variables === c.id);
            return (
              <button
                key={c.id}
                type="button"
                onClick={() => toggle(c.id, linked)}
                disabled={isPending}
                className={[
                  'w-full flex items-center gap-3 px-4 py-3 rounded-lg border text-left',
                  'transition-all duration-150 cursor-pointer select-none',
                  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-1',
                  linked
                    ? 'bg-accentSoft border-accentSoftBorder'
                    : 'bg-surface border-border hover:border-accent/40 hover:bg-accent/5',
                  isPending ? 'opacity-60' : '',
                ].join(' ')}
              >
                <span
                  className={[
                    'flex-shrink-0 w-5 h-5 rounded-md border-2 flex items-center justify-center transition-all duration-150',
                    linked
                      ? 'bg-accent border-accent'
                      : 'border-border bg-transparent',
                  ].join(' ')}
                >
                  {linked && (
                    <Check className="w-3 h-3 text-white stroke-[3]" />
                  )}
                </span>
                <div className="min-w-0 flex-1">
                  <span className={[
                    'block text-[13px] font-medium leading-tight',
                    linked ? 'text-accent' : 'text-text',
                  ].join(' ')}>
                    {c.libelle}
                  </span>
                  {c.description && (
                    <span className="block text-[11.5px] text-textSoft mt-0.5 leading-snug">
                      {c.description}
                    </span>
                  )}
                </div>
              </button>
            );
          })}
        </div>
      </CardBody>
    </Card>
  );
}
