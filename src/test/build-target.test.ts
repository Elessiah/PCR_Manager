// @vitest-environment node
// Cible du frontend (lot W4) : l'interface s'affiche dans WebView2 (Chromium Edge) sous Windows 11.
// Cible minimale Chrome 130 / ES2024 (décision utilisateur du 15/12/2026). Ces tests gardent :
// - la cible elle-même (ni abaissée, ni relevée sans décision) ;
// - qu'une syntaxe plus récente que Chrome 130 est transformée ;
// - que le bundle produit n'appelle aucune API plus récente que Chrome 130 (une WebView2 restée
//   hors ligne longtemps garde la version de l'installeur : écran blanc sinon).
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { transform } from 'esbuild';
import { build, resolveConfig } from 'vite';

const ROOT = resolve(__dirname, '../..');

async function productionTarget(): Promise<string[]> {
  const config = await resolveConfig({ root: ROOT, mode: 'production' }, 'build', 'production');
  return config.build.target as string[];
}

/**
 * API absentes de Chrome 130 (MDN, colonne Chrome / WebView2) : esbuild transforme la syntaxe,
 * pas les API. Le bundle ne doit pas les appeler. À compléter si une API récente apparaît.
 */
const API_APRES_CHROME_130: Array<[string, RegExp]> = [
  ['Atomics.pause (Chrome 133)', /\bAtomics\.pause\b/],
  ['Error.isError (Chrome 134)', /\bError\.isError\b/],
  ['Float16Array (Chrome 135)', /\bFloat16Array\b/],
  ['Math.f16round (Chrome 135)', /\bMath\.f16round\b/],
  ['RegExp.escape (Chrome 136)', /\bRegExp\.escape\b/],
  // Appels statiques et méthodes propres à Uint8Array seulement : une fonction `toBase64` d'une
  // bibliothèque ne doit pas faire échouer le test.
  ['Uint8Array base64 / hex (Chrome 140)', /\bUint8Array\.from(?:Base64|Hex)\b|\.setFrom(?:Base64|Hex)\(/],
  ['Math.sumPrecise', /\bMath\.sumPrecise\b/],
  ['Iterator.concat', /\bIterator\.concat\b/],
  ['Map / WeakMap getOrInsert', /\.getOrInsert(?:Computed)?\(/],
  ['Temporal', /\bTemporal\.(?:Now|PlainDate|PlainDateTime|ZonedDateTime|Instant|Duration)\b/],
];

/** API récentes trouvées dans `code` (noms lisibles, dans l'ordre de la liste). */
function apiRecentes(code: string): string[] {
  return API_APRES_CHROME_130.filter(([, motif]) => motif.test(code)).map(([nom]) => nom);
}

/**
 * Propriétés et fonctions CSS absentes de Chrome 130 : la règle concernée serait ignorée sans
 * erreur (mise en page cassée). `cssTarget` transforme la syntaxe, pas les propriétés.
 */
const CSS_APRES_CHROME_130: Array<[string, RegExp]> = [
  ['text-box (Chrome 133)', /[;{]text-box(?:-trim|-edge)?:/],
  ['shape() (Chrome 135)', /[:\s,(]shape\(/],
  ['if() (Chrome 137)', /[:\s,(]if\(/],
  ['sibling-index() / sibling-count() (Chrome 138)', /\bsibling-(?:index|count)\(/],
  ['@function (Chrome 139)', /@function\b/],
];

function cssRecent(css: string): string[] {
  return CSS_APRES_CHROME_130.filter(([, motif]) => motif.test(css)).map(([nom]) => nom);
}

describe('cible de compilation du frontend (WebView2)', () => {
  it('la configuration Vite de production utilise exactement es2024 + chrome130 (build-target.ts)', async () => {
    expect(await productionTarget()).toEqual(['es2024', 'chrome130']);
  });

  it('garde la syntaxe déjà connue de Chrome 130 (champs privés, ?., ??=)', async () => {
    const { code } = await transform(
      'export class A { #x = 1; get(o) { o.y ??= 2; return o?.z ?? this.#x; } }',
      { target: await productionTarget(), format: 'esm' },
    );
    expect(code).toContain('#x');
    expect(code).toContain('??=');
    expect(code).toContain('?.');
  });

  it('transforme `using` (Chrome 134), inconnu de Chrome 130', async () => {
    const { code } = await transform(
      'export function f(g) { using r = g(); return r.v; }',
      { target: await productionTarget(), format: 'esm', loader: 'js' },
    );
    expect(code).not.toMatch(/\busing\s+r\b/);
  });
});

describe('détection des API plus récentes que Chrome 130', () => {
  it('signale chaque API de la liste', () => {
    expect(apiRecentes('const x = RegExp.escape(s); new Float16Array(2);')).toEqual([
      'Float16Array (Chrome 135)',
      'RegExp.escape (Chrome 136)',
    ]);
    expect(apiRecentes('Uint8Array.fromBase64(s)')).toEqual(['Uint8Array base64 / hex (Chrome 140)']);
    expect(apiRecentes('u8.setFromHex(s)')).toEqual(['Uint8Array base64 / hex (Chrome 140)']);
    expect(apiRecentes('m.getOrInsert(k, v)')).toEqual(['Map / WeakMap getOrInsert']);
    expect(apiRecentes('Temporal.Now.instant()')).toEqual(['Temporal']);
  });

  it("n'en signale aucune dans du code ordinaire", () => {
    expect(apiRecentes('const a = [1, 2].at(-1); Promise.withResolvers(); structuredClone(o); btoa(s);')).toEqual([]);
  });

  it("ne confond pas une fonction homonyme d'une bibliothèque avec l'API de Uint8Array", () => {
    expect(apiRecentes('function toBase64(b){} const fromHex = (s) => s; x.toBase64(); getOrInsert(m)')).toEqual([]);
  });

  it('signale les propriétés et fonctions CSS plus récentes que Chrome 130', () => {
    expect(cssRecent('.a{text-box:trim-both cap alphabetic}')).toEqual(['text-box (Chrome 133)']);
    expect(cssRecent('.a{width:if(style(--x:1):2px;else:1px)}')).toEqual(['if() (Chrome 137)']);
    expect(cssRecent('.a{order:sibling-index()}')).toEqual(['sibling-index() / sibling-count() (Chrome 138)']);
    expect(cssRecent('@function --x(){}')).toEqual(['@function (Chrome 139)']);
  });

  it("ne signale rien dans du CSS ordinaire (gap, inset, oklch, :where)", () => {
    expect(cssRecent('.a{display:flex;gap:4px;inset:0;color:oklch(0.5 0.1 250)}:where(.b){margin:0}')).toEqual([]);
  });
});

describe('bundle de production : aucune API plus récente que Chrome 130', () => {
  let sortie = '';
  let js = '';
  let css = '';

  beforeAll(async () => {
    sortie = mkdtempSync(join(tmpdir(), 'pcr-cible-'));
    // Vitest fixe NODE_ENV=test, que Vite respecte : sans cela, React et les dépendances seraient
    // construits en mode développement, pas comme le bundle livré.
    const nodeEnv = process.env.NODE_ENV;
    process.env.NODE_ENV = 'production';
    try {
      await build({
        root: ROOT,
        mode: 'production',
        logLevel: 'silent',
        build: { outDir: sortie, emptyOutDir: true, reportCompressedSize: false },
      });
    } finally {
      process.env.NODE_ENV = nodeEnv;
    }
    const assets = join(sortie, 'assets');
    const lire = (ext: string) =>
      readdirSync(assets)
        .filter((f) => f.endsWith(ext))
        .map((f) => readFileSync(join(assets, f), 'utf-8'))
        .join('\n');
    js = lire('.js');
    css = lire('.css') + readFileSync(join(sortie, 'index.html'), 'utf-8');
  }, 180_000);

  afterAll(() => {
    if (sortie) rmSync(sortie, { recursive: true, force: true });
  });

  it('le bundle contient du JavaScript', () => {
    expect(js.length).toBeGreaterThan(1000);
  });

  it("le bundle n'appelle aucune API absente de Chrome 130", () => {
    expect(apiRecentes(js)).toEqual([]);
  });

  it('le bundle est construit en mode production (React sans avertissements de développement)', () => {
    expect(js).not.toContain('react-dom.development');
    expect(js).not.toMatch(/Warning: Each child in a list should have a unique "key" prop/);
  });

  it("le CSS produit n'utilise aucune propriété absente de Chrome 130", () => {
    expect(css.length).toBeGreaterThan(1000);
    expect(cssRecent(css)).toEqual([]);
  });
});
