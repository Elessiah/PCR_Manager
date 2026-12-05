// @vitest-environment node
// Version affichée en bas à droite de l'écran de démarrage : index.html transformé par la
// configuration Vite réelle (plugin vite-app-version.ts).
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import { createServer, type ViteDevServer } from 'vite';

const ROOT = resolve(__dirname, '../..');
const INDEX = readFileSync(resolve(ROOT, 'index.html'), 'utf-8');
const PKG = JSON.parse(readFileSync(resolve(ROOT, 'package.json'), 'utf-8')) as { version: string };
const TAURI = JSON.parse(readFileSync(resolve(ROOT, 'src-tauri/tauri.conf.json'), 'utf-8')) as { version: string };
const PLACEHOLDER = '%APP_VERSION%';

let server: ViteDevServer;

async function transform(html: string): Promise<string> {
  return server.transformIndexHtml('/', html);
}

describe("version de l'application sur l'écran de démarrage", () => {
  beforeAll(async () => {
    server = await createServer({
      configFile: resolve(ROOT, 'vite.config.ts'),
      root: ROOT,
      logLevel: 'silent',
      server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    });
  });

  afterAll(async () => {
    await server?.close();
  });

  it("index.html prévoit l'emplacement de la version dans l'écran de démarrage", () => {
    const splash = INDEX.slice(INDEX.indexOf('<div id="splash">'), INDEX.indexOf('<div id="root">'));
    expect(splash).toContain(`<p id="splash-version" data-splash-version>Version ${PLACEHOLDER}</p>`);
  });

  it('la configuration Vite remplace la version par celle de package.json', async () => {
    const html = await transform(INDEX);
    expect(html).not.toContain(PLACEHOLDER);
    expect(html).toContain(`Version ${PKG.version}</p>`);
  });

  it('remplace toutes les occurrences', async () => {
    const html = await transform(`<html><body><p>${PLACEHOLDER}</p><i>${PLACEHOLDER}</i></body></html>`);
    expect(html).toContain(`<p>${PKG.version}</p><i>${PKG.version}</i>`);
  });

  it("la version de package.json est celle de l'application Tauri", () => {
    expect(PKG.version).toBe(TAURI.version);
  });
});
