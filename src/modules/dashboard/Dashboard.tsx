import React, { useMemo, useState, useRef, useEffect } from 'react';
import { useNavigate } from 'react-router';
import { useQuery, useQueries, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { KpiTile } from '../../components/ui/KpiTile';
import { Card, CardHead, CardBody, CardTitle } from '../../components/ui/Card';
import { Badge } from '../../components/ui/Badge';
import { Dot } from '../../components/ui/Dot';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { api } from '../../lib/api';
import { statusFromDate, statusToBadgeVariant, type StatusColor } from '../../lib/status';
import { ETAB_STATUS_LABELS, etablissementEcheances, etablissementLabel } from '../../lib/etablissementEcheances';
import { useEtablissement } from '../../hooks/useEtablissement';
import { useMidnightRefresh } from '../../hooks/useMidnightRefresh';
import { formatDateFr, jourIso, todayIso } from '../../lib/dates';
import { latestVerifications, verificationDeadline } from '../../lib/deadlines';
import { habilitationItemStatuses, useAlertDelayConfig, type HabDelaiItemType, type HabItemType } from '../../lib/alertDelays';
import { relativeDayLabel } from '../../lib/relativeDays';
import { currentCycleLabels, filterCurrentCycles, isRealise } from '../../lib/cqCycles';
import { ALERT_MONTHS, appareilGlobalStatus } from '../../lib/appareilStatus';
import { FieldError, FieldHint, FormError } from '../../components/ui/FormField';
import { competenceStatus } from '../../lib/status';
import {
  IMPORT_CODE_EXAMPLE,
  IMPORT_MAX_LABEL,
  cleanImportCode,
  exportErrorMessage,
  formatImportCode,
  importErrorMessage,
  estEtablissementModifie,
  messageAnalysePerimee,
  ETABLISSEMENTS_MODIFIES_PENDANT_IMPORT,
  validateImportCode,
  validateImportFile,
} from './dataTransfer';
import type { ControleQualite, Habilitation, VerificationTechnique, HabilitationStatus, CompetenceTravailleur, ImportResultExtended, ChoixEtablissement, ConflitEtablissement, ChoixDelais, ChoixEvaluations, ConflitDelai, ConflitEvaluation } from '../../types/domain';
import { competenceActions } from '../../lib/evaluationActions';
import { ImportConflitsEtablissement } from './ImportConflitsEtablissement';
import { RefreshCw, FileCheck, CheckCircle, ShieldCheck, Activity, Zap, Database, ChevronDown, GraduationCap, X, Building2 } from 'lucide-react';

// Mêmes catégories / libellés / seuils que la page Actions (src/modules/actions/Actions.tsx) :
// 3 mois pour les appareils, délai par item (travailleur > établissement > défaut) pour les habilitations.
type ActionCategory = 'verification' | 'controle' | 'formation' | 'visite_med' | 'dosimetrie' | 'etablissement';

const TYPE_LABELS: Record<ActionCategory, string> = {
  verification: 'Vérification',
  controle: 'Contrôle',
  formation: 'Formation',
  visite_med: 'Visite médicale',
  dosimetrie: 'Dosimétrie',
  etablissement: 'Établissement',
};

const STATUS_LABELS = {
  en_retard: 'En retard',
  a_prevoir: 'À prévoir',
  valide: 'À jour',
  non_applicable: 'Non renseigné',
} as const;

interface AlertCount {
  danger: number;
  warn: number;
  /** Éléments jamais saisis (pas de date) : ni en retard ni à jour. */
  missing: number;
  /** Faux si aucun travailleur / appareil n'est concerné. */
  hasData: boolean;
}

interface Action {
  id: string;
  categorie: ActionCategory;
  libelle: string;
  deadline: string | null;
  /** Délai d'alerte « À prévoir » (mois). */
  alertMonths: number;
  cible: {
    type: 'appareil' | 'travailleur' | 'etablissement';
    id: number;
    label: string;
  };
}

/** Fiche cible d'une échéance prioritaire. */
function actionUrl(cible: Action['cible']): string {
  if (cible.type === 'etablissement') return '/etablissement';
  return cible.type === 'travailleur' ? `/travailleurs/${cible.id}` : `/appareils/${cible.id}`;
}

export default function Dashboard() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const dataMenuRef = useRef<HTMLDivElement>(null);

  const jour = useMidnightRefresh();

  // Data menu dropdown
  const [dataMenuOpen, setDataMenuOpen] = useState(false);

  // Export modal
  const [exportModalOpen, setExportModalOpen] = useState(false);
  const [exportCode, setExportCode] = useState<string>('');
  const [exportFileB64, setExportFileB64] = useState<string>('');
  const [exportLoading, setExportLoading] = useState(false);
  const [exportError, setExportError] = useState<string>('');

  // Import modal
  const [importModalOpen, setImportModalOpen] = useState(false);
  const [importFile, setImportFile] = useState<File | null>(null);
  // Fichier gardé en mémoire alors que le champ natif est vide (retour de l'étape « conflits »).
  const [importFichierConserve, setImportFichierConserve] = useState(false);
  // Retour de l'étape « conflits » : le focus va au champ fichier (le bouton précédent a disparu).
  const retourFormulaire = useRef(false);
  const [importCode, setImportCode] = useState('');
  const [importLoading, setImportLoading] = useState(false);
  const [importError, setImportError] = useState<string>('');
  const [importSuccess, setImportSuccess] = useState<ImportResultExtended | null>(null);
  const [importFileError, setImportFileError] = useState<string | null>(null);
  const [importCodeError, setImportCodeError] = useState<string | null>(null);
  // Étape « conflits » : fichier déjà lu et analysé, en attente des choix de l'utilisateur.
  const [importConflits, setImportConflits] = useState<{
    fileB64: string;
    code: string;
    conflits: ConflitEtablissement[];
    delais: ConflitDelai[];
    evaluations: ConflitEvaluation[];
    appariement: string[];
  } | null>(null);
  const [importAnnule, setImportAnnule] = useState(false);

  // Close menu on outside click
  useEffect(() => {
    const handleMouseDown = (e: MouseEvent) => {
      if (dataMenuRef.current && !dataMenuRef.current.contains(e.target as Node)) {
        setDataMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handleMouseDown);
    return () => document.removeEventListener('mousedown', handleMouseDown);
  }, []);

  // Échap ferme les modales d'export / import (sauf pendant un traitement en cours)
  useEffect(() => {
    if (!exportModalOpen && !importModalOpen) return;
    const handleKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (exportModalOpen && !exportLoading) {
        setExportModalOpen(false);
        setExportCode('');
        setExportFileB64('');
        setExportError('');
      }
      if (importModalOpen && !importLoading) {
        setImportModalOpen(false);
        setImportSuccess(null);
        setImportFile(null);
        setImportCode('');
        setImportError('');
        setImportFileError(null);
        setImportCodeError(null);
        setImportConflits(null);
        setImportAnnule(false);
      }
    };
    document.addEventListener('keydown', handleKey);
    return () => document.removeEventListener('keydown', handleKey);
  }, [exportModalOpen, importModalOpen, exportLoading, importLoading]);

  const { data: travailleurs = [], isLoading: loadingTrav, isError: errorTrav } = useQuery({
    queryKey: ['travailleurs'],
    queryFn: () => api.travailleur.list(),
    refetchOnMount: 'always',
    retry: 1,
  });

  const { data: appareils = [], isLoading: loadingApp } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
    refetchOnMount: 'always',
    retry: 1,
  });

  const { data: verifications = [], isLoading: loadingVerif } = useQuery({
    queryKey: ['verifications'],
    queryFn: () => api.verification.list(),
    refetchOnMount: 'always',
    retry: 1,
  });

  const { data: controles = [], isLoading: loadingControle } = useQuery({
    queryKey: ['controles'],
    queryFn: () => api.controleQualite.list(),
    refetchOnMount: 'always',
    retry: 1,
  });

  const habilitationQueries = useQueries({
    queries: travailleurs.map(t => ({
      queryKey: ['habilitation', t.id],
      queryFn: () => api.habilitation.compute(t.id),
      retry: 1,
    })),
  });

  const habilitationRawQueries = useQueries({
    queries: travailleurs.map(t => ({
      queryKey: ['habilitation', 'raw', t.id],
      queryFn: () => api.habilitation.getForTravailleur(t.id),
      retry: 1,
    })),
  });

  // Dernière évaluation terminée de chaque travailleur (lot F).
  const { data: dernieresEvaluations = [], isLoading: loadingEvaluations } = useQuery({
    queryKey: ['evaluations', 'dernieres'],
    queryFn: () => api.evaluation.dernieres(),
    retry: 1,
  });

  const competencesAppareilQueries = useQueries({
    queries: travailleurs.map(t => ({
      queryKey: ['competence', t.id],
      queryFn: () => api.competence.getForTravailleur(t.id),
      retry: 1,
    })),
  });

  const { data: competenceRefs = [], isLoading: loadingCompRefs } = useQuery({
    queryKey: ['competenceRefs'],
    queryFn: () => api.competence.list(),
    retry: 1,
  });

  const alertConfig = useAlertDelayConfig();
  const etablissement = useEtablissement();
  // Numéro d'enregistrement (rappel 6 mois) et inventaire IRSN (rappel 1 mois), comme la page Actions.
  // `jour` : recalcule les statuts à minuit même si `etablissement` n'a pas changé.
  const etabEcheances = useMemo(() => etablissementEcheances(etablissement), [etablissement, jour]); // eslint-disable-line react-hooks/exhaustive-deps

  const isLoading = loadingTrav || loadingApp || loadingVerif || loadingControle || loadingCompRefs || loadingEvaluations || habilitationQueries.some(q => q.isPending) || habilitationRawQueries.some(q => q.isPending) || competencesAppareilQueries.some(q => q.isPending);

  const habitationsData = useMemo(() => {
    return habilitationQueries.map((q, idx) => ({
      travailleurId: travailleurs[idx]?.id,
      status: (q.data ?? {
        statut: 'non_validee',
        details: {
          formation_rp_ok: false,
          dosimetries_ok: false,
          competences_ok: false,
          visite_med_ok: false,
        },
      }) as HabilitationStatus,
    }));
  }, [habilitationQueries, travailleurs]);

  const actions = useMemo(() => {
    const actionsList: Action[] = [];
    const appareilMap = new Map(appareils.map(a => [a.id, a]));

    const latestVerifMap = latestVerifications(verifications);

    latestVerifMap.forEach((v) => {
      const appareil = appareilMap.get(v.appareil_id);
      if (!appareil) return;

      const deadline = verificationDeadline(v);
      if (!deadline) return;

      actionsList.push({
        id: `verif-${v.id}`,
        categorie: 'verification',
        libelle: `Vérification ${v.type_ === 'annuelle_interne' ? 'annuelle' : 'triennale'}`,
        deadline,
        alertMonths: ALERT_MONTHS,
        cible: {
          type: 'appareil',
          id: v.appareil_id,
          label: appareil.designation,
        },
      });
    });

    // Seul le cycle courant (dernier CQ externe + ses internes) génère des actions :
    // les internes des cycles précédents sont dans l'historique de la fiche appareil.
    const cqLabels = currentCycleLabels(controles);
    filterCurrentCycles(controles).forEach((cq) => {
      if (isRealise(cq)) return;
      const appareil = appareilMap.get(cq.appareil_id);
      if (!appareil) return;

      const libelle = cqLabels.get(cq.id) ?? 'Contrôle qualité';

      actionsList.push({
        id: `cq-${cq.id}`,
        categorie: 'controle',
        libelle,
        deadline: jourIso(cq.date_echeance),
        alertMonths: ALERT_MONTHS,
        cible: {
          type: 'appareil',
          id: cq.appareil_id,
          label: appareil.designation,
        },
      });
    });

    // Build habMap from habilitationRawQueries
    const habMap = new Map<number, Habilitation>();
    habilitationRawQueries.forEach((q, idx) => {
      if (q.data && travailleurs[idx]) {
        habMap.set(travailleurs[idx].id, q.data as Habilitation);
      }
    });

    // Add travailleur habilitation actions
    travailleurs.forEach((t) => {
      const hab = habMap.get(t.id);
      if (!hab) return;

      const it = habilitationItemStatuses(hab, alertConfig);
      const cible = { type: 'travailleur' as const, id: t.id, label: `${t.prenom} ${t.nom}` };
      // Dosimétrie : sans échéance (lot E), jamais dans les échéances prioritaires.
      const habItems: { id: string; categorie: ActionCategory; libelle: string; itemType: HabDelaiItemType }[] = [
        { id: `formation-${t.id}`, categorie: 'formation', libelle: 'Formation RP travailleurs', itemType: 'formation_rp_travailleur' },
        { id: `formation_pat-${t.id}`, categorie: 'formation', libelle: 'Formation RP patients', itemType: 'formation_rp_patient' },
        { id: `visite_med-${t.id}`, categorie: 'visite_med', libelle: 'Visite médicale', itemType: 'visite_medicale' },
      ];
      habItems.forEach(({ id, categorie, libelle, itemType }) => {
        const { deadline, alertMonths } = it[itemType];
        if (!deadline || alertMonths === null) return;
        actionsList.push({ id, categorie, libelle, deadline, alertMonths, cible });
      });
    });

    etabEcheances.forEach((e) => {
      actionsList.push({
        id: `etablissement-${e.type}`,
        categorie: 'etablissement',
        libelle: e.libelle,
        deadline: e.deadline,
        alertMonths: e.alertMonths,
        cible: { type: 'etablissement', id: etablissement?.id ?? 1, label: etablissementLabel(etablissement) },
      });
    });

    // Échéances prioritaires = en retard ou à prévoir (mêmes seuils que la page Actions).
    const filtered = actionsList.filter((a) => {
      const status = statusFromDate(a.deadline, a.alertMonths);
      return status === 'en_retard' || status === 'a_prevoir';
    });

    // Tri identique à la page Actions : en retard puis à prévoir, échéance croissante, puis libellé.
    return filtered.sort((a, b) => {
      const da = a.deadline ?? '9999-99-99';
      const db = b.deadline ?? '9999-99-99';
      if (da !== db) return da.localeCompare(db);
      return a.cible.label.localeCompare(b.cible.label, 'fr');
    });
  }, [appareils, verifications, controles, travailleurs, habilitationRawQueries, alertConfig, etabEcheances, etablissement]);

  const alertCategories = useMemo((): Record<string, AlertCount> => {
    const hasTravailleurs = travailleurs.length > 0;
    const hasAppareils = appareils.length > 0;

    const countByStatus = (items: Action[]) => {
      const danger = items.filter(a => statusFromDate(a.deadline, a.alertMonths) === 'en_retard').length;
      const warn = items.filter(a => statusFromDate(a.deadline, a.alertMonths) === 'a_prevoir').length;
      return { danger, warn };
    };

    // Vérifications non renseignées : appareil sans annuelle ou sans triennale (comme la page Actions).
    const verifTypesByAppareil = new Map<number, Set<string>>();
    verifications.forEach((v) => {
      if (!verifTypesByAppareil.has(v.appareil_id)) verifTypesByAppareil.set(v.appareil_id, new Set());
      verifTypesByAppareil.get(v.appareil_id)!.add(v.type_);
    });
    let verificationsMissing = 0;
    let controlesMissing = 0;
    appareils.forEach((app) => {
      const types = verifTypesByAppareil.get(app.id);
      if (!types?.has('annuelle_interne')) verificationsMissing++;
      if (!types?.has('triennale_externe')) verificationsMissing++;
      // CQ externe jamais saisi : la fiche appareil affiche « À compléter ».
      if (!controles.some(c => c.appareil_id === app.id && c.type_ === 'externe')) controlesMissing++;
    });

    let competencesDanger = 0;
    let competencesWarn = 0;

    const checkCompetenceExpiry = (
      comp: { validated: number; date_peremption: string | null; competence_ref_id: number },
    ) => {
      const compRef = competenceRefs.find(r => r.id === comp.competence_ref_id);
      // Seules les compétences propres aux appareils restent (lot F : générales supprimées).
      if (!compRef || compRef.propre_appareil !== 1) return;
      // Même statut que l'onglet Habilitation : une compétence désactivée à sa péremption reste « expirée ».
      const st = competenceStatus(comp.validated, comp.date_peremption, compRef.duree_alerte_mois);
      if (st === 'en_retard') {
        competencesDanger++;
      } else if (st === 'a_prevoir') {
        competencesWarn++;
      }
    };

    competencesAppareilQueries.forEach((query) => {
      // Comme competenceDeadlines : une validation par appareil qui n'est plus exigée ne compte pas.
      (query.data || []).forEach((comp: CompetenceTravailleur) => { if (comp.requis !== false) checkCompetenceExpiry(comp); });
    });

    // Habilitations : délai d'alerte par item, comme la page Actions et la fiche travailleur ;
    // une date jamais saisie compte comme « non renseignée », jamais comme « à jour ».
    const formations = { danger: 0, warn: 0, missing: 0 };
    const visites = { danger: 0, warn: 0, missing: 0 };
    const dosimetrie = { danger: 0, warn: 0, missing: 0 };
    const tally = (bucket: { danger: number; warn: number; missing: number }, s: StatusColor) => {
      if (s === 'en_retard') bucket.danger++;
      else if (s === 'a_prevoir') bucket.warn++;
      else if (s === 'non_applicable') bucket.missing++;
    };

    travailleurs.forEach((_, idx) => {
      const hab = habilitationRawQueries[idx]?.data as Habilitation | undefined;
      const it = hab ? habilitationItemStatuses(hab, alertConfig) : null;
      // Habilitation absente : toutes les rubriques sont « non renseignées ».
      // HabItemType (et non HabDelaiItemType) : les dosimétries sont comptées volontairement
      // (« Non inscrit » = non renseigné), comme la page Actions et la barre latérale.
      const st = (k: HabItemType): StatusColor => it?.[k].status ?? 'non_applicable';
      tally(formations, st('formation_rp_travailleur'));
      tally(formations, st('formation_rp_patient'));
      tally(visites, st('visite_medicale'));
      tally(dosimetrie, st('dosimetrie_passive'));
      tally(dosimetrie, st('dosimetrie_operationnelle'));
    });

    const etablissementBucket = { danger: 0, warn: 0, missing: 0 };
    etabEcheances.forEach(e => tally(etablissementBucket, e.status));

    // Compétences des appareils non validées et évaluations « Non évalué » / « à compléter »
    // (statut calculé par le backend), comme la page Actions.
    const competencesMissing = habilitationQueries.reduce((n, q, idx) => {
      const tid = travailleurs[idx]?.id;
      const derniere = dernieresEvaluations.find(e => e.travailleur_id === tid);
      return n + competenceActions((q.data as HabilitationStatus | undefined)?.details, derniere).length;
    }, 0);

    return {
      formations: { ...formations, hasData: hasTravailleurs },
      visites: { ...visites, hasData: hasTravailleurs },
      verifications: { ...countByStatus(actions.filter(a => a.categorie === 'verification')), missing: verificationsMissing, hasData: hasAppareils },
      controles: { ...countByStatus(actions.filter(a => a.categorie === 'controle')), missing: controlesMissing, hasData: hasAppareils },
      dosimetrie: { ...dosimetrie, hasData: hasTravailleurs },
      competences: { danger: competencesDanger, warn: competencesWarn, missing: competencesMissing, hasData: hasTravailleurs },
      etablissement: { ...etablissementBucket, hasData: etabEcheances.length > 0 },
    };
  }, [etabEcheances, actions, travailleurs, appareils, verifications, controles, dernieresEvaluations, competencesAppareilQueries, competenceRefs, habilitationRawQueries, habilitationQueries, alertConfig]);

  const habilitationsStats = useMemo(() => {
    const stats = { validee: 0, partielle: 0, non_validee: 0 };
    habitationsData.forEach(h => {
      const status = h.status.statut;
      if (status === 'validee') stats.validee++;
      else if (status === 'partielle') stats.partielle++;
      else stats.non_validee++;
    });
    return stats;
  }, [habitationsData]);

  // Statut global de chaque appareil : mêmes règles que la fiche appareil (pire statut
  // parmi vérifications annuelle / triennale et CQ internes non réalisés ; « incomplet »
  // si une vérification ou le CQ externe n'a jamais été saisi).
  const appareilsStats = useMemo(() => {
    const stats = { valide: 0, a_prevoir: 0, en_retard: 0, incomplet: 0 };
    const verifsByAppareil = new Map<number, VerificationTechnique[]>();
    verifications.forEach(v => {
      if (!verifsByAppareil.has(v.appareil_id)) verifsByAppareil.set(v.appareil_id, []);
      verifsByAppareil.get(v.appareil_id)!.push(v);
    });
    const controlesByAppareil = new Map<number, ControleQualite[]>();
    controles.forEach(cq => {
      if (!controlesByAppareil.has(cq.appareil_id)) controlesByAppareil.set(cq.appareil_id, []);
      controlesByAppareil.get(cq.appareil_id)!.push(cq);
    });

    appareils.forEach(app => {
      stats[appareilGlobalStatus(verifsByAppareil.get(app.id) ?? [], controlesByAppareil.get(app.id) ?? [])]++;
    });

    return stats;
  }, [appareils, verifications, controles]);

  const kpiInRetard = useMemo(() => {
    return Object.values(alertCategories).reduce((sum, cat) => sum + cat.danger, 0);
  }, [alertCategories]);

  const kpiAPrevoir = useMemo(() => {
    return Object.values(alertCategories).reduce((sum, cat) => sum + cat.warn, 0);
  }, [alertCategories]);

  const todayFormatted = formatDateFr(todayIso());

  const handleGenerateExport = async () => {
    setExportLoading(true);
    setExportError('');
    try {
      const result = await api.data.exportEncrypted();
      setExportCode(result.code);
      setExportFileB64(result.file_b64);
    } catch (err) {
      setExportError(exportErrorMessage(err, 'generate'));
    } finally {
      setExportLoading(false);
    }
  };

  const handleCopyExportCode = async () => {
    const codeWithoutDashes = exportCode.replace(/-/g, '');
    try {
      await navigator.clipboard.writeText(codeWithoutDashes);
      toast.success('Code copié dans le presse-papiers');
    } catch {
      toast.error('Copie impossible : sélectionnez le code à la souris et notez-le.');
    }
  };

  const handleDownloadExportFile = async () => {
    try {
      const today = todayIso().replace(/-/g, '');
      const defaultName = `pcr-export-${today}.pcrexp`;
      const destPath = await invoke<string | null>('choose_save_path', { defaultName });
      if (!destPath) return;
      await invoke<string>('save_export_file', { fileB64: exportFileB64, destPath });
      setExportError('');
      toast.success(`Fichier enregistré : ${destPath}`);
    } catch (err) {
      setExportError(exportErrorMessage(err, 'save'));
    }
  };

  const handleImportFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0] ?? null;
    setImportFile(file);
    setImportFichierConserve(false);
    setImportError('');
    // Vérification immédiate (extension, taille) dès la sélection du fichier.
    setImportFileError(file ? validateImportFile(file) : null);
  };

  const handleImportCodeChange = (value: string) => {
    const formatted = formatImportCode(value);
    setImportCode(formatted);
    setImportError('');
    if (importCodeError) setImportCodeError(validateImportCode(formatted));
  };

  const resetImportForm = () => {
    setImportFile(null);
    setImportCode('');
    setImportError('');
    setImportFileError(null);
    setImportCodeError(null);
    setImportConflits(null);
    setImportAnnule(false);
    setImportFichierConserve(false);
  };

  /** Seconde étape : import effectif (une seule transaction côté Rust), avec les choix de l'utilisateur. */
  const appliquerImport = async (
    fileB64: string,
    code: string,
    choixEtablissement: ChoixEtablissement[],
    appariementVu: string[],
    choixDelais?: ChoixDelais,
    choixEvaluations?: ChoixEvaluations,
  ) => {
    const result = await api.data.importEncrypted({ fileB64, code, choixEtablissement, appariementVu, choixDelais, choixEvaluations });
    setImportSuccess(result);
    resetImportForm();

    // Invalider toutes les requêtes impactées par l'import
    await qc.invalidateQueries({ queryKey: ['etablissement'] });
    await qc.invalidateQueries({ queryKey: ['travailleurs'] });
    await qc.invalidateQueries({ queryKey: ['appareils'] });
    await qc.invalidateQueries({ queryKey: ['verifications'] });
    await qc.invalidateQueries({ queryKey: ['controles'] });
    await qc.invalidateQueries({ queryKey: ['habilitation'] });
    await qc.invalidateQueries({ queryKey: ['habilitationRaw'] });
    await qc.invalidateQueries({ queryKey: ['travailleurAppareils'] });
    await qc.invalidateQueries({ queryKey: ['evaluations'] });
    await qc.invalidateQueries({ queryKey: ['etablissementLogo'] });
    await qc.invalidateQueries({ queryKey: ['habilitationConfig'] });
    for (const key of ['competence', 'competenceRefs', 'competences', 'competence_list', 'appareilCompetenceLinks', 'appareilCompetences']) {
      await qc.invalidateQueries({ queryKey: [key] });
    }
  };

  useEffect(() => {
    if (importModalOpen && !importConflits && retourFormulaire.current) {
      retourFormulaire.current = false;
      document.getElementById('import-file')?.focus();
    }
  }, [importModalOpen, importConflits]);

  const handleConfirmConflits = async (choix: ChoixEtablissement[], choixDelais: ChoixDelais, choixEvaluations: ChoixEvaluations) => {
    if (!importConflits || importLoading) return;
    setImportLoading(true);
    setImportError('');
    try {
      await appliquerImport(importConflits.fileB64, importConflits.code, choix, importConflits.appariement, choixDelais, choixEvaluations);
    } catch (err) {
      // L'étape reste affichée : l'utilisateur peut corriger ses choix (rien n'a été écrit).
      // Établissement, délais ou évaluations modifiés depuis l'analyse : les différences
      // affichées sont périmées, retour au formulaire (fichier et code conservés).
      const perime = messageAnalysePerimee(err);
      if (perime) {
        setImportConflits(null);
        setImportFichierConserve(true);
        setImportError(perime);
        retourFormulaire.current = true;
      } else {
        setImportError(importErrorMessage(err));
      }
    } finally {
      setImportLoading(false);
    }
  };

  const handleCancelConflits = () => {
    setImportConflits(null);
    setImportError('');
    setImportAnnule(true);
    setImportFichierConserve(true);
    retourFormulaire.current = true;
  };

  const handleImport = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (importLoading) return;
    const fileErr = validateImportFile(importFile);
    const codeErr = validateImportCode(importCode);
    setImportFileError(fileErr);
    setImportCodeError(codeErr);
    if (fileErr || codeErr || !importFile) {
      document.getElementById(fileErr ? 'import-file' : 'import-code')?.focus();
      return;
    }

    setImportLoading(true);
    setImportError('');
    setImportSuccess(null);
    setImportAnnule(false);

    try {
      const reader = new FileReader();
      reader.onload = async () => {
        try {
          const arrayBuffer = reader.result as ArrayBuffer;
          const bytes = new Uint8Array(arrayBuffer);
          let binaryString = '';
          for (let i = 0; i < bytes.length; i++) {
            binaryString += String.fromCharCode(bytes[i]);
          }
          const fileB64 = btoa(binaryString);

          const code = cleanImportCode(importCode);
          // Analyse d'abord (rien n'est écrit) : si l'établissement du fichier diffère de
          // celui de ce poste, l'utilisateur choisit champ par champ avant tout import.
          const analyse = await api.data.analyseImport({ fileB64, code });
          const delais = analyse.conflits_delais ?? [];
          const evaluations = analyse.conflits_evaluations ?? [];
          if (analyse.conflits_etablissement.length > 0 || delais.length > 0 || evaluations.length > 0) {
            setImportConflits({ fileB64, code, conflits: analyse.conflits_etablissement, delais, evaluations, appariement: analyse.appariement_etablissements });
            return;
          }
          await appliquerImport(fileB64, code, [], analyse.appariement_etablissements);
        } catch (err) {
          // Refus « modifié depuis l'analyse » sans étape de différences : aucune différence n'a
          // été affichée, message sans « différences ».
          const msg = estEtablissementModifie(err) ? ETABLISSEMENTS_MODIFIES_PENDANT_IMPORT : importErrorMessage(err);
          setImportError(msg);
          if (/code incorrect/i.test(msg)) document.getElementById('import-code')?.focus();
        } finally {
          setImportLoading(false);
        }
      };
      reader.onerror = () => {
        setImportError('Impossible de lire ce fichier. Vérifiez qu\'il n\'est pas ouvert dans une autre application ou stocké sur un disque déconnecté, puis réessayez.');
        setImportLoading(false);
      };
      reader.readAsArrayBuffer(importFile);
    } catch {
      setImportError('Impossible de lire ce fichier. Vérifiez qu\'il n\'est pas ouvert dans une autre application, puis réessayez.');
      setImportLoading(false);
    }
  };

  if (isLoading) {
    return <div className="text-textMuted text-sm">Chargement des données...</div>;
  }

  if (errorTrav) {
    return (
      <div className="flex flex-col items-center justify-center py-24 gap-4 text-center">
        <div className="text-danger text-sm font-semibold">Base de données inaccessible</div>
        <div className="text-textMuted text-xs max-w-sm">
          La connexion à la base de données a échoué. Vérifiez que vous êtes bien authentifié,
          puis rechargez l'application.
        </div>
        <button
          onClick={() => qc.invalidateQueries()}
          className="px-4 py-2 text-xs font-semibold bg-accent text-white rounded-md hover:bg-accentHover"
        >
          Réessayer
        </button>
      </div>
    );
  }

  const topActions = actions.slice(0, 8);
  // KPI « À jour » : « Conforme » seulement si TOUS les travailleurs ont une habilitation validée.
  const nbTravailleurs = travailleurs.length;
  const aRegulariser = nbTravailleurs - habilitationsStats.validee;
  const kpiAJourChip = nbTravailleurs === 0
    ? <Badge variant="neutral">Aucun travailleur</Badge>
    : aRegulariser === 0
    ? <Badge variant="ok">Conforme</Badge>
    : <Badge variant={habilitationsStats.non_validee > 0 ? 'danger' : 'warn'}>{aRegulariser} à régulariser</Badge>;
  const kpiAJourTone = nbTravailleurs > 0 && aRegulariser === 0
    ? 'ok'
    : habilitationsStats.non_validee > 0 ? 'danger' : nbTravailleurs > 0 ? 'warn' : undefined;

  const sources = [
    { key: 'formations', label: 'Formations', icon: FileCheck, ...alertCategories.formations },
    { key: 'visites', label: 'Visites médicales', icon: CheckCircle, ...alertCategories.visites },
    { key: 'competences', label: 'Compétences', icon: GraduationCap, ...alertCategories.competences },
    { key: 'verifications', label: 'Vérifications', icon: ShieldCheck, ...alertCategories.verifications },
    { key: 'controles', label: 'Contrôles qualité', icon: Activity, ...alertCategories.controles },
    { key: 'dosimetrie', label: 'Dosimétrie', icon: Zap, ...alertCategories.dosimetrie },
    { key: 'etablissement', label: 'Établissement', icon: Building2, ...alertCategories.etablissement },
  ];

  return (
    <div className="space-y-6">
      <PageHead
        title="Tableau de bord"
        sub={`État réglementaire du service au ${todayFormatted}`}
        actions={
          <div className="flex items-center gap-2">
            {/* Data dropdown menu */}
            <div ref={dataMenuRef} className="relative">
              <button
                onClick={() => setDataMenuOpen(!dataMenuOpen)}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold text-textMuted hover:text-text border border-border rounded-md"
              >
                <Database size={14} />
                Données
                <ChevronDown size={12} />
              </button>
              {dataMenuOpen && (
                <div className="absolute top-full right-0 mt-1 bg-surface border border-border rounded-md shadow-lg z-50 min-w-48">
                  <button
                    onClick={() => {
                      setExportModalOpen(true);
                      setExportCode('');
                      setExportFileB64('');
                      setExportError('');
                      setDataMenuOpen(false);
                    }}
                    className="w-full text-left px-4 py-2.5 text-xs hover:bg-surface2 first:rounded-t-md"
                  >
                    Exporter (chiffré)
                  </button>
                  <button
                    onClick={() => {
                      setImportModalOpen(true);
                      resetImportForm();
                      setImportSuccess(null);
                      setDataMenuOpen(false);
                    }}
                    className="w-full text-left px-4 py-2.5 text-xs hover:bg-surface2 last:rounded-b-md border-t border-border"
                  >
                    Importer (chiffré)
                  </button>
                </div>
              )}
            </div>

            <button onClick={() => qc.invalidateQueries()} className="inline-flex items-center gap-2 px-3 py-1.5 text-xs font-semibold text-white bg-accent hover:bg-accentHover border border-accentBorder rounded-md">
              <RefreshCw size={14} />
              Actualiser
            </button>
          </div>
        }
      />

      {/* KPI Grid 3 cols */}
      <div className="grid grid-cols-3 gap-3.5">
        <KpiTile
          label="En retard"
          value={kpiInRetard}
          tone="danger"
          chip={<Badge variant="danger">{kpiInRetard} action{kpiInRetard !== 1 ? 's' : ''}</Badge>}
          footer="Échéances réglementaires dépassées"
        />
        <KpiTile
          label="À prévoir"
          value={kpiAPrevoir}
          tone="warn"
          chip={<Badge variant="warn">{kpiAPrevoir} action{kpiAPrevoir !== 1 ? 's' : ''}</Badge>}
          footer="Échéances proches (délai d'alerte de chaque item)"
        />
        <KpiTile
          label="À jour"
          value={`${habilitationsStats.validee} / ${nbTravailleurs}`}
          tone={kpiAJourTone}
          chip={kpiAJourChip}
          footer="Travailleurs avec habilitation validée"
        />
      </div>

      {/* 2-col grid 1.6fr / 1fr */}
      <div className="grid gap-3.5" style={{ gridTemplateColumns: '1.6fr 1fr' }}>
        {/* LEFT — Échéances prioritaires */}
        <Card>
          <CardHead>
            <CardTitle>Échéances prioritaires</CardTitle>
            <button
              onClick={() => navigate('/actions')}
              className="inline-flex items-center gap-1 text-textMuted hover:text-text text-xs font-semibold"
            >
              Voir toutes les actions
              <RefreshCw size={14} style={{ transform: 'rotate(90deg)' }} />
            </button>
          </CardHead>
          {topActions.length === 0 ? (
            <CardBody className="text-textMuted text-sm">Aucune action.</CardBody>
          ) : (
            <Table>
              <THead>
                <TR>
                  <TH>Sujet</TH>
                  <TH>Type</TH>
                  <TH>Échéance</TH>
                  <TH className="text-right">Statut</TH>
                </TR>
              </THead>
              <TBody>
                {topActions.map(action => {
                  const status = statusFromDate(action.deadline, action.alertMonths);
                  return (
                    <TR
                      key={action.id}
                      className="cursor-pointer"
                      onClick={() => navigate(actionUrl(action.cible))}
                    >
                      <TD>
                        <div className="font-semibold">{action.cible.label}</div>
                        <div className="text-textSoft text-xs mt-px">{action.libelle}</div>
                      </TD>
                      <TD className="text-textMuted text-sm">
                        {TYPE_LABELS[action.categorie]}
                      </TD>
                      <TD>
                        <div className="font-mono tabular-nums text-xs">{formatDateFr(action.deadline)}</div>
                        <div className="text-textSoft text-xs mt-px">{relativeDayLabel(action.deadline)}</div>
                      </TD>
                      <TD className="text-right">
                        <Badge variant={statusToBadgeVariant[status]}>
                          {action.categorie === 'etablissement' ? ETAB_STATUS_LABELS[status] : STATUS_LABELS[status]}
                        </Badge>
                      </TD>
                    </TR>
                  );
                })}
              </TBody>
            </Table>
          )}
        </Card>

        {/* RIGHT — 3 cards stacked */}
        <div className="flex flex-col gap-3.5">
          {/* Sources des alertes */}
          <Card>
            <CardHead>
              <CardTitle>Sources des alertes</CardTitle>
            </CardHead>
            <CardBody className="flex flex-col gap-2.5">
              {sources.map(src => {
                const IconComponent = src.icon;
                return (
                  <div key={src.key} className="flex items-center gap-2.5">
                    <div className="w-7 h-7 rounded-md bg-surface2 border border-border grid place-items-center text-textMuted flex-shrink-0">
                      <IconComponent size={14} />
                    </div>
                    <div className="flex-1 text-sm font-medium">{src.label}</div>
                    <div className="flex gap-1.5 flex-wrap justify-end">
                      {src.danger > 0 && (
                        <Badge variant="danger">
                          {src.danger} {src.key === 'etablissement' ? `échu${src.danger > 1 ? 's' : ''}` : 'retard'}
                        </Badge>
                      )}
                      {src.warn > 0 && <Badge variant="warn">{src.warn} à prévoir</Badge>}
                      {src.danger === 0 && src.warn === 0 && (
                        !src.hasData
                          ? <Badge variant="neutral" icon={null}>Aucune donnée</Badge>
                          : src.missing > 0
                          ? <Badge variant="neutral">{src.missing} non renseigné{src.missing > 1 ? 's' : ''}</Badge>
                          : <Badge variant="ok">À jour</Badge>
                      )}
                    </div>
                  </div>
                );
              })}
            </CardBody>
          </Card>

          {/* Habilitations travailleurs */}
          <Card>
            <CardHead>
              <CardTitle>Habilitations travailleurs</CardTitle>
            </CardHead>
            <CardBody>
              {habilitationsStats.validee + habilitationsStats.partielle + habilitationsStats.non_validee === 0 ? (
                <div className="text-xs text-textMuted">Aucune donnée</div>
              ) : (
                <>
                  {/* Segment bar */}
                  <div className="flex gap-1.5 mb-3">
                    {[
                      { count: habilitationsStats.validee, color: 'ok' },
                      { count: habilitationsStats.partielle, color: 'warn' },
                      { count: habilitationsStats.non_validee, color: 'danger' },
                    ].map((seg, i) => (
                      seg.count > 0 && (
                        <div
                          key={i}
                          className="h-2 rounded-sm flex-1 min-w-3"
                          style={{ backgroundColor: `var(--${seg.color})` }}
                        />
                      )
                    ))}
                  </div>
                  {/* Legend */}
                  <div className="flex flex-col gap-1.5 text-xs">
                    <div className="flex items-center gap-2">
                      <Dot variant="ok" />
                      <span className="flex-1">Validée</span>
                      <span className="font-mono tabular-nums text-textSoft">{habilitationsStats.validee}</span>
                    </div>
                    <div className="flex items-center gap-2">
                      <Dot variant="warn" />
                      <span className="flex-1">Partielle</span>
                      <span className="font-mono tabular-nums text-textSoft">{habilitationsStats.partielle}</span>
                    </div>
                    <div className="flex items-center gap-2">
                      <Dot variant="danger" />
                      <span className="flex-1">Non validée</span>
                      <span className="font-mono tabular-nums text-textSoft">{habilitationsStats.non_validee}</span>
                    </div>
                  </div>
                </>
              )}
            </CardBody>
          </Card>

          {/* Parc d'appareils */}
          <Card>
            <CardHead>
              <CardTitle>Parc d'appareils</CardTitle>
            </CardHead>
            <CardBody>
              {appareils.length === 0 ? (
                <div className="text-xs text-textMuted">Aucune donnée</div>
              ) : (
                <>
                  {/* Segment bar */}
                  <div className="flex gap-1.5 mb-3">
                    {[
                      { count: appareilsStats.valide, color: 'ok' },
                      { count: appareilsStats.a_prevoir, color: 'warn' },
                      { count: appareilsStats.en_retard, color: 'danger' },
                      { count: appareilsStats.incomplet, color: 'neutral' },
                    ].map((seg, i) => (
                      seg.count > 0 && (
                        <div
                          key={i}
                          className="h-2 rounded-sm flex-1 min-w-3"
                          style={{ backgroundColor: `var(--${seg.color})` }}
                        />
                      )
                    ))}
                  </div>
                  {/* Legend */}
                  <div className="flex flex-col gap-1.5 text-xs">
                    <div className="flex items-center gap-2">
                      <Dot variant="ok" />
                      <span className="flex-1">Valide</span>
                      <span className="font-mono tabular-nums text-textSoft">{appareilsStats.valide}</span>
                    </div>
                    <div className="flex items-center gap-2">
                      <Dot variant="warn" />
                      <span className="flex-1">À prévoir</span>
                      <span className="font-mono tabular-nums text-textSoft">{appareilsStats.a_prevoir}</span>
                    </div>
                    <div className="flex items-center gap-2">
                      <Dot variant="danger" />
                      <span className="flex-1">En retard</span>
                      <span className="font-mono tabular-nums text-textSoft">{appareilsStats.en_retard}</span>
                    </div>
                    <div className="flex items-center gap-2" title="Vérification annuelle, triennale ou CQ externe jamais saisi">
                      <Dot variant="neutral" />
                      <span className="flex-1">Incomplet / non renseigné</span>
                      <span className="font-mono tabular-nums text-textSoft">{appareilsStats.incomplet}</span>
                    </div>
                  </div>
                </>
              )}
            </CardBody>
          </Card>
        </div>
      </div>

      {/* Export Modal */}
      {exportModalOpen && (
        <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50 p-4">
          <div className="bg-surface rounded-lg shadow-lg max-w-md w-full p-6 max-h-[90vh] overflow-y-auto">
            {!exportCode && (
              <div>
                <div className="flex items-center justify-between mb-4">
                  <h2 className="text-lg font-semibold">Exporter les données</h2>
                  <button
                    onClick={() => {
                      setExportModalOpen(false);
                      setExportCode('');
                      setExportFileB64('');
                      setExportError('');
                    }}
                    className="text-textMuted hover:text-text"
                  >
                    <X className="w-5 h-5" />
                  </button>
                </div>
                <p className="text-xs text-textSoft mb-4">
                  Générez un code d'export chiffré avec les données de votre établissement. Vous pourrez utiliser ce code et le fichier généré pour restaurer vos données ailleurs.
                </p>
                <p className="text-xs text-textSoft mb-4" data-testid="export-documents-non-inclus">
                  Les documents joints (PDF du K-bis, du numéro d'enregistrement, de l'inventaire IRSN…) ne sont pas inclus dans l'export : conservez-en une copie séparément.
                </p>
                <FormError className="mb-4">{exportError || null}</FormError>
                <button
                  onClick={handleGenerateExport}
                  disabled={exportLoading}
                  className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md disabled:opacity-50 disabled:cursor-not-allowed"
                >
                  {exportLoading ? 'Génération...' : 'Générer l\'export'}
                </button>
              </div>
            )}

            {exportCode && (
              <div className="space-y-4">
                <div className="flex items-center justify-between mb-4">
                  <h2 className="text-lg font-semibold">Exporter les données</h2>
                  <button
                    onClick={() => {
                      setExportModalOpen(false);
                      setExportCode('');
                      setExportFileB64('');
                      setExportError('');
                    }}
                    className="text-textMuted hover:text-text"
                  >
                    <X className="w-5 h-5" />
                  </button>
                </div>
                <FormError>{exportError || null}</FormError>

                <div className="p-3 bg-orange-50 border border-orange-200 rounded-md text-xs text-orange-800">
                  <strong>⚠ Important :</strong> Notez ou copiez ce code MAINTENANT. Il ne sera plus jamais affiché.
                </div>

                <div>
                  <label className="text-xs font-semibold text-textMuted block mb-2">Code (sans tirets)</label>
                  <div className="p-3 bg-surface2 border border-border rounded-md font-mono text-lg tracking-widest text-center">
                    {exportCode.replace(/-/g, '').match(/.{1,5}/g)?.join('-') || exportCode}
                  </div>
                  <button
                    onClick={handleCopyExportCode}
                    title="Copie le code sans tirets dans le presse-papiers"
                    className="w-full mt-2 px-4 py-2 text-xs font-semibold border border-border rounded-md hover:bg-surface2"
                  >
                    Copier le code
                  </button>
                </div>

                <div>
                  <button
                    onClick={handleDownloadExportFile}
                    className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md"
                  >
                    Télécharger le fichier
                  </button>
                </div>

                <button
                  onClick={() => {
                    setExportModalOpen(false);
                    setExportCode('');
                    setExportFileB64('');
                  }}
                  className="w-full px-4 py-2 text-xs font-semibold border border-border rounded-md hover:bg-surface2"
                >
                  Fermer
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Import Modal */}
      {importModalOpen && (
        <div role="dialog" aria-modal="true" aria-labelledby="import-titre" className="fixed inset-0 bg-black/50 flex items-center justify-center z-50 p-4">
          <div className={`bg-surface rounded-lg shadow-lg ${importConflits ? 'max-w-2xl' : 'max-w-md'} w-full p-6 max-h-[90vh] overflow-y-auto`}>
            <h2 id="import-titre" className="text-lg font-semibold mb-4">Importer les données</h2>
            {/* Conteneur permanent : le texte est ajouté après coup, donc annoncé par les lecteurs d'écran. */}
            <p role="status" className={importAnnule ? 'text-xs text-textMuted mb-3' : 'sr-only'} data-testid="import-annule">
              {importAnnule ? "Import annulé : aucune donnée n'a été modifiée." : ''}
            </p>

            {importConflits && !importSuccess ? (
              <ImportConflitsEtablissement
                conflits={importConflits.conflits}
                conflitsDelais={importConflits.delais}
                conflitsEvaluations={importConflits.evaluations}
                loading={importLoading}
                error={importError}
                onConfirm={handleConfirmConflits}
                onCancel={handleCancelConflits}
              />
            ) : !importSuccess ? (
              <form noValidate onSubmit={handleImport} className="space-y-4">
                {/* Sémantique réelle (export_import.rs) : INSERT OR IGNORE par identifiant, dans une transaction. */}
                <p className="text-xs text-textSoft" data-testid="import-help">
                  Les données du fichier s'ajoutent à celles déjà présentes sur ce poste. Un élément qui existe déjà
                  (même identifiant) est conservé tel quel : il n'est ni remplacé ni mis à jour par l'import.
                  Seule exception, l'établissement : ses champs vides sont complétés et, si des valeurs diffèrent,
                  vous choisissez champ par champ celle à garder avant que rien ne soit enregistré.
                  Rien n'est supprimé, ni les documents joints.
                </p>
                <FormError>{importError || null}</FormError>

                <div className="flex flex-col gap-1.5">
                  <label htmlFor="import-file" className="text-xs font-semibold text-textMuted">
                    Fichier d'export (.pcrexp)<span className="text-danger ml-0.5" aria-hidden="true">*</span>
                  </label>
                  <input
                    id="import-file"
                    type="file"
                    accept=".pcrexp,.bin"
                    onChange={handleImportFile}
                    aria-invalid={importFileError ? true : undefined}
                    aria-describedby={importFileError ? 'import-file-error' : 'import-file-hint'}
                    className={`w-full px-3 py-2 text-xs border rounded-md ${importFileError ? 'border-danger' : 'border-border'}`}
                  />
                  {importFileError ? (
                    <FieldError id="import-file-error">{importFileError}</FieldError>
                  ) : (
                    <FieldHint id="import-file-hint">
                      {importFile
                        ? `Fichier sélectionné : ${importFile.name}${importFichierConserve ? ' (conservé : inutile de le choisir à nouveau)' : ''}`
                        : `Fichier créé via « Données › Exporter (chiffré) », ex. pcr-export-20250315.pcrexp (${IMPORT_MAX_LABEL} max).`}
                    </FieldHint>
                  )}
                </div>

                <div className="flex flex-col gap-1.5">
                  <label htmlFor="import-code" className="text-xs font-semibold text-textMuted">
                    Code d'export (10 caractères)<span className="text-danger ml-0.5" aria-hidden="true">*</span>
                  </label>
                  <input
                    id="import-code"
                    type="text"
                    value={importCode}
                    onChange={(e) => handleImportCodeChange(e.target.value)}
                    onBlur={() => { if (importCode) setImportCodeError(validateImportCode(importCode)); }}
                    placeholder={IMPORT_CODE_EXAMPLE}
                    autoComplete="off"
                    autoCapitalize="characters"
                    spellCheck={false}
                    aria-invalid={importCodeError ? true : undefined}
                    aria-describedby={importCodeError ? 'import-code-error' : 'import-code-hint'}
                    className={`w-full px-3 py-2 text-sm border rounded-md font-mono tracking-widest ${importCodeError ? 'border-danger' : 'border-border'}`}
                  />
                  {importCodeError ? (
                    <FieldError id="import-code-error">{importCodeError}</FieldError>
                  ) : (
                    <FieldHint id="import-code-hint">
                      Code affiché au moment de l'export, ex. {IMPORT_CODE_EXAMPLE}. Le tiret et les minuscules sont acceptés.
                    </FieldHint>
                  )}
                </div>

                <button
                  type="submit"
                  disabled={importLoading}
                  className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md disabled:opacity-50 disabled:cursor-not-allowed"
                >
                  {importLoading ? 'Import en cours…' : 'Importer'}
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setImportModalOpen(false);
                    resetImportForm();
                  }}
                  className="w-full px-4 py-2 text-xs font-semibold border border-border rounded-md hover:bg-surface2"
                >
                  Fermer
                </button>
              </form>
            ) : (
              <div className="space-y-4">
                <div className="p-3 bg-green-50 border border-green-200 rounded-md text-xs text-green-800">
                  <strong>✓ Import réussi</strong>
                </div>

                <div className="text-xs space-y-2">
                  {importSuccess.etablissements_added > 0 && (
                    <p>{importSuccess.etablissements_added} établissement(s) importé(s)</p>
                  )}
                  {importSuccess.etablissement_champs_modifies > 0 && (
                    <p>{importSuccess.etablissement_champs_modifies} champ(s) de l'établissement mis à jour</p>
                  )}
                  {importSuccess.travailleurs_added > 0 && (
                    <p>{importSuccess.travailleurs_added} travailleur(s) importé(s)</p>
                  )}
                  {importSuccess.appareils_added > 0 && (
                    <p>{importSuccess.appareils_added} appareil(s) importé(s)</p>
                  )}
                  {importSuccess.competences_added > 0 && (
                    <p>{importSuccess.competences_added} compétence(s) importée(s)</p>
                  )}
                  {importSuccess.competences_type_a_verifier > 0 && (
                    <p>{importSuccess.competences_type_a_verifier} compétence(s) d'un ancien export importée(s) comme propre(s) aux appareils : vérifiez les appareils concernés dans la page Évaluations.</p>
                  )}
                  {(importSuccess.evaluations_added ?? 0) > 0 && (
                    <p>{importSuccess.evaluations_added} évaluation(s) des compétences importée(s)</p>
                  )}
                  {(importSuccess.evaluations_remplacees ?? 0) > 0 && (
                    <p>{importSuccess.evaluations_remplacees} évaluation(s) des compétences remplacée(s) par la version du fichier</p>
                  )}
                  {(importSuccess.evaluations_non_importees ?? 0) > 0 && (
                    <p>{importSuccess.evaluations_non_importees} évaluation(s) des compétences non importée(s) : invalides ou liées à un travailleur non importé.</p>
                  )}
                  {(importSuccess.delais_modifies ?? 0) > 0 && (
                    <p>{importSuccess.delais_modifies} délai(s) d'alerte repris du fichier</p>
                  )}
                  {(importSuccess.peremptions_recalculees ?? 0) > 0 && (
                    <p>{importSuccess.peremptions_recalculees} validation(s) de compétence dont la date de péremption a été recalculée avec la durée de validité de ce poste : vérifiez leur statut dans l'onglet Habilitation.</p>
                  )}
                  {importSuccess.habilitations_added > 0 && (
                    <p>{importSuccess.habilitations_added} habilitation(s) importée(s)</p>
                  )}
                  {(importSuccess.habilitations_mises_a_jour ?? 0) > 0 && (
                    <p>{importSuccess.habilitations_mises_a_jour} habilitation(s) mise(s) à jour (dates plus récentes reprises du fichier)</p>
                  )}
                  {importSuccess.verifications_added > 0 && (
                    <p>{importSuccess.verifications_added} vérification(s) importée(s)</p>
                  )}
                  {importSuccess.controles_added > 0 && (
                    <p>{importSuccess.controles_added} contrôle(s) importé(s)</p>
                  )}
                </div>

                {(importSuccess.appareils_non_rattaches?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Appareil(s) non rattaché(s) : {importSuccess.appareils_non_rattaches.join(', ')}
                    </p>
                    <p>
                      Dans cette base, le même numéro interne désigne un autre appareil, ou un appareil qui n'a pas pu être reconnu comme le même (numéro de série, désignation, marque, modèle, établissement, lieu d'utilisation ou année de mise en service différents, marque et modèle renseignés d'un seul côté, ou, sans numéro de série, ni lieu d'utilisation ni année de mise en service identiques des deux côtés), ou l'appareil du fichier est incomplet.
                      {' '}{importSuccess.lignes_non_importees} ligne(s) liée(s) (contrôles, vérifications, compétences, affectations) n'ont pas été importées, pour ne pas les rattacher au mauvais appareil.
                      {' '}Si c'est le même appareil, saisissez le même numéro de série sur les deux postes (ou, à défaut, la même désignation, marque, modèle, établissement, lieu d'utilisation et année de mise en service ; un établissement renommé est reconnu par son SIRET), puis refaites l'export et l'import.
                    </p>
                  </div>
                )}

                {(importSuccess.travailleurs_non_rattaches?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Travailleur(s) non rattaché(s) : {importSuccess.travailleurs_non_rattaches.join(', ')}
                    </p>
                    <p>
                      Dans cette base, le même numéro interne désigne une autre personne, ou une personne qui n'a pas pu être reconnue comme la même (nom, prénom ou date de naissance différents, numéro de sécurité sociale, ADELI/RPPS, de suivi médical ou de porteur de dosimètre différents, ou nom corrigé sur un poste sans aucun de ces numéros identique des deux côtés), ou le travailleur du fichier est incomplet.
                      {' '}{importSuccess.lignes_travailleurs_non_importees} ligne(s) liée(s) (habilitations, compétences, affectations) n'ont pas été importées, pour ne pas les rattacher à la mauvaise personne.
                      {' '}Si c'est la même personne, saisissez le même nom, prénom et date de naissance sur les deux postes (ou, si le nom a été corrigé, le même numéro de sécurité sociale, ADELI/RPPS, de suivi médical ou de porteur de dosimètre), et corrigez un numéro (sécurité sociale, ADELI/RPPS, suivi médical, porteur de dosimètre) qui diffère d'un poste à l'autre — un n° ADELI face à un n° RPPS, ou un n° de sécurité sociale avec ou sans sa clé, ne diffèrent pas : ne les modifiez pas —, puis refaites l'export et l'import ; sinon, saisissez-les depuis la fiche du travailleur.
                    </p>
                  </div>
                )}

                {(importSuccess.lignes_orphelines ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      {importSuccess.lignes_orphelines} ligne(s) du fichier non importée(s)
                    </p>
                    <p>
                      Ces lignes (habilitations, compétences, contrôles, vérifications, affectations) se rapportent à un travailleur, un appareil ou une compétence absent du fichier ou incomplet : elles n'ont pas été importées, pour ne pas les rattacher à la mauvaise fiche.
                      {' '}Le fichier est probablement incomplet ou a été modifié : refaites un export complet depuis l'autre poste, puis importez-le.
                    </p>
                  </div>
                )}

                {(importSuccess.appareils_hors_limites?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Appareil(s) aux contrôles ou vérifications trop nombreux : {importSuccess.appareils_hors_limites.join(', ')}
                    </p>
                    <p>
                      Le fichier contient pour ce(s) appareil(s) plus de 500 vérifications d'un même type le même jour, plus de 50 contrôles qualité d'un même type à la même échéance, ou plus de 2000 contrôles qualité : leurs contrôles ou vérifications n'ont pas été importés (le reste du fichier l'a été).
                      {' '}Supprimez les doublons depuis la fiche de l'appareil sur l'autre poste, puis refaites l'export et l'import.
                    </p>
                  </div>
                )}

                {(importSuccess.dates_non_reprises?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Date(s) non reprise(s) pour : {importSuccess.dates_non_reprises.join(', ')}
                    </p>
                    <p>
                      Le fichier contient pour ce(s) travailleur(s) une date d'habilitation ou de compétence invalide, incohérente, dans le futur alors qu'une autre date est déjà saisie ici, ou une date d'inscription à une dosimétrie future ou différente de celle saisie ici : elle n'a pas été reprise (la date de cette base est gardée, une valeur invalide est laissée vide).
                      {' '}Vérifiez-la depuis la fiche du travailleur, sur les deux postes.
                    </p>
                  </div>
                )}

                {(importSuccess.numeros_dosimetrie_non_repris?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Numéro(s) de dosimétrie non repris pour : {importSuccess.numeros_dosimetrie_non_repris.join(', ')}
                    </p>
                    <p>
                      Le fichier contient pour ce(s) travailleur(s) un numéro de dosimétrie invalide (plus de 50 caractères ou caractère spécial), ou différent de celui déjà saisi ici : il n'a pas été repris (le numéro de cette base est gardé, une valeur invalide est laissée vide).
                      {' '}Vérifiez-le depuis la fiche du travailleur, sur les deux postes.
                    </p>
                  </div>
                )}

                {(importSuccess.externes_planifies_en_double?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Contrôle(s) externe(s) en double : {importSuccess.externes_planifies_en_double.join(', ')}
                    </p>
                    <p>
                      Le fichier contient la réalisation d'un contrôle externe déjà planifié à la même échéance dans cette base. Le contrôle planifié a été conservé.
                      {' '}S'il fait doublon, supprimez-le depuis la fiche de l'appareil.
                    </p>
                  </div>
                )}

                {(importSuccess.controles_a_verifier?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Contrôle(s) à vérifier : {importSuccess.controles_a_verifier.join(', ')}
                    </p>
                    <p>
                      Le fichier contient une réalisation de ce contrôle qui n'a pas pu être reportée dans cette base (date absente, illisible, dans le futur ou incohérente avec le cycle).
                      {' '}Vérifiez-le et saisissez sa réalisation depuis la fiche de l'appareil.
                    </p>
                  </div>
                )}

                {(importSuccess.verifications_a_verifier?.length ?? 0) > 0 && (
                  <div role="alert" className="text-xs rounded-md border border-warnBorder bg-warnBg text-warn p-3 space-y-1">
                    <p className="font-semibold">
                      Vérification(s) à vérifier : {importSuccess.verifications_a_verifier.join(', ')}
                    </p>
                    <p>
                      {importSuccess.verifications_a_verifier.length > 1
                        ? "Ces vérifications ont été modifiées sur l'autre poste (date, type, réalisé par, organisme ou observations différents). La plus ancienne date valide a été retenue (l'échéance suivante n'est jamais repoussée) et le type de cette base est gardé (l'import ne change jamais le type) ; les textes absents ont été complétés, sauf si un texte est contradictoire : ceux de cette base sont alors gardés tels quels. Vérifiez-les et corrigez-les au besoin depuis la fiche de l'appareil, sur les deux postes."
                        : "Cette vérification a été modifiée sur l'autre poste (date, type, réalisé par, organisme ou observations différents). La plus ancienne date valide a été retenue (l'échéance suivante n'est jamais repoussée) et le type de cette base est gardé (l'import ne change jamais le type) ; les textes absents ont été complétés, sauf si un texte est contradictoire : ceux de cette base sont alors gardés tels quels. Vérifiez-la et corrigez-la au besoin depuis la fiche de l'appareil, sur les deux postes."}
                    </p>
                  </div>
                )}

                <button
                  onClick={() => {
                    setImportModalOpen(false);
                    setImportSuccess(null);
                  }}
                  className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md"
                >
                  Fermer
                </button>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
