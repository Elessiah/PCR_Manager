// @vitest-environment node
// Garde du filtre « documentation seule » de la CI (.github/workflows/ci.yml, job `changes`) :
// une PR qui ne touche que `docs/**` ou des `*.md` à la racine ne lance ni build, ni tests, ni lint. Cela
// n'est sûr que si aucun code ne lit ces fichiers. Ce test échoue dès qu'un import, un
// `include_str!` ou une ressource Tauri pointe vers `docs/` ou un `.md` ; comme il faut
// modifier du code pour cela, le test tourne forcément à ce moment-là.
import { existsSync, lstatSync, readFileSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { basename, join, relative, resolve } from 'node:path';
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
/** Fichiers de configuration du build et de la CI : aucun chemin vers `docs/` ni `.md`. */
const CONFIG_FILES = [
  'package.json',
  'src-tauri/tauri.conf.json',
  'src-tauri/Cargo.toml',
  'outils/diagnostic-telephone/Cargo.toml',
];
const WORKFLOWS_DIR = '.github/workflows';
const SKIPPED_DIRS = new Set(['node_modules', 'target', 'dist', '.git']);
const CODE_EXT = /\.(?:[cm]?[jt]sx?|rs|html|css)$/;

/** Liens symboliques rencontrés : un lien vers `docs/` ou un `.md` serait du code modifiable par la doc. */
const symlinks: string[] = [];

function listFiles(dir: string): string[] {
  const abs = resolve(ROOT, dir);
  if (!existsSync(abs)) return [];
  const out: string[] = [];
  for (const name of readdirSync(abs)) {
    if (SKIPPED_DIRS.has(name)) continue;
    const rel = join(dir, name);
    if (lstatSync(resolve(ROOT, rel)).isSymbolicLink()) {
      symlinks.push(rel);
      continue;
    }
    if (statSync(resolve(ROOT, rel)).isDirectory()) out.push(...listFiles(rel));
    else if (CODE_EXT.test(name) && name !== SELF) out.push(rel);
  }
  return out;
}

/** Cible d'un lien symbolique, relative au dépôt (`null` si le lien est cassé). */
function symlinkTarget(rel: string): string | null {
  try {
    return relative(ROOT, realpathSync(resolve(ROOT, rel))).replace(/\\/g, '/');
  } catch {
    return null;
  }
}

/** Chemin qui désigne la documentation : un segment `docs`, ou un fichier `.md` / `.mdx`. */
function pointsToDocs(spec: string): boolean {
  const path = spec.split('?')[0].replace(/\\/g, '/');
  return /(?:^|\/)docs(?:\/|$)/.test(path) || /\.mdx?$/i.test(path);
}

/** Littéraux de chaîne ('…', "…", `…`) d'un extrait de code. */
function stringLiterals(text: string): string[] {
  return [...text.matchAll(/(['"`])((?:\\.|(?!\1)[^\\\n])*)\1/g)].map((m) => m[2]);
}

/**
 * Arguments des appels qui chargent un fichier (`import()`, `require`, `import.meta.glob`,
 * `new URL`, lectures de fichier, macros `include*!` de Rust, `concat!` compris) : texte entre
 * la parenthèse ouvrante et sa parenthèse fermante, parenthèses imbriquées comprises.
 */
function loaderCallArgs(source: string): string[] {
  const call =
    /(?:\bimport\.meta\.glob(?:Eager)?|\bimport|\brequire|\bnew\s+URL|\b(?:readFileSync|readFile|createReadStream|read_to_string|read_dir|File::open|fs::read)|\binclude(?:_str|_bytes)?!)\s*\(/g;
  const out: string[] = [];
  for (const m of source.matchAll(call)) {
    const start = (m.index ?? 0) + m[0].length;
    let depth = 1;
    let i = start;
    let quote = '';
    for (; i < source.length && i < start + 2000 && depth > 0; i++) {
      const c = source[i];
      if (quote) {
        if (c === '\\') i++;
        else if (c === quote) quote = '';
      } else if (c === "'" || c === '"' || c === '`') quote = c;
      else if (c === '(') depth++;
      else if (c === ')') depth--;
    }
    out.push(source.slice(start, i - 1));
  }
  return out;
}

/** Chemins chargés par du code : imports JS/TS, `require`, `import()`, `import.meta.glob`, macros `include*!` de Rust… */
function loadedPaths(source: string): string[] {
  const patterns = [
    /\bfrom\s*(['"`])([^'"`\n]+)\1/g,
    /\bimport\s+(['"`])([^'"`\n]+)\1/g,
    /<(?:script|link)\b[^>]*\b(?:src|href)\s*=\s*(['"])([^'"\n]+)\1/gi,
    /@import\s+(?:url\(\s*)?(['"])([^'"\n]+)\1/g,
  ];
  const direct = patterns.flatMap((re) => [...source.matchAll(re)].map((m) => m[2]));
  // Pour un appel, chaque littéral, et leur concaténation (`concat!("../do", "cs/x")`).
  const fromCalls = loaderCallArgs(source).flatMap((args) => {
    const lits = stringLiterals(args);
    return lits.length > 1 ? [...lits, lits.join('')] : lits;
  });
  return [...direct, ...fromCalls];
}

/** Retire les commentaires `#` d'un YAML (précédés d'un blanc ou en début de ligne). */
function stripYamlComments(text: string): string {
  return text.replace(/(^|\s)#.*$/gm, '$1');
}

describe('garde du filtre « documentation seule » de la CI', () => {
  it('reconnaît les chemins de documentation', () => {
    expect(loadedPaths("import x from '../../docs/a.ts';").filter(pointsToDocs)).toEqual(['../../docs/a.ts']);
    expect(loadedPaths("const t = await import('./notes.md?raw');").filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths('const s = include_str!("../../docs/x.txt");').filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths("import './README.MD';").filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths("import { a } from './docsHelper';").filter(pointsToDocs)).toEqual([]);
    expect(loadedPaths("import { a } from '@/lib/api';").filter(pointsToDocs)).toEqual([]);
    expect(loadedPaths("const m = import.meta.glob('../../docs/*.md', { as: 'raw' });").filter(pointsToDocs)).not.toEqual([]);
    expect(loadedPaths("import.meta.glob(['./a.ts', '/docs/b.ts'])").filter(pointsToDocs)).toContain('/docs/b.ts');
    expect(loadedPaths("const u = new URL('../docs/x.png', import.meta.url);").filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths("readFileSync(resolve(ROOT, 'docs/x.json'), 'utf-8')").filter(pointsToDocs)).toContain('docs/x.json');
    expect(
      loadedPaths('const s = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/x.txt"));').filter(pointsToDocs),
    ).not.toEqual([]);
    expect(loadedPaths('let t = std::fs::read_to_string("README.md")?;').filter(pointsToDocs)).toHaveLength(1);
    expect(loadedPaths('include_bytes!(concat!("../do", "cs/x"))').filter(pointsToDocs)).toHaveLength(1);
    // Un message qui cite un guide n'est pas un chargement.
    expect(loadedPaths('println!("Voir docs/guide.md");').filter(pointsToDocs)).toEqual([]);
    expect(loadedPaths("import { readFile } from './io'; readFile(path); log('docs/x.md');").filter(pointsToDocs)).toEqual([]);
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

  it('aucun lien symbolique du code ne pointe vers docs/ ou un .md', () => {
    symlinks.length = 0;
    SCANNED_DIRS.forEach(listFiles);
    const offenders = symlinks.filter((l) => {
      const target = symlinkTarget(l);
      return target === null || target.startsWith('..') || pointsToDocs(target);
    });
    expect(offenders).toEqual([]);
  });

  it('la configuration du build et les workflows ne citent ni docs/ ni un .md', () => {
    const workflows = readdirSync(resolve(ROOT, WORKFLOWS_DIR))
      .filter((n) => /\.ya?ml$/.test(n))
      .map((n) => `${WORKFLOWS_DIR}/${n}`);
    expect(workflows.length).toBeGreaterThan(0);
    const offenders = [...CONFIG_FILES.filter((f) => existsSync(resolve(ROOT, f))), ...workflows].flatMap((f) => {
      let text = readFileSync(resolve(ROOT, f), 'utf-8');
      if (f.startsWith(WORKFLOWS_DIR)) text = stripYamlComments(text);
      // Le tri du job `changes` (ci.yml) nomme forcément ces motifs.
      text = text.replace(/^\s*(?:docs\/\*|\*\/\*|\*\.md)\) return [01] ;;$/gm, '');
      return text
        .split('\n')
        .filter((line) => /(?:^|[^\w-])docs[\\/]|\.mdx?\b/i.test(line))
        .map((line) => `${f}: ${line.trim()}`);
    });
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
