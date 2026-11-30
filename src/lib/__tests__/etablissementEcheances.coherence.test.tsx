/**
 * Échéances de l'établissement (numéro d'enregistrement, inventaire IRSN) : même statut
 * sur la page Actions, le tableau de bord, le compteur de la barre latérale et la cloche.
 *
 * Date de référence : 27/05/2026. Rappels : 6 mois (enregistrement), 1 mois (IRSN) ;
 * le jour de l'échéance compte comme « Échu ».
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { act, renderWithProviders, screen, within, waitFor } from '../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Actions from '../../modules/actions/Actions';
import Dashboard from '../../modules/dashboard/Dashboard';
import Sidebar from '../../components/layout/Sidebar';
import Topbar from '../../components/layout/Topbar';
import type { Etablissement } from '../../types/domain';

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
  numero_enregistrement: 'CODEP-LYO-2024-012345',
  enregistrement_date_echeance: null,
  irsn_date_envoi: null,
  irsn_date_echeance: null,
  ...overrides,
});

function setup(e: Etablissement) {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    switch (cmd) {
      case 'etablissement_get': return e;
      default: return [];
    }
  });
}

function actionsRow(libelle: string): HTMLElement | undefined {
  return screen.queryAllByRole('row').find(r => r.textContent?.includes(libelle) && r.textContent?.includes('Clinique du Parc'));
}

describe('Échéances établissement : Actions, tableau de bord, barre latérale, cloche', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(FIXED_DATE);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('Actions_enregistrementIn5Months_rowAPrevoirLinkedToEtablissement', async () => {
    setup(etab({ enregistrement_date_echeance: '2026-10-27', irsn_date_echeance: '2027-01-15' }));
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => expect(actionsRow("Numéro d'enregistrement")).toBeDefined());
    const row = actionsRow("Numéro d'enregistrement")!;
    expect(within(row).getByText('À prévoir')).toBeInTheDocument();
    expect(within(row).getByText('Établissement')).toBeInTheDocument();
    // IRSN à plus d'un mois : « À jour », non listé.
    expect(actionsRow('Inventaire IRSN')).toBeUndefined();
  });

  it('Actions_irsnDueToday_rowEchu', async () => {
    setup(etab({ enregistrement_date_echeance: '2030-01-01', irsn_date_echeance: '2026-05-27' }));
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => expect(actionsRow('Inventaire IRSN')).toBeDefined());
    expect(within(actionsRow('Inventaire IRSN')!).getByText('Échu')).toBeInTheDocument();
  });

  it('Actions_datesMissing_rowsNonRenseigne', async () => {
    setup(etab());
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => expect(actionsRow('Inventaire IRSN')).toBeDefined());
    expect(within(actionsRow('Inventaire IRSN')!).getByText('Non renseigné')).toBeInTheDocument();
    expect(within(actionsRow("Numéro d'enregistrement")!).getByText('Non renseigné')).toBeInTheDocument();
  });

  it('Dashboard_irsnIn3Weeks_listedInPriorityTableAsAPrevoir', async () => {
    setup(etab({ enregistrement_date_echeance: '2030-01-01', irsn_date_echeance: '2026-06-17' }));
    renderWithProviders(<Dashboard />, { route: '/' });

    const cell = await screen.findByText('17/06/2026');
    const row = cell.closest('tr') as HTMLElement;
    expect(row.textContent).toContain('Inventaire IRSN');
    expect(within(row).getByText('À prévoir')).toBeInTheDocument();
  });

  it('Dashboard_enregistrementPast_listedAsEchu', async () => {
    setup(etab({ enregistrement_date_echeance: '2026-01-31', irsn_date_echeance: '2030-01-01' }));
    renderWithProviders(<Dashboard />, { route: '/' });

    const cell = await screen.findByText('31/01/2026');
    expect(within(cell.closest('tr') as HTMLElement).getByText('Échu')).toBeInTheDocument();
  });

  it('Sidebar_oneEchuOneValide_actionsCounterIsOne', async () => {
    setup(etab({ enregistrement_date_echeance: '2026-01-31', irsn_date_echeance: '2030-01-01' }));
    renderWithProviders(<Sidebar />, { route: '/' });

    const link = await screen.findByRole('link', { name: /Actions/ });
    await waitFor(() => expect(link.textContent).toBe('Actions1'));
  });

  it('Topbar_irsnEchu_bellListsItemLinkingToEtablissement', async () => {
    setup(etab({ enregistrement_date_echeance: '2030-01-01', irsn_date_echeance: '2026-05-01' }));
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    renderWithProviders(<Topbar />, { route: '/' });

    const bell = await screen.findByRole('button');
    await waitFor(() => expect(bell.textContent).toBe('1'));
    await user.click(bell);
    expect(screen.getByText('Inventaire IRSN — établissement')).toBeInTheDocument();
    expect(screen.getByText('Échu le 01/05/2026')).toBeInTheDocument();
  });

  it('Topbar_aPrevoirOnly_bellEmpty', async () => {
    setup(etab({ enregistrement_date_echeance: '2026-10-27', irsn_date_echeance: '2026-06-17' }));
    renderWithProviders(<Topbar />, { route: '/' });

    await screen.findByText('Clinique du Parc');
    expect(screen.getByRole('button').textContent).toBe('');
  });

  it('Topbar_irsnDueTomorrow_afterMidnight_bellShowsEchu', async () => {
    // Statuts recalculés à minuit même si l'établissement (cache React Query) n'a pas changé.
    vi.setSystemTime(new Date('2026-05-27T23:59:00'));
    setup(etab({ enregistrement_date_echeance: '2030-01-01', irsn_date_echeance: '2026-05-28' }));
    renderWithProviders(<Topbar />, { route: '/' });
    await screen.findByText('Clinique du Parc');
    const bell = screen.getByRole('button');
    expect(bell.textContent).toBe('');

    await act(async () => { vi.advanceTimersByTime(2 * 60_000); });

    await waitFor(() => expect(bell.textContent).toBe('1'));
  });

  it('Sidebar_irsnDueTomorrow_afterMidnight_badgeTurnsDanger', async () => {
    vi.setSystemTime(new Date('2026-05-27T23:59:00'));
    setup(etab({ enregistrement_date_echeance: '2030-01-01', irsn_date_echeance: '2026-05-28' }));
    renderWithProviders(<Sidebar />, { route: '/' });
    const link = await screen.findByRole('link', { name: /Actions/ });
    await waitFor(() => expect(within(link).getByText('1').className).toContain('text-warn'));

    await act(async () => { vi.advanceTimersByTime(2 * 60_000); });

    await waitFor(() => expect(within(link).getByText('1').className).toContain('text-danger'));
  });
});
