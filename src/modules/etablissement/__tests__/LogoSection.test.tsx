import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import LogoSection from '../LogoSection';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async (cmd: string) =>
    cmd === 'etablissement_logo_get' ? { mime: 'image/png', base64: 'AAAA' } : null);
});

describe('LogoSection', () => {
  it('retirer_demandeConfirmation_avantSuppression', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogoSection etablissementId={1} />);
    await user.click(await screen.findByRole('button', { name: /Retirer le logo/ }));
    expect(calls('etablissement_logo_delete')).toHaveLength(0);
    expect(screen.getByText('Retirer le logo ?')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Retirer' }));
    await waitFor(() => expect(calls('etablissement_logo_delete')).toHaveLength(1));
  });

  it('retirer_annuler_aucuneSuppression', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogoSection etablissementId={1} />);
    await user.click(await screen.findByRole('button', { name: /Retirer le logo/ }));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    expect(calls('etablissement_logo_delete')).toHaveLength(0);
    expect(screen.getByRole('button', { name: /Retirer le logo/ })).toBeInTheDocument();
  });
});
