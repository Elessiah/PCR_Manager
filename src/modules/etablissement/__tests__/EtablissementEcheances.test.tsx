import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Etablissement from '../Etablissement';
import type { Etablissement as EtablissementT } from '../../../types/domain';

// Fiche établissement : numéro d'enregistrement et inventaire IRSN (aujourd'hui = 27/05/2026).
const FIXED_DATE = new Date('2026-05-27T00:00:00');

const etab = (overrides: Partial<EtablissementT> = {}): EtablissementT => ({
  id: 1,
  denomination: 'Clinique Saint-Louis',
  statut_juridique: null,
  siret: null,
  adresse: null,
  code_postal: null,
  ville: null,
  telephone: null,
  email: null,
  site_internet: null,
  kbis_chemin: null,
  created_at: '2020-01-01',
  updated_at: '2024-01-01',
  numero_enregistrement: null,
  enregistrement_date_echeance: null,
  irsn_date_envoi: null,
  irsn_date_echeance: null,
  ...overrides,
});

function setup(e: EtablissementT, update: () => unknown = () => undefined) {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    switch (cmd) {
      case 'etablissement_get': return e;
      case 'document_list_for_entity': return [];
      case 'etablissement_update': return update();
      default: return undefined;
    }
  });
}

const field = (name: string) => document.getElementById(`etab-${name}`) as HTMLInputElement;
const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);

const TITRES = { enregistrement: "Numéro d'enregistrement", irsn: 'Inventaire IRSN' } as const;

/** Ouvre la section (lot O : édition en place, section par section). */
async function openEdit(section: keyof typeof TITRES = 'irsn') {
  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
  renderWithProviders(<Etablissement />, { route: '/etablissement' });
  await user.click(await screen.findByRole('button', { name: `Modifier — ${TITRES[section]}` }));
  return user;
}

