import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { createElement, type ReactNode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useMidnightRefresh, useTodayIso } from '../useMidnightRefresh';

describe('useTodayIso / useMidnightRefresh', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-11-30T23:59:00'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('useTodayIso_afterMidnight_returnsNewDay', () => {
    const { result } = renderHook(() => useTodayIso());
    expect(result.current).toBe('2026-11-30');

    act(() => { vi.advanceTimersByTime(2 * 60_000); });

    expect(result.current).toBe('2026-12-01');
  });

  it('useMidnightRefresh_atMidnight_invalidatesQueriesAndReturnsNewDay', () => {
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, 'invalidateQueries');
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client: qc }, children);
    const { result } = renderHook(() => useMidnightRefresh(), { wrapper });
    expect(invalidate).not.toHaveBeenCalled();

    act(() => { vi.advanceTimersByTime(2 * 60_000); });

    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(result.current).toBe('2026-12-01');
  });
});
