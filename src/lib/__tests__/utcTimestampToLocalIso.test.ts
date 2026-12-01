import { describe, it, expect } from 'vitest';
import { utcTimestampToLocalIso } from '../dates';

// Horodatages SQLite (UTC) affichés dans le fuseau du poste (Europe/Paris en France). Le fuseau
// ne peut pas être changé dans un worker Vitest : la date locale attendue est calculée par Intl
// (format sv-SE = AAAA-MM-JJ), la CI tournant aussi en UTC, America/New_York et Asia/Tokyo.
const jourLocal = (isoUtc: string) => new Date(isoUtc).toLocaleDateString('sv-SE');

describe('utcTimestampToLocalIso', () => {
  it('utcTimestampToLocalIso_2330UtcNov30_returnsDec01', () => {
    expect(utcTimestampToLocalIso('2026-11-30 23:30:00')).toBe(jourLocal('2026-11-30T23:30:00Z'));
  });

  it('utcTimestampToLocalIso_1000Utc_sameDay', () => {
    expect(utcTimestampToLocalIso('2026-11-30 10:00:00')).toBe(jourLocal('2026-11-30T10:00:00Z'));
  });

  it('utcTimestampToLocalIso_summerTime2230Utc_returnsNextDay', () => {
    // Heure d'été (UTC+2) : 22:30 UTC = 00:30 le lendemain à Paris.
    expect(utcTimestampToLocalIso('2026-07-14 22:30:00')).toBe(jourLocal('2026-07-14T22:30:00Z'));
  });

  it('utcTimestampToLocalIso_isoWithTAndZ_parsed', () => {
    expect(utcTimestampToLocalIso('2026-11-30T23:30:00.000Z')).toBe(jourLocal('2026-11-30T23:30:00Z'));
  });

  it('utcTimestampToLocalIso_dateOnly_sameDay', () => {
    expect(utcTimestampToLocalIso('2026-11-30')).toBe(jourLocal('2026-11-30T00:00:00Z'));
  });

  it('utcTimestampToLocalIso_emptyOrGarbage_returnsNull', () => {
    expect(utcTimestampToLocalIso('')).toBeNull();
    expect(utcTimestampToLocalIso(null)).toBeNull();
    expect(utcTimestampToLocalIso('hier')).toBeNull();
  });
});
