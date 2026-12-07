// Historique des contrôles des appareils (lot R) : entrées CQ, VT et maintenances de chaque
// appareil, de la plus récente à la plus ancienne, filtres par type et par période.
//
// Purement informatif : rien ici n'entre dans le statut d'un appareil. Les états des CQ
// viennent de `splitCqCycles` (réalisé / manqué / non réalisé de cycle clos), les libellés de
// `interneLabel`, le résumé des grilles de `resumeGrille` : mêmes règles que la fiche.
// Les contrôles à venir du cycle CQ en cours ne sont pas de l'historique (fiche et Actions).

import type {
  Appareil,
  ControleQualite,
  HistoriqueControles,
  MaintenancePreventive,
  Panne,
  VerificationTechnique,
  VtInterneGrille,
} from '../types/domain';
import { dateSaisie, echeancesInternesEnChaine, externeDate, interneLabel, isRealise, splitCqCycles, type CqEtatHistorique } from './cqCycles';
import { derniereVerification } from './appareilEcheances';
import { jourDeTri } from './deadlines';
import { formatDateFr, jourIso } from './dates';
import { resumeGrille, vtItemLibelle } from './vtInterne';

export type CategorieHistorique = 'cq' | 'vt' | 'maintenance';
export type SousTypeHistorique = 'cq_externe' | 'cq_interne' | 'vt_interne' | 'vt_externe' | 'panne' | 'preventive';
export type EntiteHistorique = 'controle_qualite' | 'verification' | 'panne' | 'preventive';

/** Résultat d'une entrée, rendu en pastille (même vocabulaire que la fiche). */
export type ResultatHistorique =
  | { kind: 'realise' }
  | { kind: 'manque'; echeance: string; closDate: string }
  | { kind: 'clos' }
  | { kind: 'ancien_non_realise' }
  | { kind: 'grille'; resume: string }
  | { kind: 'saisie_simple' }
  | { kind: 'maintenance' };

export interface ArHistorique {
  libelle: string;
  /** « fait le JJ/MM/AAAA », « non marqué fait » ou « clôturé par une … plus récente ». */
  etat: string;
}

export interface EntreeHistorique {
  /** Clé unique, ex. « cq-12 ». */
  cle: string;
  appareilId: number;
  categorie: CategorieHistorique;
  sousType: SousTypeHistorique;
  /** Jour de l'entrée (AAAA-MM-JJ) : réalisation, à défaut échéance ; '' si illisible. */
  date: string;
  /** Date telle qu'enregistrée, pour l'afficher même illisible. */
  dateBrute: string;
  annee: number | null;
  libelle: string;
  resultat: ResultatHistorique;
  /** Précision sur la date (« Date de réalisation non saisie… »), ou null. */
  noteDate: string | null;
  /** Intervenant, organisme (tels que saisis dans le contrôle). */
  intervenants: string;
  /** Texte saisi affiché à l'écran (constat, observations) ; jamais repris dans le PDF. */
  texte: string | null;
  /** Éléments « À réaliser » d'une grille VT interne. */
  ar: ArHistorique[];
  /** Entité qui porte le rapport PDF joint. */
  entite: EntiteHistorique;
  entiteId: number;
  grille: VtInterneGrille | null;
  /** CQ concerné (pastille « Date à compléter / à vérifier »). */
  controle: ControleQualite | null;
  /** Contexte d'un CQ (actions de l'onglet « Historique » de la fiche). */
  cq: ContexteCq | null;
  /** Lignes d'origine (lignes modifiables de l'onglet « Historique » de la fiche). */
  verification: VerificationTechnique | null;
  /** Dernière vérification de son type : ses éléments « À réaliser » restent ouverts. */
  derniereDeSonType: boolean;
  panne: Panne | null;
  preventive: MaintenancePreventive | null;
}

export interface ContexteCq {
  /** Cycle courant, cycle clos (historique) ou interne détaché (externe supprimé). */
  position: 'courant' | 'clos' | 'detache';
  /** Échéance montrée (chaîne CQ pour un interne de cycle, sinon enregistrée). */
  echeance: string;
  /** Date du CQ externe du cycle (interne), sinon null. */
  externeDate: string | null;
  /** Internes rattachés (CQ externe : conséquences de sa suppression). */
  internes: ControleQualite[];
  /** CQ externe courant : date de l'externe qui deviendrait la référence s'il est supprimé. */
  referenceSuivanteDate: string | null;
}

