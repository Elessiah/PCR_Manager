import { renderHook } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useVerrouillageAuto } from '../useAutoLogout';

// Capture du rappel onFocusChanged pour le déclencher à la main.
let focusCallback: ((event: { payload: boolean }) => Promise<void>) | null = null;
const mockUnlisten = vi.fn();
const mockIsMinimized = vi.fn();
const mockOnFocusChanged = vi.fn();

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onFocusChanged: mockOnFocusChanged,
    isMinimized: mockIsMinimized,
  }),
}));

const MINUTE = 60 * 1000;

describe('useVerrouillageAuto', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    focusCallback = null;
    mockIsMinimized.mockResolvedValue(false);
    mockUnlisten.mockClear();
    mockOnFocusChanged.mockReset();
    mockOnFocusChanged.mockImplementation((cb: (e: { payload: boolean }) => Promise<void>) => {
      focusCallback = cb;
      return Promise.resolve(mockUnlisten);
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('useVerrouillageAuto_inactif_neVerrouillePasEtSansEcouteur', () => {
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, false));
    vi.advanceTimersByTime(35 * MINUTE);
    expect(lock).not.toHaveBeenCalled();
    expect(mockOnFocusChanged).not.toHaveBeenCalled();
  });

  it('useVerrouillageAuto_verrouillageSansEffet_resteArmePourLeCycleSuivant', () => {
    // `lock` peut ne rien verrouiller (aucune méthode active) : le minuteur ne doit pas mourir.
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    vi.advanceTimersByTime(15 * MINUTE + 1000);
    expect(lock).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(15 * MINUTE + 1000);
    expect(lock).toHaveBeenCalledTimes(2);
  });

  it('useVerrouillageAuto_15minSansActivite_verrouille', () => {
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    vi.advanceTimersByTime(15 * MINUTE + 1000);
    expect(lock).toHaveBeenCalledTimes(1);
  });

  it('useVerrouillageAuto_activiteAvant15min_neVerrouillePas', () => {
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    vi.advanceTimersByTime(14 * MINUTE);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
    vi.advanceTimersByTime(2 * MINUTE);
    expect(lock).not.toHaveBeenCalled();
  });

  it('useVerrouillageAuto_deriveDuMinuteurVeille_verrouilleImmediatement', () => {
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    // Le PC dort 2 min : l'horloge avance sans que le minuteur ne tourne.
    vi.setSystemTime(Date.now() + 2 * MINUTE);
    vi.advanceTimersByTime(1000);
    expect(lock).toHaveBeenCalledTimes(1);
  });

  it('useVerrouillageAuto_longCalculDeQuelquesSecondes_neVerrouillePas', () => {
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    // Fil principal bloqué 5 s (import, export) : pas une mise en veille.
    vi.setSystemTime(Date.now() + 5000);
    vi.advanceTimersByTime(1000);
    expect(lock).not.toHaveBeenCalled();
  });

  it('useVerrouillageAuto_reduite30min_verrouilleAuRetour', async () => {
    mockIsMinimized.mockResolvedValue(true);
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    await focusCallback!({ payload: false });
    vi.setSystemTime(Date.now() + 30 * MINUTE);
    await focusCallback!({ payload: true });
    expect(lock).toHaveBeenCalledTimes(1);
  });

  it('useVerrouillageAuto_reduiteMoinsDe30min_neVerrouillePasAuRetour', async () => {
    mockIsMinimized.mockResolvedValue(true);
    const lock = vi.fn();
    renderHook(() => useVerrouillageAuto(lock, true));
    await focusCallback!({ payload: false });
    vi.setSystemTime(Date.now() + 29 * MINUTE);
    await focusCallback!({ payload: true });
    expect(lock).not.toHaveBeenCalled();
  });

  it('useVerrouillageAuto_demontage_retireLEcouteurTauri', async () => {
    const lock = vi.fn();
    const { unmount } = renderHook(() => useVerrouillageAuto(lock, true));
    await Promise.resolve();
    unmount();
    expect(mockUnlisten).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(20 * MINUTE);
    expect(lock).not.toHaveBeenCalled();
  });
});
