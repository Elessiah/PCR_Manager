// Export / import chiffré : validation côté client et messages d'erreur actionnables.
import { getErrorMessage } from '../../lib/errors';

/** Alphabet du code d'export (backend : sans 0/O, 1/I/L pour éviter les confusions). */
const CODE_ALPHABET_RE = /^[ABCDEFGHJKMNPQRSTUVWXYZ23456789]+$/;
/** Longueur du code des sauvegardes depuis le 07/12/2026 (décision : 16 au lieu de 10). */
export const IMPORT_CODE_LENGTH = 16;
/** Longueur du code des sauvegardes plus anciennes, toujours acceptée à l'import. */
export const IMPORT_CODE_LEGACY_LENGTH = 10;
export const IMPORT_CODE_EXAMPLE = 'AB3K-D7XQ-2MPR-9TW4';

/**
 * Aucune limite de taille du fichier importé (lot S) : la sauvegarde est transmise par morceaux
 * (`importUpload.ts`) et lue au fil de l'eau côté Rust. Seule une sauvegarde d'avant la 1.8
 * (lue en entier) reste limitée à 225 Mo, avec un message du backend.
 */
const IMPORT_EXTENSIONS = ['.pcrexp', '.bin'];

/** Majuscules, sans espaces ni tirets, 16 caractères max. */
export function cleanImportCode(raw: string): string {
  return raw.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, IMPORT_CODE_LENGTH);
}

/**
 * Mise en forme pendant la frappe, comme à l'export : par groupes de 4
 * (« AB3KD7XQ2MPR9TW4 » → « AB3K-D7XQ-2MPR-9TW4 »), et un code de 10 caractères exactement
 * dans son format d'origine (« AB3KD7XQ2M » → « AB3KD-7XQ2M »).
 */
export function formatImportCode(raw: string): string {
  return formatExportCode(cleanImportCode(raw));
}

/** Nombre de caractères utiles saisis ou collés (avant la coupure à 16). */
function longueurSaisie(raw: string): number {
  return raw.replace(/[^A-Za-z0-9]/g, '').length;
}

/** Avis immédiat quand un collage dépasse 16 caractères (la suite est ignorée). */
export function importCodeTruncationNotice(raw: string): string | null {
  const n = longueurSaisie(raw);
  return n > IMPORT_CODE_LENGTH
    ? `Seuls les ${IMPORT_CODE_LENGTH} premiers caractères sont gardés : le texte saisi ou collé en comptait ${n}. Vérifiez le code.`
    : null;
}

/**
 * Avis non bloquant à la sortie du champ quand la longueur n'est ni 16 ni 10 : l'import reste
 * possible (le déchiffrement décide), mais une faute de frappe est probable.
 */
export function importCodeLengthNotice(raw: string): string | null {
  const n = longueurSaisie(raw);
  if (n === 0 || n === IMPORT_CODE_LENGTH || n === IMPORT_CODE_LEGACY_LENGTH) return null;
  return `${n} caractère${n > 1 ? 's' : ''} saisi${n > 1 ? 's' : ''} : un code compte ${IMPORT_CODE_LENGTH} caractères (${IMPORT_CODE_LEGACY_LENGTH} pour une sauvegarde plus ancienne). Vérifiez-le.`;
}

/**
 * Code de l'export affiché par groupes : 4 caractères (`XXXX-XXXX-XXXX-XXXX`), ou 5 pour un code
 * de 10 caractères (format d'origine `XXXXX-XXXXX`).
 */
export function formatExportCode(code: string): string {
  const c = code.replace(/[^A-Za-z0-9]/g, '');
  const groupes = c.match(c.length === IMPORT_CODE_LEGACY_LENGTH ? /.{1,5}/g : /.{1,4}/g);
  return groupes ? groupes.join('-') : code;
}

/**
 * La longueur n'est jamais refusée ici (décision du 07/12/2026) : un code de 16 caractères
 * (sauvegarde récente) ou de 10 (sauvegarde plus ancienne) est valable, et c'est le
 * déchiffrement qui dit si le code correspond au fichier.
 */
export function validateImportCode(raw: string): string | null {
  const c = cleanImportCode(raw);
  if (!c) {
    return `Saisissez le code de 16 caractères affiché lors de l'export (ex. ${IMPORT_CODE_EXAMPLE}), ou de 10 caractères pour une sauvegarde plus ancienne.`;
  }
  if (!CODE_ALPHABET_RE.test(c)) {
    return 'Le code ne contient jamais les caractères 0, O, 1, I ni L : relisez-le attentivement ou copiez-collez-le.';
  }
  return null;
}

export function validateImportFile(file: File | null): string | null {
  if (!file) {
    return 'Choisissez le fichier d\'export (.pcrexp) créé via « Données › Exporter (chiffré) ».';
  }
  const name = file.name.toLowerCase();
  if (!IMPORT_EXTENSIONS.some(ext => name.endsWith(ext))) {
    return `« ${file.name} » n'est pas un fichier d'export PCR Manager. Sélectionnez un fichier se terminant par .pcrexp (ex. pcr-export-20250315.pcrexp).`;
  }
  if (file.size === 0) {
    return `« ${file.name} » est vide. Refaites l'export depuis le poste d'origine puis réessayez.`;
  }
  return null;
}

function rawMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === 'object' && 'message' in err && typeof (err as { message: unknown }).message === 'string') {
    return (err as { message: string }).message;
  }
  return '';
}

