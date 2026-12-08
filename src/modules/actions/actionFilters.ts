// Filtres de la page Actions (lot U) : deux dimensions combinables, statut ET catégorie.
//
// Le statut reprend les couleurs des badges (rouge en retard, orange à prévoir, neutre non
// renseigné). La catégorie est regroupée par domaine (Travailleurs, Appareils, Établissement) ;
// un domaine entier peut être choisi. Les filtres sont gardés dans l'adresse
// (`?statut=&categorie=`) ; une valeur inconnue est ignorée (filtre par défaut).

import type { StatusColor } from '../../lib/status';

export type ActionCategory =
  | 'verification'
  | 'controle'
  | 'formation'
  | 'visite_med'
  | 'dosimetrie'
  | 'formation_appareil'
  | 'evaluation'
  | 'etablissement'
  | 'rapport';

export type Domaine = 'travailleurs' | 'appareils' | 'etablissement';

export type StatutFiltre = 'tout' | 'en_retard' | 'a_prevoir' | 'non_renseigne';
/** « toutes », un domaine entier, ou une catégorie (« etablissement » : domaine et catégorie). */
export type CategorieFiltre = 'toutes' | Domaine | ActionCategory;

export interface Filtres {
  statut: StatutFiltre;
  categorie: CategorieFiltre;
}

export const FILTRES_PAR_DEFAUT: Filtres = { statut: 'tout', categorie: 'toutes' };

/** Domaine de chaque catégorie d'action. */
export const DOMAINE_DE: Record<ActionCategory, Domaine> = {
  formation: 'travailleurs',
  visite_med: 'travailleurs',
  dosimetrie: 'travailleurs',
  formation_appareil: 'travailleurs',
  evaluation: 'travailleurs',
  verification: 'appareils',
  controle: 'appareils',
  rapport: 'appareils',
  etablissement: 'etablissement',
};

export interface GroupeDomaine {
  domaine: Domaine;
  label: string;
  categories: { value: ActionCategory; label: string }[];
}

export const GROUPES_DOMAINES: GroupeDomaine[] = [
  {
    domaine: 'travailleurs',
    label: 'Travailleurs',
    categories: [
      { value: 'formation', label: 'Formation RP' },
      { value: 'visite_med', label: 'Visite médicale' },
      { value: 'dosimetrie', label: 'Dosimétrie' },
      { value: 'formation_appareil', label: 'Formation appareils' },
      { value: 'evaluation', label: 'Évaluations' },
    ],
  },
  {
    domaine: 'appareils',
    label: 'Appareils',
    categories: [
      { value: 'verification', label: 'Vérifications' },
      { value: 'controle', label: 'Contrôles qualité' },
      { value: 'rapport', label: 'Rapports' },
    ],
  },
  {
    domaine: 'etablissement',
    label: 'Établissement',
    categories: [{ value: 'etablissement', label: 'Établissement' }],
  },
];

export const LIBELLE_DOMAINE: Record<Domaine, string> = {
  travailleurs: 'Travailleurs',
  appareils: 'Appareils',
  etablissement: 'Établissement',
};

/** Couleur de la pastille de chaque domaine (variables CSS de `index.css`). */
export const COULEUR_DOMAINE: Record<Domaine, string> = {
  travailleurs: 'var(--dom-travailleurs)',
  appareils: 'var(--dom-appareils)',
  etablissement: 'var(--dom-etablissement)',
};

export const FILTRES_STATUT: { value: StatutFiltre; label: string; variant: 'danger' | 'warn' | 'neutral' | null }[] = [
  { value: 'tout', label: 'Tout', variant: null },
  { value: 'en_retard', label: 'En retard', variant: 'danger' },
  { value: 'a_prevoir', label: 'À prévoir', variant: 'warn' },
  { value: 'non_renseigne', label: 'Non renseigné', variant: 'neutral' },
];

const STATUTS = new Set<string>(FILTRES_STATUT.map((f) => f.value));
const CATEGORIES = new Set<string>(['toutes', 'travailleurs', 'appareils', ...Object.keys(DOMAINE_DE)]);

/** Anciennes valeurs (filtre unique d'avant le lot U, « À venir » qui filtrait « à prévoir »). */
// `Map` plutôt qu'un objet : « constructor », « __proto__ »… ne doivent rien renvoyer.
const ANCIENS_STATUTS = new Map<string, StatutFiltre>([['a_venir', 'a_prevoir']]);
const ANCIENNES_CATEGORIES = new Map<string, CategorieFiltre>([
  ['controles', 'controle'],
  ['verifications', 'verification'],
  ['rapports', 'rapport'],
  ['evaluations', 'evaluation'],
]);

