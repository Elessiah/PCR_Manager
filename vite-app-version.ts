// Injecte la version de l'application (package.json, tenue à jour par release-please) dans
// index.html, à la place de %APP_VERSION% : l'écran de démarrage l'affiche avant même que
// le bundle JavaScript ne soit chargé.
import type { Plugin } from 'vite';

const PLACEHOLDER = '%APP_VERSION%';

export function appVersionPlugin(version: string): Plugin {
  if (!/^[0-9A-Za-z.+-]+$/.test(version)) {
    throw new Error(`Version d'application invalide dans package.json : ${version}`);
  }
  return {
    name: 'pcr-app-version',
    transformIndexHtml: html => html.split(PLACEHOLDER).join(version),
  };
}
