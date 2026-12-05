// Calcul du calendrier du sélecteur de date (DateInput) : dates ISO AAAA-MM-JJ, semaines
// commençant le lundi, sans fuseau horaire (tout en UTC « calendaire »).
// Code compatible Safari 13 (WebKit des Mac anciens) : aucune API récente.

export const MOIS_FR = [
  'janvier', 'février', 'mars', 'avril', 'mai', 'juin',
  'juillet', 'août', 'septembre', 'octobre', 'novembre', 'décembre',
];

/** En-têtes de colonnes, lundi en premier : [abréviation, nom complet]. */
export const JOURS_FR: ReadonlyArray<readonly [string, string]> = [
  ['lu', 'lundi'], ['ma', 'mardi'], ['me', 'mercredi'], ['je', 'jeudi'],
  ['ve', 'vendredi'], ['sa', 'samedi'], ['di', 'dimanche'],
];

const ISO_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

function pad(n: number): string {
  return String(n).padStart(2, '0');
}

/** Date UTC → ISO AAAA-MM-JJ. */
function toIso(d: Date): string {
  return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
}

/** ISO → Date UTC (minuit). */
function fromIso(iso: string): Date {
  const m = ISO_RE.exec(iso);
  if (!m) return new Date(NaN);
  return new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
}

/** Année, mois (0 = janvier) et jour d'une date ISO. */
export function isoParts(iso: string): { annee: number; mois: number; jour: number } {
  const d = fromIso(iso);
  return { annee: d.getUTCFullYear(), mois: d.getUTCMonth(), jour: d.getUTCDate() };
}

/** Date ISO depuis année, mois (0 = janvier) et jour. */
export function isoFromParts(annee: number, mois: number, jour: number): string {
  return toIso(new Date(Date.UTC(annee, mois, jour)));
}

export function joursDansMois(annee: number, mois: number): number {
  return new Date(Date.UTC(annee, mois + 1, 0)).getUTCDate();
}

export function ajouterJours(iso: string, n: number): string {
  const d = fromIso(iso);
  d.setUTCDate(d.getUTCDate() + n);
  return toIso(d);
}

/** Change mois et/ou année en gardant le jour, ramené au dernier jour du mois si besoin. */
export function allerA(iso: string, annee: number, mois: number): string {
  const { jour } = isoParts(iso);
  const cible = new Date(Date.UTC(annee, mois, 1));
  const a = cible.getUTCFullYear();
  const m = cible.getUTCMonth();
  return isoFromParts(a, m, Math.min(jour, joursDansMois(a, m)));
}

/** Ajoute des mois en gardant le jour, ramené au dernier jour du mois (31/01 + 1 → 29/02). */
export function ajouterMois(iso: string, n: number): string {
  const { annee, mois } = isoParts(iso);
  return allerA(iso, annee, mois + n);
}

/** Rang du jour dans la semaine française : 0 = lundi … 6 = dimanche. */
export function rangJourSemaine(iso: string): number {
  return (fromIso(iso).getUTCDay() + 6) % 7;
}

/** Hors des bornes min / max (ISO : ordre lexicographique = ordre chronologique). */
export function horsBornes(iso: string, min?: string, max?: string): boolean {
  return (!!min && ISO_RE.test(min) && iso < min) || (!!max && ISO_RE.test(max) && iso > max);
}

/** Ramène une date dans [min, max]. */
export function borner(iso: string, min?: string, max?: string): string {
  if (min && ISO_RE.test(min) && iso < min) return min;
  if (max && ISO_RE.test(max) && iso > max) return max;
  return iso;
}

/**
 * Semaines (lundi → dimanche) affichées pour un mois : 4 à 6 lignes de 7 dates ISO ;
 * les jours des mois voisins complètent la première et la dernière semaine.
 */
export function semainesDuMois(annee: number, mois: number): string[][] {
  const premier = isoFromParts(annee, mois, 1);
  const dernier = isoFromParts(annee, mois, joursDansMois(annee, mois));
  let jour = ajouterJours(premier, -rangJourSemaine(premier));
  const semaines: string[][] = [];
  while (jour <= dernier) {
    const semaine: string[] = [];
    for (let i = 0; i < 7; i++) {
      semaine.push(jour);
      jour = ajouterJours(jour, 1);
    }
    semaines.push(semaine);
  }
  return semaines;
}
