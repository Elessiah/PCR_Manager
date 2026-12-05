// @vitest-environment node
// Le frontend tourne dans le WebKit du Mac (WKWebView) : avec un Safari ancien, une syntaxe
// trop récente empêche tout le bundle de se charger (« SyntaxError: Invalid character: '#' »).
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, it, expect } from 'vitest';
import { transform } from 'esbuild';
import { resolveConfig } from 'vite';

const ROOT = resolve(__dirname, '../..');

async function productionTarget(): Promise<string[]> {
  const config = await resolveConfig({ root: ROOT, mode: 'production' }, 'build', 'production');
  return config.build.target as string[];
}


function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap(name => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      return name === '__tests__' || name === '__mocks__' || name === 'test' ? [] : sourceFiles(path);
    }
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

describe('cible de compilation du frontend', () => {
  it('la configuration Vite de production utilise la cible Safari 13', async () => {
    expect(await productionTarget()).toContain('safari13');
  });

  it('transforme les champs privés de classe (#x), inconnus des Safari anciens', async () => {
    const { code } = await transform(
      'export class A { #x = 1; get() { return this.#x ?? 2; } }',
      { target: await productionTarget(), format: 'esm' },
    );
    expect(code).not.toMatch(/this\.#|#x\s*=/);
    expect(code).not.toContain('??');
  });

  it("le code de l'application n'utilise pas BigInt (absent avant Safari 14)", () => {
    const fautifs = sourceFiles(resolve(ROOT, 'src')).filter(f =>
      /\bBigInt\b|\d+n\b/.test(readFileSync(f, 'utf-8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '')),
    );
    expect(fautifs).toEqual([]);
  });

  it("le code n'appelle pas .showPicker() (Safari 16+ : sans effet sur les Mac anciens, lot J)", () => {
    const fautifs = sourceFiles(resolve(ROOT, 'src')).filter(f =>
      // Sans retirer les commentaires (un « // » dans une chaîne masquerait la suite de la ligne).
      /\.showPicker\b/.test(readFileSync(f, 'utf-8')),
    );
    expect(fautifs).toEqual([]);
  });
});
