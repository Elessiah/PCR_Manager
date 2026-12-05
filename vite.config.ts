import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { fileURLToPath } from 'node:url'
import { readFileSync } from 'node:fs'
import { appVersionPlugin } from './vite-app-version'

const { version } = JSON.parse(
  readFileSync(new URL('./package.json', import.meta.url), 'utf-8'),
) as { version: string }

// https://vitejs.dev/config/
export default defineConfig(({ mode }) => ({
  plugins: [react(), appVersionPlugin(version)],
  clearScreen: false,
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
