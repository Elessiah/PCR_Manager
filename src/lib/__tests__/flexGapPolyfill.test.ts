// Repli `gap` flex pour le WebKit de macOS Catalina (Safari 13.1) : jsdom ne calcule pas la mise
// en page ni `column-gap`/`row-gap`, les écarts sont donc fournis par `lireEcarts` et les
// positions (passage à la ligne) simulées.
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  appliquerEcart,
  appliquerPartout,
  installerPolyfillGapFlex,
  navigateurGereGapFlex,
  type LireEcarts,
} from '../flexGapPolyfill';

const ecarts = (colonne: number, ligne: number): LireEcarts => () => ({ colonne, ligne });

function conteneur(style: string, enfants: string[], classe = 'gap-2'): HTMLDivElement {
  const div = document.createElement('div');
  div.className = classe;
  div.setAttribute('style', style);
  div.innerHTML = enfants.join('');
  document.body.appendChild(div);
  return div;
}

const enfant = (div: Element, i: number) => div.children[i] as HTMLElement;
const marges = (el: Element) => {
  const s = (el as HTMLElement).style;
  return [s.marginLeft, s.marginRight, s.marginTop, s.marginBottom];
};

/** Positions simulées : `haut(el)` donne le haut de la boîte (hauteur 20). */
function positions(div: Element, haut: (el: HTMLElement, i: number) => number) {
  Array.from(div.children).forEach((el, i) => {
    vi.spyOn(el, 'getBoundingClientRect').mockImplementation(() => {
      const top = haut(el as HTMLElement, i);
      return { top, bottom: top + 20, left: 0, right: 0, width: 0, height: 20, x: 0, y: top, toJSON: () => ({}) };
    });
  });
}

afterEach(() => {
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});

