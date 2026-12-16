// @vitest-environment node
// Cible du frontend (lot W4) : l'interface s'affiche dans WebView2 (Chromium Edge) sous Windows 11.
// Cible minimale Chrome 130 / ES2024 (décision utilisateur du 15/12/2026). Ces tests gardent :
// - la cible elle-même (ni abaissée, ni relevée sans décision) ;
// - qu'une syntaxe plus récente que Chrome 130 est transformée ;
// - que le bundle produit et l'écran de démarrage (`public/splash.js`, copié sans transformation)
//   n'appellent aucune API plus récente que Chrome 130. L'installeur n'embarque WebView2 que si
//   aucune n'est installée : un poste jamais mis à jour garde une WebView2 plus ancienne, que
//   l'écran de démarrage signale (version minimale = cette cible).
// Les listes ci-dessous sont des listes noires au mieux (MDN), pas une preuve d'absence.
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { build, resolveConfig, transformWithOxc } from 'vite';

const ROOT = resolve(__dirname, '../..');

/**
 * Transforme `code` avec Oxc, le transformateur de Vite 8 (celui du build, à la place d'esbuild),
 * pour la cible donnée. Échoue si Oxc signale une erreur ou un avertissement (syntaxe qu'il ne sait
 * pas abaisser pour la cible).
 */
async function transformer(code: string, target: string | string[]): Promise<string> {
  const resultat = await transformWithOxc(code, 'cible.js', { target, lang: 'js' });
  expect(resultat.warnings ?? []).toEqual([]);
  return resultat.code;
}

/** Fichiers .ts/.tsx de src/ (hors tests), lus récursivement. */
function sourcesApplication(dir = join(ROOT, 'src')): Array<[string, string]> {
  const fichiers: Array<[string, string]> = [];
  for (const nom of readdirSync(dir)) {
    const chemin = join(dir, nom);
    if (statSync(chemin).isDirectory()) {
      if (nom !== 'test' && nom !== '__mocks__') fichiers.push(...sourcesApplication(chemin));
    } else if (/\.tsx?$/.test(nom) && !/\.test\.tsx?$/.test(nom)) {
      fichiers.push([chemin, readFileSync(chemin, 'utf-8')]);
    }
  }
  return fichiers;
}

/**
 * Méthodes d'instance de Uint8Array (Chrome 140) : trop de bibliothèques ont une méthode
 * `toBase64`/`toHex` pour les chercher dans le bundle ; elles sont donc cherchées dans le code
 * source de l'application seulement.
 */
