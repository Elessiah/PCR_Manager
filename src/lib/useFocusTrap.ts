import { useEffect, useRef, type RefObject } from 'react';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Garde le focus clavier dans une boîte de dialogue ouverte (Tab / Maj+Tab bouclent)
 * et le rend, à la fermeture, à l'élément qui l'avait avant l'ouverture.
 */
export function useFocusTrap(ref: RefObject<HTMLElement | null>, active = true): void {
  // Dernier élément ayant eu le focus hors de tout dialogue : l'autofocus du dialogue ne l'écrase pas.
  // Initialisé au premier rendu : un dialogue monté à l'ouverture voit encore le bouton déclencheur actif.
  const lastOutside = useRef<HTMLElement | null>(null);
  if (lastOutside.current === null && document.activeElement instanceof HTMLElement && document.activeElement !== document.body
    && !document.activeElement.closest('[role="dialog"]')) {
    lastOutside.current = document.activeElement;
  }

  useEffect(() => {
    const remember = (e: FocusEvent) => {
      const t = e.target;
      if (t instanceof HTMLElement && !t.closest('[role="dialog"]')) lastOutside.current = t;
    };
    document.addEventListener('focusin', remember);
    return () => document.removeEventListener('focusin', remember);
  }, []);

  useEffect(() => {
    if (!active) return;
    const previous = lastOutside.current;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Tab' || !ref.current) return;
      const items = Array.from(ref.current.querySelectorAll<HTMLElement>(FOCUSABLE));
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      const current = document.activeElement;
      if (!ref.current.contains(current)) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && current === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && current === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      if (previous?.isConnected) previous.focus();
    };
  }, [ref, active]);
}
