import React, { useState, useEffect, useCallback, useRef, useId } from 'react';
import { useFocusTrap } from '../../lib/useFocusTrap';
import { useNavigate } from 'react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { Badge } from '../../components/ui/Badge';
import { statusFromDate, statusToBadgeVariant, competenceStatus } from '../../lib/status';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { DateInput, FormError, FormField, Input } from '../../components/ui';
import { addMonthsIso, formatDateFr, isValidIsoDate, todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { dosimetrieInscrite, effectiveAlertDelay, useAlertDelayConfig, type HabDelaiItemType } from '../../lib/alertDelays';
import { Activity, ArrowUpRight, ChevronRight, GraduationCap, X, Monitor, Search, Users, Star } from 'lucide-react';
import type { Habilitation, Travailleur } from '../../types/domain';
import CompetencesAppareilSubsheet from './CompetencesAppareilSubsheet';
import CompetenceCard from './CompetenceCard';

interface HabilitationTabProps {
  travailleurId: number;
}

type EditModalType = 'dosimetries' | 'dosimetries_op' | 'formationRpTravailleur' | 'formationRpPatient' | 'visiteMedicale' | null;
type VisiteMedicaleMode = 'duree' | 'dateDirecte';

interface EditingGeneralComp {
  competenceRefId: number;
  libelle: string;
  isValidated: boolean;
  /** Validée ou expirée : « Invalider » la repasse à « Non validée ». */
  canInvalidate: boolean;
}

interface PendingAlerte {
  itemType: string;
  itemLabel: string;
  oldDelai: number;
  newDelai: number;
}

export default function HabilitationTab({ travailleurId }: HabilitationTabProps) {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [editingModal, setEditingModal] = useState<EditModalType>(null);
  const [isLoadingUpdate, setIsLoadingUpdate] = useState(false);
  const [selectedAppareilIds, setSelectedAppareilIds] = useState<number[]>([]);
  const [appareilSearchQuery, setAppareilSearchQuery] = useState('');
  const [editingGeneralComp, setEditingGeneralComp] = useState<EditingGeneralComp | null>(null);
  const generalDialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(generalDialogRef, editingGeneralComp !== null);
  const [editGeneralDate, setEditGeneralDate] = useState('');
  const [generalDateTouched, setGeneralDateTouched] = useState(false);
  const [generalSaveError, setGeneralSaveError] = useState<string | null>(null);
  const [isSavingGeneral, setIsSavingGeneral] = useState(false);
  const closeModal = useCallback(() => setEditingModal(null), []);
  const [pendingAlerte, setPendingAlerte] = useState<PendingAlerte | null>(null);
  const [isPropagating, setIsPropagating] = useState(false);
  const [isAddingAppareils, setIsAddingAppareils] = useState(false);

  const { data: habStatus } = useQuery({
    queryKey: ['habilitation', travailleurId],
    queryFn: () => api.habilitation.compute(travailleurId),
  });

  const { data: habilitation } = useQuery({
    queryKey: ['habilitationRaw', travailleurId],
    queryFn: () => api.habilitation.getForTravailleur(travailleurId),
  });

  const { data: appareils = [] } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
  });

  const { data: travailleur } = useQuery({
    queryKey: ['travailleur', travailleurId],
    queryFn: () => api.travailleur.get(travailleurId),
  });

  const { data: competenceRefs = [] } = useQuery({
    queryKey: ['competenceRefs'],
    queryFn: () => api.competence.list(),
  });

  const { data: generalCompetences = [] } = useQuery({
    queryKey: ['competenceGeneral', travailleurId],
    queryFn: () => api.competence.generalGetForTravailleur(travailleurId),
  });

  const { data: travailleurAppareils = [] } = useQuery({
    queryKey: ['travailleurAppareils', travailleurId],
    queryFn: () => api.travailleurAppareil.list(travailleurId),
  });

  const alertConfig = useAlertDelayConfig();

  useEffect(() => {
    if (!editingGeneralComp) return;
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') setEditingGeneralComp(null); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [editingGeneralComp]);

  if (!habStatus || !travailleur || !habilitation) {
    return (
      <div className="flex items-center justify-center py-12 text-textMuted text-sm">
        Chargement de l'habilitation…
      </div>
    );
  }

  const appareilsAssignes = appareils.filter(a => travailleurAppareils.includes(a.id));
  const assignedSet = new Set(travailleurAppareils);
  const availableAppareils = appareils.filter(
    a => !assignedSet.has(a.id)
  );
  const competencesGenerales = competenceRefs.filter(c => c.propre_appareil === 0);

  // Décision C3 : un travailleur sans appareil n'est pas tenu aux compétences générales.
  const generalesExigees = travailleurAppareils.length > 0;

  const validatedGeneralCount = competencesGenerales.filter(ref => {
    const comp = generalCompetences.find(c => c.competence_ref_id === ref.id);
    const st = competenceStatus(comp?.validated, comp?.date_peremption, ref.duree_alerte_mois);
    return st === 'valide' || st === 'a_prevoir';
  }).length;

  const aRenouvelerGeneralCount = competencesGenerales.filter(ref => {
    const comp = generalCompetences.find(c => c.competence_ref_id === ref.id);
    return competenceStatus(comp?.validated, comp?.date_peremption, ref.duree_alerte_mois) === 'a_prevoir';
  }).length;

  const handleUpdateHabilitation = async (
    input: Parameters<typeof api.habilitation.update>[0],
    alerte?: { itemType: string; itemLabel: string; oldDelai: number; newDelai: number },
  ) => {
    try {
      setIsLoadingUpdate(true);
      await api.habilitation.update({
        dosimetriePassiveDate: habilitation.dosimetrie_passive_date,
        dosimetrieOperationnelleDate: habilitation.dosimetrie_operationnelle_date,
        formationRpTravailleursDate: habilitation.formation_rp_travailleurs_date,
        formationRpPatientsDate: habilitation.formation_rp_patients_date,
        visiteMedicaleDate: habilitation.visite_medicale_date,
        visiteMedicaleDureeMois: habilitation.visite_medicale_duree_mois,
        visiteMedicaleDatePeremption: habilitation.visite_medicale_date_peremption,
        delaiAlerteFormationRpTrav: habilitation.delai_alerte_formation_rp_trav,
        delaiAlerteFormationRpPat: habilitation.delai_alerte_formation_rp_pat,
        delaiAlerteVisiteMed: habilitation.delai_alerte_visite_med,
        ...input, // override with the specific field(s) being saved; includes travailleurId
      });
      queryClient.invalidateQueries({ queryKey: ['habilitation', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['habilitationRaw', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['habilitation', 'raw', travailleurId] });
      setEditingModal(null);
      if (alerte && alerte.oldDelai !== alerte.newDelai) {
        setPendingAlerte(alerte);
      }
    } finally {
      setIsLoadingUpdate(false);
    }
  };

  const handleAlertePropagate = async (scope: 'all' | 'default') => {
    if (!pendingAlerte) return;
    try {
      setIsPropagating(true);
      await api.habilitation.propagateAlerte({
        itemType: pendingAlerte.itemType,
        delaiMois: pendingAlerte.newDelai,
        scope,
      });
      // Le délai est propagé à d'autres travailleurs : on invalide tous les caches d'habilitation
      // (['habilitation', id], ['habilitation', 'raw', id] lus par Actions / Dashboard / Sidebar).
      queryClient.invalidateQueries({ queryKey: ['habilitationConfig'] });
      queryClient.invalidateQueries({ queryKey: ['habilitationRaw'] });
      queryClient.invalidateQueries({ queryKey: ['habilitation'] });
      setPendingAlerte(null);
    } catch (err) {
      toast.error(getErrorMessage(err, 'Impossible de mettre à jour le délai d\'alerte'));
    } finally {
      setIsPropagating(false);
    }
  };

  const handleClickGeneralCompetence = (competenceRefId: number, libelle: string) => {
    const existing = generalCompetences.find(c => c.competence_ref_id === competenceRefId);
    const isValidated = existing?.validated === 1;
    const canInvalidate = competenceStatus(existing?.validated, existing?.date_peremption, 0) !== null;
    setEditingGeneralComp({ competenceRefId, libelle, isValidated, canInvalidate });
    // Préremplissage : date existante, sinon date du jour.
    setEditGeneralDate(isValidated ? (existing?.date_validation || todayIso()) : todayIso());
    setGeneralDateTouched(false);
    setGeneralSaveError(null);
  };

  const generalDateError = validateDate(editGeneralDate, { label: 'La date de validation', required: true, notFuture: true });

  const refreshGeneralComp = () => {
    queryClient.invalidateQueries({ queryKey: ['competenceGeneral', travailleurId] });
    queryClient.invalidateQueries({ queryKey: ['habilitation', travailleurId] });
    queryClient.invalidateQueries({ queryKey: ['habilitationRaw', travailleurId] });
  };

  const handleSaveGeneralComp = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!editingGeneralComp || isSavingGeneral) return;
    setGeneralDateTouched(true);
    if (generalDateError) return;
    setGeneralSaveError(null);
    setIsSavingGeneral(true);
    try {
      await api.competence.generalSet({
        travailleurId,
        competenceRefId: editingGeneralComp.competenceRefId,
        dateValidation: editGeneralDate,
        validated: 1,
      });
      refreshGeneralComp();
      setEditingGeneralComp(null);
    } catch (err) {
      setGeneralSaveError(getErrorMessage(err, 'Impossible de valider la compétence'));
    } finally {
      setIsSavingGeneral(false);
    }
  };

  const handleInvalidateGeneralComp = async () => {
    if (!editingGeneralComp || isSavingGeneral) return;
    setGeneralSaveError(null);
    setIsSavingGeneral(true);
    try {
      await api.competence.generalSet({
        travailleurId,
        competenceRefId: editingGeneralComp.competenceRefId,
        validated: 0,
      });
      refreshGeneralComp();
      setEditingGeneralComp(null);
    } catch (err) {
      setGeneralSaveError(getErrorMessage(err, 'Impossible d\'invalider la compétence'));
    } finally {
      setIsSavingGeneral(false);
    }
  };

  const handleRemoveAppareil = async (appareilId: number) => {
    try {
      await api.travailleurAppareil.remove(travailleurId, appareilId);
      queryClient.invalidateQueries({ queryKey: ['travailleurAppareils', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['competence', travailleurId] });
      // `requis` des compétences générales dépend des appareils du travailleur (C3).
      queryClient.invalidateQueries({ queryKey: ['competenceGeneral', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['habilitation', travailleurId] });
    } catch (err) {
      toast.error(getErrorMessage(err, 'Impossible de retirer l\'appareil'));
    }
  };

  const handleAddAppareils = async () => {
    if (selectedAppareilIds.length === 0 || isAddingAppareils) return;
    setIsAddingAppareils(true);
    try {
      for (const appareilId of selectedAppareilIds) {
        await api.travailleurAppareil.add(travailleurId, appareilId);
        // Ajouté : retiré de la sélection (il quitte la liste ; après un échec partiel, seuls
        // les appareils restants restent cochés).
        setSelectedAppareilIds((ids) => ids.filter((id) => id !== appareilId));
      }
    } catch (err) {
      toast.error(getErrorMessage(err, 'Impossible d\'ajouter l\'appareil'));
    } finally {
      setIsAddingAppareils(false);
      // Relu même après un échec partiel : les appareils déjà ajoutés sont affichés.
      queryClient.invalidateQueries({ queryKey: ['travailleurAppareils', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['competence', travailleurId] });
      // `requis` des compétences générales dépend des appareils du travailleur (C3).
      queryClient.invalidateQueries({ queryKey: ['competenceGeneral', travailleurId] });
      queryClient.invalidateQueries({ queryKey: ['habilitation', travailleurId] });
    }
  };

  const formatDate = (dateStr: string | null | undefined) => formatDateFr(dateStr, 'Non renseigné — cliquez pour saisir la date');

  const visitStatusLabels: Record<string, string> = {
    valide: 'À jour',
    a_prevoir: 'À prévoir',
    en_retard: 'En retard',
    non_applicable: 'Non renseigné',
  };

  const visitDeadline = (() => {
    if (habilitation.visite_medicale_date_peremption) return habilitation.visite_medicale_date_peremption;
    if (habilitation.visite_medicale_date) {
      return addMonthsIso(habilitation.visite_medicale_date, habilitation.visite_medicale_duree_mois || 12);
    }
    return null;
  })();
  const visitAlertDelay = effectiveAlertDelay('visite_medicale', habilitation, alertConfig);
  const visitStatus = statusFromDate(visitDeadline, visitAlertDelay);

  const addYears = (dateStr: string | null | undefined, years: number): string | null =>
    dateStr ? addMonthsIso(dateStr, years * 12) : null;

  // Dosimétrie (lot E) : inscrit / non inscrit, sans échéance ni délai d'alerte.
  const dosimetrieItem = (date: string | null, numero: string | null) => {
    const inscrit = dosimetrieInscrite(date);
    return {
      variant: statusToBadgeVariant[inscrit ? 'valide' : 'non_applicable'],
      label: inscrit ? 'Inscrit' : 'Non inscrit',
      detail: inscrit
        ? `Inscrit le ${formatDateFr(date)}${numero ? ` · N° ${numero}` : ' · numéro non renseigné'}`
        : 'Non inscrit — cliquez pour inscrire',
      renseigne: inscrit,
    };
  };
  const passive = dosimetrieItem(habilitation.dosimetrie_passive_date, travailleur.numero_porteur_dosimetrie_passive);
  const operationnelle = dosimetrieItem(habilitation.dosimetrie_operationnelle_date, travailleur.numero_dosimetrie_operationnelle ?? null);

  const formRpTravAlertDelay = effectiveAlertDelay('formation_rp_travailleur', habilitation, alertConfig);
  const formRpTravDeadline = habilitation.formation_rp_travailleurs_date
    ? addYears(habilitation.formation_rp_travailleurs_date, 3)
    : null;
  const formRpTravStatus = statusFromDate(formRpTravDeadline, formRpTravAlertDelay);

  const formRpPatAlertDelay = effectiveAlertDelay('formation_rp_patient', habilitation, alertConfig);
  const formRpPatDeadline = habilitation.formation_rp_patients_date
    ? addYears(habilitation.formation_rp_patients_date, 7)
    : null;
  const formRpPatStatus = statusFromDate(formRpPatDeadline, formRpPatAlertDelay);

  const formStatusLabels: Record<string, string> = {
    valide: 'À jour',
    a_prevoir: 'À prévoir',
    en_retard: 'En retard',
    non_applicable: 'Non renseigné',
  };

  const habItems = [
    {
      id: 'dosimetries',
      icon: Activity,
      title: 'Dosimétrie passive',
      deadline: null,
      ...passive,
    },
    {
      id: 'dosimetries_op',
      icon: Activity,
      title: 'Dosimétrie opérationnelle',
      deadline: null,
      ...operationnelle,
    },
    {
      id: 'formationRpTravailleur',
      icon: GraduationCap,
      title: 'Formation RP travailleurs',
      deadline: formRpTravDeadline,
      variant: statusToBadgeVariant[formRpTravStatus],
      label: formStatusLabels[formRpTravStatus],
      detail: null,
      renseigne: !!formRpTravDeadline,
    },
    {
      id: 'formationRpPatient',
      icon: GraduationCap,
      title: 'Formation RP patients',
      deadline: formRpPatDeadline,
      variant: statusToBadgeVariant[formRpPatStatus],
      label: formStatusLabels[formRpPatStatus],
      detail: null,
      renseigne: !!formRpPatDeadline,
    },
    {
      id: 'visiteMedicale',
      icon: Activity,
      title: 'Visite médicale',
      deadline: visitDeadline,
      variant: statusToBadgeVariant[visitStatus],
      label: visitStatusLabels[visitStatus],
      detail: null,
      renseigne: !!visitDeadline,
    },
  ];
  return (
    <div className="space-y-4">
      <Card>
        <CardHead>
          <CardTitle>Items d'habilitation</CardTitle>
        </CardHead>
        <CardBody className="space-y-0">
          {habItems.map((item, i) => (
            <div
              key={item.id}
              role="button"
              tabIndex={0}
              title="Cliquez pour renseigner ou modifier"
              onClick={() => setEditingModal(item.id as EditModalType)}
              onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); setEditingModal(item.id as EditModalType); } }}
              className={`group flex items-center gap-3.5 px-4 py-3.5 cursor-pointer hover:bg-surface2 transition-colors ${i < habItems.length - 1 ? 'border-b border-border' : ''}`}
            >
              <div className="w-8 h-8 flex items-center justify-center">
                <item.icon className="w-5 h-5 text-textMuted" />
              </div>
              <div className="flex-1">
                <div className="font-medium">{item.title}</div>
                <div className="text-xs text-textMuted mt-0.5">
                  {item.detail}
                  {item.deadline ? 'Réalisé le ' : ''}
                  {item.id === 'formationRpTravailleur' && formatDate(habilitation.formation_rp_travailleurs_date)}
                  {item.id === 'formationRpPatient' && formatDate(habilitation.formation_rp_patients_date)}
                  {item.id === 'visiteMedicale' && formatDate(habilitation.visite_medicale_date)}
                  {item.deadline && <> · échéance le {formatDateFr(item.deadline)}</>}
                </div>
              </div>
              <div className="flex items-center gap-2">
                <Badge variant={item.variant}>{item.label}</Badge>
                <span className="text-xs text-accent opacity-0 group-hover:opacity-100 transition-opacity">
                  {item.renseigne ? 'Modifier' : 'Renseigner'}
                </span>
                <ChevronRight className="w-4 h-4 text-textSoft" aria-hidden="true" />
              </div>
            </div>
          ))}
        </CardBody>
      </Card>

      {habilitation && (
        <>
          <EditModalDosimetrie
            isOpen={editingModal === 'dosimetries'}
            onClose={closeModal}
            travailleur={travailleur}
            habilitation={habilitation}
            type="passive"
          />
          <EditModalDosimetrie
            isOpen={editingModal === 'dosimetries_op'}
            onClose={closeModal}
            travailleur={travailleur}
            habilitation={habilitation}
            type="operationnelle"
          />
          <EditModalDateItem
            isOpen={editingModal === 'formationRpTravailleur'}
            effectiveDelay={formRpTravAlertDelay}
            onClose={closeModal}
            onSave={handleUpdateHabilitation}
            isLoading={isLoadingUpdate}
            travailleurId={travailleurId}
            config={{
              title: 'Éditer Formation RP travailleurs', itemType: 'formation_rp_travailleur', itemLabel: 'Formation RP travailleurs',
              renewalYears: 3, dateKey: 'formationRpTravailleursDate', delaiKey: 'delaiAlerteFormationRpTrav',
              current: habilitation.formation_rp_travailleurs_date,
            }}
          />
          <EditModalDateItem
            isOpen={editingModal === 'formationRpPatient'}
            effectiveDelay={formRpPatAlertDelay}
            onClose={closeModal}
            onSave={handleUpdateHabilitation}
            isLoading={isLoadingUpdate}
            travailleurId={travailleurId}
            config={{
              title: 'Éditer Formation RP patients', itemType: 'formation_rp_patient', itemLabel: 'Formation RP patients',
              renewalYears: 7, dateKey: 'formationRpPatientsDate', delaiKey: 'delaiAlerteFormationRpPat',
              current: habilitation.formation_rp_patients_date,
            }}
          />
          <EditModalVisiteMedicale
            isOpen={editingModal === 'visiteMedicale'}
            habilitation={habilitation}
            effectiveDelay={visitAlertDelay}
            onClose={closeModal}
            onSave={handleUpdateHabilitation}
            isLoading={isLoadingUpdate}
            travailleurId={travailleurId}
          />
        </>
      )}

      <AlerteDelaiConfirmModal
        pending={pendingAlerte}
        isLoading={isPropagating}
        onAllWorkers={() => handleAlertePropagate('all')}
        onDefaultOnly={() => handleAlertePropagate('default')}
        onClose={() => setPendingAlerte(null)}
      />

      <Card>
        <CardHead>
          <CardTitle>Appareils assignés</CardTitle>
        </CardHead>
        <CardBody className="space-y-4">
          {appareilsAssignes.length > 0 ? (
            <div className="flex flex-wrap gap-2">
              {appareilsAssignes.map(appareil => (
                <div
                  key={appareil.id}
                  className="inline-flex items-center gap-2 px-3 py-1.5 bg-surface2 border border-border rounded-full text-[13px] font-medium"
                >
                  <Monitor size={13} className="text-textMuted flex-shrink-0" />
                  <span>{appareil.designation}</span>
                  <button
                    type="button"
                    onClick={() => handleRemoveAppareil(appareil.id)}
                    aria-label={`Retirer ${appareil.designation}`}
                    className="ml-0.5 inline-flex items-center justify-center w-4 h-4 rounded-full text-textMuted hover:text-danger hover:bg-dangerBg transition-colors"
                    title="Retirer cet appareil"
                  >
                    <X size={11} />
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <div className="text-[13px] text-textMuted italic">
              Aucun appareil assigné — les compétences propres ne pourront pas être validées.
            </div>
          )}

          {availableAppareils.length > 0 && (
            <>
              <div className="border-t border-border" />
              <div className="space-y-3">
                <label className="block text-[13px] font-semibold text-textMuted">
                  Ajouter des appareils
                </label>

                <div className="relative">
                  <Search className="absolute left-3 top-1/2 transform -translate-y-1/2 w-4 h-4 text-textMuted pointer-events-none" />
                  <input
                    type="text"
                    placeholder="Rechercher un appareil..."
                    value={appareilSearchQuery}
                    onChange={(e) => setAppareilSearchQuery(e.target.value)}
                    className="w-full pl-9 pr-3 py-2 bg-bg border border-border rounded text-[13px] placeholder:text-textMuted focus:outline-none focus:border-accent"
                  />
                </div>

                <div className="max-h-48 overflow-y-auto border border-border rounded bg-bg">
                  {availableAppareils
                    .filter(a => a.designation.toLowerCase().includes(appareilSearchQuery.toLowerCase()))
                    .map((appareil, index, filtered) => (
                      <div key={appareil.id}>
                        <label className="flex items-center gap-3 px-3 py-2.5 hover:bg-surface cursor-pointer transition-colors">
                          <input
                            type="checkbox"
                            checked={selectedAppareilIds.includes(appareil.id)}
                            onChange={(e) => {
                              if (e.target.checked) {
                                setSelectedAppareilIds([...selectedAppareilIds, appareil.id]);
                              } else {
                                setSelectedAppareilIds(selectedAppareilIds.filter(id => id !== appareil.id));
                              }
                            }}
                            className="w-4 h-4 rounded cursor-pointer accent-accent"
                          />
                          <Monitor size={14} className="text-textMuted flex-shrink-0" />
                          <span className="text-[13px] flex-1 min-w-0">{appareil.designation}</span>
                        </label>
                        {index < filtered.length - 1 && <div className="border-b border-border" />}
                      </div>
                    ))}
                  {availableAppareils.filter(a => a.designation.toLowerCase().includes(appareilSearchQuery.toLowerCase())).length === 0 && (
                    <div className="px-3 py-4 text-center text-[13px] text-textMuted">
                      Aucun appareil trouvé
                    </div>
                  )}
                </div>

                <button
                  onClick={handleAddAppareils}
                  disabled={selectedAppareilIds.length === 0 || isAddingAppareils}
                  className="w-full px-3 py-2 bg-accent text-white rounded text-[13px] font-semibold hover:opacity-90 disabled:opacity-50 disabled:cursor-not-allowed transition-opacity"
                >
                  Ajouter {selectedAppareilIds.length > 0 ? `(${selectedAppareilIds.length} sélectionné${selectedAppareilIds.length > 1 ? 's' : ''})` : ''}
                </button>
              </div>
            </>
          )}
        </CardBody>
      </Card>

      <Card>
        <CardHead>
          <CardTitle>Compétences générales</CardTitle>
        </CardHead>
        <CardBody className="space-y-4">
          {competencesGenerales.length === 0 ? (
            <div className="text-sm text-textMuted">Aucune compétence générale définie.</div>
          ) : (
            <>
              <div className="flex items-center justify-between mb-4">
                <div></div>
                <div className="flex items-center gap-2">
                  <span className="text-textMuted text-xs mono">
                    {validatedGeneralCount}/{competencesGenerales.length}{aRenouvelerGeneralCount > 0 && ` · ${aRenouvelerGeneralCount} à renouveler`}
                  </span>
                  {generalesExigees ? (
                    <Badge variant={
                      validatedGeneralCount === competencesGenerales.length ? 'ok' :
                      validatedGeneralCount > 0 ? 'warn' : 'neutral'
                    }>
                      {validatedGeneralCount === competencesGenerales.length ? 'Complète' :
                       validatedGeneralCount > 0 ? 'Partielle' : 'Non validée'}
                    </Badge>
                  ) : (
                    <Badge variant="neutral">Non exigées</Badge>
                  )}
                </div>
              </div>

              {!generalesExigees && (
                <p className="text-[12.5px] text-textMuted">
                  Les compétences générales sont exigées dès qu'un appareil est assigné.
                </p>
              )}

              <div className="grid grid-cols-2 gap-1">
                {competencesGenerales.map((ref) => (
                  <CompetenceCard
                    key={ref.id}
                    libelle={ref.libelle}
                    alertMonths={ref.duree_alerte_mois}
                    competence={generalCompetences.find(c => c.competence_ref_id === ref.id)}
                    onClick={() => handleClickGeneralCompetence(ref.id, ref.libelle)}
                  />
                ))}
              </div>
            </>
          )}
        </CardBody>
      </Card>

      <Card>
        <CardHead>
          <CardTitle>Compétences par appareil</CardTitle>
        </CardHead>
        <CardBody className="space-y-4">
          {appareilsAssignes.length === 0 ? (
            <div className="text-sm text-textMuted">Aucun appareil assigné — assignez-en via la section « Appareils assignés ».</div>
          ) : (
            appareilsAssignes.map((appareil, idx) => (
              <div key={appareil.id} className={idx > 0 ? 'border-t border-border pt-4' : ''}>
                <button
                  onClick={() => navigate(`/appareils/${appareil.id}`)}
                  className="flex items-center gap-1 text-[12px] font-semibold text-textMuted uppercase tracking-wide mb-3 hover:text-text transition-colors group"
                >
                  {appareil.designation}
                  <ArrowUpRight size={11} className="shrink-0 opacity-0 group-hover:opacity-100 transition-opacity" />
                </button>
                <CompetencesAppareilSubsheet
                  appareilId={appareil.id}
                  travailleurId={travailleurId}
                />
              </div>
            ))
          )}
        </CardBody>
      </Card>

      {editingGeneralComp && (
        <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50">
          <div ref={generalDialogRef} role="dialog" aria-modal="true" aria-label="Validation de la compétence" className="bg-surface rounded-lg shadow-lg w-80 p-6">
            <div className="flex items-center justify-between mb-1">
              <h2 className="text-lg font-semibold">
                {editingGeneralComp.isValidated ? 'Modifier la validation' : 'Valider la compétence'}
              </h2>
              <button type="button" onClick={() => setEditingGeneralComp(null)} className="text-textMuted hover:text-text" aria-label="Fermer">
                <X className="w-5 h-5" />
              </button>
            </div>
            <p className="text-xs text-textMuted mb-4">{editingGeneralComp.libelle}</p>
            <form noValidate onSubmit={handleSaveGeneralComp} className="space-y-4">
              <FormField
                label="Date de validation"
                required
                hint="Ex. 15/03/2025 — la date de péremption est calculée automatiquement."
                error={generalDateTouched ? generalDateError : null}
              >
                <DateInput
                  value={editGeneralDate}
                  onChange={setEditGeneralDate}
                  onBlur={() => setGeneralDateTouched(true)}
                  max={todayIso()}
                  autoFocus
                />
              </FormField>
              <FormError>{generalSaveError}</FormError>
              <div className="flex gap-2 justify-end mt-2">
                {editingGeneralComp.canInvalidate && (
                  <Button type="button" variant="dangerGhost" onClick={handleInvalidateGeneralComp} disabled={isSavingGeneral}>
                    Invalider
                  </Button>
                )}
                <Button type="button" variant="ghost" onClick={() => setEditingGeneralComp(null)} disabled={isSavingGeneral}>
                  Annuler
                </Button>
                <Button type="submit" variant="primary" disabled={isSavingGeneral}>
                  {isSavingGeneral ? 'Enregistrement…' : editingGeneralComp.isValidated ? 'Mettre à jour' : 'Valider'}
                </Button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  );
}

type SaveWithAlerte = (
  input: Parameters<typeof api.habilitation.update>[0],
  alerte?: { itemType: string; itemLabel: string; oldDelai: number; newDelai: number },
) => Promise<void>;

interface EditModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: SaveWithAlerte;
  isLoading: boolean;
  travailleurId: number;
  habilitation: Habilitation;
  effectiveDelay: number;
}

// ── Validation des nombres de mois ──────────────────────────────────────────

/** Après un envoi refusé : place le focus sur le premier champ en erreur (une fois les messages rendus). */
function focusFirstInvalid(form: Element) {
  setTimeout(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus(), 0);
}

function validateMonths(raw: string, opts: { label: string; min: number; max: number; example: string }): string | null {
  const s = raw.trim();
  if (!s) return `${opts.label} est obligatoire. ${opts.example}`;
  if (!/^\d+$/.test(s)) return `${opts.label} doit être un nombre entier de mois, sans virgule ni lettre. ${opts.example}`;
  const n = Number(s);
  if (n < opts.min || n > opts.max) return `${opts.label} doit être compris entre ${opts.min} et ${opts.max} mois. ${opts.example}`;
  return null;
}

function validateDelaiAlerte(raw: string): string | null {
  return validateMonths(raw, { label: 'Le délai d\'alerte', min: 1, max: 120, example: 'Ex. 3 (mois).' });
}

function validateDureeVisite(raw: string): string | null {
  return validateMonths(raw, { label: 'La durée de validité', min: 1, max: 60, example: 'Ex. 12 (visite annuelle).' });
}

/** Durée de validité par défaut d'une visite médicale (mois), utilisée pour proposer la péremption. */
const DEFAULT_VISITE_DUREE_MOIS = 12;

const DATE_REALISATION_HINT = 'Ex. 15/03/2025. Laissez vide si non réalisée.';

function useEscape(active: boolean, onClose: () => void) {
  useEffect(() => {
    if (!active) return;
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [active, onClose]);
}

function TodayButton({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="self-start text-[11px] font-medium text-accent hover:underline">
      Utiliser la date du jour
    </button>
  );
}

// ── Dosimétrie : inscrit / non inscrit, sans échéance (lot E) ───────────────

const DOSIMETRIE_CONFIG = {
  passive: {
    title: 'Dosimétrie passive',
    numeroLabel: 'N° du travailleur chez le fournisseur des dosimètres',
    numeroHint: 'Même numéro que « N° porteur dosimétrie passive » de la fiche du travailleur. Facultatif.',
  },
  operationnelle: {
    title: 'Dosimétrie opérationnelle',
    numeroLabel: 'N° du travailleur dans l\'application de dosimétrie',
    numeroHint: 'Numéro attribué par l\'application de dosimétrie opérationnelle. Facultatif.',
  },
} as const;

/** Enregistre l'inscription d'un travailleur à une dosimétrie (date d'inscription + numéro). */
export function EditModalDosimetrie({
  isOpen,
  onClose,
  travailleur,
  habilitation,
  type,
}: {
  isOpen: boolean;
  onClose: () => void;
  travailleur: Travailleur;
  habilitation: Habilitation;
  type: 'passive' | 'operationnelle';
}) {
  const queryClient = useQueryClient();
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef, isOpen);
  const config = DOSIMETRIE_CONFIG[type];
  const currentDate = type === 'passive' ? habilitation.dosimetrie_passive_date : habilitation.dosimetrie_operationnelle_date;
  const currentNumero = (type === 'passive' ? travailleur.numero_porteur_dosimetrie_passive : travailleur.numero_dosimetrie_operationnelle) ?? '';
  const [inscrit, setInscrit] = useState(false);
  const [date, setDate] = useState('');
  const [numero, setNumero] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [dateTouched, setDateTouched] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    if (isOpen) {
      const dejaInscrit = dosimetrieInscrite(currentDate);
      setInscrit(dejaInscrit);
      // Préremplissage : date existante, sinon date du jour (nouvelle inscription).
      setDate(dejaInscrit ? (currentDate ?? '') : todayIso());
      setNumero(currentNumero);
      setAttempted(false);
      setDateTouched(false);
      setSaveError(null);
    }
  }, [isOpen, currentDate, currentNumero]);

  useEscape(isOpen, onClose);

  if (!isOpen) return null;

  const dateError = inscrit
    ? validateDate(date, { label: 'La date d\'inscription', required: true, notFuture: true })
    : null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isSaving) return;
    const form = e.currentTarget;
    setAttempted(true);
    if (dateError) {
      focusFirstInvalid(form);
      return;
    }
    setSaveError(null);
    setIsSaving(true);
    try {
      await api.habilitation.setDosimetrie({
        travailleurId: travailleur.id,
        typeDosimetrie: type,
        dateInscription: inscrit ? date : null,
        numero: inscrit ? (numero.trim() || null) : undefined,
      });
      queryClient.invalidateQueries({ queryKey: ['habilitation', travailleur.id] });
      queryClient.invalidateQueries({ queryKey: ['habilitationRaw', travailleur.id] });
      queryClient.invalidateQueries({ queryKey: ['habilitation', 'raw', travailleur.id] });
      // Le numéro est aussi celui de la fiche du travailleur. La fiche indexe sa requête par
      // l'id de l'URL (chaîne), cet onglet par l'id numérique : les deux clés sont invalidées.
      queryClient.invalidateQueries({ queryKey: ['travailleur', travailleur.id] });
      queryClient.invalidateQueries({ queryKey: ['travailleur', String(travailleur.id)] });
      queryClient.invalidateQueries({ queryKey: ['travailleurs'] });
      onClose();
    } catch (err) {
      setSaveError(getErrorMessage(err, `Impossible d'enregistrer : ${config.title.toLowerCase()}`));
    } finally {
      setIsSaving(false);
    }
  };

  const radioName = `${titleId}-inscription`;

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50">
      <div ref={dialogRef} role="dialog" aria-modal="true" aria-labelledby={titleId} className="bg-surface rounded-lg shadow-lg w-96 p-6">
        <div className="flex items-center justify-between mb-4">
          <h2 id={titleId} className="text-lg font-semibold">{config.title}</h2>
          <button type="button" onClick={onClose} className="text-textMuted hover:text-text" aria-label="Fermer">
            <X className="w-5 h-5" />
          </button>
        </div>

        <form noValidate onSubmit={handleSubmit} className="space-y-4">
          <fieldset className="space-y-2">
            <legend className="text-[13px] font-semibold text-textMuted mb-1">Inscription</legend>
            <label className="flex items-center gap-2 text-[13px] cursor-pointer">
              <input type="radio" name={radioName} checked={inscrit} onChange={() => setInscrit(true)} />
              Inscrit
            </label>
            <label className="flex items-center gap-2 text-[13px] cursor-pointer">
              <input type="radio" name={radioName} checked={!inscrit} onChange={() => setInscrit(false)} />
              Non inscrit
            </label>
          </fieldset>

          {inscrit && (
            <>
              <FormField
                label="Date d'inscription"
                required
                hint="Ex. 15/03/2025. Pas d'échéance ni de renouvellement."
                error={attempted || dateTouched ? dateError : null}
              >
                <DateInput value={date} onChange={setDate} onBlur={() => setDateTouched(true)} max={todayIso()} />
              </FormField>
              {!date && <TodayButton onClick={() => setDate(todayIso())} />}
              <FormField label={config.numeroLabel} hint={config.numeroHint}>
                <Input value={numero} onChange={(e) => setNumero(e.target.value)} placeholder="Ex. 123456" autoComplete="off" />
              </FormField>
            </>
          )}
          {!inscrit && dosimetrieInscrite(currentDate) && (
            <p className="text-xs text-textMuted">
              La date d'inscription sera effacée ; le numéro du travailleur est conservé.
            </p>
          )}

          <FormError>{saveError}</FormError>

          <div className="flex gap-2 justify-end mt-6">
            <Button type="button" variant="ghost" onClick={onClose} disabled={isSaving}>
              Annuler
            </Button>
            <Button type="submit" variant="primary" disabled={isSaving}>
              {isSaving ? 'Enregistrement…' : 'Enregistrer'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}

// ── Items datés à renouvellement fixe (formations RP) ───────────────────────

type DateItemKey =
  | 'formationRpTravailleursDate'
  | 'formationRpPatientsDate';
type DelaiItemKey =
  | 'delaiAlerteFormationRpTrav'
  | 'delaiAlerteFormationRpPat';

interface DateItemConfig {
  title: string;
  itemType: HabDelaiItemType;
  itemLabel: string;
  renewalYears: number;
  dateKey: DateItemKey;
  delaiKey: DelaiItemKey;
  current: string | null | undefined;
}

function EditModalDateItem({
  isOpen,
  onClose,
  onSave,
  isLoading,
  travailleurId,
  effectiveDelay,
  config,
}: Omit<EditModalProps, 'habilitation'> & { config: DateItemConfig }) {
  const titleId = useId();
  const [date, setDate] = useState('');
  const [delai, setDelai] = useState(String(effectiveDelay));
  const [attempted, setAttempted] = useState(false);
  const [dateTouched, setDateTouched] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const current = config.current;

  useEffect(() => {
    if (isOpen) {
      setDate(current || '');
      setDelai(String(effectiveDelay));
      setAttempted(false);
      setDateTouched(false);
      setSaveError(null);
    }
  }, [isOpen, current, effectiveDelay]);

  useEscape(isOpen, onClose);

  if (!isOpen) return null;

  const dateError = validateDate(date, { label: 'La date de réalisation', notFuture: true });
  const delaiError = validateDelaiAlerte(delai);
  const deadline = date && !dateError ? addMonthsIso(date, config.renewalYears * 12) : null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isLoading) return;
    const form = e.currentTarget;
    setAttempted(true);
    if (dateError || delaiError) {
      focusFirstInvalid(form);
      return;
    }
    const newDelai = Number(delai);
    setSaveError(null);
    try {
      const input: Parameters<typeof api.habilitation.update>[0] = { travailleurId };
      input[config.dateKey] = date || null;
      input[config.delaiKey] = newDelai;
      await onSave(
        input,
        { itemType: config.itemType, itemLabel: config.itemLabel, oldDelai: effectiveDelay, newDelai },
      );
    } catch (err) {
      setSaveError(getErrorMessage(err, `Impossible d'enregistrer : ${config.itemLabel.toLowerCase()}`));
    }
  };

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50">
      <div role="dialog" aria-modal="true" aria-labelledby={titleId} className="bg-surface rounded-lg shadow-lg w-96 p-6">
        <div className="flex items-center justify-between mb-4">
          <h2 id={titleId} className="text-lg font-semibold">{config.title}</h2>
          <button type="button" onClick={onClose} className="text-textMuted hover:text-text" aria-label="Fermer">
            <X className="w-5 h-5" />
          </button>
        </div>

        <form noValidate onSubmit={handleSubmit} className="space-y-4">
          <FormField
            label="Date de réalisation"
            hint={`${DATE_REALISATION_HINT} Renouvellement tous les ${config.renewalYears} ans.`}
            error={attempted || dateTouched ? dateError : null}
          >
            <DateInput value={date} onChange={setDate} onBlur={() => setDateTouched(true)} max={todayIso()} autoFocus />
          </FormField>
          {!date && <TodayButton onClick={() => setDate(todayIso())} />}
          {deadline && (
            <p className="text-xs text-textMuted">
              Prochaine échéance : <span className="font-medium text-text">{formatDateFr(deadline)}</span>
            </p>
          )}

          <DelaiAlerteField value={delai} onChange={setDelai} error={attempted ? delaiError : null} />

          <FormError>{saveError}</FormError>

          <div className="flex gap-2 justify-end mt-6">
            <Button type="button" variant="ghost" onClick={onClose} disabled={isLoading}>
              Annuler
            </Button>
            <Button type="submit" variant="primary" disabled={isLoading}>
              {isLoading ? 'Enregistrement…' : 'Enregistrer'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}

