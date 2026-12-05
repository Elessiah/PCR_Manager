// Normalisation + validation des identifiants saisis dans les formulaires.
// Principe : on accepte une saisie souple (espaces, tirets, points), on normalise
// avant l'envoi au backend, et on renvoie des messages qui expliquent quoi corriger.

/** Retire espaces, points, tirets et underscores. */
export function stripSeparators(s: string): string {
  return s.replace(/[\s.\-_]/g, '');
}

// ── Numéro de sécurité sociale (NIR) ────────────────────────────────────────

/** Normalise un NIR : sans séparateurs, en majuscules (2A/2B pour la Corse). */
export function normalizeNss(s: string): string {
  return stripSeparators(s).toUpperCase();
}

/** Affichage groupé : 1 85 03 75 123 456 78 */
export function formatNss(s: string): string {
  const n = normalizeNss(s);
  const groups = [1, 2, 2, 2, 3, 3, 2];
  const out: string[] = [];
  let i = 0;
  for (const g of groups) {
    if (i >= n.length) break;
    out.push(n.slice(i, i + g));
    i += g;
  }
  if (i < n.length) out.push(n.slice(i));
  return out.join(' ');
}

/**
 * Reste de la division par 97 d'un nombre écrit en chiffres décimaux, calculé chiffre par chiffre.
 * Pas de BigInt : il n'existe pas dans le WebKit des Mac antérieurs à Safari 14, où il ferait
 * planter la validation du n° de sécurité sociale.
 */
export function mod97(digits: string): number {
  let r = 0;
  for (let i = 0; i < digits.length; i++) r = (r * 10 + (digits.charCodeAt(i) - 48)) % 97;
  return r;
}

export function validateNss(raw: string): string | null {
  const n = normalizeNss(raw);
  if (!n) return null;
  if (!/^[0-9AB]+$/.test(n)) {
    return 'Le n° de sécurité sociale ne doit contenir que des chiffres (2A/2B acceptés pour la Corse). Ex. 1 85 03 75 123 456 78.';
  }
  if (n.length !== 15) {
    return `Le n° de sécurité sociale doit comporter 15 chiffres (13 + 2 de clé) — ${n.length} saisi${n.length > 1 ? 's' : ''}. Ex. 1 85 03 75 123 456 78.`;
  }
  if (!/^\d{5}(?:\d{2}|2A|2B)\d{8}$/.test(n)) {
    return 'Le n° de sécurité sociale ne doit contenir que des chiffres (2A/2B acceptés pour la Corse). Ex. 1 85 03 75 123 456 78.';
  }
  if (!/^[12378]/.test(n)) {
    return 'Le n° de sécurité sociale doit commencer par 1 (homme) ou 2 (femme). Ex. 1 85 03 75 123 456 78.';
  }
  const body = n.slice(0, 13).replace('2A', '19').replace('2B', '18');
  const key = Number(n.slice(13));
  const expected = 97 - mod97(body);
  if (key !== expected) {
    return 'La clé du n° de sécurité sociale (2 derniers chiffres) ne correspond pas. Vérifiez la saisie sur la carte Vitale.';
  }
  return null;
}

// ── SIRET ───────────────────────────────────────────────────────────────────

export function normalizeSiret(s: string): string {
  return stripSeparators(s);
}

/** Affichage : 732 829 320 00074 */
export function formatSiret(s: string): string {
  const n = normalizeSiret(s);
  return [n.slice(0, 3), n.slice(3, 6), n.slice(6, 9), n.slice(9)].filter(Boolean).join(' ');
}

function luhnOk(digits: string): boolean {
  let sum = 0;
  for (let i = 0; i < digits.length; i++) {
    let d = Number(digits[digits.length - 1 - i]);
    if (i % 2 === 1) { d *= 2; if (d > 9) d -= 9; }
    sum += d;
  }
  return sum % 10 === 0;
}

