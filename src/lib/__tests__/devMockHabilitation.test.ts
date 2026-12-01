import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { HabilitationStatus } from '../../types/domain';

// Le mock navigateur calcule l'habilitation comme habilitation.rs (check_date_*) : jour local,
// comparaison de dates ISO, fin de mois bornée, date future refusée, sans calcul de fuseau.

let travailleurId = 9100;

async function statut(dates: Record<string, unknown>): Promise<HabilitationStatus> {
  travailleurId += 1;
  await devMockInvoke('habilitation_update', { travailleurId, ...dates });
  return devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId });
}

describe('devMockInvoke habilitation_compute — miroir des contrôles de date Rust', () => {
  afterEach(() => { vi.useRealTimers(); });

  describe('le 01/12/2026 à 23h30 (heure locale)', () => {
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date(2026, 11, 1, 23, 30, 0));
    });

    it('habilitationCompute_peremptionAujourdhui_visiteOk', async () => {
      const s = await statut({ visiteMedicaleDate: '2025-12-01', visiteMedicaleDatePeremption: '2026-12-01' });

      expect(s.details.visite_med_ok).toBe(true);
    });

    it('habilitationCompute_peremptionHier_visiteKo', async () => {
      const s = await statut({ visiteMedicaleDate: '2025-11-30', visiteMedicaleDatePeremption: '2026-11-30' });

      expect(s.details.visite_med_ok).toBe(false);
    });

    it('habilitationCompute_dosimetrieFuture_dosimetriesKo', async () => {
      const s = await statut({ dosimetriePassiveDate: '2026-12-02', dosimetrieOperationnelleDate: '2026-11-01' });

      expect(s.details.dosimetries_ok).toBe(false);
    });

    it('habilitationCompute_dosimetriesDuJour_dosimetriesOk', async () => {
      const s = await statut({ dosimetriePassiveDate: '2026-12-01', dosimetrieOperationnelleDate: '2024-12-01' });

      expect(s.details.dosimetries_ok).toBe(true);
    });
  });

  it('habilitationCompute_visite31JanvierPlus1Mois_okLe29Fevrier', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2024, 1, 29, 12, 0, 0));

    const s = await statut({ visiteMedicaleDate: '2024-01-31', visiteMedicaleDureeMois: 1 });

    expect(s.details.visite_med_ok).toBe(true);
  });

  it('habilitationCompute_visite31JanvierPlus1Mois_koLe01Mars', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2024, 2, 1, 0, 30, 0));

    const s = await statut({ visiteMedicaleDate: '2024-01-31', visiteMedicaleDureeMois: 1 });

    expect(s.details.visite_med_ok).toBe(false);
  });
});
