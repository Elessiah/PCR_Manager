// Échéances réglementaires de l'établissement : numéro d'enregistrement et inventaire IRSN.
//
// Règle unique, partagée par la fiche établissement, la page Actions, le tableau de bord,
// la sidebar et la topbar (même calcul que les autres items : statusFromDate).
//   - numéro d'enregistrement : rappel « À prévoir » 6 mois avant l'échéance ;
//   - inventaire IRSN : rappel 1 mois avant l'échéance ; échéance par défaut = envoi + 1 an ;
//   - le jour de l'échéance et après : « Échu » ; échéance absente : « Non renseigné ».

import { addMonthsIso, ANNEE_MAX, ANNEE_MIN, isValidIsoDate } from './dates';
import { statusFromDate, type StatusColor } from './status';
import type { Etablissement } from '../types/domain';

/** Délai de rappel (mois) avant l'échéance du numéro d'enregistrement. */
export const ALERTE_MOIS_ENREGISTREMENT = 6;
/** Délai de rappel (mois) avant l'échéance de l'inventaire IRSN. */
export const ALERTE_MOIS_IRSN = 1;
/** Échéance IRSN proposée par défaut : date d'envoi + 12 mois (même règle que le backend). */
export const IRSN_VALIDITE_MOIS = 12;

/** Années plausibles d'une date saisie : bornes uniques, définies dans `dates.ts` (`validateDate`). */
export { ANNEE_MIN, ANNEE_MAX };

export type EtabEcheanceType = 'enregistrement' | 'inventaire_irsn';

export interface EtabEcheance {
  type: EtabEcheanceType;
  libelle: string;
  deadline: string | null;
  alertMonths: number;
  status: StatusColor;
}

/** Libellés de statut des échéances de l'établissement (« Échu » plutôt que « En retard »). */
export const ETAB_STATUS_LABELS: Readonly<Record<StatusColor, string>> = {
  en_retard: 'Échu',
  a_prevoir: 'À prévoir',
  valide: 'À jour',
  non_applicable: 'Non renseigné',
};

/**
 * Échéance IRSN par défaut (date d'envoi + 1 an ; 29/02 → 28/02), ou null si la date est
 * invalide, si son année sort de ANNEE_MIN–ANNEE_MAX (saisie refusée : elle ne doit pas piloter
 * l'échéance) ou si l'échéance dépasserait ANNEE_MAX (elle serait refusée à l'enregistrement).
 */
export function irsnEcheanceParDefaut(dateEnvoi: string | null | undefined): string | null {
  // Borne basse propre à l'écran (proposition par défaut) : côté Rust, `opt_date_field` refuse
  // déjà une date d'envoi hors ANNEE_MIN–ANNEE_MAX avant `irsn_echeance_par_defaut`.
  if (!dateEnvoi || !isValidIsoDate(dateEnvoi) || Number(dateEnvoi.slice(0, 4)) < ANNEE_MIN) return null;
  const echeance = addMonthsIso(dateEnvoi, IRSN_VALIDITE_MOIS);
  return Number(echeance.slice(0, 4)) > ANNEE_MAX ? null : echeance;
}

function echeance(type: EtabEcheanceType, libelle: string, deadline: string | null | undefined, alertMonths: number): EtabEcheance {
  const d = deadline || null;
  return { type, libelle, deadline: d, alertMonths, status: statusFromDate(d, alertMonths) };
}

/** Échéances de l'établissement (vide tant que l'établissement n'est pas chargé ; tolère une réponse invalide). */
export function etablissementEcheances(e: Etablissement | null | undefined): EtabEcheance[] {
  if (!e || typeof e !== 'object' || Array.isArray(e)) return [];
  return [
    echeance('enregistrement', "Numéro d'enregistrement", e.enregistrement_date_echeance, ALERTE_MOIS_ENREGISTREMENT),
    echeance('inventaire_irsn', 'Inventaire IRSN', e.irsn_date_echeance, ALERTE_MOIS_IRSN),
  ];
}

/** Libellé de la cible « établissement » dans les listes d'actions. */
export function etablissementLabel(e: Etablissement | null | undefined): string {
  return e?.denomination?.trim() || 'Établissement';
}