// ── Visite médicale ─────────────────────────────────────────────────────────

interface VisiteModeProps {
  habilitation: Habilitation;
  onSave: SaveWithAlerte;
  isLoading: boolean;
  travailleurId: number;
  effectiveDelay: number;
}

const visitDateRules = { label: 'La date de visite', required: true, notFuture: true } as const;

function VisiteMedicaleModeduree({ habilitation, onSave, isLoading, travailleurId, effectiveDelay }: VisiteModeProps) {
  const [visitDate, setVisitDate] = useState('');
  const [months, setMonths] = useState(String(DEFAULT_VISITE_DUREE_MOIS));
  const [delai, setDelai] = useState(String(effectiveDelay));
  const [attempted, setAttempted] = useState(false);
  const [visitTouched, setVisitTouched] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  useEffect(() => {
    setVisitDate(habilitation?.visite_medicale_date || '');
    setMonths(String(habilitation?.visite_medicale_duree_mois || DEFAULT_VISITE_DUREE_MOIS));
    setDelai(String(effectiveDelay));
  }, [habilitation?.visite_medicale_date, habilitation?.visite_medicale_duree_mois, effectiveDelay]);

  const visitError = validateDate(visitDate, visitDateRules);
  const monthsError = validateDureeVisite(months);
  const delaiError = validateDelaiAlerte(delai);
  const expirationDate = !visitError && !monthsError ? addMonthsIso(visitDate, Number(months)) : '';

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isLoading) return;
    const form = e.currentTarget;
    setAttempted(true);
    if (visitError || monthsError || delaiError) {
      focusFirstInvalid(form);
      return;
    }
    const newDelai = Number(delai);
    setSaveError(null);
    try {
      await onSave(
        { travailleurId, visiteMedicaleDate: visitDate, visiteMedicaleDureeMois: Number(months), visiteMedicaleDatePeremption: null, delaiAlerteVisiteMed: newDelai },
        { itemType: 'visite_medicale', itemLabel: 'Visite médicale', oldDelai: effectiveDelay, newDelai },
      );
    } catch (err) {
      setSaveError(getErrorMessage(err, 'Impossible d\'enregistrer la visite médicale'));
    }
  };

  return (
    <form noValidate onSubmit={handleSubmit} className="space-y-4">
      <FormField label="Date de visite" required hint="Ex. 15/03/2025" error={attempted || visitTouched ? visitError : null}>
        <DateInput value={visitDate} onChange={setVisitDate} onBlur={() => setVisitTouched(true)} max={todayIso()} autoFocus />
      </FormField>
      {!visitDate && <TodayButton onClick={() => setVisitDate(todayIso())} />}

      <FormField label="Durée de validité (mois)" required hint="Ex. 12 pour une visite annuelle, 24 pour une visite tous les 2 ans" error={attempted ? monthsError : null}>
        <Input type="text" inputMode="numeric" value={months} onChange={(e) => setMonths(e.target.value)} className="w-24" />
      </FormField>

      {expirationDate && (
        <p className="text-xs text-textMuted">
          Péremption calculée : <span className="font-medium text-text">{formatDateFr(expirationDate)}</span>
        </p>
      )}

      <DelaiAlerteField value={delai} onChange={setDelai} error={attempted ? delaiError : null} />

      <FormError>{saveError}</FormError>

      <Button type="submit" variant="primary" disabled={isLoading} className="w-full">
        {isLoading ? 'Enregistrement…' : 'Enregistrer'}
      </Button>
    </form>
  );
}

