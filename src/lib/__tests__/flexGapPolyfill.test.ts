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

const marges = (el: Element) => {
  const s = (el as HTMLElement).style;
  return [s.marginLeft, s.marginRight, s.marginTop, s.marginBottom];
};

afterEach(() => {
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});

describe('appliquerEcart', () => {
  it("rangée : marge gauche sur chaque enfant sauf le premier", () => {
    const div = conteneur('display:flex', ['<span>a</span>', '<span>b</span>', '<svg></svg>']);
    appliquerEcart(div, ecarts(8, 8));
    expect(marges(div.children[0])).toEqual(['', '', '', '']);
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('8px');
    expect((div.children[2] as unknown as SVGElement).style.marginLeft).toBe('8px');
  });

  it('colonne : marge haute, rangée inversée : marge droite, colonne inversée : marge basse', () => {
    const col = conteneur('display:flex;flex-direction:column', ['<p>a</p>', '<p>b</p>']);
    const rr = conteneur('display:inline-flex;flex-direction:row-reverse', ['<p>a</p>', '<p>b</p>']);
    const cr = conteneur('display:flex;flex-direction:column-reverse', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(col, ecarts(4, 12));
    appliquerEcart(rr, ecarts(4, 12));
    appliquerEcart(cr, ecarts(4, 12));
    expect(marges(col.children[1])).toEqual(['', '', '12px', '']);
    expect(marges(rr.children[1])).toEqual(['', '4px', '', '']);
    expect(marges(cr.children[1])).toEqual(['', '', '', '12px']);
  });

  it("ignore les enfants hors du flux et ne compte pas un premier enfant masqué", () => {
    const div = conteneur('display:flex', [
      '<span style="display:none">x</span>',
      '<span>a</span>',
      '<span style="position:absolute">abs</span>',
      '<span>b</span>',
    ]);
    appliquerEcart(div, ecarts(6, 0));
    expect(marges(div.children[0])).toEqual(['', '', '', '']);
    expect(marges(div.children[1])).toEqual(['', '', '', '']);
    expect(marges(div.children[2])).toEqual(['', '', '', '']);
    expect((div.children[3] as HTMLElement).style.marginLeft).toBe('6px');
  });

  it("garde la marge propre d'un enfant (ml-auto, marge non nulle)", () => {
    const div = conteneur('display:flex', [
      '<span>a</span>',
      '<span class="ml-auto">b</span>',
      '<span style="margin-left:3px">c</span>',
    ]);
    appliquerEcart(div, ecarts(8, 0));
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('');
    expect((div.children[2] as HTMLElement).style.marginLeft).toBe('3px');
  });

  it("ne fait rien hors flex ou sans écart, et retire ses marges quand le conteneur ne l'est plus", () => {
    const grille = conteneur('display:grid', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(grille, ecarts(8, 8));
    expect(marges(grille.children[1])).toEqual(['', '', '', '']);

    const sansEcart = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(sansEcart, ecarts(0, 0));
    expect(marges(sansEcart.children[1])).toEqual(['', '', '', '']);

    const div = conteneur('display:flex', ['<p>a</p>', '<p style="margin-top:2px">b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('8px');
    div.style.display = 'block';
    appliquerEcart(div, ecarts(8, 0));
    // Marge d'origine remise, marge en ligne de l'enfant intacte.
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('');
    expect((div.children[1] as HTMLElement).style.marginTop).toBe('2px');
  });

  it('passage à la ligne : début de nouvelle ligne sans marge gauche, avec écart vertical', () => {
    const div = conteneur('display:flex;flex-wrap:wrap', ['<i>1</i>', '<i>2</i>', '<i>3</i>', '<i>4</i>']);
    // Lignes simulées : 1 et 2 sur la première ligne, 3 et 4 sur la deuxième.
    const lignes = [0, 0, 30, 30];
    Array.from(div.children).forEach((enfant, i) => {
      vi.spyOn(enfant, 'getBoundingClientRect').mockReturnValue({
        top: lignes[i], bottom: lignes[i] + 20, left: 0, right: 0, width: 0, height: 20, x: 0, y: lignes[i], toJSON: () => ({}),
      });
    });
    appliquerEcart(div, ecarts(8, 10));
    expect(marges(div.children[1])).toEqual(['8px', '', '', '']);
    expect(marges(div.children[2])).toEqual(['', '', '10px', '']);
    expect(marges(div.children[3])).toEqual(['8px', '', '', '']);
  });

  it('repasser sur le même conteneur ne cumule pas les marges', () => {
    const div = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    appliquerEcart(div, ecarts(8, 0));
    appliquerEcart(div, ecarts(8, 0));
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('8px');
    appliquerEcart(div, ecarts(4, 0));
    expect((div.children[1] as HTMLElement).style.marginLeft).toBe('4px');
  });
});

describe('appliquerPartout / installerPolyfillGapFlex', () => {
  it('traite les classes gap-* et les notifications sonner, pas les autres conteneurs', () => {
    const tw = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], 'flex gap-3');
    const toast = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], '');
    toast.setAttribute('data-sonner-toast', '');
    const autre = conteneur('display:flex', ['<p>a</p>', '<p>b</p>'], 'flex');
    appliquerPartout(document, ecarts(5, 0));
    expect((tw.children[1] as HTMLElement).style.marginLeft).toBe('5px');
    expect((toast.children[1] as HTMLElement).style.marginLeft).toBe('5px');
    expect((autre.children[1] as HTMLElement).style.marginLeft).toBe('');
  });

  it('suit les ajouts au DOM puis se retire', async () => {
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      setTimeout(() => cb(0), 0);
      return 0;
    });
    const retirer = installerPolyfillGapFlex(document, ecarts(7, 0));
    const div = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    await vi.waitFor(() => expect((div.children[1] as HTMLElement).style.marginLeft).toBe('7px'));
    retirer();
    const apres = conteneur('display:flex', ['<p>a</p>', '<p>b</p>']);
    await new Promise((r) => setTimeout(r, 20));
    expect((apres.children[1] as HTMLElement).style.marginLeft).toBe('');
  });

  it('détection : jsdom sans mise en page est vu comme sans gap flex, sans laisser de trace', () => {
    expect(navigateurGereGapFlex()).toBe(false);
    expect(document.body.children.length).toBe(0);
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(1);
    expect(navigateurGereGapFlex()).toBe(true);
  });
});
