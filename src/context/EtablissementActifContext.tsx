import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../lib/api';
import { getErrorMessage } from '../lib/errors';
import type { Etablissement } from '../types/domain';

/**
 * Établissement actif (lot T) : toutes les pages et commandes de données sont filtrées sur lui.
 * Seul son identifiant (donnée non sensible) est gardé entre deux lancements, dans le stockage
 * local de la fenêtre.
 */
export const CLE_ETABLISSEMENT_ACTIF = 'pcr.etablissementActif';

interface EtablissementActifValue {
  /** Identifiant de l'établissement actif (toujours un établissement existant). */
  etablissementId: number;
  /** Tous les établissements du poste, par ordre de création. */
  etablissements: Etablissement[];
  /** Change d'établissement actif (mémorisé pour le prochain lancement). */
  choisir: (id: number) => void;
}

const EtablissementActifContext = createContext<EtablissementActifValue | null>(null);

function lireMemorise(): number | null {
  try {
    const v = Number(window.localStorage.getItem(CLE_ETABLISSEMENT_ACTIF));
    return Number.isInteger(v) && v > 0 ? v : null;
  } catch {
    return null;
  }
}

function memoriser(id: number) {
  try {
    window.localStorage.setItem(CLE_ETABLISSEMENT_ACTIF, String(id));
  } catch {
    // Stockage indisponible : l'établissement actif ne sera simplement pas retenu.
  }
}

/** Établissement à afficher : celui choisi s'il existe encore, sinon le premier créé. */
export function resoudreEtablissementActif(liste: Etablissement[], choisi: number | null): number | null {
  if (liste.length === 0) return null;
  if (choisi !== null && liste.some((e) => e.id === choisi)) return choisi;
  return liste.reduce((min, e) => (e.id < min ? e.id : min), liste[0].id);
}

export function EtablissementActifProvider({ children }: { children: ReactNode }) {
  const [choisi, setChoisi] = useState<number | null>(lireMemorise);
  const { data, error, isLoading, refetch } = useQuery({
    queryKey: ['etablissements'],
    queryFn: () => api.etablissement.list(),
  });
  const etablissements = useMemo(() => {
    const liste = Array.isArray(data) ? [...data] : [];
    liste.sort((a, b) => a.id - b.id);
    return liste;
  }, [data]);
  const etablissementId = resoudreEtablissementActif(etablissements, choisi);

  // Établissement retenu disparu (supprimé, autre base) : le suivant affiché est mémorisé.
  useEffect(() => {
    if (etablissementId !== null && etablissementId !== choisi) {
      setChoisi(etablissementId);
      memoriser(etablissementId);
    }
  }, [etablissementId, choisi]);

  const choisir = useCallback((id: number) => {
    setChoisi(id);
    memoriser(id);
  }, []);

  const value = useMemo(
    () => (etablissementId === null ? null : { etablissementId, etablissements, choisir }),
    [etablissementId, etablissements, choisir],
  );

  if (value === null) {
    if (isLoading) return null;
    return (
      <div className="h-screen grid place-items-center bg-bg">
        <div className="max-w-md text-center px-6">
          <p className="text-[14px] text-text font-semibold">Impossible de charger les établissements.</p>
          <p className="text-[13px] text-textSoft mt-2">
            {error ? getErrorMessage(error) : 'Aucun établissement sur ce poste.'}
          </p>
          <button
            type="button"
            onClick={() => { void refetch(); }}
            className="mt-4 px-3 py-1.5 text-xs font-semibold text-white bg-accent hover:bg-accentHover border border-accentBorder rounded-md"
          >
            Réessayer
          </button>
        </div>
      </div>
    );
  }
  return <EtablissementActifContext.Provider value={value}>{children}</EtablissementActifContext.Provider>;
}

/** Établissement actif fixé (tests des composants, sans chargement de la liste). */
export function EtablissementActifFixe({ etablissementId, etablissements = [], choisir = () => {}, children }: {
  etablissementId: number;
  etablissements?: Etablissement[];
  choisir?: (id: number) => void;
  children: ReactNode;
}) {
  const value = useMemo(() => ({ etablissementId, etablissements, choisir }), [etablissementId, etablissements, choisir]);
  return <EtablissementActifContext.Provider value={value}>{children}</EtablissementActifContext.Provider>;
}

export function useEtablissementActif(): EtablissementActifValue {
  const v = useContext(EtablissementActifContext);
  if (!v) throw new Error('useEtablissementActif hors de EtablissementActifProvider');
  return v;
}

/** Identifiant de l'établissement actif. */
export function useEtablissementId(): number {
  return useEtablissementActif().etablissementId;
}