const METHODES_UINT8ARRAY_RECENTES = /\.(?:toBase64|toHex|setFromBase64|setFromHex)\(/;

async function productionTarget(): Promise<string[]> {
  const config = await resolveConfig({ root: ROOT, mode: 'production' }, 'build', 'production');
  return config.build.target as string[];
}

/**
 * API absentes de Chrome 130 (MDN, colonne Chrome / WebView2) : Oxc (Vite 8) transforme la syntaxe,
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

/**
 * Syntaxes JavaScript absentes de Chrome 130 qu'Oxc abaisse pour la cible : leur présence dans le
 * bundle prouverait que `build.target` n'a pas été appliqué. À compléter avec la cible.
 */
const SYNTAXE_APRES_CHROME_130: Array<[string, RegExp]> = [
  ['déclaration using / await using (Chrome 134)', /(?:^|[;{}(\s])(?:await\s+)?using\s+[A-Za-z_$][\w$]*\s*=/],
];

function syntaxesRecentes(code: string): string[] {
  return SYNTAXE_APRES_CHROME_130.filter(([, motif]) => motif.test(code)).map(([nom]) => nom);
}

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
  ['@container scroll-state() (Chrome 133)', /\bscroll-state\(/],
  ['::scroll-marker / ::scroll-button (Chrome 135)', /::scroll-(?:marker|button)\b/],
  ['reading-flow / reading-order (Chrome 137)', /[;{]reading-(?:flow|order):/],
  ['corner-shape (Chrome 139)', /[;{]corner-(?:[a-z-]+-)?shape:/],
  ['dimension stretch (Chrome 138)', /[;{](?:min-|max-)?(?:width|height|inline-size|block-size):stretch\b/],
];

function cssRecent(css: string): string[] {
  return CSS_APRES_CHROME_130.filter(([, motif]) => motif.test(css)).map(([nom]) => nom);
}

describe('cible de compilation du frontend (WebView2)', () => {
  it('la configuration Vite de production utilise exactement es2024 + chrome130 (build-target.ts)', async () => {
    expect(await productionTarget()).toEqual(['es2024', 'chrome130']);
  });

  it('garde la syntaxe déjà connue de Chrome 130 (champs privés, ?., ??=)', async () => {
    const code = await transformer(
      'export class A { #x = 1; get(o) { o.y ??= 2; return o?.z ?? this.#x; } }',
      await productionTarget(),
    );
    expect(code).toContain('#x');
    expect(code).toContain('??=');
    expect(code).toContain('?.');
  });

  it('transforme `using` (Chrome 134), inconnu de Chrome 130', async () => {
    const source = 'export function f(g) { using r = g(); return r.v; }';
    const code = await transformer(source, await productionTarget());
    expect(code).not.toMatch(/\busing\s+r\b/);
    // Contrôle du contrôle : sans cible, Oxc garde `using` (le test ci-dessus voit bien la cible).
    expect(await transformer(source, 'esnext')).toMatch(/\busing\s+r\b/);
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

  it('signale une déclaration using restée dans du code minifié, pas un identifiant homonyme', async () => {
    expect(syntaxesRecentes('function f(g){using r=g();return r.v}')).toEqual([
      'déclaration using / await using (Chrome 134)',
    ]);
    expect(syntaxesRecentes('async function f(g){await using r=g()}')).toEqual([
      'déclaration using / await using (Chrome 134)',
    ]);
    expect(syntaxesRecentes('const using = 1; f(using); "using x = 1"; x.using=2')).toEqual([]);
    // Ce qu'Oxc produit pour la cible ne contient plus la syntaxe.
    const abaisse = await transformer('export function f(g) { using r = g(); return r.v; }', await productionTarget());
    expect(syntaxesRecentes(abaisse)).toEqual([]);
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

  it('signale les sélecteurs, requêtes et propriétés CSS ajoutés après Chrome 130', () => {
    expect(cssRecent('@container scroll-state(stuck:top){.a{color:red}}')).toEqual([
      '@container scroll-state() (Chrome 133)',
    ]);
    expect(cssRecent('.a::scroll-marker{content:""}')).toEqual(['::scroll-marker / ::scroll-button (Chrome 135)']);
    expect(cssRecent('.a{reading-flow:grid-rows}')).toEqual(['reading-flow / reading-order (Chrome 137)']);
    expect(cssRecent('.a{corner-shape:squircle}')).toEqual(['corner-shape (Chrome 139)']);
    expect(cssRecent('.a{width:stretch}')).toEqual(['dimension stretch (Chrome 138)']);
  });

  it('ne confond pas `align-items: stretch` (ancien) avec la dimension stretch', () => {
    expect(cssRecent('.a{align-items:stretch;justify-content:stretch}')).toEqual([]);
  });

  it('repère les méthodes récentes de Uint8Array dans du code source', () => {
    expect(METHODES_UINT8ARRAY_RECENTES.test('const s = octets.toBase64();')).toBe(true);
    expect(METHODES_UINT8ARRAY_RECENTES.test('octets.setFromHex(h)')).toBe(true);
    expect(METHODES_UINT8ARRAY_RECENTES.test('base64(octets)')).toBe(false);
  });
});

describe("code source de l'application", () => {
  it("n'appelle aucune méthode de Uint8Array plus récente que Chrome 130 (toBase64, toHex…)", () => {
    const fautifs = sourcesApplication()
      .filter(([, code]) => METHODES_UINT8ARRAY_RECENTES.test(code))
      .map(([chemin]) => chemin);
    expect(fautifs).toEqual([]);
  });
});

describe('bundle de production : aucune API plus récente que Chrome 130', () => {
  let sortie = '';
  let js = '';
  let css = '';
  let splash = '';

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
    splash = readFileSync(join(sortie, 'splash.js'), 'utf-8');
  }, 180_000);

  afterAll(() => {
    if (sortie) rmSync(sortie, { recursive: true, force: true });
  });

  it('le bundle contient du JavaScript', () => {
    expect(js.length).toBeGreaterThan(1000);
  });

  it('le bundle livré ne contient aucune syntaxe plus récente que Chrome 130 (cible appliquée au build)', () => {
    // Revue sécurité W4b : les tests de transformation ci-dessus vérifient Oxc seul. Ici, le bundle
    // réellement produit : si un plugin ou une option court-circuitait `build.target`, une syntaxe
    // plus récente que Chrome 130 y resterait. (Retransformer tout le bundle avec Oxc fait planter
    // le diagnostic de Rolldown : recherche ciblée à la place.)
    expect(syntaxesRecentes(js)).toEqual([]);
  });

  it("le bundle n'appelle aucune API absente de Chrome 130", () => {
    expect(apiRecentes(js)).toEqual([]);
  });

  it("l'écran de démarrage (splash.js, copié tel quel) n'appelle aucune API absente de Chrome 130", () => {
    expect(splash).toContain('PCRSplash');
    expect(apiRecentes(splash)).toEqual([]);
  });

  it("l'écran de démarrage n'utilise aucune syntaxe à transformer pour Chrome 130", async () => {
    // Copié sans transformation : une syntaxe plus récente que la cible y casserait l'écran censé
    // afficher la raison d'un échec. Transformé pour la cible, il doit rester identique.
    const [cible, sansCible] = await Promise.all([
      transformer(splash, await productionTarget()),
      transformer(splash, 'esnext'),
    ]);
    expect(cible).toBe(sansCible);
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
