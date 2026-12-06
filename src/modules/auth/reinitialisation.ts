/** Mot à saisir pour confirmer la réinitialisation complète (vérifié aussi côté Rust). */
export const MOT_CONFIRMATION = 'EFFACER';

/** Même règle que le backend : espaces autour tolérés, majuscules exigées. */
export function confirmationValide(mot: string): boolean {
  return mot.trim() === MOT_CONFIRMATION;
}
