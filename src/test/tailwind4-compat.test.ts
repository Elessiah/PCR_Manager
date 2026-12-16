// @vitest-environment node
// Garde du passage à Tailwind 4 (lot W4b) : le rendu doit rester celui de Tailwind 3.
// On compile src/index.css avec l'API de Tailwind 4 et on vérifie les compatibilités
// (bordure, texte indicatif, curseur, cellules, hauteurs de ligne, couleurs, `espace-y-*`).
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { beforeAll, describe, expect, it } from 'vitest';
import { compile } from 'tailwindcss';

const ROOT = resolve(__dirname, '../..');
const require = createRequire(import.meta.url);

async function construire(classes: string[]): Promise<string> {
  const css = readFileSync(resolve(ROOT, 'src/index.css'), 'utf-8');
  const compilateur = await compile(css, {
    base: ROOT,
    loadStylesheet: async (id: string) => {
      const path = id === 'tailwindcss' ? require.resolve('tailwindcss/index.css') : require.resolve(id);
      return { path, base: dirname(path), content: readFileSync(path, 'utf-8') };
    },
  });
  return compilateur.build(classes);
}

/** Bloc CSS (espaces normalisés) dont le sélecteur commence par `selecteur`. */
function bloc(css: string, selecteur: string): string {
  const debut = css.indexOf(selecteur);
  if (debut < 0) return '';
  return css.slice(debut, css.indexOf('}', debut) + 1).replace(/\s+/g, ' ');
}

function fichiersSource(dir: string): string[] {
  return readdirSync(dir).flatMap((nom) => {
    const chemin = join(dir, nom);
    if (statSync(chemin).isDirectory()) return fichiersSource(chemin);
    return /\.(tsx?|css)$/.test(nom) ? [chemin] : [];
  });
}

describe('Tailwind 4 — compatibilités avec le rendu de Tailwind 3', () => {
  let css = '';
  beforeAll(async () => {
    css = await construire([
      'espace-y-4', 'espace-y-3.5', 'bg-green-50', 'text-orange-800',
      'text-xs', 'text-sm', 'text-base', 'text-lg', 'text-xl', 'text-2xl', 'text-3xl',
    ]);
  });

  it('espace-y-4 : marge haute sur chaque enfant visible sauf le premier, marge basse nulle', () => {
    const regle = bloc(css, '.espace-y-4 >');

    expect(regle).toContain('.espace-y-4 > :not([hidden]) ~ :not([hidden])');
    expect(regle).toContain('margin-top: calc(var(--spacing) * 4)');
    expect(regle).toContain('margin-bottom: 0');
  });

  it('espace-y-3.5 : valeur décimale prise en charge', () => {
    expect(bloc(css, '.espace-y-3\\.5 >')).toContain('margin-top: calc(var(--spacing) * 3.5)');
  });

  it('hauteurs de ligne absolues de Tailwind 3 (text-xs à text-3xl)', () => {
    expect(css).toContain('--text-xs--line-height: 1rem');
    expect(css).toContain('--text-sm--line-height: 1.25rem');
    expect(css).toContain('--text-base--line-height: 1.5rem');
    expect(css).toContain('--text-lg--line-height: 1.75rem');
    expect(css).toContain('--text-xl--line-height: 1.75rem');
    expect(css).toContain('--text-2xl--line-height: 2rem');
    expect(css).toContain('--text-3xl--line-height: 2.25rem');
  });

  it('couche de base : bordure grise, texte indicatif gris, curseur main, cellules de tableau', () => {
    expect(css).toMatch(/::file-selector-button\s*\{\s*border-color: #e5e7eb;/);
    expect(css).toMatch(/textarea::placeholder\s*\{\s*color: #9ca3af;/);
    expect(css).toMatch(/\[role='button'\]:not\(:disabled\)\s*\{\s*cursor: pointer;/);
    expect(css).toMatch(/td,\s*th\s*\{\s*padding: 1px;/);
  });

  it('couleurs green / orange de la palette aux valeurs hexadécimales de Tailwind 3', () => {
    expect(css).toContain('--color-green-50: #f0fdf4');
    expect(css).toContain('--color-orange-800: #9a3412');
  });

  it('aucune classe `space-y-N` de Tailwind 4 dans les sources : utiliser `espace-y-N`', () => {
    const fautifs = fichiersSource(resolve(ROOT, 'src')).filter((f) =>
      /(^|[^a-z-])space-y-\d/.test(readFileSync(f, 'utf-8')),
    );

    expect(fautifs).toEqual([]);
  });

  it('configuration : plugin Vite de Tailwind, pas de PostCSS ni de tailwind.config', () => {
    const vite = readFileSync(resolve(ROOT, 'vite.config.ts'), 'utf-8');
    const anciens = ['tailwind.config.ts', 'tailwind.config.js', 'postcss.config.js', 'postcss.config.cjs', 'postcss.config.mjs']
      .filter((f) => existsSync(resolve(ROOT, f)));

    expect(anciens).toEqual([]);
    expect(vite).toContain("from '@tailwindcss/vite'");
    expect(vite).toContain('tailwindcss()');
    expect(vite).toContain('css: { postcss: {} }');
  });
});
