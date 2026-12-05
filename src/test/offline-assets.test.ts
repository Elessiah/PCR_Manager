// @vitest-environment node
// Règle hors-ligne (CLAUDE.md) : aucune ressource distante au chargement de l'interface.
// Les polices sont embarquées (src/fonts.css, paquets @fontsource) et la CSP du webview
// n'autorise aucune origine distante.
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';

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
});

describe('CSP du webview (tauri.conf.json)', () => {
  it('ne référence pas Google Fonts', () => {
    expect(TAURI_RAW).not.toContain('fonts.googleapis.com');
    expect(TAURI_RAW).not.toContain('fonts.gstatic.com');
  });

  it("n'autorise aucune origine distante (seuls les protocoles internes *.localhost)", () => {
    const httpSources = ALL_SOURCES.filter((s) => /^https?:/i.test(s));
    const remote = httpSources.filter((s) => !/^https?:\/\/[a-z0-9-]+\.localhost$/i.test(s));

    expect(remote).toEqual([]);
    expect(ALL_SOURCES).not.toContain('*');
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
    const subset = /-(latin(?:-ext)?)-\d+-normal\.woff2/.exec(body)?.[1];
    const hasRange = /unicode-range:\s*U\+/.test(body);
    return `${family} ${weight} ${subset}${hasRange ? '' : ' (sans unicode-range)'}`;
  };

  it('déclare Public Sans 400-700 et JetBrains Mono 400-500, latin et latin-ext', () => {
    expect(faces.map(describeFace).sort()).toEqual([
      'JetBrains Mono 400 latin',
      'JetBrains Mono 400 latin-ext',
      'JetBrains Mono 500 latin',
      'JetBrains Mono 500 latin-ext',
      'Public Sans 400 latin',
      'Public Sans 400 latin-ext',
      'Public Sans 500 latin',
      'Public Sans 500 latin-ext',
      'Public Sans 600 latin',
      'Public Sans 600 latin-ext',
      'Public Sans 700 latin',
      'Public Sans 700 latin-ext',
    ]);
  });

  it('pointe uniquement vers des fichiers woff2 locaux qui existent', () => {
    const urls = [...FONTS_CSS.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/g)].map((m) => m[1]);

    expect(urls).toHaveLength(12);
    expect(urls.filter((u) => !/^@fontsource\/[a-z-]+\/files\/[a-z0-9-]+\.woff2$/.test(u))).toEqual([]);
    expect(urls.filter((u) => !existsSync(resolve(ROOT, 'node_modules', u)))).toEqual([]);
  });

  it('est importé par main.tsx', () => {
    expect(MAIN).toMatch(/^import '\.\/fonts\.css'$/m);
  });
});
