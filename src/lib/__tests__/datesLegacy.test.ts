// Lot B : dates enregistrées dans un ancien format (valeurs héritées, fichiers importés)
// affichées et saisies en JJ/MM/AAAA. Indépendant du fuseau horaire (CI : UTC, New_York, Tokyo).
import { describe, it, expect } from 'vitest';
import { formatDateFr, isoToFr, maskFrDate, normalizeDateValue, parseFrDate } from '../dates';
import { travailleurToValues } from '../../modules/travailleurs/travailleurForm';
import type { Travailleur } from '../../types/domain';

describe('normalizeDateValue', () => {
  it('normalizeDateValue_isoDate_returnsSame', () => {
    expect(normalizeDateValue('1976-04-12')).toBe('1976-04-12');
  });

  it('normalizeDateValue_yearFirstSlashes_returnsIso', () => {
    expect(normalizeDateValue('2016/11/02')).toBe('2016-11-02');
  });

  it('normalizeDateValue_isoWithSqliteTime_keepsWrittenDate', () => {
    expect(normalizeDateValue('1976-04-12 00:00:00')).toBe('1976-04-12');
  });

  it('normalizeDateValue_isoWithUtcTimeLateInDay_noTimezoneShift', () => {
    expect(normalizeDateValue('2026-11-30T23:30:00Z')).toBe('2026-11-30');
  });

  it('normalizeDateValue_spacesDotsSingleDigits_paddedIso', () => {
    expect(normalizeDateValue(' 2016.1.2 ')).toBe('2016-01-02');
  });

  it('normalizeDateValue_dayFirst_returnsIso', () => {
    expect(normalizeDateValue('02/11/2016')).toBe('2016-11-02');
  });

  it('normalizeDateValue_nonexistentYearFirstDate_returnsNull', () => {
    expect(normalizeDateValue('2026-02-30')).toBeNull();
  });

  it('normalizeDateValue_nonexistentDayFirstDate_returnsNull', () => {
    expect(normalizeDateValue('31/04/2024')).toBeNull();
  });

  it('normalizeDateValue_emptyOrNull_returnsNull', () => {
    expect(normalizeDateValue('')).toBeNull();
    expect(normalizeDateValue('   ')).toBeNull();
    expect(normalizeDateValue(null)).toBeNull();
  });

  it('normalizeDateValue_partialOrTwoDigitYear_returnsNull', () => {
    expect(normalizeDateValue('15/03')).toBeNull();
    expect(normalizeDateValue('15/03/85')).toBeNull();
  });

  it('normalizeDateValue_trailingGarbage_returnsNull', () => {
    expect(normalizeDateValue('2016-11-02x')).toBeNull();
  });
});

describe('isoToFr / formatDateFr — valeurs héritées', () => {
  it('isoToFr_yearFirstSlashes_returnsJjMmAaaa', () => {
    expect(isoToFr('2016/11/02')).toBe('02/11/2016');
  });

  it('isoToFr_isoWithTime_returnsJjMmAaaa', () => {
    expect(isoToFr('1976-04-12 00:00:00')).toBe('12/04/1976');
  });

  it('formatDateFr_unreadableDate_returnsFallback', () => {
    expect(formatDateFr('2026-02-30')).toBe('—');
  });
});

describe('parseFrDate / maskFrDate — date collée année en tête', () => {
  it('parseFrDate_yearFirstSlashes_returnsIso', () => {
    expect(parseFrDate('2016/11/02')).toBe('2016-11-02');
  });

  it('maskFrDate_pastedYearFirst_keptAsIs', () => {
    expect(maskFrDate('2016/11/02')).toBe('2016/11/02');
  });
});

describe('travailleurToValues — dates héritées', () => {
  it('travailleurToValues_legacyDates_normalizedToIso', () => {
    const t = {
      id: 1, etablissement_id: 1, nom: 'Dupont', prenom: 'Jean',
      date_naissance: '1976-04-12 00:00:00', date_debut_activite: '2016/11/02',
    } as Travailleur;

    const values = travailleurToValues(t);

    expect(values.dateNaissance).toBe('1976-04-12');
    expect(values.dateDebutActivite).toBe('2016-11-02');
  });
});
