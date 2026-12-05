// Repli pour `gap` sur les conteneurs flex, ignoré par le WebKit des Mac anciens.
//
// L'interface s'affiche dans le WebKit du système : sur macOS Catalina (Safari 13.1), `gap` ne
// s'applique qu'aux grilles, pas aux conteneurs flex (Safari 14.1+). Les classes Tailwind `gap-*`
// sur un `flex` y collent alors les éléments les uns aux autres. Ce repli n'est installé que si le
// navigateur ne gère pas `gap` en flex (détection réelle, voir `navigateurGereGapFlex`) : sur un
// WebKit récent ou Chromium, rien ne change.
//
// Principe : pour chaque conteneur flex qui a un écart, l'écart est reporté en marge sur ses
// enfants (marge gauche en ligne, marge haute en colonne, les deux quand les éléments passent à la
// ligne). Un enfant qui a déjà sa propre marge de ce côté (ex. `ml-auto`) est laissé tel quel.

export type Ecarts = { colonne: number; ligne: number };
export type LireEcarts = (el: Element, style: CSSStyleDeclaration) => Ecarts;

/** Conteneurs susceptibles d'avoir un écart : classes Tailwind `gap-*` et notifications sonner. */
export const SELECTEUR_CONTENEURS = '[class*="gap-"], [data-sonner-toast], [data-sonner-toast] [data-content]';

const PROPRIETES = ['marginLeft', 'marginRight', 'marginTop', 'marginBottom'] as const;
type Propriete = (typeof PROPRIETES)[number];
type AvecStyle = Element & ElementCSSInlineStyle;

/** Marges posées par le repli : valeur en ligne d'origine, pour pouvoir la remettre. */
const posees = new WeakMap<Element, Partial<Record<Propriete, string>>>();

/** Vrai si le navigateur applique `gap` aux conteneurs flex (Safari 14.1+, Chromium 84+). */
export function navigateurGereGapFlex(doc: Document = document): boolean {
  const boite = doc.createElement('div');
  boite.style.cssText = 'display:flex;flex-direction:column;row-gap:1px;position:absolute;visibility:hidden';
  boite.appendChild(doc.createElement('div'));
  boite.appendChild(doc.createElement('div'));
  (doc.body || doc.documentElement).appendChild(boite);
  const gere = boite.scrollHeight === 1;
  if (boite.parentNode) boite.parentNode.removeChild(boite);
  return gere;
}

function enPixels(valeur: string | null | undefined): number {
  const n = parseFloat(valeur || '');
  return isFinite(n) ? n : 0;
}

export const lireEcartsCalcules: LireEcarts = (_el, style) => ({
  colonne: enPixels(style.columnGap),
  ligne: enPixels(style.rowGap),
});

function poser(enfant: AvecStyle, prop: Propriete, valeur: string) {
  const origines = posees.get(enfant) || {};
  if (!(prop in origines)) origines[prop] = enfant.style[prop];
  posees.set(enfant, origines);
  enfant.style[prop] = valeur;
}

function retirer(enfant: AvecStyle, prop?: Propriete) {
  const origines = posees.get(enfant);
  if (!origines) return;
  for (const p of PROPRIETES) {
    if ((prop === undefined || p === prop) && p in origines) {
      enfant.style[p] = origines[p] as string;
      delete origines[p];
    }
  }
  if (Object.keys(origines).length === 0) posees.delete(enfant);
}

const MARGE_AUTO = /(^|\s)-?m[xytblr]?-auto(\s|$)/;

/** L'enfant a déjà sa propre marge de ce côté : l'écart ne la remplace pas. */
function aSaPropreMarge(enfant: Element, prop: Propriete): boolean {
  if (MARGE_AUTO.test(enfant.getAttribute('class') || '')) return true;
  const valeur = getComputedStyle(enfant)[prop] || '0px';
  return !/^-?[\d.]+px$/.test(valeur) || enPixels(valeur) !== 0;
}

function aUnStyle(el: Element): el is AvecStyle {
  return !!(el as Partial<AvecStyle>).style;
}

function enfantsAvecStyle(conteneur: Element): AvecStyle[] {
  const enfants: AvecStyle[] = [];
  for (let i = 0; i < conteneur.children.length; i++) {
    const enfant = conteneur.children[i];
    if (aUnStyle(enfant)) enfants.push(enfant);
  }
  return enfants;
}

function dansLeFlux(enfant: Element): boolean {
  const style = getComputedStyle(enfant);
  return style.display !== 'none' && style.display !== 'contents'
    && style.position !== 'absolute' && style.position !== 'fixed';
}

