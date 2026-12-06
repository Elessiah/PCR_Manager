/** Mot à saisir pour confirmer la réinitialisation complète (vérifié aussi côté Rust). */
export const MOT_CONFIRMATION = 'EFFACER';

/**
 * Même règle que le backend (`confirmation_valide`) : espaces, tabulations et retours à la ligne
 * autour tolérés (pas les autres blancs Unicode, que Rust ne retire pas), majuscules exigées.
 */
export function confirmationValide(mot: string): boolean {
  return mot.replace(/^[ \t\r\n]+|[ \t\r\n]+$/g, '') === MOT_CONFIRMATION;
}

/** Début du message de réinitialisation inachevée (`MESSAGE_INACHEVEE`, reinitialisation.rs). */
const DEBUT_MESSAGE_INACHEVEE = 'Une réinitialisation de PCR Manager a été commencée';

/** Vrai si l'erreur de démarrage signale une réinitialisation commencée et non terminée. */
export function estReinitialisationInachevee(erreur: string): boolean {
  return erreur.startsWith(DEBUT_MESSAGE_INACHEVEE);
}
