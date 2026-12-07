// @vitest-environment node
// Compatibilité avec le WebKit des Mac anciens (macOS Catalina = Safari 13.1, voir CLAUDE.md) :
// esbuild abaisse la SYNTAXE du JavaScript, pas les API, ni les expressions régulières, ni le CSS.
// Ces tests font échouer la CI si une API, une regex ou un CSS inconnus de Safari 13 réapparaît.
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import postcss from 'postcss';
import { build } from 'vite';
import postcssSafari13 from '../../postcss-safari13.js';

const ROOT = resolve(__dirname, '../..');

function fichiers(dir: string, extension: RegExp): string[] {
  return readdirSync(dir).flatMap((nom) => {
    const chemin = join(dir, nom);
    if (statSync(chemin).isDirectory()) {
      return nom === '__tests__' || nom === '__mocks__' || nom === 'test' ? [] : fichiers(chemin, extension);
    }
    return extension.test(nom) && !/\.test\.tsx?$/.test(nom) ? [chemin] : [];
  });
}

/** Code sans commentaires (approximation suffisante : pas de `//` hors commentaire dans src/). */
const sansCommentaires = (code: string) => code.replace(/\/\*[\s\S]*?\*\/|(^|[^:'"`])\/\/.*$/gm, '$1');

/** API absentes de Safari 13 / 13.1 (MDN, colonne Safari), à remplacer par un équivalent simple. */
const API_INTERDITES: [string, RegExp][] = [
  ['BigInt', /\bBigInt\b|\b\d+n\b/],
  ['Array.prototype.at', /\.at\(/],
  ['structuredClone', /\bstructuredClone\b/],
  ['Object.hasOwn', /\bObject\.hasOwn\b/],
  ['findLast', /\.findLast(Index)?\(/],
  ['toSorted / toReversed / toSpliced / with', /\.(toSorted|toReversed|toSpliced)\(/],
  ['groupBy', /\b(Object|Map)\.groupBy\b/],
  ['Promise.any / withResolvers', /\bPromise\.(any|withResolvers)\b/],
  ['WeakRef / FinalizationRegistry', /\b(WeakRef|FinalizationRegistry)\b/],
  ['AbortSignal.timeout / any', /\bAbortSignal\.(timeout|any)\b/],
  ['Intl récents', /\bIntl\.(Segmenter|ListFormat|DisplayNames|RelativeTimeFormat)\b/],
  ['dateStyle / timeStyle', /\b(dateStyle|timeStyle)\s*:/],
  ['String.prototype.replaceAll', /\.replaceAll\(/],
  ['crypto.randomUUID', /\brandomUUID\b/],
  ['Element.replaceChildren', /\.replaceChildren\(/],
  ['new EventTarget', /\bnew EventTarget\b/],
  ['requestSubmit', /\.requestSubmit\(/],
  ['<dialog> / showModal', /\.showModal\(|<dialog\b/],
  ['showPicker (Safari 16)', /\.showPicker\(/],
  ['Blob.text / arrayBuffer / stream', /\b(blob|file|fichier)\.(text|arrayBuffer|stream)\(/i],
  ['MediaQueryList.addEventListener', /matchMedia\([^)]*\)\.addEventListener/],
  ['regex lookbehind (Safari 16.4)', /\(\?<[=!]/],
  // Options ignorées avant Safari 14 (élément placé en haut, sous l'en-tête) : centrerDansLaVue.
  ['scrollIntoView avec options (Safari 14)', /scrollIntoView\??\.?\(\s*\{/],
];

describe('code source : API et regex connues de Safari 13', () => {
  const sources = [...fichiers(resolve(ROOT, 'src'), /\.(ts|tsx)$/), resolve(ROOT, 'public/splash.js')];

  it.each(API_INTERDITES)('%s absent de src/ et public/splash.js', (_nom, motif) => {
    const fautifs = sources.filter((f) => motif.test(sansCommentaires(readFileSync(f, 'utf-8'))));
    expect(fautifs).toEqual([]);
  });

  it('le repli `gap` flex est installé au démarrage (Safari 13 ignore gap sur un flex)', () => {
    const main = readFileSync(resolve(ROOT, 'src/main.tsx'), 'utf-8');
    expect(main).toMatch(/if \(!navigateurGereGapFlex\(\)\) installerPolyfillGapFlex\(\)/);
  });
});

/** Propriétés et sélecteurs CSS inconnus de Safari 13 (le reste de la règle est perdu). */
const SELECTEURS_RECENTS = /:(where|is|has|focus-visible)\(|:focus-visible\b/;

describe('CSS écrit à la main : compatible Safari 13', () => {
  const html = readFileSync(resolve(ROOT, 'index.html'), 'utf-8');
  const feuilles = [html, ...fichiers(resolve(ROOT, 'src'), /\.css$/).map((f) => readFileSync(f, 'utf-8'))];

  it("pas d'`inset` (Safari 14.1), de `gap` (ignoré en flex) ni de sélecteurs récents", () => {
    for (const css of feuilles) {
      expect(css).not.toMatch(/(^|[;{\s])inset\s*:/m);
      expect(css).not.toMatch(/(^|[;{\s])(row-|column-)?gap\s*:/m);
      expect(css).not.toMatch(SELECTEURS_RECENTS);
    }
  });
});

describe('postcss-safari13', () => {
  it('sépare une liste de sélecteurs contenant :where() / :is() / :has() / :focus-visible, dans le même ordre', async () => {
    const { css } = await postcss([postcssSafari13()]).process(
      'a{x:0}button,input:where([type=button]),b:is(.c){color:red}d,e{y:1}f,g:focus-visible,h:has(i){z:2}',
      { from: undefined },
    );
    expect(css).toBe(
      'a{x:0}button{color:red}input:where([type=button]){color:red}b:is(.c){color:red}d,e{y:1}'
      + 'f{z:2}g:focus-visible{z:2}h:has(i){z:2}',
    );
  });
});

describe('bundle de production : CSS et regex compatibles Safari 13', () => {
  let sortie = '';
  let js = '';
  let css = '';

  beforeAll(async () => {
    sortie = mkdtempSync(join(tmpdir(), 'pcr-safari13-'));
    await build({
      root: ROOT,
      mode: 'production',
      logLevel: 'silent',
      build: { outDir: sortie, emptyOutDir: true, reportCompressedSize: false },
    });
    const assets = join(sortie, 'assets');
    const lire = (ext: string) =>
      readdirSync(assets).filter((f) => f.endsWith(ext)).map((f) => readFileSync(join(assets, f), 'utf-8')).join('\n');
    js = lire('.js');
    css = lire('.css') + readFileSync(join(sortie, 'index.html'), 'utf-8');
  }, 180_000);

  afterAll(() => {
    if (sortie) rmSync(sortie, { recursive: true, force: true });
  });

  it("aucune regex lookbehind (erreur de syntaxe au chargement avant Safari 16.4)", () => {
    expect(js).not.toMatch(/\(\?<[=!]/);
  });

  it("aucune propriété `inset` (Safari 14.1) dans le CSS produit", () => {
    expect(css).not.toMatch(/[;{]inset:/);
  });

  it('aucune règle ne mélange un sélecteur récent à d\'autres (règle entière ignorée)', () => {
    const regles = css.match(/[^{}]+\{/g) ?? [];
    const fautives = regles
      .map((r) => r.slice(0, -1).trim())
      .filter((sel) => !sel.startsWith('@') && sel.includes(',') && SELECTEURS_RECENTS.test(sel));
    expect(fautives).toEqual([]);
  });

  // Vérification Catalina (lot M, 07/12/2026) : unités et propriétés absentes de Safari 13.1
  // (caniuse « viewport-unit-variants » : Safari 15.4 ; « css-overscroll-behavior » : Safari 16 ;
  // MDN « scrollbar-gutter » : Safari 18.2 ; « content-visibility » : Safari 18).
  it('aucune unité dvh/svh/lvh ni propriété overscroll-behavior / scrollbar-gutter / content-visibility', () => {
    expect(css).not.toMatch(/\d(dvh|svh|lvh|dvw|svw|lvw)\b/);
    expect(css).not.toMatch(/[;{](overscroll-behavior(-[xy])?|scrollbar-gutter|content-visibility):/);
  });

  // Lot M : mise en page bornée et fenêtres défilant par leur fond, en CSS connu de Safari 13
  // (Grid : Safari 10.1 ; flex-shrink, min-height, margin:auto en flex : Safari 9 ; sticky
  // sans préfixe : Safari 13, caniuse « css-sticky »).
  it('les classes du lot M produisent des déclarations connues de Safari 13', () => {
    expect(css).toContain(String.raw`.grid-rows-\[minmax\(0\,1fr\)\]{grid-template-rows:minmax(0,1fr)}`);
    expect(css).toMatch(/\.min-h-0\{min-height:0px\}/);
    expect(css).toMatch(/\.min-h-full\{min-height:100%\}/);
    expect(css).toMatch(/\.shrink-0\{flex-shrink:0\}/);
    expect(css).toMatch(/\.m-auto\{margin:auto\}/);
    expect(css).toMatch(/\.inset-0\{top:0;right:0;bottom:0;left:0\}/);
    expect(css).toMatch(/\.sticky\{position:sticky\}/);
  });

  it('le bouton du préambule Tailwind garde son fond transparent', () => {
    expect(css).toMatch(/(^|\})button\{-webkit-appearance:button;background-color:transparent/);
  });
});
