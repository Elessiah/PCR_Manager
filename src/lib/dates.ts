// Helpers de dates : saisie et affichage TOUJOURS au format français JJ/MM/AAAA,
// stockage TOUJOURS au format ISO AAAA-MM-JJ (attendu par le backend Rust).
//
// On n'utilise pas <input type="date"> : son ordre jour/mois dépend de la langue
// du système (macOS en anglais → MM/JJ/AAAA), ce qui provoquait des dates inversées.

const ISO_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
/** Bornes d'année du backend (`validators::ANNEE_MIN` / `ANNEE_MAX`, Rust). */
export const ANNEE_MIN = 1900;
export const ANNEE_MAX = 2200;

function pad(n: number): string {
  return String(n).padStart(2, '0');
}

function isRealDate(y: number, m: number, d: number): boolean {
  if (y < 1000 || y > 9999 || m < 1 || m > 12 || d < 1) return false;
  const dt = new Date(Date.UTC(y, m - 1, d));
  return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d;
}

/** Vrai si `s` est une date ISO AAAA-MM-JJ existante dans le calendrier. */
export function isValidIsoDate(s: string | null | undefined): boolean {
  if (!s) return false;
  const m = ISO_RE.exec(s);
  if (!m) return false;
  return isRealDate(Number(m[1]), Number(m[2]), Number(m[3]));
}

/**
 * Date enregistrée → ISO AAAA-MM-JJ, ou null si absente / illisible.
 * Tolère les valeurs héritées (anciennes versions, fichiers importés) : espaces autour,
 * heure après la date (« 1976-04-12 00:00:00 », « 1976-04-11T23:00:00.000Z » : la date écrite
 * est gardée, même avec un fuseau, sans calcul de fuseau), séparateurs « / » ou « . » en
 * ordre année-mois-jour (« 2016/11/02 »), ou JJ/MM/AAAA (« 02/11/2016 »). Année sur 4
 * chiffres obligatoire : une valeur ambiguë ou inexistante (31/04) renvoie null.
 * Miroir de `date_enregistree_iso` (export_import.rs : migration 6, import).
 */
export function normalizeDateValue(value: string | null | undefined): string | null {
  if (!value) return null;
  const s = value.trim();
  // Une date enregistrée, heure et fuseau compris, tient en 64 caractères ASCII (blancs autour
  // retirés) : texte plus long illisible, comme `date_enregistree_iso`.
  if (!s || s.length > 64) return null;
  // Seule une vraie heure suit la date (fraction « . » ou « , », AM/PM, fuseau Z/UTC/GMT/±HH[[:]MM],
  // chacun précédé au plus d'une espace) : « 2016-11-02 2e passage » est illisible, jamais
  // tronquée. Expression ancrée, sans quantificateur imbriqué (pas de ReDoS).
  let m =
    /^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:[ Tt]\d{1,2}:\d{2}(?::\d{2}(?:[.,]\d{1,9})?)?(?: ?[AaPp][Mm])?(?: ?(?:[Uu][Tt][Cc]|[Gg][Mm][Tt]|[Zz]|[+-]\d{2}(?::?\d{2})?))?)?$/.exec(
      s,
    );
  if (m) {
    const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
    return isRealDate(y, mo, d) ? `${y}-${pad(mo)}-${pad(d)}` : null;
  }
  m = /^(\d{1,2})[-/.](\d{1,2})[-/.](\d{4})$/.exec(s);
  if (m) {
    const [d, mo, y] = [Number(m[1]), Number(m[2]), Number(m[3])];
    return isRealDate(y, mo, d) ? `${y}-${pad(mo)}-${pad(d)}` : null;
  }
  return null;
}

/**
 * Jour d'une date enregistrée, en ISO AAAA-MM-JJ : valeur héritée normalisée, à défaut les
 * 10 premiers caractères (comparaisons, calculs d'échéance). Ne renvoie jamais null.
 */
export function jourIso(value: string | null | undefined): string {
  const s = (value ?? '').trim();
  return normalizeDateValue(s) ?? s.slice(0, 10);
}

/**
 * Date enregistrée → JJ/MM/AAAA (voir `normalizeDateValue` pour les formats tolérés).
 * Retourne '' si vide ou illisible.
 */
export function isoToFr(iso: string | null | undefined): string {
  const n = normalizeDateValue(iso);
  if (!n) return '';
  return `${n.slice(8, 10)}/${n.slice(5, 7)}/${n.slice(0, 4)}`;
}

/**
 * Affichage lecture seule : JJ/MM/AAAA, ou `fallback` (défaut '—') si absent. Une valeur
 * enregistrée illisible (« 2026-02-30 », « 12/04/76 ») est montrée telle quelle, pour être
 * vue et corrigée plutôt que prise pour une date jamais saisie. Ne dépend pas du fuseau horaire.
 */
