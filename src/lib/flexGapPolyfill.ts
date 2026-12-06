// Repli pour `gap` sur les conteneurs flex, ignoré par le WebKit des Mac anciens.
//
// L'interface s'affiche dans le WebKit du système : sur macOS Catalina (Safari 13.1), `gap` ne
// s'applique qu'aux grilles, pas aux conteneurs flex (Safari 14.1+). Les classes Tailwind `gap-*`
// sur un `flex` y collent alors les éléments les uns aux autres. Ce repli n'est installé que si le
// navigateur ne gère pas `gap` en flex (détection réelle, voir `navigateurGereGapFlex`) : sur un
// WebKit récent ou Chromium, rien ne change.
//
// Principe : pour chaque conteneur flex qui a un écart, l'écart est reporté en marge sur ses
// éléments (marge avant l'élément, ou après l'élément qui précède un texte nu comme dans
// « <svg/> Libellé ») ; en cas de passage à la ligne, les lignes suivantes reçoivent l'écart
// vertical et leur premier élément perd sa marge latérale. Un élément qui a déjà sa propre marge
// de ce côté (ex. `ml-auto`) la garde : l'écart va alors sur l'élément qui le précède.

export type Ecarts = { colonne: number; ligne: number };
export type LireEcarts = (el: Element, style: CSSStyleDeclaration) => Ecarts;

/** Conteneurs susceptibles d'avoir un écart : classes Tailwind `gap-*` et notifications sonner. */
export const SELECTEUR_CONTENEURS = '[class*="gap-"], [data-sonner-toast], [data-sonner-toast] [data-content]';

const PROPRIETES = ['marginLeft', 'marginRight', 'marginTop', 'marginBottom'] as const;
type Propriete = (typeof PROPRIETES)[number];
type AvecStyle = Element & ElementCSSInlineStyle;

/** Marges posées par le repli : valeur en ligne d'origine et valeur posée. */
type Sauvegarde = { origine: string; posee: string };
const posees = new WeakMap<Element, Partial<Record<Propriete, Sauvegarde>>>();
/** Enfants modifiés au dernier passage, par conteneur (un enfant a pu être déplacé depuis). */
const modifies = new WeakMap<Element, AvecStyle[]>();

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
  const sauvegardes = posees.get(enfant) || {};
  const deja = sauvegardes[prop];
  sauvegardes[prop] = { origine: deja ? deja.origine : enfant.style[prop], posee: valeur };
  posees.set(enfant, sauvegardes);
  enfant.style[prop] = valeur;
  // Valeur relue : le navigateur la normalise (« 8px »), c'est elle qui sera comparée au retrait.
  (sauvegardes[prop] as Sauvegarde).posee = enfant.style[prop];
}

/** Remet la marge d'origine, sauf si la valeur en ligne a été changée entre-temps (par React). */
function retirer(enfant: AvecStyle, prop?: Propriete) {
  const sauvegardes = posees.get(enfant);
  if (!sauvegardes) return;
  for (const p of PROPRIETES) {
    const s = sauvegardes[p];
    if (!s || (prop !== undefined && p !== prop)) continue;
    if (enfant.style[p] === s.posee) enfant.style[p] = s.origine;
    delete sauvegardes[p];
  }
  if (Object.keys(sauvegardes).length === 0) posees.delete(enfant);
}

const LETTRES_COTE: Record<Propriete, string> = { marginLeft: 'xl', marginRight: 'xr', marginTop: 'yt', marginBottom: 'yb' };
const margeAuto = (prop: Propriete) => new RegExp(`(^|\\s)([^\\s:]+:)*-?m[${LETTRES_COTE[prop]}]?-auto(?=\\s|$)`);
const MARGE_AUTO: Record<Propriete, RegExp> = {
  marginLeft: margeAuto('marginLeft'),
  marginRight: margeAuto('marginRight'),
  marginTop: margeAuto('marginTop'),
  marginBottom: margeAuto('marginBottom'),
};

/** L'élément a déjà sa propre marge de ce côté : l'écart ne la remplace pas. */
function aSaPropreMarge(el: Element, prop: Propriete): boolean {
  if (MARGE_AUTO[prop].test(el.getAttribute('class') || '')) return true;
  const valeur = getComputedStyle(el)[prop] || '0px';
  return !/^-?[\d.]+px$/.test(valeur) || enPixels(valeur) !== 0;
}

function aUnStyle(el: Element): el is AvecStyle {
  return !!(el as Partial<AvecStyle>).style;
}

/** Éléments flex du conteneur : enfants dans le flux et textes nus (élément anonyme). */
type Item = { el: AvecStyle | null };

function itemsDuConteneur(conteneur: Element): { items: Item[]; enfants: AvecStyle[] } {
  const items: Item[] = [];
  const enfants: AvecStyle[] = [];
  let texteEnCours = false;
  for (let n = conteneur.firstChild; n; n = n.nextSibling) {
    if (n.nodeType === 3) {
      if (!texteEnCours && /\S/.test(n.nodeValue || '')) {
        items.push({ el: null });
        texteEnCours = true;
      }
      continue;
    }
    if (n.nodeType !== 1) continue;
    const el = n as Element;
    if (!aUnStyle(el)) continue;
    enfants.push(el);
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.display === 'contents') continue;
    if (style.position === 'absolute' || style.position === 'fixed') continue;
    items.push({ el });
    texteEnCours = false;
  }
  return { items, enfants };
}