/** Lit les filtres de l'adresse ; une valeur absente ou inconnue donne le filtre par défaut. */
export function lireFiltres(params: URLSearchParams): Filtres {
  const s = params.get('statut') ?? '';
  const c = params.get('categorie') ?? '';
  const statut = STATUTS.has(s) ? (s as StatutFiltre) : (ANCIENS_STATUTS.get(s) ?? FILTRES_PAR_DEFAUT.statut);
  const categorie = CATEGORIES.has(c) ? (c as CategorieFiltre) : (ANCIENNES_CATEGORIES.get(c) ?? FILTRES_PAR_DEFAUT.categorie);
  return { statut, categorie };
}

/**
 * Écrit les filtres dans l'adresse en gardant les autres paramètres ; les valeurs par défaut
 * sont retirées (adresse « /actions » sans filtre).
 */
export function ecrireFiltres(params: URLSearchParams, filtres: Filtres): URLSearchParams {
  const next = new URLSearchParams(params.toString());
  if (filtres.statut === FILTRES_PAR_DEFAUT.statut) next.delete('statut');
  else next.set('statut', filtres.statut);
  if (filtres.categorie === FILTRES_PAR_DEFAUT.categorie) next.delete('categorie');
  else next.set('categorie', filtres.categorie);
  return next;
}

/**
 * Adresse canonique : valeur ancienne (`a_venir`), inconnue ou en double réécrite. Renvoie `null`
 * si l'adresse est déjà canonique (rien à remplacer dans l'historique).
 */
export function adresseNormalisee(params: URLSearchParams): URLSearchParams | null {
  const next = ecrireFiltres(params, lireFiltres(params));
  return next.toString() === params.toString() ? null : next;
}

export function filtresActifs(filtres: Filtres): boolean {
  return filtres.statut !== FILTRES_PAR_DEFAUT.statut || filtres.categorie !== FILTRES_PAR_DEFAUT.categorie;
}

export function correspondStatut(statut: StatutFiltre, status: StatusColor): boolean {
  if (statut === 'tout') return true;
  if (statut === 'non_renseigne') return status === 'non_applicable';
  return status === statut;
}

export function correspondCategorie(categorie: CategorieFiltre, cat: ActionCategory): boolean {
  if (categorie === 'toutes') return true;
  if (categorie === 'travailleurs' || categorie === 'appareils') return DOMAINE_DE[cat] === categorie;
  return cat === categorie;
}

export interface ActionFiltrable {
  categorie: ActionCategory;
}

/**
 * Applique les deux filtres et calcule les compteurs : ceux du statut tiennent compte de la
 * catégorie choisie, ceux de la catégorie tiennent compte du statut choisi.
 */
export function appliquerFiltres<T extends ActionFiltrable>(
  actions: T[],
  filtres: Filtres,
  statusOf: (a: T) => StatusColor,
): {
  resultat: T[];
  compteStatut: Record<StatutFiltre, number>;
  compteCategorie: Record<CategorieFiltre, number>;
} {
  const compteStatut = { tout: 0, en_retard: 0, a_prevoir: 0, non_renseigne: 0 } as Record<StatutFiltre, number>;
  const compteCategorie = {} as Record<CategorieFiltre, number>;
  CATEGORIES.forEach((c) => {
    compteCategorie[c as CategorieFiltre] = 0;
  });
  const resultat: T[] = [];
  actions.forEach((a) => {
    const status = statusOf(a);
    const okStatut = correspondStatut(filtres.statut, status);
    const okCategorie = correspondCategorie(filtres.categorie, a.categorie);
    if (okCategorie) {
      FILTRES_STATUT.forEach((f) => {
        if (correspondStatut(f.value, status)) compteStatut[f.value] += 1;
      });
    }
    if (okStatut) {
      compteCategorie.toutes += 1;
      compteCategorie[a.categorie] += 1;
      const domaine = DOMAINE_DE[a.categorie];
      if (domaine !== a.categorie) compteCategorie[domaine] += 1;
    }
    if (okStatut && okCategorie) resultat.push(a);
  });
  return { resultat, compteStatut, compteCategorie };
}
