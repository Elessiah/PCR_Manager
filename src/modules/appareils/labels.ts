// Libellés lisibles des valeurs fermées (CHECK SQL) du module appareils,
// et petits utilitaires partagés par les formulaires du module.
import { useEffect } from 'react';
import { addMonthsIso, jourIso } from '../../lib/dates';
import { latestExterne as latestExterneCq } from '../../lib/cqCycles';

export const APPAREIL_TYPES = [
  { value: 'Fixe', label: 'Fixe (installé dans une salle)' },
  { value: 'Deplacable', label: 'Déplaçable (mobile, au lit du patient, bloc…)' },
] as const;

export function appareilTypeLabel(type: string | null | undefined): string | null {
  if (!type) return null;
  if (type === 'Fixe') return 'Fixe';
  if (type === 'Deplacable') return 'Déplaçable';
  return type;
}

export const VERIFICATION_TYPES = [
  { value: 'annuelle_interne', label: 'Vérification technique interne (tous les ans)', months: 12 },
  { value: 'triennale_externe', label: 'Vérification technique externe (tous les 3 ans)', months: 36 },
] as const;

/** Libellé d'un type de vérification technique (lot H). */
export function verificationTypeLabel(type: string): string {
  return type === 'triennale_externe' ? 'Vérification technique externe' : 'Vérification technique interne';
}

/** Périodicité lisible : « 1 an » (interne) ou « 3 ans » (externe). */
export function verificationPeriodLabel(type: string): string {
  return type === 'triennale_externe' ? '3 ans' : '1 an';
}

export function verificationPeriodMonths(type: string): number {
  return type === 'triennale_externe' ? 36 : 12;
}

/**
 * Prochaine échéance d'une vérification : réalisation + 12 mois (annuelle) ou + 36 mois (triennale).
 * Jour lu par `jourIso`, comme `verificationDeadline` (tableau de bord, barre latérale, cloche).
 */
export function nextVerificationDue(type: string, dateRealisation: string): string {
  return addMonthsIso(jourIso(dateRealisation), verificationPeriodMonths(type));
}

/** Ferme une modale avec la touche Échap. */
export function useEscapeKey(onEscape: () => void, enabled = true): void {
  useEffect(() => {
    if (!enabled) return;
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onEscape(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onEscape, enabled]);
}

/** Interprète un nombre saisi à la française (« 0,5 » ou « 0.5 »). Retourne NaN si invalide, null si vide. */
export function parseDecimalFr(raw: string): number | null {
  const s = raw.trim().replace(/\s/g, '').replace(',', '.');
  if (!s) return null;
  if (!/^\d+(\.\d+)?$/.test(s)) return NaN;
  return Number(s);
}

/**
 * CQ externe le plus récent (= référence du cycle courant). Délègue à `lib/cqCycles`.
 * La liste du backend est triée par id : un simple `find` renverrait le plus ancien.
 */
export const latestExterne = latestExterneCq;
