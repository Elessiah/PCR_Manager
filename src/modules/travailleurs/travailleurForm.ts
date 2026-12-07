// Logique partagée des formulaires travailleur (création + modification) :
// valeurs, validation côté client et normalisation avant envoi au backend.
import { useMemo, useState } from 'react';
import type { Travailleur } from '../../types/domain';
import { addMonthsIso, birthDateRules, isoToFr, isValidIsoDate, normalizeDateValue, todayIso, validateDate } from '../../lib/dates';
import {
  formatNss,
  normalizeAdeliRpps,
  normalizeEmail,
  normalizeNss,
  normalizePhone,
  validateAdeliRpps,
  validateEmail,
  validateNss,
  validatePhone,
} from '../../lib/formats';
import { centrerDansLaVue } from '../../lib/defilement';

export interface TravailleurFormValues {
  nom: string;
  prenom: string;
  sexe: string;
  dateNaissance: string;
  lieuNaissance: string;
  paysNaissance: string;
  fonction: string;
  dateDebutActivite: string;
  categorieReglementaire: string;
  numeroAdeliRpps: string;
  email: string;
  telephone: string;
  numeroSecuriteSociale: string;
  numeroPorteurDosimetriePassive: string;
  numeroDosimetrieOperationnelle: string;
  numeroSuiviMedical: string;
}

export type TravailleurField = keyof TravailleurFormValues;
export type TravailleurFormErrors = Partial<Record<TravailleurField, string>>;

/** Ordre d'affichage des champs (sert aussi à placer le focus sur la première erreur). */
export const TRAVAILLEUR_FIELD_ORDER: TravailleurField[] = [
  'nom',
  'prenom',
  'sexe',
  'dateNaissance',
  'lieuNaissance',
  'paysNaissance',
  'fonction',
  'dateDebutActivite',
  'categorieReglementaire',
  'numeroAdeliRpps',
  'email',
  'telephone',
  'numeroSecuriteSociale',
  'numeroPorteurDosimetriePassive',
  'numeroDosimetrieOperationnelle',
  'numeroSuiviMedical',
];

/** Champs affichés dans la modale de création (saisie rapide). */
export const CREATE_FIELDS: TravailleurField[] = [
  'nom',
  'prenom',
  'sexe',
  'dateNaissance',
  'fonction',
  'categorieReglementaire',
  'email',
  'telephone',
];

/** id DOM d'un champ (utilisé pour le focus sur la première erreur). */
export const travailleurFieldId = (field: TravailleurField) => `travailleur-${field}`;

export function emptyTravailleurValues(): TravailleurFormValues {
  return {
    nom: '',
    prenom: '',
    sexe: '',
    dateNaissance: '',
    lieuNaissance: '',
    paysNaissance: '',
    fonction: '',
    dateDebutActivite: '',
    categorieReglementaire: '',
    numeroAdeliRpps: '',
    email: '',
    telephone: '',
    numeroSecuriteSociale: '',
    numeroPorteurDosimetriePassive: '',
    numeroDosimetrieOperationnelle: '',
    numeroSuiviMedical: '',
  };
}

export function travailleurToValues(t: Travailleur): TravailleurFormValues {
  return {
    nom: t.nom ?? '',
    prenom: t.prenom ?? '',
    sexe: t.sexe ?? '',
    dateNaissance: normalizeDateValue(t.date_naissance) ?? t.date_naissance ?? '',
    lieuNaissance: t.lieu_naissance ?? '',
    paysNaissance: t.pays_naissance ?? '',
    fonction: t.fonction ?? '',
    dateDebutActivite: normalizeDateValue(t.date_debut_activite) ?? t.date_debut_activite ?? '',
    categorieReglementaire: t.categorie_reglementaire ?? '',
    numeroAdeliRpps: t.numero_adeli_rpps ?? '',
    email: t.email ?? '',
    telephone: t.telephone ?? '',
    numeroSecuriteSociale: t.numero_securite_sociale ? formatNss(t.numero_securite_sociale) : '',
    numeroPorteurDosimetriePassive: t.numero_porteur_dosimetrie_passive ?? '',
    numeroDosimetrieOperationnelle: t.numero_dosimetrie_operationnelle ?? '',
    numeroSuiviMedical: t.numero_suivi_medical ?? '',
  };
}

/** Âge minimum plausible pour débuter une activité professionnelle. */
const MIN_AGE_ACTIVITE = 14;

