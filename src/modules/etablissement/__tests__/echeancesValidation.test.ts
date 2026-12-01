import { describe, it, expect } from 'vitest';
import {
  echeancesFromEtablissement,
  irsnEcheanceApresEnvoi,
  normalizeEcheances,
  validateEcheances,
  type EcheancesFormValues,
} from '../echeancesValidation';

const values = (overrides: Partial<EcheancesFormValues> = {}): EcheancesFormValues => ({
  numero_enregistrement: '',
  enregistrement_date_echeance: '',
  irsn_date_envoi: '',
  irsn_date_echeance: '',
  ...overrides,
});

describe('validateEcheances', () => {
  it('validateEcheances_allEmpty_noErrors', () => {
    expect(validateEcheances(values())).toEqual({});
  });

  it('validateEcheances_numero100Chars_valid', () => {
    expect(validateEcheances(values({ numero_enregistrement: 'É'.repeat(100) }))).toEqual({});
  });

  it('validateEcheances_numero101Chars_error', () => {
    const errors = validateEcheances(values({ numero_enregistrement: 'A'.repeat(101) }));
    expect(errors.numero_enregistrement).toContain('100 caractères maximum');
  });

  it('validateEcheances_invalidEnregistrementDate_errorWithLabel', () => {
    const errors = validateEcheances(values({ enregistrement_date_echeance: '31/04/2029' }));
    expect(errors.enregistrement_date_echeance).toContain("La date d'échéance du numéro d'enregistrement");
  });

  it('validateEcheances_incompleteEnvoi_error', () => {
    const errors = validateEcheances(values({ irsn_date_envoi: '15/01' }));
    expect(errors.irsn_date_envoi).toContain("La date d'envoi de l'inventaire IRSN est incomplète");
  });

  it('validateEcheances_irsnEcheanceEqualToEnvoi_error', () => {
    const errors = validateEcheances(values({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2026-01-15' }));
    expect(errors.irsn_date_echeance).toBe(
      "La date d'échéance de l'inventaire IRSN doit être postérieure à sa date d'envoi (15/01/2026). Par défaut : date d'envoi + 1 an.",
    );
  });

  it('validateEcheances_irsnEcheanceOneDayAfterEnvoi_valid', () => {
    expect(validateEcheances(values({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2026-01-16' }))).toEqual({});
  });

  it('validateEcheances_irsnEcheanceWithoutEnvoi_valid', () => {
    expect(validateEcheances(values({ irsn_date_echeance: '2027-01-15' }))).toEqual({});
  });
});

describe('irsnEcheanceApresEnvoi', () => {
  it('irsnEcheanceApresEnvoi_emptyEcheance_prefilled', () => {
    expect(irsnEcheanceApresEnvoi('', '2026-01-15', '')).toBe('2027-01-15');
  });

  it('irsnEcheanceApresEnvoi_echeanceWasOldDefault_followsNewEnvoi', () => {
    expect(irsnEcheanceApresEnvoi('2026-01-15', '2026-02-01', '2027-01-15')).toBe('2027-02-01');
  });

  it('irsnEcheanceApresEnvoi_manualEcheance_kept', () => {
    expect(irsnEcheanceApresEnvoi('2026-01-15', '2026-02-01', '2026-12-31')).toBe('2026-12-31');
  });

  it('irsnEcheanceApresEnvoi_incompleteEnvoi_unchanged', () => {
    expect(irsnEcheanceApresEnvoi('2026-01-15', '15/02', '2027-01-15')).toBe('2027-01-15');
  });
});

describe('normalizeEcheances / echeancesFromEtablissement', () => {
  it('normalizeEcheances_blankToNull_trimmed', () => {
    expect(normalizeEcheances(values({ numero_enregistrement: '  N-1 ', irsn_date_envoi: '2026-01-15' }))).toEqual({
      numeroEnregistrement: 'N-1',
      enregistrementDateEcheance: null,
      irsnDateEnvoi: '2026-01-15',
      irsnDateEcheance: null,
    });
  });

  it('echeancesFromEtablissement_nullFields_emptyStrings', () => {
    expect(echeancesFromEtablissement(null)).toEqual(values());
  });
});

describe('validateEcheances — années plausibles (mêmes bornes que le backend)', () => {
  it('validateEcheances_enregistrementYear2200_valid', () => {
    expect(validateEcheances(values({ enregistrement_date_echeance: '2200-12-31' }))).toEqual({});
  });

  it('validateEcheances_enregistrementYear2201_errorPlausible', () => {
    const errors = validateEcheances(values({ enregistrement_date_echeance: '2201-01-01' }));
    expect(errors.enregistrement_date_echeance).toContain("l'année 2201 doit être comprise entre 1900 et 2200");
  });

  it('validateEcheances_envoiYear1899_errorPlausible', () => {
    const errors = validateEcheances(values({ irsn_date_envoi: '1899-12-31' }));
    expect(errors.irsn_date_envoi).toContain("l'année 1899");
  });

  it('validateEcheances_envoiYear1900_valid', () => {
    expect(validateEcheances(values({ irsn_date_envoi: '1900-01-01' }))).toEqual({});
  });

  it('validateEcheances_irsnEcheanceYear2300_errorPlausible', () => {
    const errors = validateEcheances(values({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2300-01-15' }));
    expect(errors.irsn_date_echeance).toContain("l'année 2300");
  });

  it('irsnEcheanceApresEnvoi_envoi2200_echeanceUnchanged', () => {
    expect(irsnEcheanceApresEnvoi('', '2200-06-01', '')).toBe('');
  });
});
