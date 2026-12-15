// @vitest-environment node
// Règle hors-ligne (CLAUDE.md) : aucune ressource distante au chargement de l'interface.
// Les polices sont embarquées (src/fonts.css, paquets @fontsource) et la CSP du webview
// n'autorise aucune origine distante.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';
import { resolveConfig } from 'vite';

const ROOT = resolve(__dirname, '../..');
const INDEX = readFileSync(resolve(ROOT, 'index.html'), 'utf-8');
const TAURI_RAW = readFileSync(resolve(ROOT, 'src-tauri/tauri.conf.json'), 'utf-8');
const CSP = (JSON.parse(TAURI_RAW) as { app: { security: { csp: string } } }).app.security.csp;
const FONTS_CSS = readFileSync(resolve(ROOT, 'src/fonts.css'), 'utf-8');
const MAIN = readFileSync(resolve(ROOT, 'src/main.tsx'), 'utf-8');

/** Sources de la directive `name` de la CSP (sans le nom de la directive). */
function directive(name: string): string[] {
  const found = CSP.split(';')
    .map((d) => d.trim().split(/\s+/))
    .find((parts) => parts[0] === name);
  return found ? found.slice(1) : [];
}

const ALL_SOURCES = CSP.split(';').flatMap((d) => d.trim().split(/\s+/).slice(1));

/** Sources locales admises : mots-clés, protocoles internes de Tauri et leurs équivalents *.localhost. */
const LOCAL_SOURCE = /^(?:'self'|'unsafe-inline'|ipc:|asset:|data:|https?:\/\/[a-z0-9-]+\.localhost)$/i;

/** Cibles distantes de `url(...)` / `@import` dans une feuille de style. */
function remoteCssTargets(css: string): string[] {
  const targets = [
    ...[...css.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/gi)].map((m) => m[1]),
    ...[...css.matchAll(/@import\s+['"]([^'"]+)['"]/gi)].map((m) => m[1]),
  ];
  return targets.filter((t) => /^(?:[a-z][a-z0-9+.-]*:)?\/\//i.test(t.trim()));
}

const SRC_CSS = readdirSync(resolve(ROOT, 'src'), { recursive: true, encoding: 'utf-8' })
  .filter((f) => f.endsWith('.css'))
  .map((f) => ({ file: f, css: readFileSync(resolve(ROOT, 'src', f), 'utf-8') }));

