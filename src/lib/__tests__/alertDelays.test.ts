import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  DEFAULT_ALERT_DELAYS,
  HAB_ITEM_TYPES,
  alertDelayConfigMap,
  effectiveAlertDelay,
  habilitationItemStatuses,
} from '../alertDelays';
import type { Habilitation } from '../../types/domain';

const hab = (overrides: Partial<Habilitation> = {}): Habilitation => ({
  id: 1,
  travailleur_id: 1,
  dosimetrie_passive_date: null,
  dosimetrie_operationnelle_date: null,
  formation_rp_travailleurs_date: null,
  formation_rp_patients_date: null,
  visite_medicale_date: null,
  visite_medicale_date_peremption: null,
  visite_medicale_duree_mois: null,
  updated_at: '2025-01-01T00:00:00Z',
  delai_alerte_dosimetrie_passive: null,
  delai_alerte_dosimetrie_op: null,
  delai_alerte_formation_rp_trav: null,
  delai_alerte_formation_rp_pat: null,
  delai_alerte_visite_med: null,
  ...overrides,
});

describe('effectiveAlertDelay — priorité travailleur > établissement > défaut', () => {
  it('valeurs par défaut identiques à l\'initialisation de habilitation_config', () => {
    expect(DEFAULT_ALERT_DELAYS).toEqual({
      dosimetrie_passive: 1,
      dosimetrie_operationnelle: 1,
      formation_rp_travailleur: 1,
      formation_rp_patient: 1,
      visite_medicale: 3,
    });
  });

  it('sans délai travailleur ni config → défaut', () => {
    for (const t of HAB_ITEM_TYPES) {
      expect(effectiveAlertDelay(t, hab(), {})).toBe(DEFAULT_ALERT_DELAYS[t]);
      expect(effectiveAlertDelay(t, null, undefined)).toBe(DEFAULT_ALERT_DELAYS[t]);
    }
  });

  it('config établissement > défaut', () => {
    expect(effectiveAlertDelay('dosimetrie_passive', hab(), { dosimetrie_passive: 4 })).toBe(4);
    expect(effectiveAlertDelay('visite_medicale', undefined, { visite_medicale: 6 })).toBe(6);
    // La config d'un autre item ne s'applique pas.
    expect(effectiveAlertDelay('dosimetrie_operationnelle', hab(), { dosimetrie_passive: 4 })).toBe(1);
  });

  it('délai travailleur > config établissement > défaut', () => {
    const h = hab({
      delai_alerte_dosimetrie_passive: 6,
      delai_alerte_dosimetrie_op: 2,
      delai_alerte_formation_rp_trav: 5,
      delai_alerte_formation_rp_pat: 7,
      delai_alerte_visite_med: 1,
    });
    const config = { dosimetrie_passive: 4, dosimetrie_operationnelle: 4, formation_rp_travailleur: 4, formation_rp_patient: 4, visite_medicale: 4 };
    expect(effectiveAlertDelay('dosimetrie_passive', h, config)).toBe(6);
    expect(effectiveAlertDelay('dosimetrie_operationnelle', h, config)).toBe(2);
    expect(effectiveAlertDelay('formation_rp_travailleur', h, config)).toBe(5);
    expect(effectiveAlertDelay('formation_rp_patient', h, config)).toBe(7);
    // Délai travailleur plus court que la config : il l'emporte quand même.
    expect(effectiveAlertDelay('visite_medicale', h, config)).toBe(1);
  });

  it('délai travailleur null → on retombe sur la config', () => {
    expect(effectiveAlertDelay('formation_rp_patient', hab({ delai_alerte_formation_rp_pat: null }), { formation_rp_patient: 9 })).toBe(9);
  });
});

describe('alertDelayConfigMap', () => {
  it('indexe la config par item_type', () => {
    expect(alertDelayConfigMap([
      { item_type: 'dosimetrie_passive', delai_alerte_mois: 2 },
      { item_type: 'visite_medicale', delai_alerte_mois: 5 },
    ])).toEqual({ dosimetrie_passive: 2, visite_medicale: 5 });
  });

  it('réponse absente ou invalide → table vide (défauts)', () => {
    expect(alertDelayConfigMap(undefined)).toEqual({});
    expect(alertDelayConfigMap(null)).toEqual({});
    expect(alertDelayConfigMap({} as never)).toEqual({});
  });
});

describe('habilitationItemStatuses', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-27T00:00:00'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  // Dosimétrie passive réalisée le 2024-07-27 → échéance 2026-07-27 (dans 2 mois).
  const dosiDans2Mois = { dosimetrie_passive_date: '2024-07-27' };

  it('dosimétrie à +2 mois, délai par défaut 1 mois → À jour', () => {
    const it = habilitationItemStatuses(hab(dosiDans2Mois), {});
    expect(it.dosimetrie_passive).toEqual({ itemType: 'dosimetrie_passive', deadline: '2026-07-27', alertMonths: 1, status: 'valide' });
  });

  it('dosimétrie à +2 mois, délai travailleur 6 mois → À prévoir', () => {
    const it = habilitationItemStatuses(hab({ ...dosiDans2Mois, delai_alerte_dosimetrie_passive: 6 }), {});
    expect(it.dosimetrie_passive.alertMonths).toBe(6);
    expect(it.dosimetrie_passive.status).toBe('a_prevoir');
  });

  it('dosimétrie à +2 mois, délai établissement 3 mois → À prévoir', () => {
    const it = habilitationItemStatuses(hab(dosiDans2Mois), { dosimetrie_passive: 3 });
    expect(it.dosimetrie_passive.status).toBe('a_prevoir');
  });

  it('dates absentes → non renseigné', () => {
    const it = habilitationItemStatuses(hab(), {});
    for (const t of HAB_ITEM_TYPES) expect(it[t].status).toBe('non_applicable');
  });
});
