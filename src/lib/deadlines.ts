// Échéances réglementaires calculées côté frontend (Actions, Dashboard, Sidebar, Topbar).
//
// Les calculs passent par addMonthsIso (arithmétique calendaire pure sur AAAA-MM-JJ) :
// pas de décalage d'un jour lié au fuseau horaire / changement d'heure, et un
// 29/02 + 12 mois donne le 28/02 (au lieu de déborder au 01/03).

import { addMonthsIso, jourIso, normalizeDateValue } from './dates';
import type { Habilitation } from '../types/domain';

/** Durées de validité, en mois. */
export const VALIDITE_MOIS = {
  verificationAnnuelle: 12,
  verificationTriennale: 36,
  dosimetrie: 24,
  formationRpTravailleurs: 36,
  formationRpPatients: 84,
  /** Visite médicale sans date de péremption ni durée renseignée. */
  visiteMedicaleDefaut: 12,
} as const;

/** Date ISO + `months` mois, ou null si la date est absente. */
function plusMonths(iso: string | null | undefined, months: number): string | null {
  if (!iso) return null;
  return addMonthsIso(jourIso(iso), months);
}

/**
 * Échéance d'une vérification technique : annuelle interne → +12 mois,
 * triennale externe → +36 mois. Autres types : null (pas d'échéance calculée).
 */
export function verificationDeadline(v: { type_: string; date_realisation: string }): string | null {
  if (v.type_ === 'annuelle_interne') return plusMonths(v.date_realisation, VALIDITE_MOIS.verificationAnnuelle);
  if (v.type_ === 'triennale_externe') return plusMonths(v.date_realisation, VALIDITE_MOIS.verificationTriennale);
  return null;
}

/**
 * Clé de tri d'une date de réalisation : jour ISO normalisé (« 02/11/2016 », « 2016/11/02 »
 * lus comme la date écrite, jamais au format américain ni en NaN, sans dépendre du fuseau),
 * '' pour une date illisible, classée avant toute date lisible.
 */
export function jourDeTri(value: string | null | undefined): string {
  return normalizeDateValue(value) ?? '';
}

/**
 * Dernière vérification de chaque appareil et type (clé `appareil_id:type_`), jours comparés
 * par `jourDeTri` : une date illisible ne l'emporte jamais sur une date lisible. À égalité,
 * la première vérification de la liste est gardée.
 */
export function latestVerifications<V extends { appareil_id: number; type_: string; date_realisation: string }>(
  verifications: V[],
): Map<string, V> {
  const latest = new Map<string, V>();
  for (const v of verifications) {
    const key = `${v.appareil_id}:${v.type_}`;
    const existing = latest.get(key);
    if (!existing || jourDeTri(v.date_realisation) > jourDeTri(existing.date_realisation)) latest.set(key, v);
  }
  return latest;
}

/**
 * Visite médicale : date de péremption explicite > date + durée en mois > date + 12 mois.
 * Une durée à 0 ou null est traitée comme non renseignée (→ 12 mois).
 */
export function visiteMedicaleDeadline(
  hab: Pick<Habilitation, 'visite_medicale_date' | 'visite_medicale_date_peremption' | 'visite_medicale_duree_mois'>,
): string | null {
  if (hab.visite_medicale_date_peremption) return hab.visite_medicale_date_peremption;
  if (!hab.visite_medicale_date) return null;
  return plusMonths(hab.visite_medicale_date, hab.visite_medicale_duree_mois || VALIDITE_MOIS.visiteMedicaleDefaut);
}

export interface HabilitationDeadlines {
  dosimetriePassive: string | null;
  dosimetrieOperationnelle: string | null;
  formationRpTravailleurs: string | null;
  formationRpPatients: string | null;
  visiteMedicale: string | null;
}

/** Échéances de toutes les rubriques d'une habilitation (null = non renseigné). */
export function habilitationDeadlines(hab: Habilitation): HabilitationDeadlines {
  return {
    dosimetriePassive: plusMonths(hab.dosimetrie_passive_date, VALIDITE_MOIS.dosimetrie),
    dosimetrieOperationnelle: plusMonths(hab.dosimetrie_operationnelle_date, VALIDITE_MOIS.dosimetrie),
    formationRpTravailleurs: plusMonths(hab.formation_rp_travailleurs_date, VALIDITE_MOIS.formationRpTravailleurs),
    formationRpPatients: plusMonths(hab.formation_rp_patients_date, VALIDITE_MOIS.formationRpPatients),
    visiteMedicale: visiteMedicaleDeadline(hab),
  };
}