/** Miroir de ETABLISSEMENT_MODIFIE (Rust, import_etablissement.rs ; texte vérifié par un test Rust). */
export const ETABLISSEMENT_MODIFIE = "Import interrompu, aucune donnée n'a été modifiée : les établissements de ce poste ont été modifiés depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/** Même refus lors d'un import sans étape de différences (aucune différence affichée). */
export const ETABLISSEMENTS_MODIFIES_PENDANT_IMPORT = "Import interrompu, aucune donnée n'a été modifiée : les établissements de ce poste ont été modifiés pendant l'import. Relancez l'import.";

/** Refus de l'import : établissements modifiés depuis l'analyse (appariement ou différences périmés). */
export function estEtablissementModifie(err: unknown): boolean {
  return rawMessage(err).includes(ETABLISSEMENT_MODIFIE);
}

/** Miroir de DELAIS_MODIFIES (Rust, import_delais.rs). */
export const DELAIS_MODIFIES = "Import interrompu, aucune donnée n'a été modifiée : les délais d'alerte de ce poste ont été modifiés depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/** Miroir de EVALUATIONS_MODIFIEES (Rust, evaluation.rs). */
export const EVALUATIONS_MODIFIEES = "Import interrompu, aucune donnée n'a été modifiée : les évaluations de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/** Miroir de FORMATIONS_MODIFIEES (Rust, formation.rs). */
export const FORMATIONS_MODIFIEES = "Import interrompu, aucune donnée n'a été modifiée : les formations aux appareils de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/** Miroir de MAINTENANCES_MODIFIEES (Rust, import_maintenance.rs). */
export const MAINTENANCES_MODIFIEES = "Import interrompu, aucune donnée n'a été modifiée : les pannes, maintenances ou vérifications techniques internes de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/** Miroirs de `RATTACHEMENT_REQUIS` / `RATTACHEMENT_INVALIDE` (Rust, décision du 08/12/2026) :
 *  établissements de ce poste changés depuis les choix « Fusionner dans » / « Créer ». */
export const RATTACHEMENT_REQUIS = "Import interrompu, aucune donnée n'a été modifiée : choisissez, pour chaque établissement de la sauvegarde qui n'existe pas sur ce poste, s'il faut le fusionner dans un établissement existant ou créer une nouvelle entreprise.";
export const RATTACHEMENT_INVALIDE = "Import interrompu, aucune donnée n'a été modifiée : les choix des établissements ne correspondent plus au fichier ou à ce poste. Relancez l'import.";

/** Refus de l'import parce que les différences affichées sont périmées : message à afficher
 *  (retour au formulaire, fichier et code conservés), ou null pour une autre erreur. */
export function messageAnalysePerimee(err: unknown): string | null {
  const m = rawMessage(err);
  for (const msg of [ETABLISSEMENT_MODIFIE, DELAIS_MODIFIES, EVALUATIONS_MODIFIEES, FORMATIONS_MODIFIEES, MAINTENANCES_MODIFIEES, RATTACHEMENT_REQUIS, RATTACHEMENT_INVALIDE]) {
    if (m.includes(msg)) return msg;
  }
  // Nom choisi pour « Créer une nouvelle entreprise » pris entre-temps sur ce poste : les choix
  // sont à refaire depuis le début de l'import.
  if (/Import interrompu, aucune donnée n'a été modifiée : un autre établissement s'appelle déjà/.test(m)) return m;
  return null;
}

/** Erreurs renvoyées par `data_import_encrypted`, reformulées avec la marche à suivre. */
export function importErrorMessage(err: unknown): string {
  const m = rawMessage(err);
  if (/code incorrect/i.test(m)) {
    return `Code incorrect pour ce fichier. Vérifiez les 16 caractères (ex. ${IMPORT_CODE_EXAMPLE}), ou les 10 d'une sauvegarde plus ancienne : il doit s'agir du code affiché lors de CET export précis. `
      + 'Si le code est correct, le fichier a pu être abîmé pendant la copie : refaites l\'export depuis le poste d\'origine.';
  }
  if (/fichier invalide|fichier trop court|base64 invalide/i.test(m)) {
    return 'Ce fichier n\'est pas un export PCR Manager valide. Sélectionnez le fichier .pcrexp créé via « Données › Exporter (chiffré) ».';
  }
  if (/compression|json invalide/i.test(m)) {
    return 'Le contenu du fichier est illisible (fichier abîmé ou incomplet). Refaites l\'export depuis le poste d\'origine, puis réessayez.';
  }
  if (/version non support/i.test(m)) {
    return 'Ce fichier a été créé par une version plus récente de PCR Manager. Mettez l\'application à jour, puis relancez l\'import.';
  }
  return getErrorMessage(err, 'L\'import a échoué');
}

/** Erreurs d'export ou d'enregistrement du fichier d'export. */
export function exportErrorMessage(err: unknown, step: 'generate' | 'save'): string {
  const m = rawMessage(err);
  if (step === 'save' && /chemin de destination invalide/i.test(m)) {
    return 'Emplacement d\'enregistrement invalide. Choisissez un dossier de votre PC (ex. Documents) et un nom se terminant par .pcrexp.';
  }
  if (step === 'save' && /permission denied|operation not permitted|refus/i.test(m)) {
    return 'Impossible d\'écrire dans ce dossier (accès refusé). Choisissez un autre emplacement, par exemple le dossier Documents.';
  }
  return getErrorMessage(
    err,
    step === 'generate' ? 'L\'export a échoué' : 'Impossible d\'enregistrer le fichier d\'export',
  );
}
