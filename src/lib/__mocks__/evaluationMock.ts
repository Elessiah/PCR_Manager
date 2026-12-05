// Mock navigateur des évaluations des compétences et du logo de l'établissement (lot F) : mêmes
// règles et mêmes messages que src-tauri/src/commands/evaluation.rs et etablissement_logo.rs.

import type { Cotation, Evaluation, EvaluationResume, LogoEtablissement } from '../../types/domain';
import { isValidIsoDate } from '../dates';
import { COTATIONS, ITEMS_GRILLE } from '../evaluationGrille';

export const GRILLE_CODE = 'manipulateur_ci_v1';
export const DATE_PRISE = "Une évaluation de ce travailleur existe déjà à cette date : modifiez-la dans l'historique plutôt que d'en créer une nouvelle.";
const ENREGISTRER = "Impossible d'enregistrer l'évaluation";
const N_EXISTE_PLUS = "cette évaluation n'existe plus. Rechargez la page.";
export const PDF_BROUILLON = "Impossible d'exporter l'évaluation : c'est un brouillon. Terminez la grille (tous les items cotés) puis exportez-la.";
export const LOGO_MAX = 512 * 1024;
export const LOGO_TROP_GROS = 'Le logo est trop volumineux (512 Ko au plus). Choisissez une image plus légère.';
export const LOGO_INVALIDE = 'Le logo doit être une image PNG ou JPEG. Choisissez un autre fichier.';
export const LOGO_COTE_MAX = 4000;
export const LOGO_TROP_GRAND =
  "Le logo est trop grand (4000 × 4000 pixels au plus). Réduisez l'image puis choisissez-la à nouveau.";

export class EvaluationMockError extends Error {}
const fail = (m: string): never => {
  throw new EvaluationMockError(m);
};

/** valider_saisie : date ISO valide et pas future, items connus cotés une fois, grille complète
 *  sauf brouillon. Renvoie la date et les cotations dans l'ordre de la grille. */
export function validerSaisie(
  date: unknown,
  items: unknown,
  brouillon: boolean,
  today: string,
): { date: string; cotations: (Cotation | null)[] } {
  const d = typeof date === 'string' ? date.trim() : '';
  if (!d) fail("La date de l'évaluation est obligatoire.");
  if (!isValidIsoDate(d)) fail("La date de l'évaluation est invalide.");
  if (d > today) fail("La date de l'évaluation ne peut pas être dans le futur.");
  const cotations: (Cotation | null)[] = ITEMS_GRILLE.map(() => null);
  for (const s of (Array.isArray(items) ? items : []) as { code?: unknown; cotation?: unknown }[]) {
    const idx = ITEMS_GRILLE.findIndex((i) => i.code === s.code);
    if (idx < 0) fail("La grille a changé : rechargez la page puis saisissez de nouveau l'évaluation.");
    const c = typeof s.cotation === 'string' ? s.cotation.trim() : '';
    if (!(COTATIONS as readonly string[]).includes(c)) {
      fail(`Cotation invalide pour « ${ITEMS_GRILLE[idx].libelle} » : choisissez A, E, N ou NV.`);
    }
    if (cotations[idx]) fail(`L'item « ${ITEMS_GRILLE[idx].libelle} » est coté deux fois.`);
    cotations[idx] = c as Cotation;
  }
  const manquants = cotations.filter((c) => !c).length;
  if (manquants > 0 && !brouillon) {
    fail(`Cotez tous les items de la grille avant d'enregistrer (${manquants} item${manquants > 1 ? 's' : ''} sans cotation), ou enregistrez l'évaluation en brouillon.`);
  }
  return { date: d, cotations };
}

function items(cotations: (Cotation | null)[]): Evaluation['items'] {
  return ITEMS_GRILLE.flatMap((i, k) => {
    const c = cotations[k];
    return c ? [{ code: i.code, section: i.section, libelle: i.libelle, ordre: k + 1, cotation: c }] : [];
  });
}

const recentes = (a: Evaluation, b: Evaluation) => b.date_evaluation.localeCompare(a.date_evaluation) || b.id - a.id;

export function creerEvaluation(
  store: Evaluation[],
  args: { travailleurId: number; dateEvaluation: unknown; items: unknown; brouillon: boolean },
  ctx: { id: number; today: string; travailleurExiste: boolean },
): Evaluation {
  const { date, cotations } = validerSaisie(args.dateEvaluation, args.items, args.brouillon, ctx.today);
  if (!ctx.travailleurExiste) fail(`${ENREGISTRER} : le travailleur n'existe plus. Rechargez la page.`);
  if (store.some((e) => e.travailleur_id === args.travailleurId && e.date_evaluation === date)) fail(DATE_PRISE);
  const ev: Evaluation = {
    id: ctx.id,
    travailleur_id: args.travailleurId,
    date_evaluation: date,
    grille: GRILLE_CODE,
    brouillon: args.brouillon,
    created_at: new Date().toISOString(),
    items: items(cotations),
  };
  store.push(ev);
  return ev;
}

