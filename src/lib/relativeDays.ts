// Libellé relatif d'une échéance (« dans 12 j », « il y a 11 mois »…).
//
// Calcul sur dates ISO AAAA-MM-JJ uniquement (jours calendaires, en UTC) : pas de
// décalage d'un jour selon l'heure de la journée ni lors d'un changement d'heure.
// Mêmes paliers que la page Actions : < 30 jours → en jours, au-delà → en mois (÷ 30).

import { todayIso } from './dates';

const ISO_PREFIX_RE = /^(\d{4})-(\d{2})-(\d{2})/;

function isoToUtcDays(iso: string): number | null {
  const m = ISO_PREFIX_RE.exec(iso);
  if (!m) return null;
  return Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])) / 86_400_000;
}

/** Nombre de jours calendaires de `fromIso` à `toIso` (positif si `toIso` est après), ou null si invalide. */
export function daysBetweenIso(fromIso: string, toIso: string): number | null {
  const a = isoToUtcDays(fromIso);
  const b = isoToUtcDays(toIso);
  if (a === null || b === null) return null;
  return Math.round(b - a);
}

/** Libellé relatif d'une échéance par rapport à aujourd'hui (ou `today`). '' si absente/invalide. */
export function relativeDayLabel(deadlineIso: string | null | undefined, today: string = todayIso()): string {
  if (!deadlineIso) return '';
  const days = daysBetweenIso(today, deadlineIso);
  if (days === null) return '';
  if (days === 0) return "aujourd'hui";
  if (days === 1) return 'demain';
  if (days === -1) return 'hier';
  if (days > 0 && days < 30) return `dans ${days} j`;
  if (days < 0 && days > -30) return `il y a ${-days} j`;
  if (days > 0) return `dans ${Math.round(days / 30)} mois`;
  return `il y a ${Math.round(-days / 30)} mois`;
}
