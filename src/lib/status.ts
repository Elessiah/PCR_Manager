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

export const statusToBadgeVariant: Record<StatusColor, 'ok' | 'warn' | 'danger' | 'neutral'> = {
  valide: 'ok',
  a_prevoir: 'warn',
  en_retard: 'danger',
  non_applicable: 'neutral',
};
