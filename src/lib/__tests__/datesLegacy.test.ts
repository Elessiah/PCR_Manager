// Lot B : dates enregistrées dans un ancien format (valeurs héritées, fichiers importés)
// affichées et saisies en JJ/MM/AAAA. Indépendant du fuseau horaire (CI : UTC, New_York, Tokyo).
import { describe, it, expect } from 'vitest';
import { formatDateFr, isoToFr, maskFrDate, normalizeDateValue, parseFrDate, validateDate } from '../dates';
import { echeancesFromEtablissement } from '../../modules/etablissement/echeancesValidation';
import type { Etablissement } from '../../types/domain';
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

  it('normalizeDateValue_isoWithTimeWithoutZone_keepsWrittenDate', () => {
    expect(normalizeDateValue('2026-11-30T23:30:00')).toBe('2026-11-30');
  });

  it('normalizeDateValue_utcNoonTimestamp_keepsWrittenDate', () => {
    expect(normalizeDateValue('2026-11-30T12:00:00.000Z')).toBe('2026-11-30');
  });

  // Revue données 1 : date écrite gardée avec un fuseau (affichage d'avant la migration 6,
  // même règle que Rust), jamais le jour local du poste.
  it('normalizeDateValue_zonedUtcLateEvening_keepsWrittenDate', () => {
    expect(normalizeDateValue('1976-04-11T23:00:00Z')).toBe('1976-04-11');
    expect(normalizeDateValue('2026-11-30T00:30:00+14:00')).toBe('2026-11-30');
  });

  it('normalizeDateValue_zonedImpossibleDay_returnsNull', () => {
    expect(normalizeDateValue('2026-02-30T00:00:00Z')).toBeNull();
    expect(formatDateFr('2026-02-30T00:00:00Z')).toBe('2026-02-30T00:00:00Z');
  });

  it('normalizeDateValue_hour24_keepsWrittenDate', () => {
    expect(normalizeDateValue('2026-11-30T24:00:00Z')).toBe('2026-11-30');
  });

  // Revue données 2 : « t » minuscule (accepté par l'ancienne lecture RFC 3339), comme Rust.
  it('normalizeDateValue_lowercaseT_keepsWrittenDate', () => {
    expect(normalizeDateValue('1976-04-11t23:00:00z')).toBe('1976-04-11');
  });

  it('normalizeDateValue_year0999_returnsNull', () => {
    expect(normalizeDateValue('0999-01-01')).toBeNull();
  });

  it('normalizeDateValue_bomPrefixed_returnsIso', () => {
    expect(normalizeDateValue('\uFEFF2016/11/02')).toBe('2016-11-02');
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

  it('formatDateFr_unreadableDate_shownRaw', () => {
    expect(formatDateFr(' 2026-02-30 ')).toBe('2026-02-30');
    expect(formatDateFr('12/04/76', '')).toBe('12/04/76');
  });

  it('formatDateFr_absent_returnsFallback', () => {
    expect(formatDateFr(null)).toBe('—');
    expect(formatDateFr('', '')).toBe('');
  });

  it('isoToFr_unreadableDate_returnsEmpty', () => {
    expect(isoToFr('2026-02-30')).toBe('');
  });
});

describe('parseFrDate / maskFrDate — date collée année en tête', () => {
  it('parseFrDate_yearFirstSlashes_returnsIso', () => {
    expect(parseFrDate('2016/11/02')).toBe('2016-11-02');
  });

  it('maskFrDate_pastedYearFirst_keptAsIs', () => {
    expect(maskFrDate('2016/11/02')).toBe('2016/11/02');
  });

  it('maskFrDate_yearFirstBeingCorrected_keptAsIs', () => {
    expect(maskFrDate('2016/11/')).toBe('2016/11/');
  });
});

