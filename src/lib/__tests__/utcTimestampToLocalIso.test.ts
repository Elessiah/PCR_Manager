import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import { utcTimestampToLocalIso } from '../dates';

// L'application tourne en France : horodatages SQLite (UTC) affichés en Europe/Paris.
const tzInitial = process.env.TZ;
beforeAll(() => { process.env.TZ = 'Europe/Paris'; });
afterAll(() => { process.env.TZ = tzInitial; });

describe('utcTimestampToLocalIso', () => {
  it('utcTimestampToLocalIso_2330UtcNov30_returnsDec01', () => {
    expect(utcTimestampToLocalIso('2026-11-30 23:30:00')).toBe('2026-12-01');
  });

  it('utcTimestampToLocalIso_1000Utc_sameDay', () => {
    expect(utcTimestampToLocalIso('2026-11-30 10:00:00')).toBe('2026-11-30');
  });

  it('utcTimestampToLocalIso_summerTime2230Utc_returnsNextDay', () => {
    // Heure d'été (UTC+2) : 22:30 UTC = 00:30 le lendemain à Paris.
    expect(utcTimestampToLocalIso('2026-07-14 22:30:00')).toBe('2026-07-15');
  });

  it('utcTimestampToLocalIso_isoWithTAndZ_parsed', () => {
    expect(utcTimestampToLocalIso('2026-11-30T23:30:00.000Z')).toBe('2026-12-01');
  });

  it('utcTimestampToLocalIso_dateOnly_sameDay', () => {
    expect(utcTimestampToLocalIso('2026-11-30')).toBe('2026-11-30');
  });

  it('utcTimestampToLocalIso_emptyOrGarbage_returnsNull', () => {
    expect(utcTimestampToLocalIso('')).toBeNull();
    expect(utcTimestampToLocalIso(null)).toBeNull();
    expect(utcTimestampToLocalIso('hier')).toBeNull();
  });
});
