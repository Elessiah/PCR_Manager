import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { competenceStatus, competenceStatusLabel, statusFromDate, statusToBadgeVariant } from '../status';

describe('status', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-05-15T12:00:00Z'));
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  // Aujourd'hui : 15/05/2026 (cf. beforeEach).
  describe('competenceStatus', () => {
    it('competenceStatus_nonValideeSansPeremption_retourneNull', () => {
      expect(competenceStatus(0, null, 3)).toBeNull();
      expect(competenceStatus(undefined, undefined, 3)).toBeNull();
    });

    it('competenceStatus_desactiveeAPeremptionPassee_retourneEnRetard', () => {
      expect(competenceStatus(0, '2026-05-14', 3)).toBe('en_retard');
    });

    it('competenceStatus_nonValideePeremptionFuture_retourneNull', () => {
      expect(competenceStatus(0, '2027-05-15', 3)).toBeNull();
    });

    it('competenceStatus_valideePermanente_retourneValide', () => {
      expect(competenceStatus(1, null, 3)).toBe('valide');
    });

    it('competenceStatus_valideeDansLeDelaiAlerte_retourneAPrevoir', () => {
      expect(competenceStatus(1, '2026-07-01', 3)).toBe('a_prevoir');
    });

    it('competenceStatus_valideePeremptionAujourdhui_retourneEnRetard', () => {
      expect(competenceStatus(1, '2026-05-15', 3)).toBe('en_retard');
    });

    it('competenceStatus_valideePeremptionHeriteePassee_retourneEnRetard', () => {
      expect(competenceStatus(1, '02/11/2016', 3)).toBe('en_retard');
    });

    it('competenceStatusLabel_statuts_libellesFrancais', () => {
      expect(competenceStatusLabel).toEqual({ valide: 'Valide', a_prevoir: 'À renouveler', en_retard: 'Expirée' });
    });
  });

  describe('statusFromDate', () => {
    it('should return non_applicable for null', () => {
      expect(statusFromDate(null)).toBe('non_applicable');
    });

    it('should return non_applicable for undefined', () => {
      expect(statusFromDate(undefined)).toBe('non_applicable');
    });

    it('should return non_applicable for empty string', () => {
      expect(statusFromDate('')).toBe('non_applicable');
    });

    it('statusFromDate_dateHeriteeJjMmAaaaPassee_retourneEnRetard', () => {
      expect(statusFromDate('02/11/2016')).toBe('en_retard');
    });

    it('statusFromDate_dateHeriteeAnneeEnTeteFuture_retourneValide', () => {
      expect(statusFromDate('2027/11/02')).toBe('valide');
    });

    it('statusFromDate_dateHeriteeImpossible_retourneNonApplicable', () => {
      expect(statusFromDate('31/02/2027')).toBe('non_applicable');
    });

    it('should return non_applicable for invalid date string', () => {
      expect(statusFromDate('not-a-date')).toBe('non_applicable');
    });

    it('should return en_retard for passed deadline', () => {
      expect(statusFromDate('2026-05-14T00:00:00Z')).toBe('en_retard');
    });

    it('should return en_retard for deadline on today', () => {
      expect(statusFromDate('2026-05-15T00:00:00Z')).toBe('en_retard');
    });

    it('should return a_prevoir for deadline within alert months (default 1)', () => {
      expect(statusFromDate('2026-05-20T00:00:00Z')).toBe('a_prevoir');
    });

    it('should return valide for deadline beyond alert months', () => {
      expect(statusFromDate('2027-01-01T00:00:00Z')).toBe('valide');
    });

    it('should respect custom alertMonths parameter', () => {
      expect(statusFromDate('2026-07-15T00:00:00Z', 3)).toBe('a_prevoir');
    });

    it('should return a_prevoir for deadline at exact alert threshold', () => {
      const threshold = new Date('2026-05-15T12:00:00Z');
      threshold.setMonth(threshold.getMonth() + 1);
      expect(statusFromDate(threshold.toISOString())).toBe('a_prevoir');
    });
  });

  describe('statusToBadgeVariant', () => {
    it('should map valide to ok', () => {
      expect(statusToBadgeVariant.valide).toBe('ok');
    });

    it('should map a_prevoir to warn', () => {
      expect(statusToBadgeVariant.a_prevoir).toBe('warn');
    });

    it('should map en_retard to danger', () => {
      expect(statusToBadgeVariant.en_retard).toBe('danger');
    });

    it('should map non_applicable to neutral', () => {
      expect(statusToBadgeVariant.non_applicable).toBe('neutral');
    });
  });
});

describe('statusFromDate — seuil d\'alerte en fin de mois', () => {
  it('30/11 + 3 mois = 28/02 : une échéance au 01/03 reste « valide »', async () => {
    const { vi } = await import('vitest');
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 10, 30, 10, 0, 0));
    try {
      expect(statusFromDate('2027-02-28', 3)).toBe('a_prevoir');
      expect(statusFromDate('2027-03-01', 3)).toBe('valide');
      expect(statusFromDate('2026-11-30', 3)).toBe('en_retard');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('statusFromDate — jour inexistant', () => {
  it('une échéance « 2026-02-30 » (ou avec heure) n’est pas applicable, jamais comparée en texte', () => {
    expect(statusFromDate('2026-02-30', 3)).toBe('non_applicable');
    expect(statusFromDate('2026-02-30T10:00:00', 3)).toBe('non_applicable');
    expect(statusFromDate('2099-12-31', 3)).toBe('valide');
  });
});

describe('addMonthsIso — dates héritées', () => {
  it('« 02/11/2025 » + 12 mois = 2026-11-02, « 2025/11/02 » + 36 mois = 2028-11-02', async () => {
    const { addMonthsIso } = await import('../dates');
    expect(addMonthsIso('02/11/2025', 12)).toBe('2026-11-02');
    expect(addMonthsIso('2025/11/02', 36)).toBe('2028-11-02');
    expect(addMonthsIso('illisible', 12)).toBe('illisible');
  });
});

describe('addMonthsIso — jour inexistant et fin de mois', () => {
  it('addMonthsIso_jourInexistant_returnsValueUnchanged', async () => {
    const { addMonthsIso } = await import('../dates');
    // Le backend refuse « 2025-02-30 » : jamais ramené au 28/02 (échéance « valide » inventée).
    expect(addMonthsIso('2025-02-30', 24)).toBe('2025-02-30');
  });

  it('addMonthsIso_finDeMois_borneAuDernierJour', async () => {
    const { addMonthsIso } = await import('../dates');
    expect(addMonthsIso('2024-02-29', 12)).toBe('2025-02-28');
    expect(addMonthsIso('2024-01-31', 1)).toBe('2024-02-29');
  });
});

describe('nextVerificationDue — même lecture que verificationDeadline', () => {
  it('nextVerificationDue_dateHeriteeAvecHeure_lueCommeVerificationDeadline', async () => {
    const { nextVerificationDue } = await import('../../modules/appareils/labels');
    const { verificationDeadline } = await import('../deadlines');
    const dateRealisation = '02/11/2025 10:00';

    expect(nextVerificationDue('annuelle_interne', dateRealisation)).toBe('2026-11-02');
    expect(verificationDeadline({ type_: 'annuelle_interne', date_realisation: dateRealisation })).toBe('2026-11-02');
  });
});