describe("validateDate — bornes d'année du backend (1900–2200)", () => {
  it('validateDate_year1899_notPlausible', () => {
    expect(validateDate('1899-12-31')).toMatch(/l'année 1899 doit être comprise entre 1900 et 2200/);
  });

  it('validateDate_year1900_valid', () => {
    expect(validateDate('1900-01-01')).toBeNull();
  });

  it('validateDate_year2200_valid', () => {
    expect(validateDate('2200-12-31')).toBeNull();
  });

  it('validateDate_year2201_notPlausible', () => {
    expect(validateDate('2201-01-01')).toMatch(/l'année 2201/);
  });

  it('validateDate_legacyYearTypo_notPlausible', () => {
    expect(validateDate(normalizeDateValue('1016/11/02'))).toMatch(/l'année 1016/);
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

describe('echeancesFromEtablissement — dates héritées', () => {
  it('echeancesFromEtablissement_legacyDates_normalizedToIso', () => {
    const e = {
      numero_enregistrement: 'T750123', enregistrement_date_echeance: '2029/03/31',
      irsn_date_envoi: '15/01/2025', irsn_date_echeance: null,
    } as unknown as Etablissement;

    const values = echeancesFromEtablissement(e);

    expect(values.enregistrement_date_echeance).toBe('2029-03-31');
    expect(values.irsn_date_envoi).toBe('2025-01-15');
    expect(values.irsn_date_echeance).toBe('');
  });
});

// Lot B, revue sécurité 1 : seule une vraie heure suit la date, longueur bornée, pas de ReDoS.
describe('normalizeDateValue — sécurité', () => {
  it('normalizeDateValue_freeTextAfterDate_returnsNull', () => {
    expect(normalizeDateValue('2016-11-02 2e passage, voir rapport')).toBeNull();
  });

  it('normalizeDateValue_digitsNotATime_returnsNull', () => {
    expect(normalizeDateValue('1976-04-12 9xyz')).toBeNull();
  });

  it('normalizeDateValue_timeWithoutSeconds_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02 10:30')).toBe('2016-11-02');
  });

  it('normalizeDateValue_threeDigitOffset_returnsNull', () => {
    expect(normalizeDateValue('2026-11-30T10:00+011')).toBeNull();
  });

  it('normalizeDateValue_64Chars_returnsDate', () => {
    expect(normalizeDateValue('2016/11/02'.padEnd(64))).toBe('2016-11-02');
  });

  it('normalizeDateValue_65NonBlankChars_returnsNull', () => {
    expect(normalizeDateValue('2016-11-02T10:00:00' + '0'.repeat(46))).toBeNull();
  });

  // Lot B, revue sécurité 2 : longueur mesurée après les blancs, heures d'exports courants.
  it('normalizeDateValue_blanksBeyond64_returnsDate', () => {
    expect(normalizeDateValue('2016/11/02'.padEnd(70))).toBe('2016-11-02');
  });

  it('normalizeDateValue_nbspBeyond64Bytes_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02T10:00:00.000+01:00' + '\u00a0'.repeat(20))).toBe('2016-11-02');
  });

  it('normalizeDateValue_offsetAfterSpace_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02 10:00:00 +0100')).toBe('2016-11-02');
  });

  it('normalizeDateValue_utcGmt_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02 00:00:00 UTC')).toBe('2016-11-02');
    expect(normalizeDateValue('2016-11-02T10:00gmt')).toBe('2016-11-02');
  });

  it('normalizeDateValue_amPm_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02 10:30 AM')).toBe('2016-11-02');
    expect(normalizeDateValue('2016-11-02 10:30pm Z')).toBe('2016-11-02');
  });

  it('normalizeDateValue_commaFraction_returnsDate', () => {
    expect(normalizeDateValue('2016-11-02 10:00:00,123')).toBe('2016-11-02');
  });

  it('normalizeDateValue_unknownSuffixOrDoubleSpace_returnsNull', () => {
    expect(normalizeDateValue('2016-11-02 10:00  +0100')).toBeNull();
    expect(normalizeDateValue('2016-11-02 10:00 CET')).toBeNull();
    expect(normalizeDateValue('2016-11-02 10:00 UTCx')).toBeNull();
    expect(normalizeDateValue('2016-11-02 10:00 AM AM')).toBeNull();
  });

  it('normalizeDateValue_longDigitRun_returnsNullQuickly', () => {
    const start = performance.now();

    const result = normalizeDateValue('2016-11-02 1' + '1'.repeat(50_000));

    expect(result).toBeNull();
    expect(performance.now() - start).toBeLessThan(100);
  });
});