describe('Etablissement — numéro d\'enregistrement et inventaire IRSN', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(FIXED_DATE);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('Etablissement_savedEcheances_readModeShowsValuesAndStatus', async () => {
    setup(etab({
      numero_enregistrement: 'CODEP-LYO-2024-012345',
      enregistrement_date_echeance: '2026-10-27',
      irsn_date_envoi: '2025-05-01',
      irsn_date_echeance: '2026-05-01',
    }));
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    expect(await screen.findByText('CODEP-LYO-2024-012345')).toBeInTheDocument();
    expect(screen.getByText('27/10/2026', { selector: 'div' })).toBeInTheDocument();
    expect(screen.getByTestId('statut-enregistrement')).toHaveTextContent('À prévoir');
    expect(screen.getByTestId('statut-enregistrement')).toHaveTextContent('rappel 6 mois avant');
    expect(screen.getByTestId('statut-inventaire_irsn')).toHaveTextContent('Échu');
    expect(screen.getByTestId('statut-inventaire_irsn')).toHaveTextContent('rappel 1 mois avant');
  });

  it('Etablissement_noEcheances_statusNonRenseigne', async () => {
    setup(etab());
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    expect(await screen.findByTestId('statut-inventaire_irsn')).toHaveTextContent("Non renseignéDate d'échéance non renseignée");
  });

  it('Etablissement_typeIrsnEnvoi_echeancePrefilledOneYearLater', async () => {
    setup(etab());
    const user = await openEdit();

    await user.type(field('irsn_date_envoi'), '15/01/2026');

    await waitFor(() => expect(field('irsn_date_echeance')).toHaveValue('15/01/2027'));
  });

  it('Etablissement_retypeSavedIrsnEnvoi_defaultEcheanceFollows', async () => {
    setup(etab({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2027-01-15' }));
    const user = await openEdit();

    await user.clear(field('irsn_date_envoi'));
    await user.type(field('irsn_date_envoi'), '01/02/2026');

    await waitFor(() => expect(field('irsn_date_echeance')).toHaveValue('01/02/2027'));
  });

  it('Etablissement_irsnEnvoiAnneeHorsBornes_echeanceInchangeePuisSuitLaDateCorrigee', async () => {
    setup(etab({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2027-01-15' }));
    const user = await openEdit();

    await user.clear(field('irsn_date_envoi'));
    await user.type(field('irsn_date_envoi'), '15/01/1850');
    // Année refusée (1900–2200) : elle ne pilote pas l'échéance (avant : 15/01/1851 figée).
    expect(field('irsn_date_echeance')).toHaveValue('15/01/2027');

    await user.clear(field('irsn_date_envoi'));
    await user.type(field('irsn_date_envoi'), '10/10/2026');
    await waitFor(() => expect(field('irsn_date_echeance')).toHaveValue('10/10/2027'));
  });

  it('Etablissement_retypeIrsnEnvoiWithManualEcheance_echeanceKept', async () => {
    setup(etab({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2026-12-31' }));
    const user = await openEdit();

    await user.clear(field('irsn_date_envoi'));
    await user.type(field('irsn_date_envoi'), '01/02/2026');

    expect(field('irsn_date_envoi')).toHaveValue('01/02/2026');
    expect(field('irsn_date_echeance')).toHaveValue('31/12/2026');
  });

  it('Etablissement_flexibleDateThenBlur_noStaleError', async () => {
    setup(etab());
    const user = await openEdit();

    await user.type(field('irsn_date_envoi'), '15.01.26');
    await user.tab();

    expect(field('irsn_date_envoi')).toHaveValue('15/01/2026');
    expect(screen.queryByText(/La date d'envoi de l'inventaire IRSN/)).not.toBeInTheDocument();
  });

  it('Etablissement_updateRejected_showsSingleErrorAndKeepsInput', async () => {
    setup(etab(), () => { throw 'database is locked'; });
    const user = await openEdit('enregistrement');

    await user.type(field('numero_enregistrement'), 'N-2');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

    // Enregistrement atomique : plus de message d'enregistrement partiel.
    expect((await screen.findAllByText(/^Impossible d'enregistrer l'établissement/)).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Informations administratives enregistrées/)).not.toBeInTheDocument();
    expect(field('numero_enregistrement')).toHaveValue('N-2');
  });

  it('Etablissement_saveEnregistrement_sendsOnlyItsFieldsOthersKeepSaved', async () => {
    setup(etab({ irsn_date_envoi: '2026-01-15', irsn_date_echeance: '2027-01-15' }));
    const user = await openEdit('enregistrement');

    await user.type(field('numero_enregistrement'), ' CODEP-LYO-2024-012345 ');
    await user.type(field('enregistrement_date_echeance'), '31/03/2029');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toMatchObject({ id: 1, denomination: 'Clinique Saint-Louis' });
    expect((calls('etablissement_update')[0][1] as { echeances: unknown }).echeances).toEqual({
      numeroEnregistrement: 'CODEP-LYO-2024-012345',
      enregistrementDateEcheance: '2029-03-31',
      irsnDateEnvoi: '2026-01-15',
      irsnDateEcheance: '2027-01-15',
    });
    expect(calls('etablissement_update_echeances')).toHaveLength(0);
  });

  it('Etablissement_saveIrsn_sendsEcheancesInSingleUpdate', async () => {
    setup(etab({ numero_enregistrement: 'N-1', enregistrement_date_echeance: '2029-03-31' }));
    const user = await openEdit('irsn');

    await user.type(field('irsn_date_envoi'), '15/01/2026');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect((calls('etablissement_update')[0][1] as { echeances: unknown }).echeances).toEqual({
      numeroEnregistrement: 'N-1',
      enregistrementDateEcheance: '2029-03-31',
      irsnDateEnvoi: '2026-01-15',
      irsnDateEcheance: '2027-01-15',
    });
  });

  it('Etablissement_irsnEcheanceBeforeEnvoi_blocksSaveAndFocusesField', async () => {
    setup(etab());
    const user = await openEdit();

    await user.type(field('irsn_date_envoi'), '15/01/2026');
    await user.clear(field('irsn_date_echeance'));
    await user.type(field('irsn_date_echeance'), '01/01/2026');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

    expect(await screen.findByText(/doit être postérieure à sa date d'envoi \(15\/01\/2026\)/)).toBeInTheDocument();
    expect(screen.getByText('Certains champs sont à corriger : voir les messages en rouge sous les champs.')).toBeInTheDocument();
    expect(document.activeElement).toBe(field('irsn_date_echeance'));
    expect(calls('etablissement_update')).toHaveLength(0);
    expect(calls('etablissement_update_echeances')).toHaveLength(0);
  });

  it('Etablissement_cancel_restoresSavedEcheances', async () => {
    setup(etab({ numero_enregistrement: 'N-1' }));
    const user = await openEdit('enregistrement');

    await user.clear(field('numero_enregistrement'));
    await user.type(field('numero_enregistrement'), 'N-2');
    await user.click(screen.getByRole('button', { name: 'Annuler' }));

    expect(await screen.findByText('N-1')).toBeInTheDocument();
    // Focus rendu au bouton « Modifier » de la section.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('button', { name: "Modifier — Numéro d'enregistrement" })));
    await user.click(screen.getByRole('button', { name: "Modifier — Numéro d'enregistrement" }));
    expect(field('numero_enregistrement')).toHaveValue('N-1');
  });

  it('Etablissement_updateEcheancesRejected_showsBackendMessage', async () => {
    setup(etab(), () => { throw 'Établissement introuvable : rechargez la page puis réessayez.'; });
    const user = await openEdit();

    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

    expect(await screen.findByText(/établissement introuvable : rechargez la page puis réessayez/)).toBeInTheDocument();
  });

  it('Etablissement_sections_eachHasItsPdfRow', async () => {
    setup(etab());
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    expect(await screen.findByRole('button', { name: "Charger le PDF — numéro d'enregistrement" })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Charger le PDF — inventaire IRSN' })).toBeInTheDocument();
  });

  it('Etablissement_retirerPdf_confirmationThenDelete', async () => {
    const doc = { id: 7, entity_type: 'etablissement', entity_id: 1, type_document: 'inventaire_irsn', nom_fichier: 'irsn.pdf', chemin_relatif: 'documents/irsn.pdf', uploaded_at: '2026-05-01 10:00:00' };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      switch (cmd) {
        case 'etablissement_get': return etab();
        case 'document_list_for_entity': return [doc];
        default: return undefined;
      }
    });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    await user.click(await screen.findByRole('button', { name: 'Retirer — inventaire IRSN' }));
    expect(calls('document_delete')).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Confirmer le retrait — inventaire IRSN' }));

    await waitFor(() => expect(calls('document_delete')).toHaveLength(1));
    expect(calls('document_delete')[0][1]).toEqual({ id: 7 });
  });

  it('Etablissement_retirerPdf_annuler_noDelete', async () => {
    const doc = { id: 8, entity_type: 'etablissement', entity_id: 1, type_document: 'enregistrement', nom_fichier: 'e.pdf', chemin_relatif: 'documents/e.pdf', uploaded_at: '2026-05-01 10:00:00' };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      switch (cmd) {
        case 'etablissement_get': return etab();
        case 'document_list_for_entity': return [doc];
        default: return undefined;
      }
    });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    await user.click(await screen.findByRole('button', { name: "Retirer — numéro d'enregistrement" }));
    await user.click(screen.getByRole('button', { name: "Annuler le retrait — numéro d'enregistrement" }));

    expect(calls('document_delete')).toHaveLength(0);
    expect(screen.getByRole('button', { name: "Retirer — numéro d'enregistrement" })).toBeInTheDocument();
  });

  it('Etablissement_numeroInput_maxLengthMatchesValidator', async () => {
    setup(etab());
    await openEdit('enregistrement');
    expect(field('numero_enregistrement').maxLength).toBe(100);
  });

  it('Etablissement_statutBlock_isLiveRegion', async () => {
    setup(etab());
    renderWithProviders(<Etablissement />, { route: '/etablissement' });
    expect(await screen.findByTestId('statut-enregistrement')).toHaveAttribute('role', 'status');
  });
});
