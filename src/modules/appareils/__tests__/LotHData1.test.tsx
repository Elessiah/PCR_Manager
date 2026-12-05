import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, within } from '../../../test/test-utils';
import ControleQualiteCard from '../ControleQualiteCard';
import type { Appareil, ControleQualite } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async () => null);
});

const base = { appareil_id: 1, organisme: null, realise_par: null, observations: null, created_at: '' };
const cq = (c: Partial<ControleQualite> & Pick<ControleQualite, 'id' | 'type_' | 'date_echeance'>): ControleQualite =>
  ({ ...base, date_realisation: null, controle_externe_id: 10, statut: 'planifie', ...c });

describe('ControleQualiteCard — modale de saisie', () => {
  it('ControleInterneRealisationModal_interneApresUneRealisationTardive_afficheLEcheanceEnChaine', async () => {
    const user = userEvent.setup();
    const controles = [
      cq({ id: 10, type_: 'externe', date_echeance: '2026-01-10', date_realisation: '2026-01-10', controle_externe_id: null, statut: 'realise' }),
      cq({ id: 11, type_: 'partiel_interne', date_echeance: '2026-04-10', date_realisation: '2026-05-20', statut: 'realise' }),
      cq({ id: 12, type_: 'complet_interne', date_echeance: '2026-07-10' }),
      cq({ id: 13, type_: 'partiel_interne', date_echeance: '2026-10-10' }),
    ];
    const appareil = { id: 1, designation: 'Arceau' } as Appareil;
    renderWithProviders(<ControleQualiteCard appareil={appareil} echeances={[]} controles={controles} documents={[]} />);

    await user.click(screen.getByRole('button', { name: /Saisir la réalisation : .*complet/i }));

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('20/08/2026')).toBeInTheDocument();
    expect(within(dialog).queryByText('10/07/2026')).toBeNull();
  });
});
