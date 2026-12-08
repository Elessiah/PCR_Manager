import { useQuery } from '@tanstack/react-query';
import { api } from '../lib/api';
import { useEtablissementId } from '../context/EtablissementActifContext';
import type { Etablissement } from '../types/domain';

/** Établissement actif (même cache ['etablissement', id] que la fiche, la sidebar et la topbar). */
export function useEtablissement(): Etablissement | null {
  const etablissementId = useEtablissementId();
  const { data } = useQuery({
    queryKey: ['etablissement', etablissementId],
    queryFn: async () => (await api.etablissement.get(etablissementId)) ?? null,
    staleTime: 60_000,
  });
  return data ?? null;
}