export const LIBELLES_SOUS_TYPE: Record<SousTypeHistorique, string> = {
  cq_externe: 'Contrôle qualité externe',
  cq_interne: 'Contrôle qualité interne',
  vt_interne: 'Vérification technique interne',
  vt_externe: 'Vérification technique externe',
  panne: 'Panne',
  preventive: 'Maintenance préventive',
};

/** Texte d'un résultat (PDF, lecteurs d'écran). */
export function texteResultat(r: ResultatHistorique): string {
  switch (r.kind) {
    case 'realise': return 'Réalisé';
    case 'manque': return 'Manqué';
    case 'clos': return 'Non réalisé (cycle clos)';
    case 'ancien_non_realise': return 'Non réalisé (ancienne saisie)';
    case 'grille': return `Grille : ${r.resume}`;
    case 'saisie_simple': return 'Saisie simple';
    case 'maintenance': return '';
  }
}

function anneeDe(jour: string): number | null {
  return jour ? Number(jour.slice(0, 4)) : null;
}

function intervenants(...valeurs: Array<string | null | undefined>): string {
  return valeurs.map(v => (v ?? '').trim()).filter(Boolean).join(' · ');
}

function base(appareilId: number, dateBrute: string): Pick<EntreeHistorique, 'appareilId' | 'date' | 'dateBrute' | 'annee'> {
  const date = jourDeTri(dateBrute);
  return { appareilId, date, dateBrute: (dateBrute ?? '').trim(), annee: anneeDe(date) };
}

const SANS_LIGNE = { verification: null, derniereDeSonType: false, panne: null, preventive: null };

function entreeCq(
  c: ControleQualite,
  libelle: string,
  resultat: ResultatHistorique,
  echeance: string,
  cq: Omit<ContexteCq, 'echeance'>,
): EntreeHistorique {
  const realise = dateSaisie(c.date_realisation);
  // Date entière (pas les 10 premiers caractères) : une date héritée avec heure reste lisible.
  const dateBrute = realise ? (c.date_realisation ?? '').trim() : echeance;
  return {
    cle: `cq-${c.id}`,
    ...base(c.appareil_id, dateBrute),
    categorie: 'cq',
    sousType: c.type_ === 'externe' ? 'cq_externe' : 'cq_interne',
    libelle,
    resultat,
    noteDate: resultat.kind === 'realise' && !realise
      ? `Date de réalisation non saisie : classé à l'échéance du ${formatDateFr(echeance)}`
      : resultat.kind !== 'realise'
      ? `Échéance du ${formatDateFr(echeance)}`
      : null,
    intervenants: intervenants(c.realise_par, c.organisme),
    texte: (c.observations ?? '').trim() || null,
    ar: [],
    entite: 'controle_qualite',
    entiteId: c.id,
    grille: null,
    controle: c,
    cq: { ...cq, echeance },
    ...SANS_LIGNE,
  };
}

const ETAT_CQ: Record<CqEtatHistorique, 'realise' | 'clos'> = { realise: 'realise', manque: 'clos', clos: 'clos' };

