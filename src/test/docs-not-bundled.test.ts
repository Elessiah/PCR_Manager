// @vitest-environment node
// Garde du filtre « documentation seule » de la CI (.github/workflows/ci.yml, job `changes`) :
// une PR qui ne touche que `docs/**` ou des `*.md` ne lance ni build, ni tests, ni lint. Cela
// n'est sûr que si aucun code ne lit ces fichiers. Ce test échoue dès qu'un import, un
// `include_str!` ou une ressource Tauri pointe vers `docs/` ou un `.md` ; comme il faut
// modifier du code pour cela, le test tourne forcément à ce moment-là.
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { describe, it, expect } from 'vitest';

const ROOT = resolve(__dirname, '../..');
const SELF = basename(__filename);

const SCANNED_DIRS = ['src', 'src-tauri/src', 'e2e', 'scripts', 'outils', 'public'];
const SCANNED_FILES = [
  'index.html',
  'vite.config.ts',
  'vitest.config.ts',
  'vitest.e2e.config.ts',
  'vite-app-version.ts',
  'build-target.ts',
  'tailwind.config.ts',
  'postcss.config.js',
  'postcss-safari13.js',
  'eslint.config.js',
  'src-tauri/build.rs',
];
const SKIPPED_DIRS = new Set(['node_modules', 'target', 'dist', '.git']);
const CODE_EXT = /\.(?:[cm]?[jt]sx?|rs|html|css)$/;

function listFiles(dir: string): string[] {
  const abs = resolve(ROOT, dir);
  if (!existsSync(abs)) return [];
  const out: string[] = [];
  for (const name of readdirSync(abs)) {
    if (SKIPPED_DIRS.has(name)) continue;
    const rel = join(dir, name);
    if (statSync(resolve(ROOT, rel)).isDirectory()) out.push(...listFiles(rel));
    else if (CODE_EXT.test(name) && name !== SELF) out.push(rel);
  }
  return out;
}

/** Chemin qui désigne la documentation : un segment `docs`, ou un fichier `.md` / `.mdx`. */
function pointsToDocs(spec: string): boolean {
  const path = spec.split('?')[0].replace(/\\/g, '/');
  return /(?:^|\/)docs(?:\/|$)/.test(path) || /\.mdx?$/i.test(path);
}

/** Chemins chargés par du code : imports JS/TS, `require`, `import()`, macros `include*!` de Rust. */
function loadedPaths(source: string): string[] {
  const patterns = [
    /\bfrom\s*(['"`])([^'"`\n]+)\1/g,
    /\bimport\s*\(\s*(['"`])([^'"`\n]+)\1/g,
    /\bimport\s+(['"`])([^'"`\n]+)\1/g,
    /\brequire\s*\(\s*(['"`])([^'"`\n]+)\1/g,
    /\binclude(?:_str|_bytes)?!\s*\(\s*(")([^"\n]+)\1/g,
    /<(?:script|link)\b[^>]*\b(?:src|href)\s*=\s*(['"])([^'"\n]+)\1/gi,
    /@import\s+(?:url\(\s*)?(['"])([^'"\n]+)\1/g,
  ];
  return patterns.flatMap((re) => [...source.matchAll(re)].map((m) => m[2]));
}

describe('garde du filtre « documentation seule » de la CI', () => {
  it('reconnaît les chemins de documentation', () => {
    expect(loadedPaths("import x from '../../docs/a.ts';").filter(pointsToDocs)).toEqual(['../../docs/a.ts']);
    expect(loadedPaths("const t = await import('./notes.md?raw');").filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths('const s = include_str!("../../docs/x.txt");').filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths("import './README.MD';").filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths("import { a } from './docsHelper';").filter(pointsToDocs)).toEqual([]);
    expect(loadedPaths("import { a } from '@/lib/api';").filter(pointsToDocs)).toEqual([]);
  });

  it('aucun code ne charge un fichier de docs/ ou un .md', () => {
    const files = [...SCANNED_DIRS.flatMap(listFiles), ...SCANNED_FILES.filter((f) => existsSync(resolve(ROOT, f)))];
    expect(files.length).toBeGreaterThan(50);
    const offenders = files.flatMap((f) =>
      loadedPaths(readFileSync(resolve(ROOT, f), 'utf-8'))
        .filter(pointsToDocs)
        .map((p) => `${f} -> ${p}`),
    );
    expect(offenders).toEqual([]);
  });

  it('le bundle Tauri n\'embarque ni docs/ ni .md', () => {
    const conf = JSON.parse(readFileSync(resolve(ROOT, 'src-tauri/tauri.conf.json'), 'utf-8')) as {
      bundle?: { resources?: unknown };
    };
    const resources = JSON.stringify(conf.bundle?.resources ?? []);
    expect(/docs[\\/]|\.mdx?\b/i.test(resources)).toBe(false);
  });
});
