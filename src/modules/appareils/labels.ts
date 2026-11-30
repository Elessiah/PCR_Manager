// Libellés lisibles des valeurs fermées (CHECK SQL) du module appareils,
// et petits utilitaires partagés par les formulaires du module.
import { useEffect } from 'react';
import { addMonthsIso } from '../../lib/dates';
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
  { value: 'annuelle_interne', label: 'Annuelle interne (tous les 12 mois)', months: 12 },
  { value: 'triennale_externe', label: 'Triennale externe (tous les 36 mois)', months: 36 },
] as const;

export function verificationPeriodMonths(type: string): number {
  return type === 'triennale_externe' ? 36 : 12;
}

/** Prochaine échéance d'une vérification : réalisation + 12 mois (annuelle) ou + 36 mois (triennale). */
export function nextVerificationDue(type: string, dateRealisation: string): string {
  return addMonthsIso(dateRealisation, verificationPeriodMonths(type));
}

export const CONTROLE_TYPES = [
  { value: 'externe', label: 'Externe (organisme agréé)' },
  { value: 'partiel_interne', label: 'Partiel interne' },
  { value: 'complet_interne', label: 'Complet interne' },
] as const;

export const CONTROLE_STATUTS = [
  { value: 'planifie', label: 'Planifié (à faire)' },
  { value: 'realise', label: 'Réalisé' },
  { value: 'en_retard', label: 'En retard' },
] as const;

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
