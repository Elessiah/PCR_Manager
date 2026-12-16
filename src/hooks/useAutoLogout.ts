import { useEffect, useRef } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';

export const INACTIVITY_TIMEOUT_MS = 15 * 60 * 1000; // 15 min sans clavier ni souris (lot W2)
export const MINIMIZED_TIMEOUT_MS  = 30 * 60 * 1000; // 30 min d'application réduite
const TICK_MS            = 1_000;
// Dérive > 60 s = le PC était en veille. Jamais quelques secondes : un long calcul (import,
// export) ou le ralentissement des minuteurs d'une fenêtre masquée ne doit pas verrouiller.
export const DRIFT_THRESHOLD_MS = 60_000;

const EVENEMENTS_ACTIVITE = ['mousemove', 'mousedown', 'keydown', 'wheel', 'touchstart'] as const;

/**
 * Verrouillage automatique (lot W2, décision W2-Q8) :
 *  - mise en veille : verrouillage immédiat par le backend Rust (`PBT_APMSUSPEND`, et Win+L par
 *    `WTS_SESSION_LOCK`) ; ici, seulement un repli par une dérive du minuteur de plus de 60 s ;
 *  - 15 min sans clavier ni souris ;
 *  - application réduite pendant 30 min (vérifié au retour).
 * Le verrouillage garde l'application montée (saisie en cours conservée en mémoire).
 */
export function useVerrouillageAuto(lock: () => void, actif: boolean): void {
  const minimizedAtRef = useRef<number | null>(null);
  const lastTickRef    = useRef<number>(Date.now());
  const lastActivityRef = useRef<number>(Date.now());

  useEffect(() => {
    if (!actif) return;

    lastTickRef.current     = Date.now();
    lastActivityRef.current = Date.now();
    minimizedAtRef.current  = null;

    let active = true;

    // `lock` peut ne rien verrouiller (aucune méthode active, déjà verrouillée) : le minuteur reste
    // armé, avec un nouveau délai d'inactivité, au lieu d'être désactivé jusqu'au prochain cycle.
    const doLock = () => {
      if (!active) return;
      lastActivityRef.current = Date.now();
      minimizedAtRef.current  = null;
      lock();
    };

    const onActivity = () => { lastActivityRef.current = Date.now(); };
    for (const e of EVENEMENTS_ACTIVITE) window.addEventListener(e, onActivity, { passive: true });

    // Veille (dérive du minuteur, désactivée quand réduite : le WebView ralentit les minuteurs en
    // arrière-plan) et inactivité.
    const intervalId = setInterval(() => {
      if (!active) return;
      const now     = Date.now();
      const elapsed = now - lastTickRef.current;
      lastTickRef.current = now;
      if (minimizedAtRef.current === null && !document.hidden && elapsed > TICK_MS + DRIFT_THRESHOLD_MS) {
        doLock();
        return;
      }
      if (now - lastActivityRef.current >= INACTIVITY_TIMEOUT_MS) doLock();
    }, TICK_MS);

    // Réduction via les événements de focus Tauri (absents en mode navigateur).
    let unlisten: (() => void) | undefined;
    try {
      getCurrentWindow()
        .onFocusChanged(async ({ payload: focused }: { payload: boolean }) => {
          if (!active) return;
          if (focused) {
            const wasMinimizedAt   = minimizedAtRef.current;
            minimizedAtRef.current = null;
            lastTickRef.current    = Date.now();
            if (wasMinimizedAt !== null && Date.now() - wasMinimizedAt >= MINIMIZED_TIMEOUT_MS) {
              doLock();
            }
          } else {
            const minimized = await getCurrentWindow().isMinimized();
            if (minimized && minimizedAtRef.current === null) {
              minimizedAtRef.current = Date.now();
            }
          }
        })
        .then((fn: () => void) => { unlisten = fn; });
    } catch {
      // Mode navigateur sans contexte Tauri : détection de la réduction indisponible.
    }

    return () => {
      active = false;
      clearInterval(intervalId);
      for (const e of EVENEMENTS_ACTIVITE) window.removeEventListener(e, onActivity);
      unlisten?.();
    };
  }, [actif, lock]);
}