/** Entrées CQ d'UN appareil (cycle courant : seulement le réalisé). */
export function entreesCq(controles: ControleQualite[]): EntreeHistorique[] {
  const { current, history, orphans } = splitCqCycles(controles);
  const out: EntreeHistorique[] = [];
  const sansCycle = { externeDate: null, internes: [], referenceSuivanteDate: null };
  if (current) {
    const chaine = echeancesInternesEnChaine(current);
    const externeCourant = externeDate(current.externe);
    if (isRealise(current.externe)) {
      out.push(entreeCq(current.externe, 'Contrôle qualité externe', { kind: 'realise' }, jourIso(current.externe.date_echeance), {
        position: 'courant',
        externeDate: null,
        internes: current.internes,
        referenceSuivanteDate: history[0] ? externeDate(history[0].externe) : null,
      }));
    }
    for (const i of current.internes) {
      if (isRealise(i)) {
        out.push(entreeCq(i, interneLabel(i, current), { kind: 'realise' }, chaine.get(i.id) ?? jourIso(i.date_echeance), {
          ...sansCycle, position: 'courant', externeDate: externeCourant,
        }));
      }
    }
  }
  for (const cycle of history) {
    const e = cycle.externe;
    out.push(entreeCq(e, 'Contrôle qualité externe', isRealise(e) ? { kind: 'realise' } : { kind: 'ancien_non_realise' }, jourIso(e.date_echeance), {
      position: 'clos', externeDate: null, internes: cycle.internes, referenceSuivanteDate: null,
    }));
    for (const i of cycle.internes) {
      const resultat: ResultatHistorique = i.etat === 'manque'
        ? { kind: 'manque', echeance: i.echeance, closDate: cycle.closDate }
        : { kind: ETAT_CQ[i.etat] };
      out.push(entreeCq(i, interneLabel(i, cycle), resultat, i.echeance, { ...sansCycle, position: 'clos', externeDate: externeDate(e) }));
    }
  }
  for (const o of orphans) {
    out.push(entreeCq(o, `${interneLabel(o)} (détaché)`, { kind: o.etat === 'realise' ? 'realise' : 'clos' }, o.echeance, { ...sansCycle, position: 'detache' }));
  }
  return out;
}

/** Entrées VT d'UN appareil (éléments « À réaliser » comme sur la fiche). */
export function entreesVt(verifications: VerificationTechnique[], grilles: VtInterneGrille[]): EntreeHistorique[] {
  const derniereInterne = derniereVerification(verifications, 'annuelle_interne');
  const derniereExterne = derniereVerification(verifications, 'triennale_externe');
  const grilleDe = new Map(grilles.map(g => [g.verification_id, g]));
  return verifications.map((v): EntreeHistorique => {
    const grille = grilleDe.get(v.id) ?? null;
    const interne = v.type_ !== 'triennale_externe';
    return {
      cle: `vt-${v.id}`,
      ...base(v.appareil_id, v.date_realisation),
      categorie: 'vt',
      sousType: interne ? 'vt_interne' : 'vt_externe',
      libelle: LIBELLES_SOUS_TYPE[interne ? 'vt_interne' : 'vt_externe'],
      resultat: grille ? { kind: 'grille', resume: resumeGrille(grille) } : { kind: 'saisie_simple' },
      noteDate: null,
      // Intervenant de la grille, ou à défaut (champ vide) celui de la vérification.
      intervenants: intervenants((grille?.intervenant ?? '').trim() || v.realise_par, v.organisme),
      texte: (v.observations ?? '').trim() || null,
      ar: (grille?.items ?? []).filter(i => i.cotation === 'AR').map(i => ({
        libelle: vtItemLibelle(i.code),
        etat: i.ar_fait_le
          ? `fait le ${formatDateFr(i.ar_fait_le)}`
          : v.id === derniereInterne?.id ? 'non marqué fait' : 'clôturé par une vérification technique interne plus récente',
      })),
      entite: 'verification',
      entiteId: v.id,
      grille,
      controle: null,
      cq: null,
      verification: v,
      derniereDeSonType: v.id === (interne ? derniereInterne : derniereExterne)?.id,
      panne: null,
      preventive: null,
    };
  });
}

export function entreesMaintenances(pannes: Panne[], preventives: MaintenancePreventive[]): EntreeHistorique[] {
  const commun = {
    resultat: { kind: 'maintenance' } as ResultatHistorique,
    noteDate: null, ar: [], grille: null, controle: null, cq: null, verification: null, derniereDeSonType: false,
    categorie: 'maintenance' as const,
  };
  return [
    ...pannes.map((p): EntreeHistorique => ({
      ...commun,
      cle: `panne-${p.id}`,
      ...base(p.appareil_id, p.date_panne),
      sousType: 'panne',
      libelle: `Panne : ${p.type_panne}`,
      panne: p,
      preventive: null,
      intervenants: '',
      texte: (p.constat ?? '').trim() || null,
      entite: 'panne',
      entiteId: p.id,
    })),
    ...preventives.map((p): EntreeHistorique => ({
      ...commun,
      cle: `preventive-${p.id}`,
      ...base(p.appareil_id, p.date_maintenance),
      sousType: 'preventive',
      libelle: 'Maintenance préventive',
      panne: null,
      preventive: p,
      intervenants: intervenants(p.intervenant),
      texte: (p.constat ?? '').trim() || null,
      entite: 'preventive',
      entiteId: p.id,
    })),
  ];
}