/** Les deux boîtes sont-elles sur des lignes différentes (aucun recouvrement vertical) ? */
const autreLigne = (bande: { top: number; bottom: number }, r: { top: number; bottom: number }) =>
  r.top >= bande.bottom - 0.5 || r.bottom <= bande.top + 0.5;

/**
 * Reporte l'écart d'un conteneur flex sur les marges de ses éléments.
 * Renvoie `null` si le conteneur n'a rien à compenser, sinon s'il passe à la ligne.
 */
export function appliquerEcart(
  conteneur: Element,
  lireEcarts: LireEcarts = lireEcartsCalcules,
): { passeALaLigne: boolean } | null {
  // Repart des marges d'origine : classes, contenu ou enfants ont pu changer depuis le dernier passage.
  const precedents = modifies.get(conteneur);
  if (precedents) for (const enfant of precedents) retirer(enfant);
  modifies.delete(conteneur);

  const style = getComputedStyle(conteneur);
  if (style.display !== 'flex' && style.display !== 'inline-flex') return null;
  const { colonne, ligne } = lireEcarts(conteneur, style);
  if (colonne <= 0 && ligne <= 0) return null;

  const { items, enfants } = itemsDuConteneur(conteneur);
  for (const enfant of enfants) retirer(enfant);
  modifies.set(conteneur, enfants);

  const direction = style.flexDirection || 'row';
  const enColonne = direction.indexOf('column') === 0;
  const inverse = direction.indexOf('reverse') !== -1;
  const passeALaLigne = style.flexWrap === 'wrap' || style.flexWrap === 'wrap-reverse';
  const avant: Propriete = enColonne ? (inverse ? 'marginBottom' : 'marginTop') : (inverse ? 'marginRight' : 'marginLeft');
  const apres: Propriete = enColonne ? (inverse ? 'marginTop' : 'marginBottom') : (inverse ? 'marginLeft' : 'marginRight');
  const ecart = enColonne ? ligne : colonne;
  const valeur = `${ecart}px`;

  if (ecart > 0) {
    for (let i = 1; i < items.length; i++) {
      const courant = items[i].el;
      const precedent = items[i - 1].el;
      if (courant && !aSaPropreMarge(courant, avant)) poser(courant, avant, valeur);
      // Texte nu après un élément (« <svg/> Libellé ») ou élément qui a déjà sa marge (`ml-auto`) :
      // la marge va sur l'élément qui précède, l'espace reste réservé comme avec un vrai `gap`.
      else if (precedent && !aSaPropreMarge(precedent, apres)) poser(precedent, apres, valeur);
    }
  }

  // Passage à la ligne (rangées) : le premier élément d'une ligne perd sa marge latérale (s'il
  // reste bien en début de ligne sans elle), toute ligne suivante reçoit l'écart vertical.
  if (passeALaLigne && !enColonne) {
    const elements = items.map((it) => it.el).filter((el): el is AvecStyle => el !== null);
    const lignes: number[] = [];
    let bande = elements.length ? elements[0].getBoundingClientRect() : null;
    let numero = 0;
    lignes.push(0);
    for (let i = 1; i < elements.length && bande; i++) {
      const el = elements[i];
      let r = el.getBoundingClientRect();
      if (autreLigne(bande, r)) {
        const posee = posees.get(el)?.[avant];
        if (posee) {
          const anterieure = bande;
          retirer(el, avant);
          r = el.getBoundingClientRect();
          // Sans sa marge, l'élément remonterait sur la ligne précédente : un vrai `gap` l'aurait
          // laissé à la ligne, on garde donc la marge (léger décalage plutôt que chevauchement).
          if (!autreLigne(anterieure, r)) {
            poser(el, avant, valeur);
            r = el.getBoundingClientRect();
          }
        }
        numero++;
        bande = r;
      } else {
        bande = { top: Math.min(bande.top, r.top), bottom: Math.max(bande.bottom, r.bottom) } as DOMRect;
      }
      lignes.push(numero);
    }
    if (ligne > 0) {
      const vertical: Propriete = style.flexWrap === 'wrap-reverse' ? 'marginBottom' : 'marginTop';
      elements.forEach((el, i) => {
        if (lignes[i] > 0 && !aSaPropreMarge(el, vertical)) poser(el, vertical, `${ligne}px`);
      });
    }
  }
  return { passeALaLigne };
}

/** Retire toutes les marges posées sur les enfants d'un conteneur. */
export function retirerEcart(conteneur: Element): void {
  const precedents = modifies.get(conteneur);
  if (precedents) for (const enfant of precedents) retirer(enfant);
  modifies.delete(conteneur);
}

