// Fermeture d'une fenêtre par un clic sur son fond plein écran, sans perte de saisie accidentelle.
import { useRef } from 'react';
import type React from 'react';

/**
 * Le fond ne ferme la fenêtre que pour un clic commencé ET terminé sur lui (ou sur le cadre
 * intérieur `cadreRef`), hors de sa barre de défilement : glisser la barre (toujours visible
 * avec une souris sur macOS), ou relâcher hors de la fenêtre une sélection de texte commencée
 * dans un champ (le `click` part alors de l'ancêtre commun, le fond), ne perd pas la saisie.
 * `bloque` (saisie en cours) : le fond ne ferme jamais.
 */
export function useClicFond(onClose: () => void, bloque = false) {
  const fondRef = useRef<HTMLDivElement>(null);
  const cadreRef = useRef<HTMLDivElement>(null);
  const pressionSurFond = useRef(false);
  const estFond = (cible: EventTarget | null) =>
    cible !== null && (cible === fondRef.current || cible === cadreRef.current);
  const onMouseDown = (e: React.MouseEvent) => {
    const fond = fondRef.current;
    // Barre de défilement verticale du fond : à droite de sa zone utile (`clientWidth`).
    const surBarre = !!fond && fond.offsetWidth > fond.clientWidth
      && e.clientX - fond.getBoundingClientRect().left >= fond.clientWidth;
    pressionSurFond.current = estFond(e.target) && !surBarre;
  };
  const onClick = (e: React.MouseEvent) => {
    const fermer = pressionSurFond.current && estFond(e.target) && !bloque;
    pressionSurFond.current = false;
    if (fermer) onClose();
  };
  return { fondRef, cadreRef, onMouseDown, onClick };
}
