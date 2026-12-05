// Caches liés à la formation aux appareils (lot G) : dates du travailleur, travailleurs affectés
// à un appareil, appareils « À former » (Actions, tableau de bord, barre latérale), statut
// d'habilitation (formations_ok) et affectations (une saisie assigne l'appareil).

import type { QueryClient } from '@tanstack/react-query';

export const formationsTravailleurKey = (travailleurId: number) => ['formations', 'travailleur', travailleurId] as const;
export const formationsAppareilKey = (appareilId: number) => ['formations', 'appareil', appareilId] as const;
export const A_FORMER_KEY = ['formations', 'aFormer'] as const;

/** Après une saisie, une modification ou un effacement de formation. */
export function invalidateFormations(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: ['formations'] });
  qc.invalidateQueries({ queryKey: ['habilitation'] });
  qc.invalidateQueries({ queryKey: ['travailleurAppareils'] });
}
