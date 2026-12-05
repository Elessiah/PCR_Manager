// Cycles de contrôles qualité (CQ) d'un appareil.
//
// Un CQ externe ouvre un cycle de 3 CQ internes (partiel +3 mois, complet +6,
// partiel +9) rattachés par `controle_externe_id`. Règles métier :
//  - cycle courant = CQ externe réalisé le plus récent (date de réalisation, à
//    défaut d'échéance, max, puis id max) ; à défaut, l'externe planifié le plus récent
//    + les internes qui pointent vers lui. Seul ce cycle compte dans les statuts,
//    compteurs et actions ;
//  - les cycles plus anciens forment l'historique (du plus récent au plus ancien) :
//    leurs internes non réalisés sont « clos », ou « manqués » si leur échéance était
//    déjà passée à la date du CQ externe suivant ;
//  - internes orphelins (`controle_externe_id` NULL ou externe disparu) : historique
//    seulement, jamais dans le statut.
// Pur calcul côté front : rien ne change dans le schéma ni le backend.

import type { ControleQualite } from '../types/domain';
import { addMonthsIso, jourIso } from './dates';

export type CqLike = Pick<ControleQualite, 'id' | 'type_' | 'statut' | 'date_echeance' | 'controle_externe_id'> & {
  date_realisation?: string | null;
};

export type CqEtatHistorique = 'realise' | 'manque' | 'clos';

export interface CqCycle<T extends CqLike> {
  externe: T;
  internes: T[];
}

/** `echeance` : échéance EN CHAÎNE (cf. `echeancesInternesEnChaine`), à défaut l'échéance
 *  enregistrée (internes détachés). */
export type CqInterneHistorique<T extends CqLike> = T & { etat: CqEtatHistorique; echeance: string };

export interface CqCycleHistorique<T extends CqLike> {
  externe: T;
  /** Date (ISO) du CQ externe qui a clos ce cycle. */
  closDate: string;
  internes: Array<CqInterneHistorique<T>>;
}

export interface CqCycles<T extends CqLike> {
  current: CqCycle<T> | null;
  history: Array<CqCycleHistorique<T>>;
  orphans: Array<CqInterneHistorique<T>>;
}

export function isInterne(c: Pick<ControleQualite, 'type_'>): boolean {
  return c.type_ === 'partiel_interne' || c.type_ === 'complet_interne';
}

/** Réalisé = statut « realise » OU date de réalisation saisie (même définition que le
 *  backend, macro `non_realise!` : d'anciennes lignes ont une date sans le statut). */
export function isRealise(c: Pick<ControleQualite, 'statut'> & { date_realisation?: string | null }): boolean {
  return c.statut === 'realise' || !dateVide(c.date_realisation);
}

/** Date de réalisation absente ou faite de blancs (même règle que le backend). */
export function dateVide(d: string | null | undefined): boolean {
  return !(d ?? '').trim();
}

/** Date de réalisation saisie (AAAA-MM-JJ), ou null si absente / faite de blancs. */
export function dateSaisie(d: string | null | undefined): string | null {
  return dateVide(d) ? null : d!.trim().slice(0, 10);
}

/** Observation posée par la migration 4 sur un interne « Réalisé » sans date repassé
 *  planifié (miroir de NOTE_ANCIEN_REALISE, Rust) : une consigne, pas un résultat. */
export const NOTE_ANCIEN_REALISE = 'Ancienne saisie « Réalisé » sans date de réalisation : saisir la date de réalisation.';

/** Observations enregistrées avec un statut : la consigne NOTE_ANCIEN_REALISE disparaît dès
 *  que le contrôle est « Réalisé » (miroir de observations_enregistrees, Rust). */
export function observationsEnregistrees(statut: string, observations: string | null): string | null {
  return statut === 'realise' && (observations ?? '').trim() === NOTE_ANCIEN_REALISE ? null : observations;
}

/** « Réalisé » sans date de réalisation (ancienne saisie, laissée telle quelle par la
 *  migration 4) : la PCR doit saisir la date. N'est jamais « en retard » ni compté dans les
 *  compteurs d'actions. */
export function dateACompleter(c: Pick<ControleQualite, 'statut'> & { date_realisation?: string | null }): boolean {
  return c.statut === 'realise' && dateVide(c.date_realisation);
}

/** Date de réalisation dans le futur (faute de frappe ou contrôle à venir ?) : à vérifier.
 *  `today` = date du jour ISO (AAAA-MM-JJ). */
