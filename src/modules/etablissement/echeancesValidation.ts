// Saisie du numéro d'enregistrement et de l'inventaire IRSN (fiche établissement).
// Mêmes règles que le backend (commands::etablissement::valider_echeances).
import { isoToFr, isValidIsoDate, normalizeDateValue, validateDate } from '../../lib/dates';
import { ANNEE_MAX, ANNEE_MIN, irsnEcheanceParDefaut } from '../../lib/etablissementEcheances';
import type { Etablissement } from '../../types/domain';

export const NUMERO_ENREGISTREMENT_MAX = 100;

/** Valeurs du formulaire : dates ISO AAAA-MM-JJ (ou saisie brute incomplète), '' si vide. */
export interface EcheancesFormValues {
  numero_enregistrement: string;
  enregistrement_date_echeance: string;
  irsn_date_envoi: string;
  irsn_date_echeance: string;
}

export type EcheanceField = keyof EcheancesFormValues;
export type EcheancesErrors = Partial<Record<EcheanceField, string>>;

/** Ordre d'affichage : sert à placer le focus sur le premier champ en erreur. */
export const ECHEANCE_FIELD_ORDER: EcheanceField[] = [
  'numero_enregistrement',
  'enregistrement_date_echeance',
  'irsn_date_envoi',
  'irsn_date_echeance',
];

export function echeancesFromEtablissement(e: Etablissement | null | undefined): EcheancesFormValues {
  return {
    numero_enregistrement: e?.numero_enregistrement ?? '',
    enregistrement_date_echeance: normalizeDateValue(e?.enregistrement_date_echeance) ?? e?.enregistrement_date_echeance ?? '',
    irsn_date_envoi: normalizeDateValue(e?.irsn_date_envoi) ?? e?.irsn_date_envoi ?? '',
    irsn_date_echeance: normalizeDateValue(e?.irsn_date_echeance) ?? e?.irsn_date_echeance ?? '',
  };
}

/**
 * validateDate + bornes d'année du backend (ANNEE_MIN–ANNEE_MAX) : une date acceptée ici
 * n'est pas refusée ensuite par `etablissement_update`.
 */
function validateDatePlausible(value: string, label: string): string | null {
  const err = validateDate(value, { label });
  if (err || !value) return err;
  const annee = Number(value.slice(0, 4));
  if (annee < ANNEE_MIN || annee > ANNEE_MAX) {
    return `${label} n'est pas plausible : l'année ${annee} doit être comprise entre ${ANNEE_MIN} et ${ANNEE_MAX}. Vérifiez la saisie (JJ/MM/AAAA).`;
  }
  return null;
}

export function validateEcheanceField(field: EcheanceField, v: EcheancesFormValues): string | null {
  switch (field) {
    case 'numero_enregistrement':
      return [...v.numero_enregistrement.trim()].length > NUMERO_ENREGISTREMENT_MAX
        ? `Le numéro d'enregistrement est trop long (${NUMERO_ENREGISTREMENT_MAX} caractères maximum). Ex. CODEP-LYO-2024-012345.`
        : null;
    case 'enregistrement_date_echeance':
      return validateDatePlausible(v.enregistrement_date_echeance, "La date d'échéance du numéro d'enregistrement");
    case 'irsn_date_envoi':
      return validateDatePlausible(v.irsn_date_envoi, "La date d'envoi de l'inventaire IRSN");
    case 'irsn_date_echeance': {
      const err = validateDatePlausible(v.irsn_date_echeance, "La date d'échéance de l'inventaire IRSN");
      if (err) return err;
      if (isValidIsoDate(v.irsn_date_envoi) && v.irsn_date_echeance && v.irsn_date_echeance <= v.irsn_date_envoi) {
        return `La date d'échéance de l'inventaire IRSN doit être postérieure à sa date d'envoi (${isoToFr(v.irsn_date_envoi)}). Par défaut : date d'envoi + 1 an.`;
      }
      return null;
    }
  }
}

export function validateEcheances(v: EcheancesFormValues): EcheancesErrors {
  const errors: EcheancesErrors = {};
  for (const f of ECHEANCE_FIELD_ORDER) {
    const msg = validateEcheanceField(f, v);
    if (msg) errors[f] = msg;
  }
  return errors;
}

/**
 * Nouvelle échéance IRSN quand la date d'envoi change : pré-remplie à envoi + 1 an si elle
 * est vide ou si elle valait encore la valeur par défaut de l'ancienne date d'envoi ;
 * une échéance modifiée à la main est conservée.
 */
export function irsnEcheanceApresEnvoi(ancienEnvoi: string, nouvelEnvoi: string, echeance: string): string {
  const defaut = irsnEcheanceParDefaut(nouvelEnvoi);
  if (!defaut) return echeance;
  const ancienDefaut = irsnEcheanceParDefaut(ancienEnvoi);
  if (!echeance || (ancienDefaut !== null && echeance === ancienDefaut)) return defaut;
  return echeance;
}

/** Valeurs envoyées au backend : texte nettoyé, champ vide → null. */
export function normalizeEcheances(v: EcheancesFormValues) {
  const clean = (s: string) => s.trim() || null;
  return {
    numeroEnregistrement: clean(v.numero_enregistrement),
    enregistrementDateEcheance: clean(v.enregistrement_date_echeance),
    irsnDateEnvoi: clean(v.irsn_date_envoi),
    irsnDateEcheance: clean(v.irsn_date_echeance),
  };
}