export function formatDateFr(iso: string | null | undefined, fallback = '—'): string {
  return isoToFr(iso) || iso?.trim() || fallback;
}

/**
 * Interprète une saisie française souple et renvoie l'ISO, ou null si incomplète/invalide.
 * Accepte : 15/03/1985, 15-03-1985, 15.03.1985, 15 03 1985, 15031985, 15/3/85, 1985-03-15.
 * Années sur 2 chiffres : ≤ (année courante + 10) % 100 → 20xx, sinon 19xx.
 */
export function parseFrDate(input: string): string | null {
  const s = input.trim();
  if (!s) return null;
  if (isValidIsoDate(s)) return s;
  // Date complète déjà écrite AAAA/MM/JJ, JJ/MM/AAAA… (collage, valeur héritée).
  const normalized = normalizeDateValue(s);
  if (normalized) return normalized;

  let d: number, mo: number, y: number;
  const digitsOnly = s.replace(/\D/g, '');
  const parts = s.split(/[^\d]+/).filter(Boolean);

  if (parts.length === 3) {
    [d, mo, y] = parts.map(Number);
    if (parts[2].length === 2) y = expandYear(y);
    else if (parts[2].length !== 4) return null;
  } else if (parts.length === 1 && (digitsOnly.length === 8 || digitsOnly.length === 6)) {
    d = Number(digitsOnly.slice(0, 2));
    mo = Number(digitsOnly.slice(2, 4));
    y = digitsOnly.length === 8 ? Number(digitsOnly.slice(4)) : expandYear(Number(digitsOnly.slice(4)));
  } else {
    return null;
  }
  if (!isRealDate(y, mo, d)) return null;
  return `${y}-${pad(mo)}-${pad(d)}`;
}

function expandYear(yy: number): number {
  const pivot = (new Date().getFullYear() + 10) % 100;
  return yy <= pivot ? 2000 + yy : 1900 + yy;
}

/**
 * Masque de saisie : insère automatiquement les « / » pendant la frappe.
 * « 1503 » → « 15/03 », « 15031985 » → « 15/03/1985 ».
 */
export function maskFrDate(raw: string, previous = ''): string {
  // Date collée année en tête puis effacée au clavier (« 2016/11/02 » → « 2016 » → « 201 ») :
  // on reste en saisie année en tête, le masque en ferait « 20/16 ».
  if (/^\s*\d{4}(?:[-/.]|$)/.test(previous) && /^\s*\d{1,4}$/.test(raw) && (previous.startsWith(raw) || /^\s*\d{4}$/.test(raw))) {
    return raw.trim();
  }
  // Date collée année en tête (« 2016/11/02 », « 2016-11-02 »), même en cours de correction
  // (« 2016/11/ ») : gardée telle quelle, normalisée à la sortie du champ (le masque la
  // transformerait en « 20/16/1102 »).
  if (/^\s*\d{4}[-/.]/.test(raw)) return raw.trim().slice(0, 10);
  // L'utilisateur a tapé ses propres séparateurs (ex. 1/3/85 ou 15-03-1985) :
  // on respecte sa saisie, elle sera interprétée et normalisée à la sortie du champ.
  if (/[^\d/]/.test(raw) || /(^|\/)\d?\//.test(raw)) return raw.slice(0, 10);
  const digits = raw.replace(/\D/g, '').slice(0, 8);
  const auto = autoMask(digits);
  if (raw.endsWith('/') && (digits.length === 2 || digits.length === 4)) return `${auto}/`;
  return auto;
}

function autoMask(digits: string): string {
  if (digits.length <= 2) return digits;
  if (digits.length <= 4) return `${digits.slice(0, 2)}/${digits.slice(2)}`;
  return `${digits.slice(0, 2)}/${digits.slice(2, 4)}/${digits.slice(4)}`;
}

/** Date du jour en ISO (heure locale). */
export function todayIso(): string {
  const n = new Date();
  return `${n.getFullYear()}-${pad(n.getMonth() + 1)}-${pad(n.getDate())}`;
}

/**
 * Horodatage UTC stocké par SQLite (`datetime('now')` : « AAAA-MM-JJ HH:MM:SS ») → date
 * ISO dans le fuseau local (Europe/Paris sur le Mac). Ex. 2026-11-30 23:30:00 → 2026-12-01.
 * Retourne null si la valeur est vide ou illisible.
 */
export function utcTimestampToLocalIso(ts: string | null | undefined): string | null {
  if (!ts) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2})(?::(\d{2}))?)?/.exec(ts);
  if (!m) return null;
  const [, y, mo, d, h = '0', mi = '0', se = '0'] = m;
  const date = new Date(Date.UTC(Number(y), Number(mo) - 1, Number(d), Number(h), Number(mi), Number(se)));
  if (Number.isNaN(date.getTime())) return null;
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/**
 * Ajoute des mois à une date (utile pour proposer une date d'échéance). Une date héritée
 * (« 02/11/2025 », « 2025/11/02 ») est lue comme la date écrite ; une valeur illisible ou un
 * jour inexistant (« 2025-02-30 », refusé par le backend) est renvoyé tel quel, jamais ramené
 * à un jour réel.
 */
