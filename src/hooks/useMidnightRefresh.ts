import { useEffect, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { todayIso } from '../lib/dates';

/** Délai (ms) jusqu'au prochain minuit local (+1 s de marge). */
function msUntilNextMidnight(): number {
  const now = new Date();
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(0, 0, 1, 0);
  return tomorrow.getTime() - now.getTime();
}

/**
 * Date du jour (ISO, heure locale) mise à jour à chaque minuit : à placer dans les
 * dépendances des `useMemo` qui calculent un statut par rapport à aujourd'hui, pour
 * qu'ils se recalculent même si les données (partagées structurellement par React
 * Query) n'ont pas changé.
 */
export function useTodayIso(): string {
  const [today, setToday] = useState(todayIso);

  useEffect(() => {
    let timeoutId: ReturnType<typeof setTimeout>;
    const schedule = () => {
      timeoutId = setTimeout(() => {
        setToday(todayIso());
        schedule();
      }, msUntilNextMidnight());
    };
    schedule();
    return () => clearTimeout(timeoutId);
  }, []);

  return today;
}

/**
 * Invalide le cache React Query à chaque minuit afin que les statuts basés
 * sur la date (en_retard, a_prevoir, valide) se recalculent automatiquement
 * sans intervention de l'utilisateur. Retourne la date du jour (cf. useTodayIso).
 */
export function useMidnightRefresh(): string {
  const qc = useQueryClient();
  const today = useTodayIso();

  useEffect(() => {
    let timeoutId: ReturnType<typeof setTimeout>;

    const scheduleNextRefresh = () => {
      timeoutId = setTimeout(() => {
        qc.invalidateQueries();
        scheduleNextRefresh();
      }, msUntilNextMidnight());
    };

    scheduleNextRefresh();
    return () => clearTimeout(timeoutId);
  }, [qc]);

  return today;
}