export function dateAVerifier(c: { date_realisation?: string | null }, today: string): boolean {
  const d = dateSaisie(c.date_realisation);
  return !!d && d > today;
}

/** Contrôle renseigné : « réalisé par », organisme ou observations saisis. Un interne non
 *  réalisé mais renseigné (ligne héritée) est conservé, détaché, quand on supprime son CQ
 *  externe (même règle que supprimer_controle_qualite, Rust). */
export function aDesDonnees(c: { realise_par?: string | null; organisme?: string | null; observations?: string | null }): boolean {
  return [c.realise_par, c.organisme, c.observations].some(v => (v ?? '').trim() !== '');
}

/** Date effective d'un CQ externe : réalisation, à défaut échéance. */
export function externeDate(c: CqLike): string {
  return jourIso(dateVide(c.date_realisation) ? c.date_echeance : c.date_realisation);
}

/** Ordre « plus récent d'abord » des CQ externes : les réalisés d'abord (un externe se
 *  saisit réalisé ; un externe « planifié » est un reste de l'ancien formulaire libre et ne
 *  doit pas masquer l'externe réellement réalisé), puis date effective (réalisation, à
 *  défaut échéance) décroissante, puis id décroissant. */
function compareExterneDesc(a: CqLike, b: CqLike): number {
  return Number(isRealise(b)) - Number(isRealise(a))
    || externeDate(b).localeCompare(externeDate(a))
    || b.id - a.id;
}

function compareInterneAsc(a: CqLike, b: CqLike): number {
  return a.date_echeance.localeCompare(b.date_echeance) || a.id - b.id;
}

/** Pas (mois) entre deux contrôles de la chaîne CQ. */
export const CQ_PAS_MOIS = 3;

/**
 * Échéances EN CHAÎNE des internes d'un cycle (id → AAAA-MM-JJ) : chaque interne est dû
 * 3 mois après la réalisation du précédent (le 1ᵉʳ, 3 mois après le CQ externe). Un interne
 * non réalisé ne décale pas la référence : les suivants restent comptés depuis la dernière
 * réalisation (référence + 3 × k mois), sans dérive de fin de mois (30/11 → 28/02 → 30/05).
 * Source unique de la fiche, des actions, de la modale de saisie et de l'historique.
 */
export function echeancesInternesEnChaine<T extends CqLike>(cycle: CqCycle<T> | null | undefined): Map<number, string> {
  const out = new Map<number, string>();
  if (!cycle) return out;
  let reference = externeDate(cycle.externe);
  let pas = 1;
  for (const i of cycle.internes) {
    out.set(i.id, addMonthsIso(reference, CQ_PAS_MOIS * pas));
    const realise = dateSaisie(i.date_realisation);
    if (realise) {
      reference = realise;
      pas = 1;
    } else {
      pas += 1;
    }
  }
  return out;
}

/**
 * Découpe les CQ d'UN appareil en cycle courant, historique et orphelins.
 * L'ordre d'entrée est indifférent (le backend trie par id).
 */
export function splitCqCycles<T extends CqLike>(controles: T[]): CqCycles<T> {
  const externes = controles.filter(c => c.type_ === 'externe').sort(compareExterneDesc);
  const externeIds = new Set(externes.map(e => e.id));
  const internes = controles.filter(isInterne).sort(compareInterneAsc);

  const internesOf = (externeId: number) => internes.filter(i => i.controle_externe_id === externeId);

  const [latest, ...older] = externes;
  const current: CqCycle<T> | null = latest ? { externe: latest, internes: internesOf(latest.id) } : null;

  const history = older.map((externe, idx): CqCycleHistorique<T> => {
    // externes[idx] est le CQ externe immédiatement plus récent (celui qui a clos ce cycle).
    const closDate = externeDate(externes[idx]);
    const cycleInternes = internesOf(externe.id);
    const chaine = echeancesInternesEnChaine({ externe, internes: cycleInternes });
    return {
      externe,
      closDate,
      internes: cycleInternes.map((i) => {
        const echeance = chaine.get(i.id) ?? jourIso(i.date_echeance);
        return { ...i, echeance, etat: isRealise(i) ? 'realise' : echeance < closDate ? 'manque' : 'clos' };
      }),
    };
  });

  const orphans = internes
    .filter(i => i.controle_externe_id == null || !externeIds.has(i.controle_externe_id))
    .map(i => ({ ...i, echeance: jourIso(i.date_echeance), etat: (isRealise(i) ? 'realise' : 'clos') as CqEtatHistorique }));

  return { current, history, orphans };
}

