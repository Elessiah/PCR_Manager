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

/** Début du message d'un dossier de données copié depuis l'ancienne version macOS (`MESSAGE_DOSSIER_MAC`, db.rs). */
const DEBUT_MESSAGE_DOSSIER_MAC = "Ce dossier de données vient de l'ancienne version macOS";

/** Début du message d'une base dont la clé n'est pas sur ce PC (`MESSAGE_BASE_SANS_CLE`, backend Rust). */
const DEBUT_MESSAGE_BASE_SANS_CLE = 'Le dossier de données contient une base PCR Manager dont la clé';

/** Début du message d'une base d'un premier lancement interrompu (`MESSAGE_PREMIER_LANCEMENT_INTERROMPU`, backend Rust). */
const DEBUT_MESSAGE_PREMIER_LANCEMENT_INTERROMPU = 'Le premier lancement de PCR Manager sur ce PC a sans doute été interrompu';

/**
 * Vrai si l'erreur de démarrage signale un dossier de données copié d'un Mac ou d'un autre
 * ordinateur (base sans clé sur ce PC) : « Réessayer » échouera toujours.
 */
export function estDossierMac(erreur: string): boolean {
  return (
    erreur.startsWith(DEBUT_MESSAGE_DOSSIER_MAC) ||
    erreur.startsWith(DEBUT_MESSAGE_BASE_SANS_CLE) ||
    erreur.startsWith(DEBUT_MESSAGE_PREMIER_LANCEMENT_INTERROMPU)
  );
}

/** Vrai si l'erreur de démarrage signale une réinitialisation commencée et non terminée. */
export function estReinitialisationInachevee(erreur: string): boolean {
  return erreur.startsWith(DEBUT_MESSAGE_INACHEVEE);
}
