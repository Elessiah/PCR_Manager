// Modales de saisie du module appareils : appareil (création / modification),
// vérification technique, contrôle qualité externe (cycle) et réalisation d'un contrôle interne.
import { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { X, Users } from 'lucide-react';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { addMonthsIso, formatDateFr, jourIso, todayIso, validateDate } from '../../lib/dates';
import { dateACompleter, dateSaisie, isRealise, NOTE_ANCIEN_REALISE } from '../../lib/cqCycles';
import { getErrorMessage } from '../../lib/errors';
import type { Appareil, ControleQualite, VerificationTechnique } from '../../types/domain';
import { CaseJoindre, joindreApresCreation } from './RapportPdf';
import { Button } from '../../components/ui/Button';
import { DateInput } from '../../components/ui/DateInput';
import { FormError, FormField, Input, Select, Textarea } from '../../components/ui/FormField';
import {
  APPAREIL_TYPES,
  VERIFICATION_TYPES,
  nextVerificationDue,
  parseDecimalFr,
  useEscapeKey,
  verificationPeriodLabel,
  verificationTypeLabel,
} from './labels';

type Errors<K extends string> = Partial<Record<K, string>>;

/** Place le focus sur le premier champ en erreur (ordre = ordre des clés de `order`). */
export function focusFirstError<K extends string>(errors: Errors<K>, order: readonly K[], idPrefix: string) {
  const first = order.find(k => errors[k]);
  if (!first) return;
  const el = document.getElementById(`${idPrefix}-${first}`);
  el?.focus();
}

export function ModalShell({ title, onClose, children, wide, dirty }: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  wide?: boolean;
  /** Saisie en cours : un clic à côté de la fenêtre ne la ferme plus (évite de perdre un long formulaire). */
  dirty?: boolean;
}) {
  useEscapeKey(onClose);
  // Rend le focus au bouton qui a ouvert la fenêtre à sa fermeture (clavier, lecteur d'écran).
  // (lu au rendu : avant que le champ de la fenêtre ne prenne le focus)
  const [declencheur] = useState(() => (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement ? document.activeElement : null));
  // Différé : le double montage du mode strict (développement) ne doit pas voler le focus du champ.
  const monte = useRef(false);
  useEffect(() => {
    monte.current = true;
    return () => {
      monte.current = false;
      setTimeout(() => {
        if (!monte.current && declencheur?.isConnected) declencheur.focus();
      }, 0);
    };
  }, [declencheur]);
  // Le fond ne ferme la fenêtre que pour un clic commencé ET terminé sur lui, hors de sa barre de
  // défilement : glisser la barre (toujours visible avec une souris sur macOS), ou relâcher hors
  // de la fenêtre une sélection de texte commencée dans un champ, ne perd pas la saisie.
  const fondRef = useRef<HTMLDivElement>(null);
  const cadreRef = useRef<HTMLDivElement>(null);
  const pressionSurFond = useRef(false);
  const estFond = (cible: EventTarget | null) => cible === fondRef.current || cible === cadreRef.current;
  const surPression = (e: React.MouseEvent) => {
    const fond = fondRef.current;
    // Barre de défilement verticale du fond : à droite de sa zone utile (`clientWidth`).
    const surBarre = !!fond && fond.offsetWidth > fond.clientWidth
      && e.clientX - fond.getBoundingClientRect().left >= fond.clientWidth;
    pressionSurFond.current = estFond(e.target) && !surBarre;
  };
  const surClic = (e: React.MouseEvent) => {
    const fermer = pressionSurFond.current && estFond(e.target) && !dirty;
    pressionSurFond.current = false;
    if (fermer) onClose();
  };
  // Le défilement est porté par le fond plein écran, jamais par la fenêtre arrondie : dans le
  // WebKit de macOS Catalina (Safari 13), une boîte arrondie qui défile rogne ses descendants
  // `position: fixed`, et le calendrier des champs date (DateInput) y était invisible (lot M).
  // Même principe que les fenêtres des fiches travailleur, où le calendrier fonctionne.
  // Marges dans un cadre intérieur (`min-h-full`) : Safari 13 ignore le padding bas d'un
  // conteneur flex qui défile ; `m-auto` centre la fenêtre et laisse son haut accessible.
  return (
    <div
      ref={fondRef}
      data-modal-fond
      style={{ marginTop: 0 }}
      className="fixed inset-0 bg-black/50 z-50 overflow-y-auto"
      onMouseDown={surPression}
      onClick={surClic}
    >
      <div ref={cadreRef} className="flex min-h-full p-4">
        <div
          role="dialog"
          aria-modal="true"
          aria-label={title}
          className={`bg-surface rounded-xl shadow-xl w-full ${wide ? 'max-w-lg' : 'max-w-md'} p-6 space-y-4 m-auto`}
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
    </div>
  );
}