/**
 * CQ d'UN appareil qui comptent pour les statuts / actions : l'externe du cycle courant
 * et ses internes. Les anciens cycles et les orphelins sont ignorés.
 */
export function currentCycleControles<T extends CqLike>(controlesDeLAppareil: T[]): T[] {
  const { current } = splitCqCycles(controlesDeLAppareil);
  return current ? [current.externe, ...current.internes] : [];
}

/**
 * Variante multi-appareils de `currentCycleControles` : filtre une liste contenant les CQ
 * de plusieurs appareils, en conservant l'ordre d'origine.
 */
export function filterCurrentCycles<T extends CqLike & Pick<ControleQualite, 'appareil_id'>>(controles: T[]): T[] {
  const byAppareil = new Map<number, T[]>();
  for (const c of controles) {
    const list = byAppareil.get(c.appareil_id);
    if (list) list.push(c);
    else byAppareil.set(c.appareil_id, [c]);
  }
  const kept = new Set<T>();
  for (const list of byAppareil.values()) currentCycleControles(list).forEach(c => kept.add(c));
  return controles.filter(c => kept.has(c));
}

/** CQ externe de référence : réalisé d'abord, puis date de réalisation (à défaut échéance) la plus récente, puis id. */
export function latestExterne<T extends CqLike>(controles: T[]): T | undefined {
  return controles.filter(c => c.type_ === 'externe').sort(compareExterneDesc)[0];
}

type ExterneDates = Pick<ControleQualite, 'date_echeance'> & { date_realisation?: string | null };
type InterneDates = Pick<ControleQualite, 'type_' | 'date_echeance'>;

/** Décalage brut en mois entre la date de l'externe et l'échéance d'un interne, ou null. */
export function cycleOffsetMonths(externe: ExterneDates, interne: Pick<ControleQualite, 'date_echeance'>): number | null {
  const [ey, em] = jourIso(dateVide(externe.date_realisation) ? externe.date_echeance : externe.date_realisation).slice(0, 7).split('-').map(Number);
  const [iy, im] = jourIso(interne.date_echeance).slice(0, 7).split('-').map(Number);
  if ([ey, em, iy, im].some(n => !Number.isFinite(n))) return null;
  const diff = (iy - ey) * 12 + (im - em);
  return diff > 0 ? diff : null;
}

/**
 * Jalon (3, 6 ou 9 mois) d'un interne DANS son cycle : complet = 6 mois ; partiel = 3 mois
 * s'il précède le complet du cycle, 9 mois sinon. Sans complet dans le cycle, on se repère
 * sur l'écart avec l'externe. null hors cycle (orphelin).
 */
export function cycleMilestoneMonths(
  interne: InterneDates,
  cycle: { externe?: ExterneDates | null; internes: InterneDates[] } | null | undefined,
): 3 | 6 | 9 | null {
  if (!cycle) return null;
  if (interne.type_ === 'complet_interne') return 6;
  const complet = cycle.internes.find(c => c.type_ === 'complet_interne');
  if (complet) return interne.date_echeance <= complet.date_echeance ? 3 : 9;
  const offset = cycle.externe ? cycleOffsetMonths(cycle.externe, interne) : null;
  if (offset == null) return null;
  return offset <= 6 ? 3 : 9;
}

/** Libellé d'un interne, ex. « Contrôle qualité partiel interne (9 mois) ». */
export function interneLabel(
  interne: InterneDates,
  cycle?: { externe?: ExterneDates | null; internes: InterneDates[] } | null,
): string {
  const base = interne.type_ === 'complet_interne' ? 'Contrôle qualité complet interne' : 'Contrôle qualité partiel interne';
  const months = cycleMilestoneMonths(interne, cycle);
  return months ? `${base} (${months} mois)` : base;
}

/**
 * Libellés des CQ des cycles courants (multi-appareils), pour le tableau de bord et la
 * page Actions : « Contrôle qualité externe » ou « … interne (3 | 6 | 9 mois) ».
 */
export function currentCycleLabels<T extends CqLike & Pick<ControleQualite, 'appareil_id'>>(controles: T[]): Map<number, string> {
  const byAppareil = new Map<number, T[]>();
  for (const c of controles) byAppareil.set(c.appareil_id, [...(byAppareil.get(c.appareil_id) ?? []), c]);
  const labels = new Map<number, string>();
  for (const list of byAppareil.values()) {
    const { current } = splitCqCycles(list);
    if (!current) continue;
    labels.set(current.externe.id, 'Contrôle qualité externe');
    for (const i of current.internes) labels.set(i.id, interneLabel(i, current));
  }
  return labels;
}
