import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  etablissementEcheances,
  etablissementLabel,
  irsnEcheanceParDefaut,
} from '../etablissementEcheances';
import type { Etablissement } from '../../types/domain';

// Aujourd'hui = 27/05/2026.
const FIXED_DATE = new Date('2026-05-27T00:00:00');

const etab = (overrides: Partial<Etablissement> = {}): Etablissement => ({
  id: 1,
  denomination: 'Clinique du Parc',
  statut_juridique: null,
  siret: null,
  adresse: null,
  code_postal: null,
  ville: null,
  telephone: null,
  email: null,
  site_internet: null,
  kbis_chemin: null,
  created_at: '2025-01-01',
  updated_at: '2025-01-01',
  numero_enregistrement: null,
  enregistrement_date_echeance: null,
  irsn_date_envoi: null,
  irsn_date_echeance: null,
  ...overrides,
});

const statusOf = (e: Etablissement, type: 'enregistrement' | 'inventaire_irsn') =>
  etablissementEcheances(e).find(x => x.type === type)!.status;

describe('etablissementEcheances', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(FIXED_DATE);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('etablissementEcheances_null_returnsEmpty', () => {
    expect(etablissementEcheances(null)).toEqual([]);
    expect(etablissementEcheances(undefined)).toEqual([]);
  });

  it('etablissementEcheances_arrayResponse_returnsEmpty', () => {
    expect(etablissementEcheances([] as unknown as Etablissement)).toEqual([]);
  });

  it('etablissementEcheances_noDates_bothNonApplicable', () => {
    expect(etablissementEcheances(etab())).toEqual([
      { type: 'enregistrement', libelle: "Numéro d'enregistrement", deadline: null, alertMonths: 6, status: 'non_applicable' },
      { type: 'inventaire_irsn', libelle: 'Inventaire IRSN', deadline: null, alertMonths: 1, status: 'non_applicable' },
    ]);
  });

  it('etablissementEcheances_enregistrementIn5Months_aPrevoir', () => {
    expect(statusOf(etab({ enregistrement_date_echeance: '2026-10-27' }), 'enregistrement')).toBe('a_prevoir');
  });

  it('etablissementEcheances_enregistrementAtExactly6Months_aPrevoir', () => {
    expect(statusOf(etab({ enregistrement_date_echeance: '2026-11-27' }), 'enregistrement')).toBe('a_prevoir');
  });

  it('etablissementEcheances_enregistrementOneDayAfter6Months_valide', () => {
    expect(statusOf(etab({ enregistrement_date_echeance: '2026-11-28' }), 'enregistrement')).toBe('valide');
  });

  it('etablissementEcheances_irsnIn3Weeks_aPrevoir', () => {
    expect(statusOf(etab({ irsn_date_echeance: '2026-06-17' }), 'inventaire_irsn')).toBe('a_prevoir');
  });

  it('etablissementEcheances_irsnIn2Months_valide', () => {
    expect(statusOf(etab({ irsn_date_echeance: '2026-07-27' }), 'inventaire_irsn')).toBe('valide');
  });

  it('etablissementEcheances_deadlineToday_enRetard', () => {
    expect(statusOf(etab({ irsn_date_echeance: '2026-05-27' }), 'inventaire_irsn')).toBe('en_retard');
  });

  it('etablissementEcheances_deadlinePast_enRetard', () => {
    expect(statusOf(etab({ enregistrement_date_echeance: '2025-12-31' }), 'enregistrement')).toBe('en_retard');
  });
});

describe('irsnEcheanceParDefaut', () => {
  it('irsnEcheanceParDefaut_validDate_plusOneYear', () => {
    expect(irsnEcheanceParDefaut('2026-01-15')).toBe('2027-01-15');
  });

  it('irsnEcheanceParDefaut_29February_28FebruaryNextYear', () => {
    expect(irsnEcheanceParDefaut('2024-02-29')).toBe('2025-02-28');
  });

  it('irsnEcheanceParDefaut_anneeSousLaBorne_returnsNull', () => {
    expect(irsnEcheanceParDefaut('1850-01-15')).toBeNull();
    expect(irsnEcheanceParDefaut('1900-01-15')).toBe('1901-01-15');
  });

  it('irsnEcheanceParDefaut_invalidOrEmpty_returnsNull', () => {
    expect(irsnEcheanceParDefaut('15/01/2026')).toBeNull();
    expect(irsnEcheanceParDefaut('')).toBeNull();
    expect(irsnEcheanceParDefaut(null)).toBeNull();
  });
});

describe('etablissementLabel', () => {
  it('etablissementLabel_denomination_returnsIt', () => {
    expect(etablissementLabel(etab())).toBe('Clinique du Parc');
  });

  it('etablissementLabel_blankDenomination_fallback', () => {
    expect(etablissementLabel(etab({ denomination: '  ' }))).toBe('Établissement');
    expect(etablissementLabel(null)).toBe('Établissement');
  });
});

describe("irsnEcheanceParDefaut — bornes d'année", () => {
  it('irsnEcheanceParDefaut_envoi2199Dec31_returns2200Dec31', () => {
    expect(irsnEcheanceParDefaut('2199-12-31')).toBe('2200-12-31');
  });

  it('irsnEcheanceParDefaut_envoi2200Jan01_returnsNull', () => {
    expect(irsnEcheanceParDefaut('2200-01-01')).toBeNull();
  });
});
