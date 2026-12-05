// Caches liés aux évaluations des compétences (lot F) : historique du travailleur, dernières
// évaluations (Actions, tableau de bord, barre latérale, page Évaluations) et statut
// d'habilitation (evaluation_ok).

import type { QueryClient } from '@tanstack/react-query';

export const evaluationsKey = (travailleurId: number) => ['evaluations', 'travailleur', travailleurId] as const;
export const DERNIERES_KEY = ['evaluations', 'dernieres'] as const;

export function invalidateEvaluations(qc: QueryClient, travailleurId: number): void {
  qc.invalidateQueries({ queryKey: ['evaluations'] });
  qc.invalidateQueries({ queryKey: ['habilitation', travailleurId] });
}
