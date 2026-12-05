import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { fileURLToPath } from 'node:url'
import { readFileSync } from 'node:fs'
import { appVersionPlugin } from './vite-app-version'
import { BUILD_TARGET } from './build-target'

const { version } = JSON.parse(
  readFileSync(new URL('./package.json', import.meta.url), 'utf-8'),
) as { version: string }

// https://vitejs.dev/config/
export default defineConfig(({ mode }) => ({
  plugins: [react(), appVersionPlugin(version)],
  clearScreen: false,
  build: {
    // Tauri affiche l'interface dans le WebKit du système (WKWebView), donc avec la version de
    // Safari installée sur le Mac, pas une version récente. La cible par défaut de Vite (Safari 16)
    // laisse passer des syntaxes inconnues des Mac plus anciens (ex. champs privés `#x` de
    // TanStack Query) : le bundle ne se chargeait pas (« SyntaxError: Invalid character: '#' »).
    // Cible alignée sur le macOS minimal de Tauri (10.13, Safari 13) ; voir build-target.test.ts.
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