function VisiteMedicaleModeDateDirecte({ habilitation, onSave, isLoading, travailleurId, effectiveDelay }: VisiteModeProps) {
  const [visitDate, setVisitDate] = useState('');
  const [expirationDate, setExpirationDate] = useState('');
  /** Vrai tant que la péremption est la proposition automatique (visite + durée) et n'a pas été modifiée à la main. */
  const [expirationAuto, setExpirationAuto] = useState(false);
  const [delai, setDelai] = useState(String(effectiveDelay));
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState({ visit: false, expiration: false });
  const [saveError, setSaveError] = useState<string | null>(null);

  const dureeProposee = habilitation?.visite_medicale_duree_mois || DEFAULT_VISITE_DUREE_MOIS;

  useEffect(() => {
    setVisitDate(habilitation?.visite_medicale_date || '');
    const visit = habilitation?.visite_medicale_date || '';
    const peremption = habilitation?.visite_medicale_date_peremption || '';
    // Sans péremption enregistrée, on propose visite + durée connue.
    const propose = !peremption && isValidIsoDate(visit);
    setExpirationDate(propose ? addMonthsIso(visit, dureeProposee) : peremption);
    setExpirationAuto(propose);
    setDelai(String(effectiveDelay));
  }, [habilitation?.visite_medicale_date, habilitation?.visite_medicale_date_peremption, effectiveDelay, dureeProposee]);

  const visitError = validateDate(visitDate, visitDateRules);
  let expirationError = validateDate(expirationDate, { label: 'La date de péremption', required: true });
  if (!expirationError && !visitError && expirationDate <= visitDate) {
    expirationError = `La date de péremption doit être postérieure à la date de visite (${formatDateFr(visitDate)}).`;
  }
  const delaiError = validateDelaiAlerte(delai);

  const handleVisitChange = (v: string) => {
    setVisitDate(v);
    // Propose une péremption = visite + durée connue, tant que l'utilisateur ne l'a pas saisie lui-même.
    if (isValidIsoDate(v) && (!expirationDate || expirationAuto)) {
      setExpirationDate(addMonthsIso(v, dureeProposee));
      setExpirationAuto(true);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isLoading) return;
    const form = e.currentTarget;
    setAttempted(true);
    if (visitError || expirationError || delaiError) {
      focusFirstInvalid(form);
      return;
    }
    const newDelai = Number(delai);
    setSaveError(null);
    try {
      await onSave(
        { travailleurId, visiteMedicaleDate: visitDate, visiteMedicaleDureeMois: null, visiteMedicaleDatePeremption: expirationDate, delaiAlerteVisiteMed: newDelai },
        { itemType: 'visite_medicale', itemLabel: 'Visite médicale', oldDelai: effectiveDelay, newDelai },
      );
    } catch (err) {
      setSaveError(getErrorMessage(err, 'Impossible d\'enregistrer la visite médicale'));
    }
  };

  return (
    <form noValidate onSubmit={handleSubmit} className="space-y-4">
      <FormField label="Date de visite" required hint="Ex. 15/03/2025" error={attempted || touched.visit ? visitError : null}>
        <DateInput
          value={visitDate}
          onChange={handleVisitChange}
          onBlur={() => setTouched(t => ({ ...t, visit: true }))}
          max={todayIso()}
          autoFocus
        />
      </FormField>
      {!visitDate && <TodayButton onClick={() => handleVisitChange(todayIso())} />}

      <FormField
        label="Date de péremption"
        required
        hint={expirationAuto
          ? `Proposée automatiquement : visite + ${dureeProposee} mois. Modifiable selon l'avis du médecin du travail.`
          : 'Date indiquée par le médecin du travail, postérieure à la visite. Ex. 15/03/2026'}
        error={attempted || touched.expiration ? expirationError : null}
      >
        <DateInput
          value={expirationDate}
          onChange={(v) => { setExpirationDate(v); setExpirationAuto(false); }}
          onBlur={() => setTouched(t => ({ ...t, expiration: true }))}
          min={isValidIsoDate(visitDate) ? visitDate : undefined}
        />
      </FormField>

      <DelaiAlerteField value={delai} onChange={setDelai} error={attempted ? delaiError : null} />

      <FormError>{saveError}</FormError>

      <Button type="submit" variant="primary" disabled={isLoading} className="w-full">
        {isLoading ? 'Enregistrement…' : 'Enregistrer'}
      </Button>
    </form>
  );
}