/** Règles de la date de début d'activité : pas au-delà d'un an dans le futur, pas avant les 14 ans du travailleur. */
export function validateDateDebutActivite(value: string, dateNaissance: string): string | null {
  const today = todayIso();
  const birthOk = isValidIsoDate(dateNaissance);
  const min = birthOk ? addMonthsIso(dateNaissance, MIN_AGE_ACTIVITE * 12) : addMonthsIso(today, -80 * 12);
  return validateDate(value, {
    label: 'La date de début d\'activité',
    max: addMonthsIso(today, 12),
    maxMessage: 'La date de début d\'activité ne peut pas être à plus d\'un an dans le futur. Vérifiez l\'année (format JJ/MM/AAAA).',
    min,
    minMessage: birthOk
      ? `La date de début d'activité est antérieure aux ${MIN_AGE_ACTIVITE} ans du travailleur (né le ${isoToFr(dateNaissance)}). Vérifiez l'année.`
      : 'La date de début d\'activité semble trop ancienne. Vérifiez l\'année (format JJ/MM/AAAA).',
  });
}

/**
 * Valide les champs affichés (`fields`) et renvoie un message par champ en erreur.
 * Les champs vides optionnels ne sont jamais en erreur.
 */
export function validateTravailleur(
  v: TravailleurFormValues,
  fields: TravailleurField[] = TRAVAILLEUR_FIELD_ORDER,
): TravailleurFormErrors {
  const shown = new Set(fields);
  const e: TravailleurFormErrors = {};
  const set = (f: TravailleurField, msg: string | null) => {
    if (msg && shown.has(f)) e[f] = msg;
  };
  set('nom', v.nom.trim() ? null : 'Le nom est obligatoire. Ex. Dupont.');
  set('prenom', v.prenom.trim() ? null : 'Le prénom est obligatoire. Ex. Jean.');
  set('dateNaissance', validateDate(v.dateNaissance, birthDateRules()));
  set('dateDebutActivite', validateDateDebutActivite(v.dateDebutActivite, v.dateNaissance));
  set('numeroAdeliRpps', validateAdeliRpps(v.numeroAdeliRpps));
  set('email', validateEmail(v.email));
  set('telephone', validatePhone(v.telephone));
  set('numeroSecuriteSociale', validateNss(v.numeroSecuriteSociale));
  return e;
}

/** Premier champ en erreur dans l'ordre d'affichage. */
export function firstErrorField(errors: TravailleurFormErrors): TravailleurField | undefined {
  return TRAVAILLEUR_FIELD_ORDER.find(f => errors[f]);
}

const orNull = (s: string) => {
  const t = s.trim();
  return t ? t : null;
};

/** Valeurs prêtes pour l'API (trim, identifiants sans espaces, téléphone formaté, email en minuscules). */
export function normalizeTravailleur(v: TravailleurFormValues) {
  return {
    nom: v.nom.trim(),
    prenom: v.prenom.trim(),
    sexe: v.sexe || null,
    dateNaissance: v.dateNaissance || null,
    lieuNaissance: orNull(v.lieuNaissance),
    paysNaissance: orNull(v.paysNaissance),
    fonction: v.fonction || null,
    dateDebutActivite: v.dateDebutActivite || null,
    categorieReglementaire: v.categorieReglementaire || null,
    numeroAdeliRpps: orNull(normalizeAdeliRpps(v.numeroAdeliRpps)),
    email: orNull(normalizeEmail(v.email)),
    telephone: orNull(normalizePhone(v.telephone)),
    numeroSecuriteSociale: orNull(normalizeNss(v.numeroSecuriteSociale)),
    numeroPorteurDosimetriePassive: orNull(v.numeroPorteurDosimetriePassive),
    numeroDosimetrieOperationnelle: orNull(v.numeroDosimetrieOperationnelle),
    numeroSuiviMedical: orNull(v.numeroSuiviMedical),
  };
}

/**
 * État d'un formulaire travailleur : erreurs affichées après le premier envoi ou à la sortie du champ,
 * et effacées dès que la saisie redevient correcte (validation recalculée à chaque frappe).
 */
export function useTravailleurForm(initial: TravailleurFormValues, fields: TravailleurField[] = TRAVAILLEUR_FIELD_ORDER) {
  const [values, setValues] = useState(initial);
  const [touched, setTouched] = useState<Partial<Record<TravailleurField, boolean>>>({});
  const [attempted, setAttempted] = useState(false);

  const allErrors = useMemo(() => validateTravailleur(values, fields), [values, fields]);
  const errors: TravailleurFormErrors = {};
  for (const f of fields) {
    if (allErrors[f] && (attempted || touched[f])) errors[f] = allErrors[f];
  }

  const setField = (field: TravailleurField, value: string) => setValues(v => ({ ...v, [field]: value }));
  const touch = (field: TravailleurField) => setTouched(t => (t[field] ? t : { ...t, [field]: true }));

  /** À appeler à l'envoi : renvoie true si le formulaire est valide, sinon place le focus sur la première erreur. */
  const checkBeforeSubmit = (): boolean => {
    setAttempted(true);
    const first = firstErrorField(allErrors);
    if (!first) return true;
    const el = document.getElementById(travailleurFieldId(first));
    el?.focus();
    centrerDansLaVue(el);
    return false;
  };

  return { values, setField, touch, errors, checkBeforeSubmit };
}