/** Applique le repli à tous les conteneurs concernés sous `racine`. */
export function appliquerPartout(racine: ParentNode, lireEcarts: LireEcarts = lireEcartsCalcules): void {
  const conteneurs = racine.querySelectorAll(SELECTEUR_CONTENEURS);
  for (let i = 0; i < conteneurs.length; i++) appliquerEcart(conteneurs[i], lireEcarts);
}

type ObservateurTaille = { observe(el: Element): void; unobserve(el: Element): void; disconnect(): void };

/**
 * Installe le repli : application immédiate, puis seulement sur les conteneurs touchés par chaque
 * changement du DOM (rendus React, fenêtres modales, notifications) ; tout est repris quand la
 * fenêtre change de taille. Renvoie la fonction de retrait (marges d'origine remises).
 * `lireEcarts` n'est remplaçable que pour les tests (simulation d'un WebKit sans gap flex).
 */
export function installerPolyfillGapFlex(
  doc: Document = document,
  lireEcarts: LireEcarts = lireEcartsCalcules,
): () => void {
  const win = doc.defaultView;
  /** Conteneurs dont des enfants portent des marges du repli. */
  const suivis = new Set<Element>();
  /** Conteneurs qui passent à la ligne : leur mise en page dépend de leur largeur. */
  const aLaLigne = new Set<Element>();
  const aTraiter = new Set<Element>();
  let toutReprendre = true;
  let enAttente = false;
  let actif = true;

  const RO = (win as (Window & { ResizeObserver?: new (cb: (e: { target: Element }[]) => void) => ObservateurTaille }) | null)
    ?.ResizeObserver;
  const tailles: ObservateurTaille | null = RO
    ? new RO((entrees) => {
      for (const e of entrees) aTraiter.add(e.target);
      planifier();
    })
    : null;

  const traiter = (el: Element) => {
    const resultat = appliquerEcart(el, lireEcarts);
    if (resultat) suivis.add(el);
    else suivis.delete(el);
    const wrap = !!resultat && resultat.passeALaLigne;
    if (wrap && !aLaLigne.has(el)) {
      aLaLigne.add(el);
      if (tailles) tailles.observe(el);
    } else if (!wrap && aLaLigne.has(el)) {
      aLaLigne.delete(el);
      if (tailles) tailles.unobserve(el);
    }
  };

  const passer = () => {
    enAttente = false;
    if (!actif) return;
    const conteneurs = new Set<Element>();
    if (toutReprendre) {
      const tous = doc.querySelectorAll(SELECTEUR_CONTENEURS);
      for (let i = 0; i < tous.length; i++) conteneurs.add(tous[i]);
      suivis.forEach((el) => conteneurs.add(el));
    } else {
      aTraiter.forEach((el) => {
        if (el.matches(SELECTEUR_CONTENEURS) || suivis.has(el)) conteneurs.add(el);
      });
      aLaLigne.forEach((el) => conteneurs.add(el));
    }
    toutReprendre = false;
    aTraiter.clear();
    conteneurs.forEach((el) => {
      if (el.isConnected) traiter(el);
      else {
        suivis.delete(el);
        if (aLaLigne.delete(el) && tailles) tailles.unobserve(el);
      }
    });
    // Nos propres écritures de style ne doivent pas relancer un passage.
    if (observateur) observateur.takeRecords();
  };

  function planifier() {
    if (enAttente || !actif) return;
    enAttente = true;
    if (win && typeof win.requestAnimationFrame === 'function') win.requestAnimationFrame(passer);
    else setTimeout(passer, 0);
  }

  const noter = (enregistrements: MutationRecord[]) => {
    for (const r of enregistrements) {
      const el = r.target.nodeType === 1 ? (r.target as Element) : r.target.parentElement;
      if (!el) continue;
      // L'élément lui-même et son parent (un enfant affiché / masqué change les éléments du parent).
      aTraiter.add(el);
      if (el.parentElement) aTraiter.add(el.parentElement);
      if (r.type === 'childList') {
        r.addedNodes.forEach((n) => {
          if (n.nodeType !== 1) return;
          aTraiter.add(n as Element);
          const dedans = (n as Element).querySelectorAll(SELECTEUR_CONTENEURS);
          for (let i = 0; i < dedans.length; i++) aTraiter.add(dedans[i]);
        });
      }
    }
    planifier();
  };
  const toutPlanifier = () => {
    toutReprendre = true;
    planifier();
  };

  const observateur = typeof MutationObserver === 'function' ? new MutationObserver(noter) : null;
  passer();
  if (observateur) {
    observateur.observe(doc.documentElement, { childList: true, subtree: true, characterData: true, attributes: true });
  }
  if (win) win.addEventListener('resize', toutPlanifier);
  // Les polices chargées après coup changent les largeurs, donc les passages à la ligne.
  const polices = (doc as Document & { fonts?: { ready?: Promise<unknown> } }).fonts;
  if (polices && polices.ready) polices.ready.then(toutPlanifier, () => undefined);

  return () => {
    actif = false;
    if (observateur) observateur.disconnect();
    if (tailles) tailles.disconnect();
    if (win) win.removeEventListener('resize', toutPlanifier);
    suivis.forEach(retirerEcart);
    suivis.clear();
    aLaLigne.clear();
  };
}
