// Délai d'alerte « À prévoir » des items d'habilitation (dosimétries, formations RP, visite médicale).
//
// Règle unique, partagée par la fiche travailleur, la page Actions, le tableau de bord et la sidebar :
//   1. délai personnalisé du travailleur (habilitation.delai_alerte_*), s'il est renseigné ;
//   2. sinon délai configuré pour l'établissement (table habilitation_config) ;
//   3. sinon valeur par défaut (DEFAULT_ALERT_DELAYS, identique aux valeurs initiales de la base).
//
// Les vérifications techniques et contrôles qualité des appareils n'ont pas de configuration :
// ils gardent le seuil fixe ALERT_MONTHS (3 mois) de appareilStatus.ts.

import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from './api';
import { habilitationDeadlines, type HabilitationDeadlines } from './deadlines';
import { statusFromDate, type StatusColor } from './status';
import type { Habilitation, HabilitationConfig } from '../types/domain';

export type HabItemType =
  | 'dosimetrie_passive'
  | 'dosimetrie_operationnelle'
  | 'formation_rp_travailleur'
  | 'formation_rp_patient'
  | 'visite_medicale';

export const HAB_ITEM_TYPES: readonly HabItemType[] = [
  'dosimetrie_passive',
  'dosimetrie_operationnelle',
  'formation_rp_travailleur',
  'formation_rp_patient',
  'visite_medicale',
];

/** Délais par défaut (mois) — mêmes valeurs que l'initialisation de habilitation_config (schema.sql). */
export const DEFAULT_ALERT_DELAYS: Readonly<Record<HabItemType, number>> = {
  dosimetrie_passive: 1,
  dosimetrie_operationnelle: 1,
  formation_rp_travailleur: 1,
  formation_rp_patient: 1,
  visite_medicale: 3,
};

type DelaiField =
  | 'delai_alerte_dosimetrie_passive'
  | 'delai_alerte_dosimetrie_op'
  | 'delai_alerte_formation_rp_trav'
  | 'delai_alerte_formation_rp_pat'
  | 'delai_alerte_visite_med';

/** Colonne du délai personnalisé du travailleur pour chaque item. */
export const HAB_DELAI_FIELD: Readonly<Record<HabItemType, DelaiField>> = {
  dosimetrie_passive: 'delai_alerte_dosimetrie_passive',
  dosimetrie_operationnelle: 'delai_alerte_dosimetrie_op',
  formation_rp_travailleur: 'delai_alerte_formation_rp_trav',
  formation_rp_patient: 'delai_alerte_formation_rp_pat',
  visite_medicale: 'delai_alerte_visite_med',
};

/** Clé de l'échéance correspondante dans habilitationDeadlines(). */
export const HAB_DEADLINE_KEY: Readonly<Record<HabItemType, keyof HabilitationDeadlines>> = {
  dosimetrie_passive: 'dosimetriePassive',
  dosimetrie_operationnelle: 'dosimetrieOperationnelle',
  formation_rp_travailleur: 'formationRpTravailleurs',
  formation_rp_patient: 'formationRpPatients',
  visite_medicale: 'visiteMedicale',
};

/** Délais configurés pour l'établissement, indexés par item_type. */
export type AlertDelayConfig = Partial<Record<string, number>>;

/** Convertit la réponse de `habilitation_config_get` en table item_type → délai (tolère une réponse invalide). */
export function alertDelayConfigMap(config: HabilitationConfig[] | null | undefined): AlertDelayConfig {
  if (!Array.isArray(config)) return {};
  const map: AlertDelayConfig = {};
  for (const c of config) {
    if (c && typeof c.item_type === 'string' && typeof c.delai_alerte_mois === 'number') {
      map[c.item_type] = c.delai_alerte_mois;
    }
  }
  return map;
}

/**
 * Délai d'alerte effectif (mois) d'un item : travailleur > établissement > défaut.
 * `hab` absent (pas encore chargé) → établissement > défaut.
 */
export function effectiveAlertDelay(
  itemType: HabItemType,
  hab: Partial<Pick<Habilitation, DelaiField>> | null | undefined,
  config: AlertDelayConfig | null | undefined,
): number {
  const perWorker = hab?.[HAB_DELAI_FIELD[itemType]];
  if (perWorker !== null && perWorker !== undefined) return perWorker;
  return config?.[itemType] ?? DEFAULT_ALERT_DELAYS[itemType];
}

export interface HabItemStatus {
  itemType: HabItemType;
  deadline: string | null;
  alertMonths: number;
  status: StatusColor;
}

/** Échéance, délai effectif et statut de chaque item d'habilitation d'un travailleur. */
export function habilitationItemStatuses(
  hab: Habilitation,
  config: AlertDelayConfig | null | undefined,
): Record<HabItemType, HabItemStatus> {
  const dl = habilitationDeadlines(hab);
  const out = {} as Record<HabItemType, HabItemStatus>;
  for (const itemType of HAB_ITEM_TYPES) {
    const deadline = dl[HAB_DEADLINE_KEY[itemType]];
    const alertMonths = effectiveAlertDelay(itemType, hab, config);
    out[itemType] = { itemType, deadline, alertMonths, status: statusFromDate(deadline, alertMonths) };
  }
  return out;
}

/** Charge (et met en cache sous ['habilitationConfig']) les délais configurés pour l'établissement. */
export function useAlertDelayConfig(): AlertDelayConfig {
  const { data } = useQuery({
    queryKey: ['habilitationConfig'],
    queryFn: () => api.habilitation.getConfig(),
  });
  return useMemo(() => alertDelayConfigMap(data), [data]);
}
