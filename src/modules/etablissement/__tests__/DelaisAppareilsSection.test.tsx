import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { EditionSectionsProvider } from '../../../components/ui/EditionSection';
import DelaisAppareilsSection, { validateDelaiAppareil } from '../DelaisAppareilsSection';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async (cmd: string) =>
    cmd === 'habilitation_config_get' ? [{ item_type: 'controle_qualite', delai_alerte_mois: 2 }, { item_type: 'vt_interne', delai_alerte_mois: 1 }, { item_type: 'vt_externe', delai_alerte_mois: 3 }] : null);
});

describe('validateDelaiAppareil', () => {
  it('validateDelaiAppareil_cqZero_error', () => {
    expect(validateDelaiAppareil('controle_qualite', '0')).toMatch(/entre 1 et 3 mois/);
  });
  it('validateDelaiAppareil_cqOne_ok', () => {
    expect(validateDelaiAppareil('controle_qualite', '1')).toBeNull();
  });
  it('validateDelaiAppareil_cqThree_ok', () => {
    expect(validateDelaiAppareil('controle_qualite', '3')).toBeNull();
  });
  it('validateDelaiAppareil_cqFour_error', () => {
    expect(validateDelaiAppareil('controle_qualite', '4')).toMatch(/entre 1 et 3 mois/);
  });
  it('validateDelaiAppareil_vtExterne36_ok', () => {
    expect(validateDelaiAppareil('vt_externe', '36')).toBeNull();
  });
  it('validateDelaiAppareil_vtExterne37_error', () => {
    expect(validateDelaiAppareil('vt_externe', '37')).toMatch(/entre 1 et 36 mois/);
  });
  it('validateDelaiAppareil_blank_error', () => {
    expect(validateDelaiAppareil('vt_interne', ' ')).toMatch(/obligatoire/);
  });
  it('validateDelaiAppareil_decimal_error', () => {
    expect(validateDelaiAppareil('vt_interne', '1,5')).toMatch(/nombre entier/);
  });
});

describe('DelaisAppareilsSection', () => {
  it('section_save_onlyChangedItemsPropagatedWithScopeDefault_toast', async () => {
    const user = userEvent.setup();
    renderWithProviders(<EditionSectionsProvider><DelaisAppareilsSection /></EditionSectionsProvider>);
    await waitFor(() => expect(screen.getByLabelText(/Vérification technique interne \(mois\)/)).toHaveValue('1'));
    await user.click(screen.getByRole('button', { name: 'Modifier — Rappels des appareils' }));
    const vtInterne = screen.getByLabelText(/Vérification technique interne \(mois\)/);
    await user.clear(vtInterne);
    await user.type(vtInterne, '2');
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('Délais de rappel enregistrés'));
    expect(calls('habilitation_alerte_propagate')).toHaveLength(1);
    expect(calls('habilitation_alerte_propagate')[0][1]).toMatchObject({ itemType: 'vt_interne', delaiMois: 2, scope: 'default' });
  });

  it('section_invalidValue_noApiCall_errorShown', async () => {
    const user = userEvent.setup();
    renderWithProviders(<EditionSectionsProvider><DelaisAppareilsSection /></EditionSectionsProvider>);
    await waitFor(() => expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toHaveValue('2'));
    await user.click(screen.getByRole('button', { name: 'Modifier — Rappels des appareils' }));
    const cqInput = screen.getByLabelText(/Contrôle qualité \(mois\)/);
    await user.clear(cqInput);
    await user.type(cqInput, '9');
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    expect(await screen.findByText(/entre 1 et 3 mois/)).toBeInTheDocument();
    expect(calls('habilitation_alerte_propagate')).toHaveLength(0);
  });
});
