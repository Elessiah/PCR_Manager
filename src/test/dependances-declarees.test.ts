// @vitest-environment node
// Chaque paquet importé par le code, les tests, les scripts et la configuration doit être déclaré
// dans package.json (lot W4b, revue de sécurité). Sinon Node le trouve parfois dans un
// node_modules parent (par exemple celui du dépôt principal, au-dessus des worktrees) : le test
// passe sur ce poste et casse sur un `npm ci` propre, ou une garde (build-target.test.ts) disparaît
// sans bruit. Exemple réel : `esbuild`, retiré avec Vite 8, encore importé par la garde de cible.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { builtinModules } from 'node:module';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const ROOT = resolve(__dirname, '../..');

const paquet = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf-8')) as {
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
};
const DECLARES = new Set([
  ...Object.keys(paquet.dependencies ?? {}),
  ...Object.keys(paquet.devDependencies ?? {}),
]);

/** Spécificateurs importés (`from '…'`, `import '…'`, `import('…')`, `vi.mock('…')`). */
export function specificateurs(code: string): string[] {
  const motif = /(?:\bfrom\s+|\bimport\s+|\bimport\(\s*|\bvi\.mock\(\s*)['"]([^'"]+)['"]/g;
  return [...code.matchAll(motif)].map((m) => m[1]);
}

/** Nom du paquet npm d'un spécificateur nu, ou null (relatif, absolu, module de Node). */
export function nomDuPaquet(spec: string): string | null {
  if (spec.startsWith('.') || spec.startsWith('/') || /^[a-zA-Z]:/.test(spec)) return null;
  if (spec.startsWith('node:') || builtinModules.includes(spec.split('/')[0])) return null;
  // Les motifs et textes cités dans les tests (`@/lib`, motifs d’expressions régulières…) ne sont pas des paquets.
  if (!/^(?:@[a-z0-9][\w.-]*\/)?[a-z0-9][\w.-]*(?:\/.*)?$/.test(spec)) return null;
  const parties = spec.split('/');
  return spec.startsWith('@') ? parties.slice(0, 2).join('/') : parties[0];
}

function fichiers(dir: string, extensions: RegExp): string[] {
  const liste: string[] = [];
  for (const nom of readdirSync(dir)) {
    const chemin = join(dir, nom);
    if (statSync(chemin).isDirectory()) liste.push(...fichiers(chemin, extensions));
    else if (extensions.test(nom)) liste.push(chemin);
  }
  return liste;
}

const SOURCES = [
  ...fichiers(join(ROOT, 'src'), /\.(?:tsx?|mjs|js)$/),
  ...fichiers(join(ROOT, 'e2e'), /\.tsx?$/),
  ...fichiers(join(ROOT, 'scripts'), /\.(?:mjs|js|ts)$/),
  ...readdirSync(ROOT)
    .filter((f) => /\.(?:ts|mjs|js)$/.test(f))
    .map((f) => join(ROOT, f)),
];

describe('extraction des paquets importés', () => {
  it('reconnaît les formes d’import et ignore les chemins relatifs et Node', () => {
    const code = [
      "import { a } from 'vite';",
      "import '@testing-library/jest-dom/vitest';",
      "const m = await import('@tauri-apps/api/event');",
      "vi.mock('sonner', () => ({}));",
      "import { b } from './local';",
      "import { c } from 'node:fs';",
      "import d from 'path';",
      "expect(x).not.toMatch(/from '@\\/lib'/);",
    ].join('\n');
    expect(specificateurs(code).map(nomDuPaquet)).toEqual([
      'vite',
      '@testing-library/jest-dom',
      '@tauri-apps/api',
      'sonner',
      null,
      null,
      null,
      null,
    ]);
  });
});

describe('nom du paquet d’un spécificateur', () => {
  it('garde la portée et le nom d’un paquet à portée importé par un sous-chemin', () => {
    expect(nomDuPaquet('@tauri-apps/api/core')).toBe('@tauri-apps/api');
  });

  it('garde le premier segment d’un paquet sans portée importé par un sous-chemin', () => {
    expect(nomDuPaquet('react-dom/client')).toBe('react-dom');
  });

  it('ignore un chemin absolu Windows', () => {
    expect(nomDuPaquet('C:/work/PCR_Manager/node_modules/vite/dist/node/index.js')).toBeNull();
  });
});

describe('dépendances déclarées', () => {
  it('trouve des fichiers à vérifier', () => {
    expect(SOURCES.length).toBeGreaterThan(50);
  });

  it('chaque paquet importé est déclaré dans package.json', () => {
    const manquants = new Set<string>();
    for (const chemin of SOURCES) {
      for (const spec of specificateurs(readFileSync(chemin, 'utf-8'))) {
        const nom = nomDuPaquet(spec);
        if (nom && !DECLARES.has(nom)) manquants.add(`${nom} (${chemin.slice(ROOT.length + 1)})`);
      }
    }
    expect([...manquants]).toEqual([]);
  });
});