/** Reporte l'écart d'un conteneur flex sur les marges de ses enfants. */
export function appliquerEcart(conteneur: Element, lireEcarts: LireEcarts = lireEcartsCalcules): void {
  const tous = enfantsAvecStyle(conteneur);
  // Repart des marges d'origine : les classes ou le contenu ont pu changer depuis le dernier passage.
  for (const enfant of tous) retirer(enfant);

  const style = getComputedStyle(conteneur);
  if (style.display !== 'flex' && style.display !== 'inline-flex') return;
  const { colonne, ligne } = lireEcarts(conteneur, style);
  if (colonne <= 0 && ligne <= 0) return;

  const direction = style.flexDirection || 'row';
  const enColonne = direction.indexOf('column') === 0;
  const inverse = direction.indexOf('reverse') !== -1;
  const passeALaLigne = style.flexWrap === 'wrap' || style.flexWrap === 'wrap-reverse';
  const enfants = tous.filter(dansLeFlux);

  const propPrincipale: Propriete = enColonne
    ? (inverse ? 'marginBottom' : 'marginTop')
    : (inverse ? 'marginRight' : 'marginLeft');
  const ecartPrincipal = enColonne ? ligne : colonne;
  if (ecartPrincipal > 0) {
    for (let i = 1; i < enfants.length; i++) {
      if (!aSaPropreMarge(enfants[i], propPrincipale)) poser(enfants[i], propPrincipale, `${ecartPrincipal}px`);
    }
  }

  // Passage à la ligne (rangées seulement) : un élément qui commence une nouvelle ligne perd sa
  // marge latérale et reçoit l'écart vertical.
  if (passeALaLigne && !enColonne && ligne > 0 && enfants.length > 1) {
    let basLigne = enfants[0].getBoundingClientRect().bottom;
    for (let i = 1; i < enfants.length; i++) {
      const boite = enfants[i].getBoundingClientRect();
      if (boite.top >= basLigne - 0.5 && boite.bottom > basLigne) {
        retirer(enfants[i], propPrincipale);
        if (!aSaPropreMarge(enfants[i], 'marginTop')) poser(enfants[i], 'marginTop', `${ligne}px`);
        basLigne = enfants[i].getBoundingClientRect().bottom;
      } else {
        basLigne = Math.max(basLigne, boite.bottom);
      }
    }
  }
}

/** Applique le repli à tous les conteneurs concernés sous `racine`. */
export function appliquerPartout(racine: ParentNode, lireEcarts: LireEcarts = lireEcartsCalcules): void {
  const conteneurs = racine.querySelectorAll(SELECTEUR_CONTENEURS);
  for (let i = 0; i < conteneurs.length; i++) appliquerEcart(conteneurs[i], lireEcarts);
}

/**
 * Installe le repli : application immédiate puis à chaque changement du DOM (rendus React,
 * fenêtres modales, notifications) et de taille de fenêtre. Renvoie la fonction de retrait.
 * `lireEcarts` n'est remplaçable que pour les tests (simulation d'un WebKit sans gap flex).
 */
export function installerPolyfillGapFlex(
  doc: Document = document,
  lireEcarts: LireEcarts = lireEcartsCalcules,
): () => void {
  const win = doc.defaultView;
  let enAttente = false;
  let actif = true;

  // Nos propres changements de style ne relancent pas l'observateur (attribut `style` non suivi).
  const passer = () => {
    enAttente = false;
    if (actif) appliquerPartout(doc, lireEcarts);
  };
  const planifier = () => {
    if (enAttente || !actif) return;
    enAttente = true;
    if (win && typeof win.requestAnimationFrame === 'function') win.requestAnimationFrame(passer);
    else setTimeout(passer, 0);
  };

  passer();
  const observateur = typeof MutationObserver === 'function' ? new MutationObserver(planifier) : null;
  if (observateur) {
    observateur.observe(doc.documentElement, {
      childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['class', 'hidden'],
    });
  }
  if (win) win.addEventListener('resize', planifier);
  // Les polices chargées après coup changent les largeurs, donc les passages à la ligne.
  const polices = (doc as Document & { fonts?: { ready?: Promise<unknown> } }).fonts;
  if (polices && polices.ready) polices.ready.then(planifier, () => undefined);

  return () => {
    actif = false;
    if (observateur) observateur.disconnect();
    if (win) win.removeEventListener('resize', planifier);
  };
}
