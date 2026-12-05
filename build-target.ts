// Cible de compilation du frontend (esbuild), partagée par vite.config.ts et son test.
// Safari 13 = WebKit de macOS 10.13 à 10.15 sans mise à jour de Safari, macOS minimal de Tauri 2.
export const BUILD_TARGET = ['es2019', 'safari13'];