export function modifierEvaluation(
  store: Evaluation[],
  args: { id: number; dateEvaluation: unknown; items: unknown; brouillon: boolean },
  today: string,
): Evaluation {
  const { date, cotations } = validerSaisie(args.dateEvaluation, args.items, args.brouillon, today);
  const ev = store.find((e) => e.id === args.id);
  if (!ev) return fail(`${ENREGISTRER} : ${N_EXISTE_PLUS}`);
  if (store.some((e) => e.id !== ev.id && e.travailleur_id === ev.travailleur_id && e.date_evaluation === date)) fail(DATE_PRISE);
  Object.assign(ev, { date_evaluation: date, grille: GRILLE_CODE, brouillon: args.brouillon, items: items(cotations) });
  return ev;
}

export function supprimerEvaluation(store: Evaluation[], id: number): void {
  const idx = store.findIndex((e) => e.id === id);
  if (idx < 0) fail(`Impossible de supprimer l'évaluation : ${N_EXISTE_PLUS}`);
  store.splice(idx, 1);
}

export function listerEvaluations(store: readonly Evaluation[], travailleurId: number): Evaluation[] {
  return store.filter((e) => e.travailleur_id === travailleurId).sort(recentes);
}

/** Dernière évaluation terminée de chaque travailleur (brouillons exclus). */
export function dernieresEvaluations(store: readonly Evaluation[]): EvaluationResume[] {
  const parTravailleur = new Map<number, Evaluation>();
  [...store].filter((e) => !e.brouillon).sort(recentes).forEach((e) => {
    if (!parTravailleur.has(e.travailleur_id)) parTravailleur.set(e.travailleur_id, e);
  });
  return [...parTravailleur.values()]
    .sort((a, b) => a.travailleur_id - b.travailleur_id)
    .map((e) => ({
      travailleur_id: e.travailleur_id,
      evaluation_id: e.id,
      date_evaluation: e.date_evaluation,
      non_acquis: e.items.filter((i) => i.cotation !== 'A').map((i) => i.libelle),
    }));
}

/** evaluation_ok : vrai sans appareil ; sinon dernière évaluation terminée entièrement « A ». */
export function evaluationOk(store: readonly Evaluation[], travailleurId: number, aDesAppareils: boolean): boolean {
  if (!aDesAppareils) return true;
  const d = dernieresEvaluations(store).find((e) => e.travailleur_id === travailleurId);
  return !!d && d.non_acquis.length === 0;
}

export function verifierExportable(store: readonly Evaluation[], id: number): void {
  const ev = store.find((e) => e.id === id);
  if (!ev) fail("Impossible d'exporter l'évaluation : elle n'existe plus. Rechargez la page.");
  if (ev!.brouillon) fail(PDF_BROUILLON);
}

/** dimensions_image : (largeur, hauteur) lues dans l'en-tête PNG (IHDR) ou JPEG (SOF), sans décoder. */
export function dimensionsImage(bin: string, mime: 'image/png' | 'image/jpeg'): [number, number] | null {
  const o = (i: number) => (i < bin.length ? bin.charCodeAt(i) : NaN);
  const be16 = (i: number) => o(i) * 256 + o(i + 1);
  const be32 = (i: number) => be16(i) * 65536 + be16(i + 2);
  if (mime === 'image/png') {
    if (bin.slice(12, 16) !== 'IHDR' || bin.length < 24) return null;
    return [be32(16), be32(20)];
  }
  let i = 2;
  for (;;) {
    while (o(i) === 0xff && o(i + 1) === 0xff) i += 1;
    if (o(i) !== 0xff || Number.isNaN(o(i + 1))) return null;
    const m = o(i + 1);
    if ((m >= 0xd0 && m <= 0xd7) || m === 0x01) {
      i += 2;
    } else if (m === 0xd9 || m === 0xda) {
      return null;
    } else if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) {
      const h = be16(i + 5);
      const w = be16(i + 7);
      return Number.isNaN(h) || Number.isNaN(w) ? null : [w, h];
    } else {
      const len = be16(i + 2);
      if (Number.isNaN(len) || len < 2) return null;
      i += 2 + len;
    }
  }
}

/** logo_recu : base64 décodable, 512 Ko au plus, PNG ou JPEG reconnu au contenu, 4000 px de côté au plus. */
export function logoRecu(fileB64: unknown): LogoEtablissement {
  const b64 = typeof fileB64 === 'string' ? fileB64.trim() : '';
  if (b64.length > Math.ceil(LOGO_MAX / 3) * 4) fail(LOGO_TROP_GROS);
  let bin = '';
  try {
    bin = atob(b64);
  } catch {
    fail(LOGO_INVALIDE);
  }
  if (bin.length > LOGO_MAX) fail(LOGO_TROP_GROS);
  const mime = bin.startsWith('\x89PNG\r\n\x1a\n') ? 'image/png' : bin.startsWith('\xFF\xD8\xFF') ? 'image/jpeg' : null;
  if (!mime) return fail(LOGO_INVALIDE);
  const dims = dimensionsImage(bin, mime);
  if (!dims || dims[0] === 0 || dims[1] === 0) return fail(LOGO_INVALIDE);
  if (dims[0] > LOGO_COTE_MAX || dims[1] > LOGO_COTE_MAX) return fail(LOGO_TROP_GRAND);
  return { mime, base64: b64 };
}
