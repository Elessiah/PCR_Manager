import { describe, it, expect, beforeEach, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import ControlesQualiteSection from '../ControlesQualiteSection';
import VerificationsSection from '../VerificationsSection';
import { validateControle } from '../AppareilModals';
import { renderWithProviders } from '../../../test/test-utils';
import { addMonthsIso, todayIso } from '../../../lib/dates';

vi.mock('@tauri-apps/api/core');

describe('validateControle', () => {
  const base = { type: 'externe', statut: 'planifie', dateEcheance: '2025-06-15', dateRealisation: '' };

  it('accepte un contrôle planifié sans date de réalisation', () => {
    expect(validateControle(base)).toEqual({});
  });

  it('exige la date d\'échéance', () => {
    expect(validateControle({ ...base, dateEcheance: '' }).dateEcheance).toMatch(/échéance est obligatoire/);
  });

  it('« Réalisé » sans date de réalisation : explique quoi faire', () => {
    expect(validateControle({ ...base, statut: 'realise' }).dateRealisation)
      .toMatch(/« Réalisé » doit avoir une date de réalisation.*ou choisissez le statut « Planifié »/);
  });

  it('date de réalisation avec un statut autre que « Réalisé » : signalé sur le statut', () => {
    expect(validateControle({ ...base, dateRealisation: '2025-06-01' }).statut)
      .toMatch(/choisissez le statut « Réalisé »/);
  });

  it('refuse une date de réalisation dans le futur', () => {
    expect(validateControle({ ...base, statut: 'realise', dateRealisation: addMonthsIso(todayIso(), 1) }).dateRealisation)
      .toMatch(/ne peut pas être dans le futur/);
  });

  it('« En retard » n\'est possible que pour une échéance dépassée', () => {
    expect(validateControle({ ...base, statut: 'en_retard', dateEcheance: addMonthsIso(todayIso(), 2) }).statut)
      .toMatch(/échéance déjà dépassée/);
    expect(validateControle({ ...base, statut: 'en_retard', dateEcheance: '2020-01-01' })).toEqual({});
  });

  it('refuse un type ou un statut hors liste', () => {
    const e = validateControle({ ...base, type: 'autre', statut: 'x' });
    expect(e.type).toBeTruthy();
    expect(e.statut).toBeTruthy();
  });
});

describe('ControlesQualiteSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'controle_qualite_list') return Promise.resolve([]);
      if (command === 'verification_list') return Promise.resolve([]);
      if (command === 'controle_qualite_create') return Promise.resolve(1);
      return Promise.resolve(null);
    });
  });

  it('affiche des libellés lisibles pour les types et statuts', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ControlesQualiteSection appareilId={1} />);
    await user.click(await screen.findByRole('button', { name: /Saisir un contrôle/ }));

    expect(screen.getByRole('option', { name: /Partiel interne/ })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: /Planifié/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'partiel_interne' })).not.toBeInTheDocument();
  });

  it('statut « Réalisé » : préremplit la date du jour et envoie un contrôle cohérent', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ControlesQualiteSection appareilId={1} />);
    await user.click(await screen.findByRole('button', { name: /Saisir un contrôle/ }));

    await user.selectOptions(screen.getByLabelText(/Statut/), 'realise');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_create', expect.objectContaining({
        appareilId: 1,
        type: 'externe',
        statut: 'realise',
        dateRealisation: todayIso(),
      }));
    });
  });

  it('statut « Réalisé » sans date : bloque l\'envoi avec un message sous le champ', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ControlesQualiteSection appareilId={1} />);
    await user.click(await screen.findByRole('button', { name: /Saisir un contrôle/ }));

    await user.selectOptions(screen.getByLabelText(/Statut/), 'realise');
    await user.clear(screen.getByLabelText(/Date de réalisation/));
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/doit avoir une date de réalisation/)).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_create', expect.anything());
  });
});

describe('ControlesQualiteSection — formulaire complet', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'controle_qualite_list') return Promise.resolve([]);
      if (command === 'controle_qualite_create') return Promise.resolve(1);
      return Promise.resolve(null);
    });
  });

  async function open() {
    const user = userEvent.setup();
    renderWithProviders(<ControlesQualiteSection appareilId={1} />);
    await user.click(await screen.findByRole('button', { name: /Saisir un contrôle/ }));
    return user;
  }

  it('planifié : envoie l\'échéance ISO, réalisation nulle, champs texte nettoyés', async () => {
    const user = await open();
    await user.selectOptions(screen.getByLabelText(/Type de contrôle/), 'complet_interne');
    const ech = screen.getByLabelText(/Date d'échéance/);
    await user.clear(ech);
    await user.type(ech, '15/06/2099');
    await user.type(screen.getByLabelText(/Organisme/), '  Apave ');
    await user.type(screen.getByLabelText(/Réalisé par/), '   ');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_create', expect.objectContaining({
        appareilId: 1, type: 'complet_interne', statut: 'planifie', dateEcheance: '2099-06-15', dateRealisation: null,
        organisme: 'Apave', realisePar: null, observations: null,
      }));
    });
  });

  it('échéance vide : message « obligatoire » et focus sur le champ', async () => {
    const user = await open();
    const ech = screen.getByLabelText(/Date d'échéance/);
    await user.clear(ech);
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
    expect(await screen.findByText(/La date d'échéance est obligatoire/)).toBeInTheDocument();
    expect(ech).toHaveFocus();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_create', expect.anything());
  });

  it('date de réalisation saisie avec statut « Planifié » : signalé sur le statut', async () => {
    const user = await open();
    await user.type(screen.getByLabelText(/Date de réalisation/), '01/01/2024');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
    expect(await screen.findByText(/choisissez le statut « Réalisé »/)).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_create', expect.anything());
  });

  it('erreur backend traduite', async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'controle_qualite_list') return Promise.resolve([]);
      if (command === 'controle_qualite_create') return Promise.reject('NOT NULL constraint failed: controle_qualite.date_echeance');
      return Promise.resolve(null);
    });
    const user = await open();
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
    expect(await screen.findByText(/Impossible d'enregistrer le contrôle qualité : le champ « date echeance » est obligatoire/)).toBeInTheDocument();
  });

  it('affiche le CQ externe le plus récent comme référence du cycle', async () => {
    const mk = (id: number, date: string) => ({
      id, appareil_id: 1, type_: 'externe', date_realisation: date, date_echeance: date, controle_externe_id: null,
      organisme: null, realise_par: null, statut: 'realise', observations: null, created_at: '',
    });
    vi.mocked(invoke).mockImplementation((command: string) =>
      Promise.resolve(command === 'controle_qualite_list' ? [mk(1, '2023-05-01'), mk(2, '2024-05-01')] : null));
    renderWithProviders(<ControlesQualiteSection appareilId={1} />);
    expect(await screen.findByText('01/05/2024')).toBeInTheDocument();
    expect(screen.queryByText('01/05/2023')).not.toBeInTheDocument();
  });
});

describe('VerificationsSection', () => {
  it('affiche les dates au format JJ/MM/AAAA et l\'échéance calculée', async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'verification_list') {
        return Promise.resolve([
          { id: 1, appareil_id: 1, type_: 'annuelle_interne', date_realisation: '2024-02-29', realise_par: null, organisme: null, observations: null, created_at: '' },
        ]);
      }
      return Promise.resolve(null);
    });
    renderWithProviders(<VerificationsSection appareilId={1} />);
    expect(await screen.findByText('29/02/2024')).toBeInTheDocument();
    expect(screen.getByText('28/02/2025')).toBeInTheDocument();
  });
});
