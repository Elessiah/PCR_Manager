import { describe, it, expect, vi, afterEach } from 'vitest';
import { daysBetweenIso, relativeDayLabel } from '../relativeDays';

describe('daysBetweenIso', () => {
  it('compte des jours calendaires, indépendamment du changement d\'heure', () => {
    expect(daysBetweenIso('2026-03-28', '2026-03-30')).toBe(2); // passage à l'heure d'été
    expect(daysBetweenIso('2026-10-24', '2026-10-26')).toBe(2); // passage à l'heure d'hiver
    expect(daysBetweenIso('2026-11-30', '2026-01-10')).toBe(-324);
  });

  it('accepte un suffixe horaire et rejette une date invalide', () => {
    expect(daysBetweenIso('2026-11-30', '2026-12-01T23:59:00')).toBe(1);
    expect(daysBetweenIso('2026-11-30', 'n/a')).toBeNull();
  });
});

describe('relativeDayLabel', () => {
  const today = '2026-11-30';

  it('paliers identiques à la page Actions', () => {
    expect(relativeDayLabel('2026-11-30', today)).toBe("aujourd'hui");
    expect(relativeDayLabel('2026-12-01', today)).toBe('demain');
    expect(relativeDayLabel('2026-11-29', today)).toBe('hier');
    expect(relativeDayLabel('2026-12-15', today)).toBe('dans 15 j');
    expect(relativeDayLabel('2026-11-10', today)).toBe('il y a 20 j');
    expect(relativeDayLabel('2027-02-27', today)).toBe('dans 3 mois'); // 89 j
    expect(relativeDayLabel('2026-01-10', today)).toBe('il y a 11 mois'); // 324 j
  });

  it('vide si pas d\'échéance', () => {
    expect(relativeDayLabel(null, today)).toBe('');
    expect(relativeDayLabel('', today)).toBe('');
  });

  describe('sans `today` explicite', () => {
    afterEach(() => { vi.useRealTimers(); });

    it('ne décale pas d\'un jour selon l\'heure de la journée', () => {
      vi.useFakeTimers();
      vi.setSystemTime(new Date('2026-11-30T00:05:00'));
      expect(relativeDayLabel('2026-12-01')).toBe('demain');
      vi.setSystemTime(new Date('2026-11-30T23:55:00'));
      expect(relativeDayLabel('2026-12-01')).toBe('demain');
      expect(relativeDayLabel('2026-11-30')).toBe("aujourd'hui");
    });
  });
});
