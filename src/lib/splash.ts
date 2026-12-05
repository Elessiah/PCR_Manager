// Pont vers l'écran de démarrage de index.html (public/splash.js).
// Sans écran de démarrage (tests, page déjà affichée), chaque appel ne fait rien.

export type SplashStep = 'db' | 'session';

interface SplashApi {
  step: (id: string) => void;
  finish: () => void;
  fail: (message: string) => void;
}

declare global {
  interface Window {
    PCRSplash?: SplashApi;
  }
}

function splash(): SplashApi | undefined {
  return typeof window === 'undefined' ? undefined : window.PCRSplash;
}

/** Passe à l'étape indiquée (les étapes précédentes sont marquées terminées). */
export function splashStep(id: SplashStep): void {
  splash()?.step(id);
}

/** Démarrage terminé (ou erreur prise en charge par l'application) : retire l'écran. */
export function splashFinish(): void {
  splash()?.finish();
}
