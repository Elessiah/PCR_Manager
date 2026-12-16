import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath } from 'node:url'
import { readFileSync } from 'node:fs'
import { appVersionPlugin } from './vite-app-version'
import { BUILD_TARGET } from './build-target'

const { version } = JSON.parse(
  readFileSync(new URL('./package.json', import.meta.url), 'utf-8'),
) as { version: string }

// https://vitejs.dev/config/
export default defineConfig(({ mode }) => ({
  // Tailwind 4 : plugin Vite officiel (la configuration est dans src/index.css, bloc @theme).
  plugins: [react(), tailwindcss(), appVersionPlugin(version)],
  clearScreen: false,
  // Pas de PostCSS : Tailwind 4 passe par son plugin Vite. Config vide explicite pour que Vite
  // ne remonte pas chercher un postcss.config.js dans un dossier parent.
  css: { postcss: {} },
  build: {
    // Tauri affiche l'interface dans WebView2 (Windows 11) : cible minimale Chrome 130 / ES2024,
    // gardée par build-target.test.ts (décision utilisateur du 15/12/2026, lot W4).
    target: BUILD_TARGET,
    // Les polices restent des fichiers (jamais intégrées en `data:`) : la CSP du webview
    // n'autorise que `font-src 'self'`, une police en `data:` serait bloquée.
    assetsInlineLimit: (file: string) => (/\.(woff2?|ttf|otf)$/i.test(file) ? false : undefined),
  },
  server: {
    port: 1420,
    strictPort: true,
    // Ne pas surveiller le backend : un `cargo build` verrouille des .exe dans
    // src-tauri/target et fait planter le watcher (EBUSY), ce qui coupe le serveur.
    watch: { ignored: ['**/src-tauri/**'] },
  },
  resolve: {
    // Dev bypass : en mode non-production, @tauri-apps/api/core est remplacé
    // par tauri-proxy.ts qui délègue au vrai invoke si __TAURI_INTERNALS__
    // est présent (tauri:dev), sinon utilise le store mock en mémoire.
    alias: mode !== 'production' ? {
      '@tauri-apps/api/core': fileURLToPath(
        new URL('./src/lib/tauri-proxy.ts', import.meta.url)
      ),
    } : {},
  },
}))
