// Modales de saisie du module appareils : appareil (création / modification),
// vérification technique, contrôle qualité externe (cycle) et contrôle qualité libre.
import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { X, Users } from 'lucide-react';
import { api } from '../../lib/api';
import { addMonthsIso, formatDateFr, todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import type { Appareil, ControleQualite } from '../../types/domain';
import { Button } from '../../components/ui/Button';
import { DateInput } from '../../components/ui/DateInput';
import { FormError, FormField, Input, Select, Textarea } from '../../components/ui/FormField';
import {
  APPAREIL_TYPES,
  CONTROLE_STATUTS,
  CONTROLE_TYPES,
  VERIFICATION_TYPES,
  nextVerificationDue,
  parseDecimalFr,
  useEscapeKey,
  verificationPeriodMonths,
} from './labels';

type Errors<K extends string> = Partial<Record<K, string>>;

/** Place le focus sur le premier champ en erreur (ordre = ordre des clés de `order`). */
function focusFirstError<K extends string>(errors: Errors<K>, order: readonly K[], idPrefix: string) {
  const first = order.find(k => errors[k]);
  if (!first) return;
  const el = document.getElementById(`${idPrefix}-${first}`);
  el?.focus();
}

function ModalShell({ title, onClose, children, wide }: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  wide?: boolean;
}) {
  useEscapeKey(onClose);
  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`bg-surface rounded-xl shadow-xl w-full ${wide ? 'max-w-lg' : 'max-w-md'} p-6 space-y-4 max-h-[90vh] overflow-y-auto`}
        onClick={e => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <h2 className="text-lg font-semibold">{title}</h2>
          <button type="button" onClick={onClose} className="text-textMuted hover:text-text" aria-label="Fermer">
            <X size={20} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

function FormActions({ onCancel, pending, submitLabel }: { onCancel: () => void; pending: boolean; submitLabel: string }) {
  return (
    <div className="flex gap-2 justify-end pt-2">
      <Button type="button" variant="ghost" onClick={onCancel}>Annuler</Button>
      <Button type="submit" variant="primary" disabled={pending}>
        {pending ? 'Enregistrement…' : submitLabel}
      </Button>
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Appareil
// ─────────────────────────────────────────────────────────────────────────────

const APPAREIL_FIELDS = ['designation', 'numeroSerie', 'anneeMiseEnService', 'tensionNominaleKv', 'intensiteMaximaleMa'] as const;
type AppareilField = typeof APPAREIL_FIELDS[number];

export interface AppareilFormValues {
  designation: string;
  marque: string;
  modele: string;
  numeroSerie: string;
  type: string;
  anneeMiseEnService: string;
  lieuUtilisation: string;
  utilisationPartagee: boolean;
  tensionNominaleKv: string;
  intensiteMaximaleMa: string;
}

function valuesFromAppareil(a?: Appareil): AppareilFormValues {
  const validType = APPAREIL_TYPES.some(t => t.value === a?.type_) ? a!.type_! : '';
  return {
    designation: a?.designation ?? '',
    marque: a?.marque ?? '',
    modele: a?.modele ?? '',
    numeroSerie: a?.numero_serie ?? '',
    type: validType,
    anneeMiseEnService: a?.annee_mise_en_service?.toString() ?? '',
    lieuUtilisation: a?.lieu_utilisation ?? '',
    utilisationPartagee: Boolean(a?.utilisation_partagee),
    tensionNominaleKv: a?.tension_nominale_kv?.toString().replace('.', ',') ?? '',
    intensiteMaximaleMa: a?.intensite_maximale_ma?.toString().replace('.', ',') ?? '',
  };
}

/** Validation côté client d'un appareil. `others` = autres appareils (détection de doublon de n° de série). */
export function validateAppareil(v: AppareilFormValues, others: Appareil[] = []): Errors<AppareilField> {
  const errors: Errors<AppareilField> = {};
  if (!v.designation.trim()) {
    errors.designation = 'La désignation est obligatoire. Ex. Arceau de bloc Philips Zenition.';
  }
  const ns = v.numeroSerie.trim().toLowerCase();
  if (ns) {
    const dup = others.find(a => (a.numero_serie ?? '').trim().toLowerCase() === ns);
    if (dup) {
      errors.numeroSerie = `Ce numéro de série est déjà utilisé par l'appareil « ${dup.designation} ». Vérifiez la saisie (chaque appareil a un numéro unique).`;
    }
  }
  const year = v.anneeMiseEnService.trim();
  if (year) {
    const max = new Date().getFullYear();
    if (!/^\d{4}$/.test(year) || Number(year) < 1950 || Number(year) > max) {
      errors.anneeMiseEnService = `Indiquez l'année sur 4 chiffres, entre 1950 et ${max}. Ex. 2019.`;
    }
  }
  const kv = parseDecimalFr(v.tensionNominaleKv);
  if (kv !== null && (Number.isNaN(kv) || kv <= 0 || kv > 1000)) {
    errors.tensionNominaleKv = 'Saisissez la tension en kV, un nombre entre 1 et 1000. Ex. 70 ou 125.';
  }
  const ma = parseDecimalFr(v.intensiteMaximaleMa);
  if (ma !== null && (Number.isNaN(ma) || ma <= 0 || ma > 5000)) {
    errors.intensiteMaximaleMa = 'Saisissez l\'intensité en mA, un nombre supérieur à 0. Ex. 8 ou 500.';
  }
  return errors;
}

export function AppareilFormModal({ appareil, onClose }: { appareil?: Appareil; onClose: () => void }) {
  const qc = useQueryClient();
  const isEdit = Boolean(appareil);
  const [values, setValues] = useState<AppareilFormValues>(() => valuesFromAppareil(appareil));
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState<Partial<Record<AppareilField, boolean>>>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  const { data: allAppareils } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
  });
  const others = (Array.isArray(allAppareils) ? allAppareils : []).filter(a => a.id !== appareil?.id);

  const errors = validateAppareil(values, others);
  const shown = (k: AppareilField) => (attempted || touched[k] ? errors[k] : undefined);
  const set = <K extends keyof AppareilFormValues>(k: K, val: AppareilFormValues[K]) => setValues(v => ({ ...v, [k]: val }));
  const blur = (k: AppareilField) => () => setTouched(t => ({ ...t, [k]: true }));

  const mutation = useMutation({
    mutationFn: async (): Promise<void> => {
      const payload = {
        designation: values.designation.trim(),
        marque: values.marque.trim() || null,
        modele: values.modele.trim() || null,
        numeroSerie: values.numeroSerie.trim() || null,
        type: values.type || null,
        anneeMiseEnService: values.anneeMiseEnService.trim() ? Number(values.anneeMiseEnService.trim()) : null,
        lieuUtilisation: values.lieuUtilisation.trim() || null,
        utilisationPartagee: values.utilisationPartagee ? 1 : 0,
        tensionNominaleKv: parseDecimalFr(values.tensionNominaleKv),
        intensiteMaximaleMa: parseDecimalFr(values.intensiteMaximaleMa),
      };
      if (appareil) {
        await api.appareil.update({ id: appareil.id, etablissementId: appareil.etablissement_id, ...payload });
      } else {
        await api.appareil.create({ etablissementId: 1, ...payload });
      }
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['appareils'] });
      if (appareil) qc.invalidateQueries({ queryKey: ['appareil', String(appareil.id)] });
      onClose();
    },
    onError: (err: unknown) => {
      setSubmitError(getErrorMessage(err, isEdit ? 'Impossible d\'enregistrer les modifications' : 'Impossible d\'ajouter l\'appareil'));
    },
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (Object.keys(errors).length > 0) {
      focusFirstError(errors, APPAREIL_FIELDS, 'app');
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title={isEdit ? 'Modifier l\'appareil' : 'Ajouter un appareil'} onClose={onClose}>
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        <FormField label="Désignation" required hint="Nom usuel de l'appareil. Ex. Arceau de bloc Philips Zenition." error={shown('designation')}>
          <Input
            id="app-designation"
            value={values.designation}
            onChange={e => set('designation', e.target.value)}
            onBlur={blur('designation')}
            placeholder="Ex. Arceau de bloc opératoire"
            autoFocus
          />
        </FormField>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Marque" hint="Ex. Philips, Siemens, GE">
            <Input id="app-marque" value={values.marque} onChange={e => set('marque', e.target.value)} placeholder="Ex. Philips" />
          </FormField>
          <FormField label="Modèle" hint="Ex. Allura Xper FD20">
            <Input id="app-modele" value={values.modele} onChange={e => set('modele', e.target.value)} placeholder="Ex. Allura Xper FD20" />
          </FormField>
        </div>
        <FormField label="Numéro de série" hint="Inscrit sur la plaque signalétique. Ex. SN-2019-004512." error={shown('numeroSerie')}>
          <Input
            id="app-numeroSerie"
            value={values.numeroSerie}
            onChange={e => set('numeroSerie', e.target.value)}
            onBlur={blur('numeroSerie')}
            placeholder="Ex. SN-2019-004512"
            className="font-mono"
          />
        </FormField>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Type d'installation">
            <Select id="app-type" value={values.type} onChange={e => set('type', e.target.value)}>
              <option value="">— Non précisé —</option>
              {APPAREIL_TYPES.map(t => <option key={t.value} value={t.value}>{t.label}</option>)}
            </Select>
          </FormField>
          <FormField label="Année de mise en service" hint="4 chiffres. Ex. 2019" error={shown('anneeMiseEnService')}>
            <Input
              id="app-anneeMiseEnService"
              inputMode="numeric"
              maxLength={4}
              value={values.anneeMiseEnService}
              onChange={e => set('anneeMiseEnService', e.target.value.replace(/\D/g, ''))}
              onBlur={blur('anneeMiseEnService')}
              placeholder="Ex. 2019"
            />
          </FormField>
        </div>
        <FormField label="Lieu d'utilisation" hint="Ex. Salle 2 – Bloc opératoire, Cabinet dentaire A">
          <Input id="app-lieuUtilisation" value={values.lieuUtilisation} onChange={e => set('lieuUtilisation', e.target.value)} placeholder="Ex. Salle 2 – Bloc opératoire" />
        </FormField>
        <button
          type="button"
          onClick={() => set('utilisationPartagee', !values.utilisationPartagee)}
          aria-pressed={values.utilisationPartagee}
          className={[
            'flex items-center gap-3 w-full px-3 py-2.5 rounded border text-sm font-medium transition-colors duration-150',
            values.utilisationPartagee
              ? 'border-accent bg-accentSoft text-accent'
              : 'border-border bg-surface text-textMuted hover:bg-surfaceHover',
          ].join(' ')}
        >
          <span className={[
            'relative inline-flex h-5 w-9 shrink-0 rounded-full transition-colors duration-200',
            values.utilisationPartagee ? 'bg-accent' : 'bg-border',
          ].join(' ')}>
            <span className={[
              'absolute top-0.5 left-0.5 h-4 w-4 rounded-full bg-white shadow transition-transform duration-200',
              values.utilisationPartagee ? 'translate-x-4' : 'translate-x-0',
            ].join(' ')} />
          </span>
          <Users size={14} className="shrink-0" />
          Utilisation partagée
        </button>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Tension nominale (kV)" hint="En kilovolts. Ex. 70 ou 125" error={shown('tensionNominaleKv')}>
            <Input
              id="app-tensionNominaleKv"
              inputMode="decimal"
              value={values.tensionNominaleKv}
              onChange={e => set('tensionNominaleKv', e.target.value)}
              onBlur={blur('tensionNominaleKv')}
              placeholder="Ex. 125"
            />
          </FormField>
          <FormField label="Intensité maximale (mA)" hint="En milliampères. Ex. 8 ou 500" error={shown('intensiteMaximaleMa')}>
            <Input
              id="app-intensiteMaximaleMa"
              inputMode="decimal"
              value={values.intensiteMaximaleMa}
              onChange={e => set('intensiteMaximaleMa', e.target.value)}
              onBlur={blur('intensiteMaximaleMa')}
              placeholder="Ex. 500"
            />
          </FormField>
        </div>
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel={isEdit ? 'Enregistrer' : 'Ajouter'} />
      </form>
    </ModalShell>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Vérification technique
// ─────────────────────────────────────────────────────────────────────────────

export function validateVerification(v: { dateRealisation: string }): { dateRealisation?: string } {
  const err = validateDate(v.dateRealisation, {
    label: 'La date de réalisation',
    required: true,
    notFuture: true,
    min: '1950-01-01',
  });
  return err ? { dateRealisation: err } : {};
}

export function VerificationFormModal({ appareilId, onClose }: { appareilId: number; onClose: () => void }) {
  const qc = useQueryClient();
  const [type, setType] = useState<string>('annuelle_interne');
  const [dateRealisation, setDateRealisation] = useState(todayIso());
  const [realisePar, setRealisePar] = useState('');
  const [organisme, setOrganisme] = useState('');
  const [observations, setObservations] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const errors = validateVerification({ dateRealisation });
  const dateError = attempted || touched ? errors.dateRealisation : undefined;
  const months = verificationPeriodMonths(type);
  const dateHint = errors.dateRealisation
    ? 'Ex. 15/03/2025. Ne peut pas être dans le futur.'
    : `Prochaine échéance proposée : ${formatDateFr(nextVerificationDue(type, dateRealisation))} (réalisation + ${months} mois).`;

  const mutation = useMutation({
    mutationFn: () =>
      api.verification.create({
        appareilId,
        type,
        dateRealisation,
        realisePar: realisePar.trim() || null,
        organisme: organisme.trim() || null,
        observations: observations.trim() || null,
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['verifications'] });
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, 'Impossible d\'enregistrer la vérification')),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (errors.dateRealisation) {
      document.getElementById('verif-dateRealisation')?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title="Nouvelle vérification technique" onClose={onClose}>
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        <FormField label="Type de vérification" required>
          <Select id="verif-type" value={type} onChange={e => setType(e.target.value)} autoFocus>
            {VERIFICATION_TYPES.map(t => <option key={t.value} value={t.value}>{t.label}</option>)}
          </Select>
        </FormField>
        <FormField label="Date de réalisation" required hint={dateHint} error={dateError}>
          <DateInput
            id="verif-dateRealisation"
            value={dateRealisation}
            onChange={setDateRealisation}
            onBlur={() => setTouched(true)}
            max={todayIso()}
          />
        </FormField>
        <FormField label="Réalisé par" hint="Personne ayant effectué la vérification. Ex. Jean Martin (PCR)">
          <Input id="verif-realisePar" value={realisePar} onChange={e => setRealisePar(e.target.value)} placeholder="Ex. Jean Martin (PCR)" />
        </FormField>
        <FormField label="Organisme" hint="Pour une vérification externe. Ex. Apave, Bureau Veritas">
          <Input id="verif-organisme" value={organisme} onChange={e => setOrganisme(e.target.value)} placeholder="Ex. Bureau Veritas" />
        </FormField>
        <FormField label="Observations">
          <Textarea
            id="verif-observations"
            value={observations}
            onChange={e => setObservations(e.target.value)}
            className="resize-none h-20"
            placeholder="Ex. Conforme, aucune non-conformité relevée"
          />
        </FormField>
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel="Ajouter" />
      </form>
    </ModalShell>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Contrôle qualité externe (point de départ du cycle) — fiche appareil
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Cycle des contrôles internes générés par le trigger SQL `trg_generer_cq_internes`
 * à l'insertion d'un CQ externe. Le front ne crée PAS ces contrôles lui-même
 * (sinon ils seraient en double) : cette constante ne sert qu'à l'affichage.
 */
export const CYCLE_INTERNE = [
  { mois: 3, libelle: 'partiel' },
  { mois: 6, libelle: 'complet' },
  { mois: 9, libelle: 'partiel' },
] as const;

export function ControleExterneModal({ appareilId, onClose }: { appareilId: number; onClose: () => void }) {
  const qc = useQueryClient();
  const [dateRealisation, setDateRealisation] = useState(todayIso());
  const [organisme, setOrganisme] = useState('');
  const [observations, setObservations] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const dateErr = validateVerification({ dateRealisation }).dateRealisation;
  const shownErr = attempted || touched ? dateErr : undefined;
  const hint = dateErr
    ? 'Date à laquelle l\'organisme a réalisé le contrôle. Ex. 15/03/2025.'
    : `Contrôles internes planifiés automatiquement : ${CYCLE_INTERNE.map(c => `${c.libelle} vers le ${formatDateFr(addMonthsIso(dateRealisation, c.mois))}`).join(', ')}.`;

  const mutation = useMutation({
    // Les 3 contrôles internes sont créés par le trigger SQL trg_generer_cq_internes.
    mutationFn: () => api.controleQualite.create({
      appareilId,
      type: 'externe',
      dateRealisation,
      dateEcheance: dateRealisation,
      statut: 'realise',
      organisme: organisme.trim() || null,
      observations: observations.trim() || null,
    }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      onClose();
    },
    onError: (err: unknown) => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      setSubmitError(getErrorMessage(err, 'Impossible d\'enregistrer le contrôle qualité'));
    },
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (dateErr) {
      document.getElementById('cqext-dateRealisation')?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title="Nouveau contrôle qualité externe" onClose={onClose}>
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        <FormField label="Date de réalisation" required hint={hint} error={shownErr}>
          <DateInput
            id="cqext-dateRealisation"
            value={dateRealisation}
            onChange={setDateRealisation}
            onBlur={() => setTouched(true)}
            max={todayIso()}
            autoFocus
          />
        </FormField>
        <FormField label="Organisme" hint="Organisme agréé ayant réalisé le contrôle. Ex. Apave, Bureau Veritas">
          <Input id="cqext-organisme" value={organisme} onChange={e => setOrganisme(e.target.value)} placeholder="Ex. Bureau Veritas" />
        </FormField>
        <FormField label="Observations">
          <Textarea
            id="cqext-observations"
            value={observations}
            onChange={e => setObservations(e.target.value)}
            className="resize-none h-20"
            placeholder="Ex. Contrôle conforme"
          />
        </FormField>
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel="Ajouter" />
      </form>
    </ModalShell>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Réalisation d'un contrôle qualité interne planifié (partiel 3 mois, complet 6 mois, partiel 9 mois)
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Saisie (ou correction) de la réalisation d'un CQ interne du cycle : date, réalisé par,
 * résultat. Le contrôle garde son type, son échéance et son rattachement au CQ externe
 * (le cycle reste à exactement 3 contrôles internes).
 */
export function ControleInterneRealisationModal({ controle, libelle, onClose }: {
  controle: ControleQualite;
  /** Ex. « Contrôle qualité partiel interne (3 mois) ». */
  libelle: string;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const dejaRealise = controle.statut === 'realise';
  const [dateRealisation, setDateRealisation] = useState(controle.date_realisation?.slice(0, 10) || todayIso());
  const [realisePar, setRealisePar] = useState(controle.realise_par ?? '');
  const [observations, setObservations] = useState(controle.observations ?? '');
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const dateErr = validateVerification({ dateRealisation }).dateRealisation;
  const shownErr = attempted || touched ? dateErr : undefined;

  const mutation = useMutation({
    mutationFn: (realise: boolean) => api.controleQualite.update({
      id: controle.id,
      appareilId: controle.appareil_id,
      type: controle.type_,
      statut: realise ? 'realise' : 'planifie',
      dateRealisation: realise ? dateRealisation : null,
      dateEcheance: controle.date_echeance,
      controleExterneId: controle.controle_externe_id ?? null,
      organisme: controle.organisme ?? null,
      // Annuler la réalisation efface aussi « réalisé par » et le résultat.
      realisePar: realise ? realisePar.trim() || null : null,
      observations: realise ? observations.trim() || null : null,
    }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible d'enregistrer la réalisation du contrôle")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (dateErr) {
      document.getElementById('cqint-dateRealisation')?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate(true);
  };

  return (
    <ModalShell title={dejaRealise ? 'Modifier la réalisation' : 'Saisir la réalisation'} onClose={onClose}>
      <p className="text-[13px] text-textSoft">
        {libelle} · échéance le <span className="font-mono">{formatDateFr(controle.date_echeance)}</span>
      </p>
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        <FormField label="Date de réalisation" required hint="Date à laquelle le contrôle a été fait. Ex. 15/03/2025." error={shownErr}>
          <DateInput
            id="cqint-dateRealisation"
            value={dateRealisation}
            onChange={setDateRealisation}
            onBlur={() => setTouched(true)}
            max={todayIso()}
            autoFocus
          />
        </FormField>
        <FormField label="Réalisé par" hint="Ex. Jean Martin (PCR)">
          <Input id="cqint-realisePar" value={realisePar} onChange={e => setRealisePar(e.target.value)} placeholder="Ex. Jean Martin" />
        </FormField>
        <FormField label="Résultat / observations" hint="Ex. Conforme, ou détail des non-conformités relevées.">
          <Textarea
            id="cqint-observations"
            value={observations}
            onChange={e => setObservations(e.target.value)}
            className="resize-none h-20"
            placeholder="Ex. Conforme"
          />
        </FormField>
        <FormError>{submitError}</FormError>
        <div className="flex gap-2 justify-between pt-2">
          {dejaRealise ? (
            <Button type="button" variant="dangerGhost" onClick={() => { setSubmitError(null); mutation.mutate(false); }} disabled={mutation.isPending}>
              Annuler la réalisation
            </Button>
          ) : <span />}
          <div className="flex gap-2">
            <Button type="button" variant="ghost" onClick={onClose}>Annuler</Button>
            <Button type="submit" variant="primary" disabled={mutation.isPending}>
              {mutation.isPending ? 'Enregistrement…' : 'Enregistrer'}
            </Button>
          </div>
        </div>
      </form>
    </ModalShell>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Contrôle qualité (saisie libre : type, statut, échéance, réalisation)
// ─────────────────────────────────────────────────────────────────────────────

const CQ_FIELDS = ['type', 'statut', 'dateEcheance', 'dateRealisation'] as const;
type CqField = typeof CQ_FIELDS[number];

export interface ControleFormValues {
  type: string;
  statut: string;
  dateEcheance: string;
  dateRealisation: string;
}

/** Règles : échéance obligatoire ; réalisation ≤ aujourd'hui ; « Réalisé » ⇔ date de réalisation renseignée. */
export function validateControle(v: ControleFormValues): Errors<CqField> {
  const errors: Errors<CqField> = {};
  if (!CONTROLE_TYPES.some(t => t.value === v.type)) errors.type = 'Choisissez le type de contrôle dans la liste.';
  if (!CONTROLE_STATUTS.some(s => s.value === v.statut)) errors.statut = 'Choisissez le statut dans la liste.';
  const ech = validateDate(v.dateEcheance, { label: 'La date d\'échéance', required: true, min: '1950-01-01' });
  if (ech) errors.dateEcheance = ech;
  const real = validateDate(v.dateRealisation, { label: 'La date de réalisation', notFuture: true, min: '1950-01-01' });
  if (real) errors.dateRealisation = real;
  else if (v.statut === 'realise' && !v.dateRealisation) {
    errors.dateRealisation = 'Un contrôle « Réalisé » doit avoir une date de réalisation : indiquez quand il a été fait (ex. 15/03/2025), ou choisissez le statut « Planifié ».';
  } else if (v.statut !== 'realise' && v.dateRealisation && !errors.statut) {
    errors.statut = 'Une date de réalisation est saisie : choisissez le statut « Réalisé », ou effacez la date si le contrôle n\'a pas encore été fait.';
  }
  if (!errors.statut && !errors.dateEcheance && v.statut === 'en_retard' && v.dateEcheance >= todayIso()) {
    errors.statut = 'Le statut « En retard » ne s\'applique qu\'à une échéance déjà dépassée. Choisissez « Planifié » ou corrigez la date d\'échéance.';
  }
  return errors;
}

export function ControleQualiteFormModal({ appareilId, onClose }: { appareilId: number; onClose: () => void }) {
  const qc = useQueryClient();
  const [values, setValues] = useState<ControleFormValues>(() => ({
    type: 'externe',
    statut: 'planifie',
    dateEcheance: addMonthsIso(todayIso(), 3),
    dateRealisation: '',
  }));
  const [organisme, setOrganisme] = useState('');
  const [realisePar, setRealisePar] = useState('');
  const [observations, setObservations] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState<Partial<Record<CqField, boolean>>>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  const errors = validateControle(values);
  const shown = (k: CqField) => (attempted || touched[k] ? errors[k] : undefined);
  const blur = (k: CqField) => () => setTouched(t => ({ ...t, [k]: true }));

  const setStatut = (statut: string) => {
    setValues(v => ({
      ...v,
      statut,
      // Facilitation : « Réalisé » sans date → on propose la date du jour.
      dateRealisation: statut === 'realise' && !v.dateRealisation ? todayIso() : v.dateRealisation,
    }));
  };

  const mutation = useMutation({
    mutationFn: () =>
      api.controleQualite.create({
        appareilId,
        type: values.type,
        dateEcheance: values.dateEcheance,
        dateRealisation: values.dateRealisation || null,
        statut: values.statut,
        organisme: organisme.trim() || null,
        realisePar: realisePar.trim() || null,
        observations: observations.trim() || null,
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, 'Impossible d\'enregistrer le contrôle qualité')),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (Object.keys(errors).length > 0) {
      focusFirstError(errors, CQ_FIELDS, 'cq');
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title="Nouveau contrôle qualité" onClose={onClose}>
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Type de contrôle" required error={shown('type')}>
            <Select id="cq-type" value={values.type} onChange={e => setValues(v => ({ ...v, type: e.target.value }))} autoFocus>
              {CONTROLE_TYPES.map(t => <option key={t.value} value={t.value}>{t.label}</option>)}
            </Select>
          </FormField>
          <FormField label="Statut" required error={shown('statut')}>
            <Select id="cq-statut" value={values.statut} onChange={e => { setStatut(e.target.value); blur('statut')(); }}>
              {CONTROLE_STATUTS.map(s => <option key={s.value} value={s.value}>{s.label}</option>)}
            </Select>
          </FormField>
        </div>
        <FormField label="Date d'échéance" required hint="Date limite à laquelle le contrôle doit être fait. Ex. 15/06/2025." error={shown('dateEcheance')}>
          <DateInput
            id="cq-dateEcheance"
            value={values.dateEcheance}
            onChange={d => setValues(v => ({ ...v, dateEcheance: d }))}
            onBlur={blur('dateEcheance')}
          />
        </FormField>
        <FormField
          label="Date de réalisation"
          required={values.statut === 'realise'}
          hint="À renseigner uniquement si le contrôle a été fait (statut « Réalisé »). Ex. 02/06/2025."
          error={shown('dateRealisation')}
        >
          <DateInput
            id="cq-dateRealisation"
            value={values.dateRealisation}
            onChange={d => setValues(v => ({ ...v, dateRealisation: d }))}
            onBlur={blur('dateRealisation')}
            max={todayIso()}
          />
        </FormField>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Organisme" hint="Ex. Bureau Veritas">
            <Input id="cq-organisme" value={organisme} onChange={e => setOrganisme(e.target.value)} placeholder="Ex. Bureau Veritas" />
          </FormField>
          <FormField label="Réalisé par" hint="Ex. Jean Martin (PCR)">
            <Input id="cq-realisePar" value={realisePar} onChange={e => setRealisePar(e.target.value)} placeholder="Ex. Jean Martin" />
          </FormField>
        </div>
        <FormField label="Observations">
          <Textarea
            id="cq-observations"
            value={observations}
            onChange={e => setObservations(e.target.value)}
            className="resize-none h-20"
            placeholder="Ex. Contrôle conforme"
          />
        </FormField>
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel="Ajouter" />
      </form>
    </ModalShell>
  );
}