/** Plus récente d'abord (date illisible en dernier), puis clé stable. */
export function compareEntrees(a: EntreeHistorique, b: EntreeHistorique): number {
  if (a.date !== b.date) {
    if (!a.date) return 1;
    if (!b.date) return -1;
    return b.date.localeCompare(a.date);
  }
  return b.entiteId - a.entiteId || a.cle.localeCompare(b.cle);
}

export interface SectionHistorique {
  appareil: Appareil;
  entrees: EntreeHistorique[];
}

/** Ordre des appareils de l'historique : désignation (français, sans casse ni accent), puis id. */
export function compareDesignation(a: Pick<Appareil, 'id' | 'designation'>, b: Pick<Appareil, 'id' | 'designation'>): number {
  return a.designation.localeCompare(b.designation, 'fr', { sensitivity: 'base' }) || a.id - b.id;
}

/** Une section par appareil (désignation, voir `compareDesignation`), entrées triées. */
export function sectionsHistorique(h: HistoriqueControles): SectionHistorique[] {
  const par = <T extends { appareil_id: number }>(liste: T[]) => {
    const m = new Map<number, T[]>();
    for (const x of liste) {
      const l = m.get(x.appareil_id);
      if (l) l.push(x);
      else m.set(x.appareil_id, [x]);
    }
    return m;
  };
  const cq = par(h.controles);
  const vt = par(h.verifications);
  const gr = par(h.grilles);
  const pa = par(h.pannes);
  const pr = par(h.preventives);
  // Ordre alphabétique français (accents compris : « Échographe » entre D et F, alors que
  // COLLATE NOCASE de SQLite ne replie que l'ASCII), puis id : même ordre avec le mock.
  const appareils = [...h.appareils].sort((a, b) => compareDesignation(a, b));
  return appareils.map(appareil => ({
    appareil,
    entrees: [
      ...entreesCq(cq.get(appareil.id) ?? []),
      ...entreesVt(vt.get(appareil.id) ?? [], gr.get(appareil.id) ?? []),
      ...entreesMaintenances(pa.get(appareil.id) ?? [], pr.get(appareil.id) ?? []),
    ].sort(compareEntrees),
  }));
}

// ── Filtres ──────────────────────────────────────────────────────────────────

export type FiltreType = 'tous' | CategorieHistorique | SousTypeHistorique;

export const OPTIONS_TYPE: ReadonlyArray<{ groupe: string | null; options: ReadonlyArray<{ value: FiltreType; label: string }> }> = [
  { groupe: null, options: [{ value: 'tous', label: 'Tous les types' }] },
  { groupe: 'Contrôles qualité', options: [
    { value: 'cq', label: 'Tous les contrôles qualité' },
    { value: 'cq_externe', label: 'Contrôles qualité externes' },
    { value: 'cq_interne', label: 'Contrôles qualité internes' },
  ] },
  { groupe: 'Vérifications techniques', options: [
    { value: 'vt', label: 'Toutes les vérifications techniques' },
    { value: 'vt_interne', label: 'Vérifications techniques internes' },
    { value: 'vt_externe', label: 'Vérifications techniques externes' },
  ] },
  { groupe: 'Maintenances', options: [
    { value: 'maintenance', label: 'Toutes les maintenances' },
    { value: 'panne', label: 'Pannes' },
    { value: 'preventive', label: 'Maintenances préventives' },
  ] },
];

export function libelleFiltreType(t: FiltreType): string {
  for (const g of OPTIONS_TYPE) for (const o of g.options) if (o.value === t) return o.label;
  return 'Tous les types';
}

export function estFiltreType(v: string | null): v is FiltreType {
  return OPTIONS_TYPE.some(g => g.options.some(o => o.value === v));
}

export interface FiltresHistorique {
  type: FiltreType;
  /** Années incluses ; null = sans borne. */
  anneeMin: number | null;
  anneeMax: number | null;
}

export const FILTRES_PAR_DEFAUT: FiltresHistorique = { type: 'tous', anneeMin: null, anneeMax: null };

