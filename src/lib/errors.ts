// Traduction des erreurs (backend Rust, SQLite, IPC Tauri) en messages compréhensibles.
//
// Les commandes Tauri rejettent avec une *chaîne* (pas une Error) : l'ancien motif
// `err instanceof Error ? err.message : 'Erreur'` perdait donc le vrai message.
// Utilisez toujours `getErrorMessage(err, 'Impossible d'enregistrer le travailleur')`.

const FIELD_LABELS: Record<string, string> = {
  nom: 'le nom',
  prenom: 'le prénom',
  sexe: 'le sexe',
  date_naissance: 'la date de naissance',
  dateNaissance: 'la date de naissance',
  fonction: 'la fonction',
  categorie_reglementaire: 'la catégorie réglementaire',
  siret: 'le SIRET',
  numero_serie: 'le numéro de série',
  numeroSerie: 'le numéro de série',
  type: 'le type',
  statut: 'le statut',
  code: 'le code',
  ordre: 'l\'ordre',
  denomination: 'la dénomination',
};

function fieldLabel(raw: string): string {
  const col = raw.split('.').pop() ?? raw;
  return FIELD_LABELS[col] ?? `le champ « ${col.replace(/_/g, ' ')} »`;
}

/** Messages backend connus → message reformulé avec la marche à suivre. */
const EXACT: Record<string, string> = {
  'SIRET invalide': 'Le SIRET doit comporter exactement 14 chiffres. Ex. 732 829 320 00074.',
  'NSS invalide': 'Le n° de sécurité sociale doit comporter 15 chiffres. Ex. 1 85 03 75 123 456 78.',
  'Email invalide': 'Adresse email invalide. Ex. jean.dupont@clinique.fr.',
  'Date invalide': 'Une date n\'est pas valide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/2025.',
  'Une erreur est survenue': 'Une erreur inattendue est survenue. Réessayez ; si le problème persiste, redémarrez l\'application.',
};

function translate(msg: string): string {
  const m = msg.trim();
  if (EXACT[m]) return EXACT[m];

  let r: RegExpExecArray | null;
  if ((r = /UNIQUE constraint failed: ([\w.,\s]+)/i.exec(m))) {
    const cols = r[1].split(',').map(s => s.trim());
    if (cols.length === 1) return `Cette valeur existe déjà : ${fieldLabel(cols[0])} doit être unique.`;
    return 'Cet élément existe déjà (doublon). Modifiez l\'élément existant plutôt que d\'en créer un nouveau.';
  }
  if (/FOREIGN KEY constraint failed/i.test(m)) {
    return 'Opération impossible : cet élément est lié à d\'autres données (ou l\'élément lié n\'existe plus). Rafraîchissez la page et réessayez.';
  }
  if ((r = /CHECK constraint failed: (?:\w+\.)?(\w+)/i.exec(m)) || (r = /CHECK constraint failed:.*?\b(\w+)\s+(?:IS|IN|=|<|>)/i.exec(m))) {
    return `Valeur non autorisée pour ${fieldLabel(r[1])}. Choisissez une valeur dans la liste proposée.`;
  }
  if (/CHECK constraint failed/i.test(m)) {
    return 'Une valeur saisie n\'est pas autorisée. Vérifiez les champs du formulaire.';
  }
  if ((r = /NOT NULL constraint failed: ([\w.]+)/i.exec(m))) {
    const label = fieldLabel(r[1]);
    return `${label.charAt(0).toUpperCase()}${label.slice(1)} est obligatoire.`;
  }
  if (/Query returned no rows|no rows returned/i.test(m)) {
    return 'Élément introuvable : il a peut-être été supprimé. Rafraîchissez la page.';
  }
  if (/database is locked|database busy/i.test(m)) {
    return 'La base de données est occupée. Patientez quelques secondes puis réessayez.';
  }
  if ((r = /invalid args `(\w+)` for command/i.exec(m))) {
    const hint = /expected .*?(i64|i32|u32|f64|integer|number)/i.test(m) ? ' (un nombre est attendu)' : '';
    return `Format incorrect pour ${fieldLabel(r[1].replace(/([A-Z])/g, '_$1').toLowerCase())}${hint}. Vérifiez la saisie.`;
  }
  if (/missing required key (\w+)/i.test(m)) {
    return 'Un champ obligatoire est manquant. Vérifiez le formulaire.';
  }
  if (/authentification requise|not authenticated|non authentifi/i.test(m)) {
    return 'Votre session a expiré. Reconnectez-vous pour continuer.';
  }
  if (/Failed to fetch|NetworkError|ECONNREFUSED/i.test(m)) {
    return 'Connexion impossible. Fermez puis relancez PCR Manager ; pour la saisie depuis le téléphone, vérifiez aussi que les appareils sont sur le même réseau.';
  }
  // Message déjà rédigé pour l'utilisateur (français) : on le garde tel quel.
  return m;
}

/**
 * Extrait un message lisible de n'importe quelle erreur (string Tauri, Error, objet).
 * `context` décrit l'action ratée et préfixe le message si celui-ci est générique.
 */
export function getErrorMessage(err: unknown, context?: string): string {
  let raw = '';
  if (typeof err === 'string') raw = err;
  else if (err instanceof Error) raw = err.message;
  else if (err && typeof err === 'object' && 'message' in err && typeof (err as { message: unknown }).message === 'string') {
    raw = (err as { message: string }).message;
  }
  if (!raw.trim()) return context ? `${context}. Réessayez.` : 'Une erreur inattendue est survenue. Réessayez.';
  const msg = translate(raw);
  if (!context) return msg;
  return `${context} : ${msg.charAt(0).toLowerCase()}${msg.slice(1)}`;
}