export function FormActions({ onCancel, pending, submitLabel }: { onCancel: () => void; pending: boolean; submitLabel: string }) {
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

const APPAREIL_FIELDS = ['designation', 'numeroSerie', 'dateMiseEnService', 'tensionNominaleKv', 'intensiteMaximaleMa'] as const;
type AppareilField = typeof APPAREIL_FIELDS[number];

export interface AppareilFormValues {
  designation: string;
  marque: string;
  modele: string;
  numeroSerie: string;
  type: string;
  /** AAAA-MM-JJ ; l'année de mise en service en est déduite par le backend (lot H). */
  dateMiseEnService: string;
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
    dateMiseEnService: a?.date_mise_en_service ?? '',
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
  const mes = validateDate(v.dateMiseEnService, { label: 'La date de mise en service', notFuture: true, min: '1950-01-01' });
  if (mes) errors.dateMiseEnService = mes;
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
        dateMiseEnService: values.dateMiseEnService || null,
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
          <FormField label="Date de mise en service" hint="Ex. 15/03/2019. Sans contrôle saisi, elle fixe les premières échéances." error={shown('dateMiseEnService')}>
            <DateInput
              id="app-dateMiseEnService"
              value={values.dateMiseEnService}
              onChange={v => set('dateMiseEnService', v)}
              onBlur={blur('dateMiseEnService')}
              max={todayIso()}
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

/**
 * Saisie simple d'une vérification technique (date + rapport PDF facultatif) : création, ou
 * modification d'une saisie simple (une VT interne saisie avec la grille se modifie par sa grille).
 */
export function VerificationFormModal({ appareilId, type: typeImpose, verification, onClose }: {
  appareilId: number;
  /** Type imposé (bouton de la section) : la liste déroulante est masquée. */
  type?: 'annuelle_interne' | 'triennale_externe';
  /** Vérification à modifier (saisie simple). */
  verification?: VerificationTechnique;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const [type, setType] = useState<string>(verification?.type_ ?? typeImpose ?? 'annuelle_interne');
  const [dateRealisation, setDateRealisation] = useState(verification ? jourIso(verification.date_realisation) : todayIso());
  const [realisePar, setRealisePar] = useState(verification?.realise_par ?? '');
  const [organisme, setOrganisme] = useState(verification?.organisme ?? '');
  const [observations, setObservations] = useState(verification?.observations ?? '');
  const [joindre, setJoindre] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const errors = validateVerification({ dateRealisation });
  const dateError = attempted || touched ? errors.dateRealisation : undefined;
  const dateHint = errors.dateRealisation
    ? 'Ex. 15/03/2025. Ne peut pas être dans le futur.'
    : `Prochaine échéance : ${formatDateFr(nextVerificationDue(type, dateRealisation))} (réalisation + ${verificationPeriodLabel(type)}).`;

  const mutation = useMutation({
    mutationFn: async () => {
      const saisie = {
        appareilId,
        type,
        dateRealisation,
        realisePar: realisePar.trim() || null,
        organisme: organisme.trim() || null,
        observations: observations.trim() || null,
      };
      if (verification) {
        await api.verification.update({ id: verification.id, ...saisie });
        return;
      }
      const id = await api.verification.create(saisie);
      if (joindre) await joindreApresCreation('verification', id, 'rapport');
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['verifications'] });
      qc.invalidateQueries({ queryKey: ['documents'] });
      toast.success(verification ? 'Vérification modifiée' : 'Vérification enregistrée');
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
    <ModalShell
      title={verification ? `Modifier la ${verificationTypeLabel(type).toLowerCase()}` : typeImpose ? `${verificationTypeLabel(type)} — saisie simple` : 'Nouvelle vérification technique'}
      onClose={onClose}
    >
      <form onSubmit={handleSubmit} className="space-y-4" noValidate>
        {!typeImpose && !verification && (
          <FormField label="Type de vérification" required>
            <Select id="verif-type" value={type} onChange={e => setType(e.target.value)} autoFocus>
              {VERIFICATION_TYPES.map(t => <option key={t.value} value={t.value}>{t.label}</option>)}
            </Select>
          </FormField>
        )}
        <FormField label="Date de réalisation" required hint={dateHint} error={dateError}>
          <DateInput
            id="verif-dateRealisation"
            value={dateRealisation}
            onChange={setDateRealisation}
            onBlur={() => setTouched(true)}
            max={todayIso()}
            autoFocus={Boolean(typeImpose || verification)}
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
        {!verification && <CaseJoindre id="verif-joindre" checked={joindre} onChange={setJoindre} libelle="Joindre le rapport (PDF) après l'enregistrement" />}
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel={verification ? 'Enregistrer' : 'Ajouter'} />
      </form>
    </ModalShell>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Contrôle qualité externe (point de départ du cycle) — fiche appareil
// ─────────────────────────────────────────────────────────────────────────────

export function ControleExterneModal({ appareilId, onClose }: { appareilId: number; onClose: () => void }) {
  const qc = useQueryClient();
  const [dateRealisation, setDateRealisation] = useState(todayIso());
  const [organisme, setOrganisme] = useState('');
  const [observations, setObservations] = useState('');
  const [joindre, setJoindre] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const dateErr = validateVerification({ dateRealisation }).dateRealisation;
  const shownErr = attempted || touched ? dateErr : undefined;
  const hint = dateErr
    ? 'Date à laquelle l\'organisme a réalisé le contrôle. Ex. 15/03/2025.'
    : `Contrôles internes planifiés automatiquement, en chaîne (chacun 3 mois après le précédent) : premier vers le ${formatDateFr(addMonthsIso(dateRealisation, 3))}.`;

  const mutation = useMutation({
    // Les 3 contrôles internes sont créés par le trigger SQL trg_generer_cq_internes.
    mutationFn: async () => {
      const id = await api.controleQualite.create({
        appareilId,
        type: 'externe',
        dateRealisation,
        dateEcheance: dateRealisation,
        statut: 'realise',
        organisme: organisme.trim() || null,
        observations: observations.trim() || null,
      });
      if (joindre) await joindreApresCreation('controle_qualite', id, 'rapport');
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      qc.invalidateQueries({ queryKey: ['documents'] });
      toast.success('Contrôle qualité enregistré');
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
        <CaseJoindre id="cqext-joindre" checked={joindre} onChange={setJoindre} libelle="Joindre le rapport (PDF) après l'enregistrement" />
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
export function ControleInterneRealisationModal({ controle: snapshot, libelle, externeDate, echeance, onClose }: {
  controle: ControleQualite;
  /** Ex. « Contrôle qualité partiel interne (3 mois) ». */
  libelle: string;
  /** Date (ISO) du CQ externe du cycle (réalisation, à défaut échéance, comme le backend) :
   *  un interne ne peut pas la précéder. */
  externeDate?: string | null;
  /** Échéance affichée (AAAA-MM-JJ) : celle de la chaîne CQ ; à défaut l'échéance enregistrée. */
  echeance?: string | null;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  // Le contrôle est relu dans le cache à l'envoi : si la liste a été rafraîchie pendant
  // que la modale est ouverte, on n'envoie pas une échéance ou un rattachement périmés.
  const { data: liste } = useQuery({ queryKey: ['controles'], queryFn: () => api.controleQualite.list() });
  const controle = liste?.find(c => c.id === snapshot.id) ?? snapshot;
  const [confirmAnnulation, setConfirmAnnulation] = useState(false);
  const minDate = externeDate ? jourIso(externeDate) : null;
  const dejaRealise = isRealise(snapshot);
  // CQ externe : seule sa date se complète (ou se corrige si elle est dans le futur) ; ses échéances
  // fixent les jalons des internes et il ne repasse pas en planifié.
  const estExterne = snapshot.type_ === 'externe';
  const aCompleter = dateACompleter(snapshot);
  // « Réalisé » sans date : champ vide, pour que la PCR tape la vraie date (pas celle du jour).
  const [dateRealisation, setDateRealisation] = useState(dateSaisie(snapshot.date_realisation) ?? (aCompleter ? '' : todayIso()));
  const [realisePar, setRealisePar] = useState(snapshot.realise_par ?? '');
  // La consigne posée par la migration 4 (NOTE_ANCIEN_REALISE) n'est pas un résultat : champ vide.
  const [observations, setObservations] = useState((snapshot.observations ?? '').trim() === NOTE_ANCIEN_REALISE ? '' : snapshot.observations ?? '');
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  // Contrôlé seulement si la date change (comme verifier_modification) : une ligne héritée
  // déjà datée avant son externe reste modifiable (réalisé par, observations).
  const dateInchangee = dateRealisation === dateSaisie(snapshot.date_realisation);
  const dateErr = validateVerification({ dateRealisation }).dateRealisation
    ?? (minDate && dateRealisation && !dateInchangee && dateRealisation < minDate
      ? `Le contrôle ne peut pas précéder le contrôle externe du cycle (du ${formatDateFr(minDate)}).`
      : undefined);
  const shownErr = attempted || touched ? dateErr : undefined;

  const mutation = useMutation({
    mutationFn: (realise: boolean) => api.controleQualite.update({
      id: controle.id,
      appareilId: controle.appareil_id,
      type: controle.type_,
      statut: realise ? 'realise' : 'planifie',
      dateRealisation: realise ? dateRealisation : null,
      // Jour seul (échéance héritée « AAAA-MM-JJTHH:MM:SS » : format refusé par le backend).
      dateEcheance: jourIso(controle.date_echeance),
      controleExterneId: controle.controle_externe_id ?? null,
      organisme: controle.organisme ?? null,
      // Annuler la réalisation efface aussi « réalisé par » et le résultat.
      realisePar: estExterne ? controle.realise_par ?? null : realise ? realisePar.trim() || null : null,
      observations: estExterne ? controle.observations ?? null : realise ? observations.trim() || null : null,
    }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible d'enregistrer la réalisation du contrôle")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    // Entrée pendant la confirmation d'annulation : ne pas enregistrer la réalisation.
    if (confirmAnnulation) return;
    setAttempted(true);
    if (dateErr) {
      document.getElementById('cqint-dateRealisation')?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate(true);
  };

  return (
    <ModalShell title={estExterne ? (aCompleter ? 'Compléter la date du contrôle externe' : 'Corriger la date du contrôle externe') : aCompleter ? 'Compléter la date de réalisation' : dejaRealise ? 'Modifier la réalisation' : 'Saisir la réalisation'} onClose={onClose}>
      <p className="text-[13px] text-textSoft">
        {libelle} · échéance le <span className="font-mono">{formatDateFr(echeance ?? controle.date_echeance)}</span>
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
        {estExterne && (
          <p className="text-[12.5px] text-textSoft">Cette date devient la référence du cycle : elle ne pourra plus être modifiée ensuite.</p>
        )}
        {!estExterne && (
          <>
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
          </>
        )}
        <FormError>{submitError}</FormError>
        {confirmAnnulation && (
          <div role="alert" className="rounded-md border border-border bg-surfaceHover p-3 text-[13px] space-y-2">
            <p>Le contrôle repasse en « Planifié » : la date, « réalisé par » et le résultat saisis seront effacés. Continuer ?</p>
            <div className="flex gap-2">
              <Button type="button" variant="dangerGhost" size="sm" onClick={() => { setSubmitError(null); mutation.mutate(false); }} disabled={mutation.isPending}>
                Oui, annuler la réalisation
              </Button>
              <Button type="button" variant="ghost" size="sm" onClick={() => setConfirmAnnulation(false)}>Non, conserver</Button>
            </div>
          </div>
        )}
        <div className="flex gap-2 justify-between pt-2">
          {/* « Réalisé » sans date (H3) : la ligne reste réalisée, seule sa date se complète. */}
          {dejaRealise && !estExterne && !aCompleter && !confirmAnnulation ? (
            <Button type="button" variant="dangerGhost" onClick={() => setConfirmAnnulation(true)} disabled={mutation.isPending}>
              Annuler la réalisation
            </Button>
          ) : <span />}
          <div className="flex gap-2">
            <Button type="button" variant="ghost" onClick={onClose}>Annuler</Button>
            <Button type="submit" variant="primary" disabled={mutation.isPending || confirmAnnulation}>
              {mutation.isPending ? 'Enregistrement…' : 'Enregistrer'}
            </Button>
          </div>
        </div>
      </form>
    </ModalShell>
  );
}