export function validateSiret(raw: string): string | null {
  const n = normalizeSiret(raw);
  if (!n) return null;
  if (!/^\d+$/.test(n)) return 'Le SIRET ne doit contenir que des chiffres. Ex. 732 829 320 00074.';
  if (n.length !== 14) {
    return `Le SIRET doit comporter exactement 14 chiffres (SIREN à 9 chiffres + NIC à 5 chiffres) — ${n.length} saisi${n.length > 1 ? 's' : ''}.`;
  }
  // La Poste (SIREN 356000000) est une exception connue à la clé de Luhn.
  if (!n.startsWith('356000000') && !luhnOk(n)) {
    return 'Ce SIRET n\'existe pas (clé de contrôle incorrecte). Vérifiez-le sur votre Kbis ou sur annuaire-entreprises.data.gouv.fr.';
  }
  return null;
}

// ── Téléphone ───────────────────────────────────────────────────────────────

/** Normalise un numéro français au format « 06 12 34 56 78 » ; les numéros étrangers sont conservés. */
export function normalizePhone(raw: string): string {
  const s = raw.trim();
  if (!s) return '';
  let d = s.replace(/[^\d+]/g, '');
  if (d.startsWith('0033')) d = '+33' + d.slice(4);
  if (d.startsWith('+33')) {
    const rest = d.slice(3).replace(/^0/, '');
    if (rest.length === 9) d = '0' + rest;
  }
  if (/^0\d{9}$/.test(d)) return d.replace(/(\d{2})(?=\d)/g, '$1 ');
  return s;
}

/** Longueur maximale d'un téléphone (miroir de `validators::TELEPHONE_MAX`, Rust). */
export const TELEPHONE_MAX = 30;

export function validatePhone(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  if (/[^\d\s.+\-()]/.test(s)) return 'Le téléphone ne doit contenir que des chiffres. Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.';
  if ([...s].length > TELEPHONE_MAX) return 'Numéro de téléphone trop long (30 caractères maximum). Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.';
  const n = normalizePhone(s);
  if (/^0\d( \d{2}){4}$/.test(n)) return null;
  const digits = s.replace(/\D/g, '');
  if (s.trim().startsWith('+') && digits.length >= 8 && digits.length <= 15) return null;
  return 'Numéro de téléphone incomplet : 10 chiffres attendus. Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.';
}

// ── Email ───────────────────────────────────────────────────────────────────

export function normalizeEmail(raw: string): string {
  return raw.trim().toLowerCase();
}

export function validateEmail(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  if (/\s/.test(s)) return 'L\'adresse email ne doit pas contenir d\'espace. Ex. jean.dupont@clinique.fr.';
  if (!s.includes('@')) return 'Il manque le « @ » dans l\'adresse email. Ex. jean.dupont@clinique.fr.';
  if (!/^[^@]+@[^@]+\.[^@.]{2,}$/.test(s)) return 'Adresse email incomplète : il manque le domaine (ex. @clinique.fr).';
  return null;
}

// ── ADELI / RPPS ────────────────────────────────────────────────────────────

export function normalizeAdeliRpps(raw: string): string {
  return stripSeparators(raw);
}

export function validateAdeliRpps(raw: string): string | null {
  const n = normalizeAdeliRpps(raw);
  if (!n) return null;
  if (!/^\d+$/.test(n)) return 'Le n° ADELI/RPPS ne doit contenir que des chiffres.';
  if (n.length !== 9 && n.length !== 11) {
    return `Le n° ADELI comporte 9 chiffres et le n° RPPS 11 chiffres — ${n.length} saisi${n.length > 1 ? 's' : ''}. Ex. RPPS 10001234567.`;
  }
  return null;
}

// ── Code postal ─────────────────────────────────────────────────────────────

export function validateCodePostal(raw: string): string | null {
  const n = raw.replace(/\s/g, '');
  if (!n) return null;
  if (!/^\d{5}$/.test(n)) return 'Le code postal doit comporter 5 chiffres. Ex. 75015.';
  return null;
}
