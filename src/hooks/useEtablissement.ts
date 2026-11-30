import { useQuery } from '@tanstack/react-query';
import { api } from '../lib/api';
import type { Etablissement } from '../types/domain';

/** Établissement n°1 (même cache ['etablissement', 1] que la fiche, la sidebar et la topbar). */
export function useEtablissement(): Etablissement | null {
  const { data } = useQuery({
    queryKey: ['etablissement', 1],
    queryFn: async () => (await api.etablissement.get(1)) ?? null,
    staleTime: 60_000,
  });
  return data ?? null;
}