describe('index.html', () => {
  it('ne référence pas Google Fonts', () => {
    expect(INDEX).not.toContain('fonts.googleapis.com');
    expect(INDEX).not.toContain('fonts.gstatic.com');
  });

  it('ne charge aucune ressource distante (src / href)', () => {
    const urls = [...INDEX.matchAll(/\s(?:src|href)\s*=\s*["']([^"']*)["']/gi)].map((m) => m[1]);

    expect(urls.length).toBeGreaterThan(0);
    expect(urls.filter((u) => /^(?:https?:)?\/\//i.test(u))).toEqual([]);
  });

  it('ne charge aucune ressource distante depuis ses styles en ligne (url / @import)', () => {
    expect(remoteCssTargets(INDEX)).toEqual([]);
  });
});

describe('feuilles de style (src/**/*.css)', () => {
  it('existent (garde-fou du test suivant)', () => {
    expect(SRC_CSS.map((f) => f.file)).toContain('fonts.css');
  });

  it("n'importent aucune ressource distante (url / @import)", () => {
    const remote = SRC_CSS.flatMap(({ file, css }) => remoteCssTargets(css).map((t) => `${file}: ${t}`));
    expect(remote).toEqual([]);
  });
});

describe('CSP du webview (tauri.conf.json)', () => {
  it('ne référence pas Google Fonts', () => {
    expect(TAURI_RAW).not.toContain('fonts.googleapis.com');
    expect(TAURI_RAW).not.toContain('fonts.gstatic.com');
  });

  it("n'autorise aucune origine distante (seulement 'self', protocoles internes et *.localhost)", () => {
    expect(ALL_SOURCES.length).toBeGreaterThan(0);
    expect(ALL_SOURCES.filter((source) => !LOCAL_SOURCE.test(source))).toEqual([]);
  });

  it("limite font-src à 'self'", () => {
    expect(directive('font-src')).toEqual(["'self'"]);
  });

  it("limite style-src à 'self' et aux styles en ligne", () => {
    expect(directive('style-src')).toEqual(["'self'", "'unsafe-inline'"]);
  });
});

describe('polices embarquées (src/fonts.css)', () => {
  const faces = [...FONTS_CSS.matchAll(/@font-face\s*{([^}]*)}/g)].map((m) => m[1]);
  const describeFace = (body: string) => {
    const family = /font-family:\s*'([^']+)'/.exec(body)?.[1];
    const weight = /font-weight:\s*(\d+)/.exec(body)?.[1];
    const subset = /-(latin(?:-ext)?|vietnamese)-\d+-normal\.woff2/.exec(body)?.[1];
    const hasRange = /unicode-range:\s*U\+/.test(body);
    return `${family} ${weight} ${subset}${hasRange ? '' : ' (sans unicode-range)'}`;
  };

  it('déclare Public Sans 400-700 et JetBrains Mono 400-500 en latin, latin-ext et vietnamese', () => {
    expect(faces.map(describeFace).sort()).toEqual([
      'JetBrains Mono 400 latin',
      'JetBrains Mono 400 latin-ext',
      'JetBrains Mono 400 vietnamese',
      'JetBrains Mono 500 latin',
      'JetBrains Mono 500 latin-ext',
      'JetBrains Mono 500 vietnamese',
      'Public Sans 400 latin',
      'Public Sans 400 latin-ext',
      'Public Sans 400 vietnamese',
      'Public Sans 500 latin',
      'Public Sans 500 latin-ext',
      'Public Sans 500 vietnamese',
      'Public Sans 600 latin',
      'Public Sans 600 latin-ext',
      'Public Sans 600 vietnamese',
      'Public Sans 700 latin',
      'Public Sans 700 latin-ext',
      'Public Sans 700 vietnamese',
    ]);
  });

  it("n'utilise jamais font-display: block (texte masqué si un fichier ne se charge pas)", () => {
    expect(faces.filter((body) => !/font-display:\s*swap;/.test(body))).toEqual([]);
  });

  it('pointe uniquement vers des fichiers woff2 locaux qui existent', () => {
    const urls = [...FONTS_CSS.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/g)].map((m) => m[1]);

    expect(urls).toHaveLength(18);
    expect(urls.filter((u) => !/^@fontsource\/[a-z-]+\/files\/[a-z0-9-]+\.woff2$/.test(u))).toEqual([]);
    expect(urls.filter((u) => !existsSync(resolve(ROOT, 'node_modules', u)))).toEqual([]);
  });

  it("embarque le texte de la licence SIL OFL de chaque police (public/licences)", () => {
    for (const name of ['OFL-public-sans.txt', 'OFL-jetbrains-mono.txt']) {
      expect(readFileSync(resolve(ROOT, 'public/licences', name), 'utf-8')).toContain('SIL OPEN FONT LICENSE Version 1.1');
    }
  });

  it("n'est jamais intégrée en data: au build (bloquée par font-src 'self')", async () => {
    const config = await resolveConfig({ root: ROOT, mode: 'production' }, 'build', 'production');
    const limit = config.build.assetsInlineLimit;

    expect(typeof limit).toBe('function');
    const inline = limit as (file: string, content: Buffer) => boolean | undefined;
    expect(inline('/x/jetbrains-mono-vietnamese-400-normal.woff2', Buffer.alloc(100))).toBe(false);
    expect(inline('/x/logo.png', Buffer.alloc(100))).toBeUndefined();
  });

  it('est importé par main.tsx', () => {
    expect(MAIN).toMatch(/^import '\.\/fonts\.css'$/m);
  });
});

describe('installeur Windows (tauri.conf.json, lot W4)', () => {
  const bundle = (JSON.parse(TAURI_RAW) as {
    bundle: { targets: string[]; macOS?: unknown; windows: Record<string, unknown> };
  }).bundle;

  it("embarque l'installeur hors ligne de WebView2 (jamais de bootstrapper qui télécharge)", () => {
    expect(bundle.windows.webviewInstallMode).toEqual({ type: 'offlineInstaller' });
    expect(TAURI_RAW).not.toMatch(/downloadBootstrapper|embedBootstrapper/);
  });

  it("ne fixe pas de version minimale de WebView2 (sa mise à jour passe par EdgeUpdate, en ligne)", () => {
    // Avec minimumWebview2Version, l'installeur NSIS de Tauri lance EdgeUpdate (« /install
    // appguid=… ») pour mettre à jour une WebView2 plus ancienne : un téléchargement à
    // l'installation. L'écran de démarrage signale plutôt une WebView2 trop ancienne.
    expect(TAURI_RAW).not.toMatch(/minimumWebview2Version/i);
  });

  it('ne produit que l’installeur NSIS (plus de .dmg ni de configuration macOS)', () => {
    expect(bundle.targets).toEqual(['nsis']);
    expect(bundle.macOS).toBeUndefined();
  });
});