function EditModalVisiteMedicale({ isOpen, habilitation, onClose, onSave, isLoading, travailleurId, effectiveDelay }: EditModalProps) {
  const titleId = useId();
  const [mode, setMode] = useState<VisiteMedicaleMode>(
    habilitation?.visite_medicale_date_peremption ? 'dateDirecte' : 'duree'
  );

  useEffect(() => {
    if (isOpen) {
      setMode(habilitation?.visite_medicale_date_peremption ? 'dateDirecte' : 'duree');
    }
  }, [isOpen, habilitation?.visite_medicale_date_peremption]);

  useEscape(isOpen, onClose);

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50">
      <div role="dialog" aria-modal="true" aria-labelledby={titleId} className="bg-surface rounded-lg shadow-lg w-[480px] p-6">
        <div className="flex items-center justify-between mb-4">
          <h2 id={titleId} className="text-lg font-semibold">Éditer Visite médicale</h2>
          <button type="button" onClick={onClose} className="text-textMuted hover:text-text" aria-label="Fermer">
            <X className="w-5 h-5" />
          </button>
        </div>
        <div className="space-y-4">
          <div className="flex gap-4">
            <label className="flex items-center gap-2 cursor-pointer">
              <input type="radio" checked={mode === 'duree'} onChange={() => setMode('duree')} className="w-4 h-4" />
              <span className="text-sm">Durée + calcul auto</span>
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input type="radio" checked={mode === 'dateDirecte'} onChange={() => setMode('dateDirecte')} className="w-4 h-4" />
              <span className="text-sm">Date de péremption directe</span>
            </label>
          </div>
          {mode === 'duree' ? (
            <VisiteMedicaleModeduree
              habilitation={habilitation}
              onSave={async (input, alerte) => { await onSave(input, alerte); onClose(); }}
              isLoading={isLoading}
              travailleurId={travailleurId}
              effectiveDelay={effectiveDelay}
            />
          ) : (
            <VisiteMedicaleModeDateDirecte
              habilitation={habilitation}
              onSave={async (input, alerte) => { await onSave(input, alerte); onClose(); }}
              isLoading={isLoading}
              travailleurId={travailleurId}
              effectiveDelay={effectiveDelay}
            />
          )}
        </div>
      </div>
    </div>
  );
}

