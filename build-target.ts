// Cible de compilation du frontend (Oxc / Rolldown depuis Vite 8, lot W4b), partagée par vite.config.ts et son test.
// L'interface s'affiche dans WebView2 (Chromium Edge) sous Windows 11 : cible minimale
// Chrome 130 / ES2024 (décision utilisateur du 15/12/2026, lot W4), gardée par build-target.test.ts.
export const BUILD_TARGET = ['es2024', 'chrome130'];