export function addMonthsIso(iso: string, months: number): string {
  const n = normalizeDateValue(iso);
  const m = n ? ISO_RE.exec(n) : null;
  if (!m) return iso;
  const y = Number(m[1]);
  const mo = Number(m[2]) - 1 + months;
  const d = Number(m[3]);
  const target = new Date(Date.UTC(y, mo, 1));
  const lastDay = new Date(Date.UTC(target.getUTCFullYear(), target.getUTCMonth() + 1, 0)).getUTCDate();
  target.setUTCDate(Math.min(d, lastDay));
  return `${target.getUTCFullYear()}-${pad(target.getUTCMonth() + 1)}-${pad(target.getUTCDate())}`;
}

export interface DateRules {
  /** Libellé du champ, utilisé dans les messages (ex. « La date de naissance »). */
  label?: string;
  required?: boolean;
  /** La date ne peut pas être dans le futur (naissance, réalisation…). */
  notFuture?: boolean;
  /** Bornes ISO incluses. */
  min?: string;
  max?: string;
  /** Message personnalisé si < min / > max. */
  minMessage?: string;
  maxMessage?: string;
}

/**
 * Valide la valeur produite par <DateInput> (ISO, '' ou saisie brute incomplète).
 * Retourne un message d'erreur compréhensible, ou null si tout va bien.
 */
export function validateDate(value: string | null | undefined, rules: DateRules = {}): string | null {
  const label = rules.label ?? 'La date';
  if (!value) return rules.required ? `${label} est obligatoire (format JJ/MM/AAAA, ex. 15/03/2025).` : null;
  if (!isValidIsoDate(value)) {
    const parts = value.split(/[^\d]+/).filter(Boolean);
    if (parts.length === 3 && parts[2].length === 4) {
      const [d, m] = parts.map(Number);
      if (m > 12 && d >= 1 && d <= 12) {
        return `${label} n'est pas valide : le mois ne peut pas dépasser 12. Jour et mois semblent inversés — saisissez ${String(m).padStart(2, '0')}/${String(d).padStart(2, '0')}/${parts[2]} (JJ/MM/AAAA).`;
      }
      if (m > 12) return `${label} n'est pas valide : le mois (${m}) ne peut pas dépasser 12. Format JJ/MM/AAAA, ex. 15/03/2025.`;
      if (d > 31 || d < 1) return `${label} n'est pas valide : le jour (${d}) doit être compris entre 1 et 31. Format JJ/MM/AAAA, ex. 15/03/2025.`;
      return `${label} n'existe pas dans le calendrier (ex. 31/04 ou 29/02 hors année bissextile). Vérifiez le jour.`;
    }
    if (parts.join('').length < 8) {
      return `${label} est incomplète. Saisissez jour, mois et année sur 4 chiffres : JJ/MM/AAAA, ex. 15/03/2025.`;
    }
    return `${label} n'est pas valide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/2025.`;
  }
  const annee = Number(value.slice(0, 4));
  if (annee < ANNEE_MIN || annee > ANNEE_MAX) {
    return `${label} n'est pas plausible : l'année ${annee} doit être comprise entre ${ANNEE_MIN} et ${ANNEE_MAX}. Vérifiez la saisie (JJ/MM/AAAA).`;
  }
  if (rules.notFuture && value > todayIso()) {
    return `${label} ne peut pas être dans le futur.`;
  }
  if (rules.min && value < rules.min) {
    return rules.minMessage ?? `${label} doit être postérieure ou égale au ${isoToFr(rules.min)}.`;
  }
  if (rules.max && value > rules.max) {
    return rules.maxMessage ?? `${label} doit être antérieure ou égale au ${isoToFr(rules.max)}.`;
  }
  return null;
}

/** Règles préconfigurées pour une date de naissance (pas dans le futur, âge entre 14 et 100 ans). */
export function birthDateRules(): DateRules {
  const today = todayIso();
  return {
    label: 'La date de naissance',
    notFuture: true,
    min: addMonthsIso(today, -100 * 12),
    max: addMonthsIso(today, -14 * 12),
    minMessage: 'La date de naissance semble trop ancienne (plus de 100 ans). Vérifiez l\'année.',
    maxMessage: 'La date de naissance indique moins de 14 ans. Vérifiez l\'année (format JJ/MM/AAAA).',
  };
}