describe('appliquerEcart', () => {
  it('rangée : marge gauche sur chaque élément sauf le premier (SVG compris)', () => {
    const div = conteneur('display:flex', ['<span>a</span>', '<span>b</span>', '<svg></svg>']);
    appliquerEcart(div, ecarts(8, 8));
    expect(marges(enfant(div, 0))).toEqual(['', '', '', '']);
    expect(enfant(div, 1).style.marginLeft).toBe('8px');
    expect((div.children[2] as unknown as SVGElement).style.marginLeft).toBe('8px');
  });

  it('texte nu après une icône (« <svg/> Libellé ») : marge droite sur l\'icône', () => {
    const bouton = conteneur('display:inline-flex', ['<svg></svg>', ' Choisir un logo']);
    appliquerEcart(bouton, ecarts(6, 0));
    expect((bouton.children[0] as unknown as SVGElement).style.marginRight).toBe('6px');

    const pastille = conteneur('display:inline-flex', ['Statut ', '<span>•</span>', ' fin']);
    appliquerEcart(pastille, ecarts(4, 0));
    expect(marges(enfant(pastille, 0))).toEqual(['4px', '4px', '', '']);

    // Espaces seuls : pas un élément flex.
    const blancs = conteneur('display:flex', ['<b>a</b>', '  \n ', '<b>b</b>']);
    appliquerEcart(blancs, ecarts(5, 0));
    expect(marges(enfant(blancs, 0))).toEqual(['', '', '', '']);
    expect(enfant(blancs, 1).style.marginLeft).toBe('5px');
  });

  it('colonne : marge haute, rangée inversée : marge droite, colonne inversée : marge basse', () => {
    const col = conteneur('display:flex;flex-direction:column', ['<p>a</p>', '<p>b</p>']);
    const rr = conteneur('display:inline-flex;flex-direction:row-reverse', ['<p>a</p>', '<p>b</p>']);
    const cr = conteneur('display:flex;flex-direction:column-reverse', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(col, ecarts(4, 12));
    appliquerEcart(rr, ecarts(4, 12));
    appliquerEcart(cr, ecarts(4, 12));
    expect(marges(enfant(col, 1))).toEqual(['', '', '12px', '']);
    expect(marges(enfant(rr, 1))).toEqual(['', '4px', '', '']);
    expect(marges(enfant(cr, 1))).toEqual(['', '', '', '12px']);
  });

  it('ignore les enfants hors du flux et ne compte pas un premier enfant masqué', () => {
    const div = conteneur('display:flex', [
      '<span style="display:none">x</span>',
      '<span>a</span>',
      '<span style="position:absolute">abs</span>',
      '<span>b</span>',
    ]);
    appliquerEcart(div, ecarts(6, 0));
    expect(marges(enfant(div, 0))).toEqual(['', '', '', '']);
    expect(marges(enfant(div, 1))).toEqual(['', '', '', '']);
    expect(marges(enfant(div, 2))).toEqual(['', '', '', '']);
    expect(enfant(div, 3).style.marginLeft).toBe('6px');
  });

  it("garde la marge propre d'un élément, côté par côté, et reporte l'écart sur le précédent", () => {
    const div = conteneur('display:flex', [
      '<span>a</span>',
      '<span class="ml-auto">b</span>',
      '<span style="margin-left:3px">c</span>',
      '<span class="md:ml-auto">d</span>',
      '<span class="mt-auto">e</span>',
    ]);
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('');
    expect(enfant(div, 2).style.marginLeft).toBe('3px');
    expect(enfant(div, 3).style.marginLeft).toBe('');
    // L'écart reste réservé : marge droite sur l'élément qui précède.
    expect(enfant(div, 0).style.marginRight).toBe('8px');
    expect(enfant(div, 1).style.marginRight).toBe('8px');
    expect(enfant(div, 2).style.marginRight).toBe('8px');
    // `mt-auto` ne concerne pas la marge gauche.
    expect(enfant(div, 4).style.marginLeft).toBe('8px');

    const col = conteneur('display:flex;flex-direction:column', ['<p>a</p>', '<p class="mx-auto">b</p>']);
    appliquerEcart(col, ecarts(0, 10));
    expect(enfant(col, 1).style.marginTop).toBe('10px');
  });

  it("ne fait rien hors flex ou sans écart, et retire ses marges quand le conteneur ne l'est plus", () => {
    const grille = conteneur('display:grid', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(grille, ecarts(8, 8));
    expect(marges(enfant(grille, 1))).toEqual(['', '', '', '']);

    const sansEcart = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    expect(appliquerEcart(sansEcart, ecarts(0, 0))).toBeNull();
    expect(marges(enfant(sansEcart, 1))).toEqual(['', '', '', '']);

    const div = conteneur('display:flex', ['<p>a</p>', '<p style="margin-top:2px">b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('8px');
    div.style.display = 'block';
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('');
    expect(enfant(div, 1).style.marginTop).toBe('2px');
  });

  it("un enfant sorti du conteneur perd sa marge au passage suivant", () => {
    const div = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    const sorti = enfant(div, 1);
    document.body.appendChild(sorti);
    appliquerEcart(div, ecarts(8, 0));
    expect(sorti.style.marginLeft).toBe('');
  });

  it('une marge changée entre-temps en ligne (par React) est conservée', () => {
    const div = conteneur('display:flex', ['<p>a</p>', '<p style="margin-left:0px">b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('8px');
    enfant(div, 1).style.marginLeft = '24px';
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('24px');
  });

  it('passage à la ligne : lignes suivantes sans marge gauche en début, écart vertical sur toute la ligne', () => {
    const div = conteneur('display:flex;flex-wrap:wrap', ['<i>1</i>', '<i>2</i>', '<i>3</i>', '<i>4</i>']);
    positions(div, (_el, i) => [0, 0, 30, 30][i]);
    appliquerEcart(div, ecarts(8, 10));
    expect(marges(enfant(div, 1))).toEqual(['8px', '', '', '']);
    expect(marges(enfant(div, 2))).toEqual(['', '', '10px', '']);
    expect(marges(enfant(div, 3))).toEqual(['8px', '', '10px', '']);
  });

  it('passage à la ligne sans écart vertical : début de ligne quand même sans marge gauche', () => {
    const div = conteneur('display:flex;flex-wrap:wrap', ['<i>1</i>', '<i>2</i>', '<i>3</i>']);
    positions(div, (_el, i) => [0, 0, 30][i]);
    appliquerEcart(div, ecarts(12, 0));
    expect(marges(enfant(div, 2))).toEqual(['', '', '', '']);
  });

  it("garde la marge d'un début de ligne qui remonterait sans elle", () => {
    const div = conteneur('display:flex;flex-wrap:wrap', ['<i>1</i>', '<i>2</i>', '<i>3</i>']);
    // Le 3e élément ne tient sur la 1re ligne que sans sa marge gauche.
    positions(div, (el, i) => (i < 2 ? 0 : el.style.marginLeft ? 30 : 0));
    appliquerEcart(div, ecarts(8, 6));
    expect(marges(enfant(div, 2))).toEqual(['8px', '', '6px', '']);
  });

  it('wrap-reverse : les lignes suivantes sont au-dessus, écart en marge basse', () => {
    const div = conteneur('display:flex;flex-wrap:wrap-reverse', ['<i>1</i>', '<i>2</i>', '<i>3</i>']);
    positions(div, (_el, i) => [30, 30, 0][i]);
    appliquerEcart(div, ecarts(8, 4));
    expect(marges(enfant(div, 2))).toEqual(['', '', '', '4px']);
  });

  it('repasser sur le même conteneur ne cumule pas les marges', () => {
    const div = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    appliquerEcart(div, ecarts(8, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('8px');
    appliquerEcart(div, ecarts(4, 0));
    expect(enfant(div, 1).style.marginLeft).toBe('4px');
  });
});

describe('appliquerPartout / installerPolyfillGapFlex', () => {
  const rafImmediat = () =>
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      setTimeout(() => cb(0), 0);
      return 0;
    });

  it('traite les classes gap-* et les notifications sonner, pas les autres conteneurs', () => {
    const tw = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], 'flex gap-3');
    const toast = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], '');
    toast.setAttribute('data-sonner-toast', '');
    const autre = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], 'flex');
    appliquerPartout(document, ecarts(5, 0));
    expect(enfant(tw, 1).style.marginLeft).toBe('5px');
    expect(enfant(toast, 1).style.marginLeft).toBe('5px');
    expect(enfant(autre, 1).style.marginLeft).toBe('');
  });

  it('suit les ajouts au DOM, les retraits de classe, puis se retire en remettant les marges', async () => {
    rafImmediat();
    const retirer = installerPolyfillGapFlex(document, (el) => ({
      colonne: (el.getAttribute('class') || '').indexOf('gap-') !== -1 ? 7 : 0,
      ligne: 0,
    }));
    const div = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    await vi.waitFor(() => expect(enfant(div, 1).style.marginLeft).toBe('7px'));

    // Conteneur ajouté à l'intérieur d'un sous-arbre.
    const bloc = document.createElement('section');
    bloc.innerHTML = '<div class="flex gap-1" style="display:flex"><p>a</p><p>b</p></div>';
    document.body.appendChild(bloc);
    const interne = bloc.firstElementChild as HTMLElement;
    await vi.waitFor(() => expect(enfant(interne, 1).style.marginLeft).toBe('7px'));

    // Le conteneur perd sa classe gap-* : marges retirées.
    div.className = 'flex';
    await vi.waitFor(() => expect(enfant(div, 1).style.marginLeft).toBe(''));

    retirer();
    expect(enfant(interne, 1).style.marginLeft).toBe('');
    const apres = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    await new Promise((r) => setTimeout(r, 20));
    expect(enfant(apres, 1).style.marginLeft).toBe('');
  });

  it('un changement de texte ne relance que les conteneurs voisins', async () => {
    rafImmediat();
    const loin = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    const proche = conteneur('display:flex', ['<p>compteur</p>', '<p>b</p>']);
    const retirer = installerPolyfillGapFlex(document, ecarts(3, 0));
    await new Promise((r) => setTimeout(r, 10));
    const espion = vi.spyOn(loin, 'firstChild', 'get');
    enfant(proche, 0).firstChild!.nodeValue = 'compteur 2';
    await new Promise((r) => setTimeout(r, 20));
    expect(espion).not.toHaveBeenCalled();
    expect(enfant(proche, 1).style.marginLeft).toBe('3px');
    retirer();
  });

  it('détection : jsdom sans mise en page est vu comme sans gap flex, sans laisser de trace', () => {
    expect(navigateurGereGapFlex()).toBe(false);
    expect(document.body.children.length).toBe(0);
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(1);
    expect(navigateurGereGapFlex()).toBe(true);
  });
});