export function correspond(e: EntreeHistorique, f: FiltresHistorique): boolean {
  if (f.type !== 'tous' && f.type !== e.categorie && f.type !== e.sousType) return false;
  if (f.anneeMin === null && f.anneeMax === null) return true;
  if (e.annee === null) return false;
  if (f.anneeMin !== null && e.annee < f.anneeMin) return false;
  if (f.anneeMax !== null && e.annee > f.anneeMax) return false;
  return true;
}

/** Sections filtrées ; un appareil sans entrée correspondante disparaît (sauf sans filtre). */
/** Établissement commun aux sections exportées en PDF, ou null (aucune section, ou plusieurs
 *  établissements : l'en-tête reste alors générique, jamais le nom d'un autre établissement que
 *  celui des lignes du PDF). */
export function etablissementUnique(sections: SectionHistorique[]): number | null {
  const ids = new Set(sections.map(s => s.appareil.etablissement_id));
  return ids.size === 1 ? sections[0].appareil.etablissement_id : null;
}

export function filtrerSections(sections: SectionHistorique[], f: FiltresHistorique): SectionHistorique[] {
  const sansFiltre = f.type === 'tous' && f.anneeMin === null && f.anneeMax === null;
  return sections
    .map(s => ({ appareil: s.appareil, entrees: sansFiltre ? s.entrees : s.entrees.filter(e => correspond(e, f)) }))
    .filter(s => sansFiltre || s.entrees.length > 0);
}

/** Années présentes (décroissantes). */
export function anneesDisponibles(sections: SectionHistorique[]): number[] {
  const set = new Set<number>();
  for (const s of sections) for (const e of s.entrees) if (e.annee !== null) set.add(e.annee);
  return Array.from(set).sort((a, b) => b - a);
}

export interface ComptesHistorique { cq: number; vt: number; maintenance: number }

export function comptes(entrees: EntreeHistorique[]): ComptesHistorique {
  const c: ComptesHistorique = { cq: 0, vt: 0, maintenance: 0 };
  for (const e of entrees) c[e.categorie] += 1;
  return c;
}

/** « 3 CQ · 2 VT · 1 maintenance » (catégories vides omises), ou « Aucune entrée ». */
export function texteComptes(c: ComptesHistorique): string {
  const parts = [
    c.cq > 0 && `${c.cq} CQ`,
    c.vt > 0 && `${c.vt} VT`,
    c.maintenance > 0 && `${c.maintenance} ${c.maintenance > 1 ? 'maintenances' : 'maintenance'}`,
  ].filter(Boolean);
  return parts.length ? parts.join(' · ') : 'Aucune entrée';
}

/** Version lue par les lecteurs d'écran (sans abréviation). */
export function texteComptesLong(c: ComptesHistorique): string {
  const p = (n: number, s: string, pl: string) => `${n} ${n > 1 ? pl : s}`;
  const parts = [
    c.cq > 0 && p(c.cq, 'contrôle qualité', 'contrôles qualité'),
    c.vt > 0 && p(c.vt, 'vérification technique', 'vérifications techniques'),
    c.maintenance > 0 && p(c.maintenance, 'maintenance', 'maintenances'),
  ].filter(Boolean);
  return parts.length ? parts.join(', ') : 'aucune entrée';
}

/** Entrées regroupées par année, dans l'ordre (plus récente d'abord ; illisibles à la fin). */
export function parAnnee(entrees: EntreeHistorique[]): Array<{ annee: number | null; entrees: EntreeHistorique[] }> {
  const out: Array<{ annee: number | null; entrees: EntreeHistorique[] }> = [];
  for (const e of entrees) {
    const dernier = out[out.length - 1];
    if (dernier && dernier.annee === e.annee) dernier.entrees.push(e);
    else out.push({ annee: e.annee, entrees: [e] });
  }
  return out;
}

/** Texte de la période choisie (« de 2020 à 2026 », « depuis 2022 », « toutes les années »). */
export function textePeriode(f: Pick<FiltresHistorique, 'anneeMin' | 'anneeMax'>): string {
  if (f.anneeMin !== null && f.anneeMax !== null) return f.anneeMin === f.anneeMax ? `année ${f.anneeMin}` : `de ${f.anneeMin} à ${f.anneeMax}`;
  if (f.anneeMin !== null) return `depuis ${f.anneeMin}`;
  if (f.anneeMax !== null) return `jusqu'à ${f.anneeMax}`;
  return 'toutes les années';
}
