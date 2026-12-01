import { addMonthsIso, isValidIsoDate, normalizeDateValue, todayIso } from './dates';

export type StatusColor = 'valide' | 'a_prevoir' | 'en_retard' | 'non_applicable';

export function statusFromDate(
  deadlineIso: string | null | undefined,
  alertMonths: number = 1
): StatusColor {
  if (!deadlineIso) return 'non_applicable';

  // Jour écrit avant un éventuel « T » ; à défaut, date héritée (« 02/11/2016 », « 2016/11/02 »)
  // normalisée : tous les appelants (Actions, tableau de bord, barre latérale, fiches) lisent
  // la même échéance.
  const head = deadlineIso.split('T')[0];
  const deadlineDateStr = isValidIsoDate(head) ? head : normalizeDateValue(deadlineIso);
  if (!deadlineDateStr) return 'non_applicable';

  const todayStr = todayIso();

  if (deadlineDateStr <= todayStr) return 'en_retard';

  // addMonthsIso borne au dernier jour du mois (30/11 + 3 mois = 28/02, pas 02/03).
  const alertStr = addMonthsIso(todayStr, alertMonths);

  if (deadlineDateStr <= alertStr) return 'a_prevoir';

  return 'valide';
}

export type CompetenceStatus = 'valide' | 'a_prevoir' | 'en_retard';

// Statut d'une compétence de travailleur, dérivé de date_peremption.
// null = jamais validée ou invalidée à la main (date_peremption remise à NULL).
// Une compétence désactivée automatiquement à sa péremption (validated = 0, date_peremption
// conservée par desactiver_competences_perimees) reste « expirée », pas « non validée ».
// date_peremption === null sur une compétence validée = pas d'expiration → toujours 'valide'.
export function competenceStatus(
  validated: number | undefined,
  datePeremption: string | null | undefined,
  alertMonths: number
): CompetenceStatus | null {
  if (validated !== 1) {
    return datePeremption && statusFromDate(datePeremption, alertMonths) === 'en_retard' ? 'en_retard' : null;
  }
  if (!datePeremption) return 'valide';
  const s = statusFromDate(datePeremption, alertMonths);
  return s === 'non_applicable' ? 'valide' : s;
}

export const statusToBadgeVariant: Record<StatusColor, 'ok' | 'warn' | 'danger' | 'neutral'> = {
  valide: 'ok',
  a_prevoir: 'warn',
  en_retard: 'danger',
  non_applicable: 'neutral',
};

/** Libellés affichés dans l'onglet Habilitation (fiche travailleur). */
export const competenceStatusLabel: Record<CompetenceStatus, string> = {
  valide: 'Valide',
  a_prevoir: 'À renouveler',
  en_retard: 'Expirée',
};
