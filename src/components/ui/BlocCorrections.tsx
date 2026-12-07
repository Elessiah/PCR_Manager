import React from 'react';

/**
 * Bloc « Valeurs enregistrées à corriger », dans la section ouverte (lot O, repris au lot O2) :
 * champs d'autres sections dont la valeur enregistrée empêche l'enregistrement de la fiche.
 * Couleurs d'avertissement existantes ; marges plutôt que `gap` (Safari 13).
 */
export function BlocCorrections({ id, children }: { id: string; children: React.ReactNode }) {
  const titreId = `${id}-corrections-titre`;
  return (
    <div role="group" aria-labelledby={titreId} className="p-3 rounded border border-warnBorder bg-warnBg space-y-3.5">
      <p id={titreId} className="text-sm text-warn leading-snug">
        Valeurs enregistrées à corriger dans d'autres sections : elles empêchent l'enregistrement et partiront avec cette section.
      </p>
      {children}
    </div>
  );
}
