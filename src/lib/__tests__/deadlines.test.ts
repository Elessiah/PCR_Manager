// Ces calculs ne doivent dépendre d'AUCUN fuseau : la CI exécute ce fichier sous
// Europe/Paris (où l'ancien calcul new Date(iso) + setMonth + toISOString perdait
// un jour au passage à l'heure d'été), UTC et America/New_York.

import { describe, it, expect } from 'vitest';
import { addMonthsIso } from '../dates';
import { habilitationDeadlines, latestVerifications, verificationDeadline, visiteMedicaleDeadline } from '../deadlines';
import type { Habilitation } from '../../types/domain';

function hab(overrides: Partial<Habilitation> = {}): Habilitation {
  return {
    id: 1,
    travailleur_id: 1,
    dosimetrie_passive_date: null,
    dosimetrie_operationnelle_date: null,
    formation_rp_travailleurs_date: null,
    formation_rp_patients_date: null,
    visite_medicale_date: null,
    visite_medicale_date_peremption: null,
    visite_medicale_duree_mois: null,
    updated_at: '2024-01-01T00:00:00Z',
    delai_alerte_dosimetrie_passive: null,
    delai_alerte_dosimetrie_op: null,
    delai_alerte_formation_rp_trav: null,
    delai_alerte_formation_rp_pat: null,
    delai_alerte_visite_med: null,
    ...overrides,
  };
}

describe('addMonthsIso (indépendant du fuseau)', () => {
  it('15/01 + 6 mois = 15/07 (pas de décalage au passage à l\'heure d\'été)', () => {
    expect(addMonthsIso('2024-01-15', 6)).toBe('2024-07-15');
  });

  it('29/02 + 12 mois = 28/02 (pas de débordement au 01/03)', () => {
    expect(addMonthsIso('2024-02-29', 12)).toBe('2025-02-28');
  });

  it('31/01 + 1 mois = dernier jour de février', () => {
    expect(addMonthsIso('2023-01-31', 1)).toBe('2023-02-28');
    expect(addMonthsIso('2024-01-31', 1)).toBe('2024-02-29');
  });

  it('accepte des mois négatifs', () => {
    expect(addMonthsIso('2024-07-15', -6)).toBe('2024-01-15');
  });
});

describe('verificationDeadline', () => {
  it('annuelle interne : +12 mois', () => {
    expect(verificationDeadline({ type_: 'annuelle_interne', date_realisation: '2024-03-15' })).toBe('2025-03-15');
  });

  it('triennale externe : +36 mois', () => {
    expect(verificationDeadline({ type_: 'triennale_externe', date_realisation: '2024-02-29' })).toBe('2027-02-28');
  });

  it('autre type : pas d\'échéance', () => {
    expect(verificationDeadline({ type_: 'autre', date_realisation: '2024-03-15' })).toBeNull();
  });
});

describe('visiteMedicaleDeadline', () => {
  it('date de péremption explicite prioritaire', () => {
    expect(visiteMedicaleDeadline(hab({
      visite_medicale_date: '2024-01-15',
      visite_medicale_duree_mois: 24,
      visite_medicale_date_peremption: '2024-06-01',
    }))).toBe('2024-06-01');
  });

  it('sinon date + durée en mois', () => {
    expect(visiteMedicaleDeadline(hab({ visite_medicale_date: '2024-01-15', visite_medicale_duree_mois: 6 }))).toBe('2024-07-15');
  });

  it('sinon date + 12 mois (durée null ou 0)', () => {
    expect(visiteMedicaleDeadline(hab({ visite_medicale_date: '2024-02-29' }))).toBe('2025-02-28');
    expect(visiteMedicaleDeadline(hab({ visite_medicale_date: '2024-02-29', visite_medicale_duree_mois: 0 }))).toBe('2025-02-28');
  });

  it('aucune date : null', () => {
    expect(visiteMedicaleDeadline(hab())).toBeNull();
  });
});

describe('habilitationDeadlines', () => {
  it('applique les durées réglementaires', () => {
    expect(habilitationDeadlines(hab({
      dosimetrie_passive_date: '2024-01-15',
      dosimetrie_operationnelle_date: '2024-02-29',
      formation_rp_travailleurs_date: '2024-03-31',
      formation_rp_patients_date: '2024-02-29',
      visite_medicale_date: '2024-01-15',
    }))).toEqual({
      dosimetriePassive: '2026-01-15',
      dosimetrieOperationnelle: '2026-02-28',
      formationRpTravailleurs: '2027-03-31',
      formationRpPatients: '2031-02-28',
      visiteMedicale: '2025-01-15',
    });
  });

  it('dates absentes : null partout', () => {
    expect(habilitationDeadlines(hab())).toEqual({
      dosimetriePassive: null,
      dosimetrieOperationnelle: null,
      formationRpTravailleurs: null,
      formationRpPatients: null,
      visiteMedicale: null,
    });
  });
});

describe('latestVerifications (dates héritées, H4)', () => {
  const verif = (id: number, date_realisation: string, appareil_id = 1, type_ = 'annuelle_interne') =>
    ({ id, appareil_id, type_, date_realisation });

  it('latestVerifications_legacyJjMmAaaa_pickedOverOlderIso', () => {
    const latest = latestVerifications([verif(1, '2016-03-01'), verif(2, '02/11/2016')]);

    expect(latest.get('1:annuelle_interne')?.id).toBe(2);
  });

  it('latestVerifications_olderLegacyJjMmAaaa_notPickedOverNewerIso', () => {
    // « 12/01/2016 » (12 janvier) : new Date() le lisait 1er décembre, plus récent à tort.
    const latest = latestVerifications([verif(1, '2016-03-01'), verif(2, '12/01/2016')]);

    expect(latest.get('1:annuelle_interne')?.id).toBe(1);
  });

  it('latestVerifications_yearFirstLegacy_comparedByDay', () => {
    const latest = latestVerifications([verif(1, '2016/11/02'), verif(2, '2016-06-30')]);

    expect(latest.get('1:annuelle_interne')?.id).toBe(1);
  });

  it('latestVerifications_sameDayDifferentFormats_keepsFirst', () => {
    const latest = latestVerifications([verif(1, '2016-11-02'), verif(2, '2016/11/02 00:00:00')]);

    expect(latest.get('1:annuelle_interne')?.id).toBe(1);
  });

  it('latestVerifications_unreadableDate_neverPickedOverReadable', () => {
    const latest = latestVerifications([verif(1, 'inconnue'), verif(2, '2025-06-01')]);

    expect(latest.get('1:annuelle_interne')?.id).toBe(2);
  });

  it('latestVerifications_differentAppareilsAndTypes_keptSeparately', () => {
    const latest = latestVerifications([
      verif(1, '2020-01-01', 1, 'annuelle_interne'),
      verif(2, '2021-01-01', 1, 'triennale_externe'),
      verif(3, '2022-01-01', 2, 'annuelle_interne'),
    ]);

    expect([...latest.entries()].map(([k, v]) => [k, v.id])).toEqual([
      ['1:annuelle_interne', 1],
      ['1:triennale_externe', 2],
      ['2:annuelle_interne', 3],
    ]);
  });
});
