// @vitest-environment node
// Lot W7 (décision utilisateur du 15/12/2026) : le code macOS est retiré, le client ne tourne que
// sous Windows 11. Garde : aucune commande, dépendance ni consigne macOS (trousseau, Touch ID,
// Cmd+Tab…) ne revient dans l'interface ni dans le backend. Les lecteurs des anciens formats de
// sauvegarde (PCREXP01 à 03) restent, eux, testés par `export_import.rs` (fixture du lot W6).
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';
import { getErrorMessage } from '../lib/errors';

const ROOT = resolve(__dirname, '../..');

function fichiers(dossier: string, extensions: string[]): string[] {
  return readdirSync(resolve(ROOT, dossier), { recursive: true, encoding: 'utf-8' })
    .map((f) => f.replace(/\\/g, '/'))
    .filter((f) => extensions.some((e) => f.endsWith(e)))
    .map((f) => `${dossier}/${f}`);
}

function lire(chemin: string): string {
  return readFileSync(resolve(ROOT, chemin), 'utf-8');
}

/** Sources de l'interface hors tests (les tests peuvent citer ces mots pour les interdire). */
const SOURCES_INTERFACE = [
  ...fichiers('src', ['.ts', '.tsx']).filter((f) => !/__tests__|\.test\.|^src\/test\//.test(f)),
  'public/splash.js',
  'index.html',
];

const SOURCES_RUST = fichiers('src-tauri/src', ['.rs']);

describe('retrait du code macOS (lot W7)', () => {
  it("l'interface ne parle plus du trousseau, de Touch ID ni des raccourcis macOS", () => {
    const interdit = /trousseau|keychain|touch id|secure enclave|cmd\+tab|mission control|toujours autoriser/i;
    const fautifs = SOURCES_INTERFACE.filter((f) => interdit.test(lire(f)));
    expect(fautifs).toEqual([]);
  });

  it("l'interface n'appelle plus les commandes du déverrouillage macOS", () => {
    const fautifs = SOURCES_INTERFACE.filter((f) => /mac_auth_|mac_se_activate|macAuth/.test(lire(f)));
    expect(fautifs).toEqual([]);
  });

  it('le backend ne compile plus de code macOS ni de commande du déverrouillage Mac', () => {
    expect(SOURCES_RUST).not.toContain('src-tauri/src/auth_mac.rs');
    const fautifs = SOURCES_RUST.filter((f) =>
      /target_os\s*=\s*"macos"|auth_mac|mac_auth_|mac_se_activate|has_mac_wrapped_key|supprimer_cle_secure_enclave/.test(lire(f)));
    expect(fautifs).toEqual([]);
  });

  it("les messages du backend ne renvoient plus vers le Trousseau d'accès de macOS", () => {
    const interdit = /Trousseau d'accès|Toujours autoriser|trousseau macOS|quand macOS|sauvegarde du Mac|sur ce Mac/;
    const fautifs = SOURCES_RUST.filter((f) => interdit.test(lire(f)));
    expect(fautifs).toEqual([]);
  });

  it('plus aucune dépendance propre à macOS dans Cargo.toml', () => {
    const cargo = lire('src-tauri/Cargo.toml');
    expect(cargo).not.toMatch(/target_os = "macos"|security-framework|core-foundation/);
  });

  it('une erreur de communication interne ne parle plus du Mac ni de l’iPhone', () => {
    const m = getErrorMessage('TypeError: Failed to fetch');
    expect(m).toMatch(/relancez/);
    expect(m).toMatch(/même réseau/);
    expect(m).not.toMatch(/\bMac\b|iPhone|Wi-Fi/);
  });
});
