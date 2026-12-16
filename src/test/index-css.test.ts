// Garde de src/index.css (lot W4) : les couleurs oklch sont déclarées directement (WebView2 les
// prend en charge depuis Chrome 111), sans doublon hex ni bloc @supports.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';

const CSS = readFileSync(resolve(__dirname, '../index.css'), 'utf-8');

describe('src/index.css', () => {
  it('ne contient aucun bloc @supports et déclare chaque variable une seule fois', () => {
    const noms = (CSS.match(/--[\w-]+(?=\s*:)/g) ?? []).sort();
    expect(CSS).not.toContain('@supports');
    expect(noms).toEqual([...new Set(noms)]);
  });

  it('garde les couleurs oklch déjà affichées par WebView2 (aucun changement visuel)', () => {
    expect(CSS).toContain('--bg: oklch(0.985 0.003 250);');
    expect(CSS).toContain('--text: oklch(0.22 0.02 255);');
    expect(CSS).toContain('--accent: oklch(0.52 0.14 245);');
    expect(CSS).toContain('--pcr-shadow-sm: 0 1px 0 oklch(0.92 0.006 250 / 0.7);');
  });
});