function DelaiAlerteField({ value, onChange, error }: { value: string; onChange: (v: string) => void; error?: string | null }) {
  const n = /^\d+$/.test(value.trim()) ? Number(value) : null;
  return (
    <div className="border-t border-border pt-4">
      <FormField
        label="Délai d'alerte « À prévoir » (mois)"
        required
        hint={n
          ? `L'item passera en orange « À prévoir » ${n} mois avant sa date d'expiration.`
          : 'Nombre de mois avant expiration (entre 1 et 120). Ex. 3.'}
        error={error}
      >
        <Input type="text" inputMode="numeric" value={value} onChange={(e) => onChange(e.target.value)} className="w-24" />
      </FormField>
    </div>
  );
}

function AlerteDelaiConfirmModal({
  pending,
  isLoading,
  onAllWorkers,
  onDefaultOnly,
  onClose,
}: {
  pending: PendingAlerte | null;
  isLoading: boolean;
  onAllWorkers: () => void;
  onDefaultOnly: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  useEffect(() => {
    if (!pending) return;
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [pending, onClose]);

  if (!pending) return null;

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-[60]">
      <div role="dialog" aria-modal="true" aria-labelledby={titleId} className="bg-surface rounded-lg shadow-lg w-[480px] p-6">
        <div className="flex items-center justify-between mb-4">
          <h2 id={titleId} className="text-lg font-semibold">Délai d'alerte modifié</h2>
          <button type="button" onClick={onClose} className="text-textMuted hover:text-text" disabled={isLoading} aria-label="Fermer">
            <X className="w-5 h-5" />
          </button>
        </div>

        <div className="space-y-4">
          <p className="text-sm text-textMuted">
            Vous avez changé le délai d'alerte «&nbsp;À prévoir&nbsp;» pour&nbsp;
            <span className="font-medium text-text">{pending.itemLabel}</span>&nbsp;:
            de <span className="font-medium text-text">{pending.oldDelai} mois</span> à&nbsp;
            <span className="font-medium text-text">{pending.newDelai} mois</span>.
          </p>
          <p className="text-sm text-textMuted">
            Souhaitez-vous appliquer ce nouveau délai à&nbsp;:
          </p>

          <div className="space-y-3">
            <button
              onClick={onAllWorkers}
              disabled={isLoading}
              className="w-full flex items-start gap-4 p-4 rounded-lg border border-border hover:border-accent hover:bg-surface2 transition-colors text-left disabled:opacity-50"
            >
              <div className="w-9 h-9 rounded-full bg-accentSoft flex items-center justify-center flex-shrink-0 mt-0.5">
                <Users className="w-4 h-4 text-accent" />
              </div>
              <div>
                <div className="font-semibold text-sm">Tous les travailleurs</div>
                <div className="text-xs text-textMuted mt-0.5">
                  Ce délai s'appliquera immédiatement à tous les travailleurs pour cet item. Les délais personnalisés existants seront réinitialisés.
                </div>
              </div>
            </button>

            <button
              onClick={onDefaultOnly}
              disabled={isLoading}
              className="w-full flex items-start gap-4 p-4 rounded-lg border border-border hover:border-accent hover:bg-surface2 transition-colors text-left disabled:opacity-50"
            >
              <div className="w-9 h-9 rounded-full bg-warnBg flex items-center justify-center flex-shrink-0 mt-0.5">
                <Star className="w-4 h-4 text-warn" />
              </div>
              <div>
                <div className="font-semibold text-sm">Nouveau délai par défaut uniquement</div>
                <div className="text-xs text-textMuted mt-0.5">
                  Ce délai sera utilisé par défaut pour les nouveaux items. Les travailleurs avec un délai personnalisé conservent le leur.
                </div>
              </div>
            </button>
          </div>

          {isLoading && (
            <p className="text-xs text-textMuted text-center">Mise à jour en cours…</p>
          )}
        </div>
      </div>
    </div>
  );
}
