import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import AppareilsList from '../AppareilsList';
import { renderWithProviders } from '../../../test/test-utils';
import type { Appareil, VerificationTechnique, ControleQualite } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');

describe('AppareilsList', () => {
  const mockAppareils: Appareil[] = [
    {
      id: 1,
      etablissement_id: 1,
      designation: 'Appareil Radiographique X100',
      marque: 'Siemens',
      modele: 'AXIOM Alpha',
      numero_serie: 'SN-2023-001',
      type_: 'Radiographe dentaire',
      annee_mise_en_service: 2023,
      lieu_utilisation: 'Cabinet dentaire A',
      utilisation_partagee: 0,
      tension_nominale_kv: 70,
      intensite_maximale_ma: 10,
      created_at: '2023-01-01T00:00:00Z',
      updated_at: '2023-01-01T00:00:00Z',
    },
    {
      id: 2,
      etablissement_id: 1,
      designation: 'Panoramique Digital',
      marque: 'Planmeca',
      modele: 'Viso G7',
      numero_serie: 'SN-2023-002',
      type_: 'Panoramique',
      annee_mise_en_service: 2022,
      lieu_utilisation: 'Cabinet dentaire B',
      utilisation_partagee: 1,
      tension_nominale_kv: 60,
      intensite_maximale_ma: 8,
      created_at: '2023-01-01T00:00:00Z',
      updated_at: '2023-01-01T00:00:00Z',
    },
  ];

  const mockVerifications: VerificationTechnique[] = [
    {
      id: 1,
      appareil_id: 1,
      type_: 'annuelle_interne',
      date_realisation: '2024-01-15',
      realise_par: 'Technicien PCR',
      organisme: 'PCR Interne',
      observations: 'Vérification OK',
      created_at: '2024-01-15T00:00:00Z',
    },
    {
      id: 2,
      appareil_id: 1,
      type_: 'triennale_externe',
      date_realisation: '2023-06-20',
      realise_par: 'Bureau technique',
      organisme: 'Organisme agréé',
      observations: null,
      created_at: '2023-06-20T00:00:00Z',
    },
  ];

  const mockControles: ControleQualite[] = [
    {
      id: 1,
      appareil_id: 1,
      type_: 'externe',
      date_realisation: '2024-01-10',
      date_echeance: '2025-01-10',
      controle_externe_id: null,
      organisme: 'Labo test',
      realise_par: 'Labo',
      statut: 'realise',
      observations: null,
      created_at: '2024-01-10T00:00:00Z',
    },
  ];

  beforeEach(() => {
    vi.clearAllMocks();
    const invoiceMock = vi.mocked(invoke);
    invoiceMock.mockImplementation((command: string) => {
      switch (command) {
        case 'appareil_list':
          return Promise.resolve(mockAppareils);
        case 'verification_list':
          return Promise.resolve(mockVerifications);
        case 'controle_qualite_list':
          return Promise.resolve(mockControles);
        default:
          return Promise.resolve(null);
      }
    });
  });

  it('should render list of appareils with basic info', async () => {
    renderWithProviders(<AppareilsList />, { route: '/appareils' });

    await waitFor(() => {
      expect(screen.getByText('Appareil Radiographique X100')).toBeInTheDocument();
    });

    expect(screen.getByText('Panoramique Digital')).toBeInTheDocument();
  });

  it('should display appareil details in table', async () => {
    renderWithProviders(<AppareilsList />, { route: '/appareils' });

    await waitFor(() => {
      expect(screen.getByText('SN-2023-001')).toBeInTheDocument();
    });

    expect(screen.getByText('SN-2023-002')).toBeInTheDocument();
    expect(screen.getByText('Cabinet dentaire A')).toBeInTheDocument();
    expect(screen.getByText('Cabinet dentaire B')).toBeInTheDocument();
  });

  it('appareil sans vérification ni CQ : « Non saisi » (et jamais « N/A »)', async () => {
    renderWithProviders(<AppareilsList />, { route: '/appareils' });
    const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
    expect(within(row).getAllByText('Non saisi')).toHaveLength(2);
    expect(screen.queryByText('N/A')).not.toBeInTheDocument();
  });

  it('vérification annuelle à jour mais triennale jamais saisie : « À compléter » (comme la fiche), pas « À jour »', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2026, 2, 1, 10, 0, 0));
    try {
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'verification_list'
          ? Promise.resolve([{ ...mockVerifications[0], appareil_id: 2, date_realisation: '2026-02-01' }])
          : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
      expect(within(row).getByText('À compléter')).toBeInTheDocument();
      expect(within(row).queryByText('À jour')).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('VT jamais réalisée, échéance lointaine depuis la mise en service : « À venir » (décision du 07/12/2026)', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2026, 2, 1, 10, 0, 0));
    try {
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
        if (command === 'appareil_list') return Promise.resolve([{ ...mockAppareils[1], date_mise_en_service: '2025-12-01' }]);
        if (command === 'verification_list') return Promise.resolve([{ ...mockVerifications[0], appareil_id: 2, date_realisation: '2026-02-01' }]);
        return base(command, args as never);
      });
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
      // VT : la triennale n'a jamais été faite (échéance 01/12/2028) ; CQ jamais fait (01/12/2026).
      const badges = within(row).getAllByText('À venir');
      expect(badges).toHaveLength(2);
      expect(badges[0].closest('span,div')).toHaveClass('bg-accentSoft');
      expect(within(row).queryByText('À jour')).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('colonne CQ : seul le cycle courant compte (ancien interne en retard et orphelin ignorés)', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2026, 2, 1, 10, 0, 0));
    try {
      const cq = (id: number, type_: string, date: string, statut: string, controle_externe_id: number | null): ControleQualite => ({
        id, appareil_id: 2, type_, date_realisation: statut === 'realise' ? date : null, date_echeance: date,
        controle_externe_id, organisme: null, realise_par: null, statut, observations: null, created_at: '',
      });
      const controles = [
        cq(10, 'externe', '2025-01-10', 'realise', null),
        cq(11, 'partiel_interne', '2025-04-10', 'planifie', 10), // ancien cycle, jamais fait
        cq(20, 'externe', '2026-01-15', 'realise', null),
        cq(21, 'partiel_interne', '2026-04-15', 'realise', 20),
        cq(22, 'complet_interne', '2026-02-15', 'realise', 20),
        cq(23, 'partiel_interne', '2026-10-15', 'realise', 20), // cycle courant entièrement réalisé
        cq(30, 'complet_interne', '2025-02-01', 'planifie', null), // orphelin
      ];
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'controle_qualite_list' ? Promise.resolve(controles) : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
      // Avant : repli sur l'interne non réalisé de l'ancien cycle (ou l'orphelin) → « En retard ».
      expect(within(row).queryByText('En retard')).not.toBeInTheDocument();
      expect(within(row).queryByText(/Prochain (10\/04|01\/02)\/2025/)).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  describe('colonne CQ : CQ non réalisé le plus ancien du cycle courant', () => {
    const cq = (id: number, type_: string, date: string, statut: string, controle_externe_id: number | null): ControleQualite => ({
      id, appareil_id: 2, type_, date_realisation: statut === 'realise' ? date : null, date_echeance: date,
      controle_externe_id, organisme: null, realise_par: null, statut, observations: null, created_at: '',
    });

    async function ligneCq(controles: ControleQualite[]) {
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'controle_qualite_list' ? Promise.resolve(controles) : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      return (await screen.findByText('Panoramique Digital')).closest('tr')!;
    }

    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date(2026, 2, 1, 10, 0, 0));
    });
    afterEach(() => { vi.useRealTimers(); });

    it('chaineCq_premierInterneEchu_externePlus3Mois_enRetard', async () => {
      // Lot H : échéance en chaîne (CQ externe + 3 mois), l'échéance stockée est ignorée.
      const row = await ligneCq([
        cq(20, 'externe', '2025-10-15', 'realise', null),
        cq(21, 'partiel_interne', '2026-06-01', 'planifie', 20),
        cq(22, 'complet_interne', '2026-07-15', 'planifie', 20),
      ]);

      expect(within(row).getByText('En retard')).toBeInTheDocument();
      expect(within(row).getByText('Prochain 15/01/2026')).toBeInTheDocument();
    });

    it('chaineCq_interneSuivant_realisationPrecedentePlus3Mois', async () => {
      const row = await ligneCq([
        cq(20, 'externe', '2025-06-01', 'realise', null),
        { ...cq(21, 'partiel_interne', '2025-09-01', 'realise', 20), date_realisation: '2025-09-20' },
        cq(22, 'complet_interne', '2025-12-01', 'planifie', 20),
      ]);

      // 20/09/2025 + 3 mois = 20/12/2025 (et non l'échéance stockée du 01/12/2025).
      expect(within(row).getByText('En retard')).toBeInTheDocument();
      expect(within(row).getByText('Prochain 20/12/2025')).toBeInTheDocument();
    });

    it('verification_derniereEnFormatAncien_gagneSurUneIsoPlusAncienne', async () => {
      const base = vi.mocked(invoke).getMockImplementation()!;
      const verif = (id: number, type_: string, date: string) => ({ ...mockVerifications[0], id, appareil_id: 2, type_, date_realisation: date });
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'verification_list'
          ? Promise.resolve([
              verif(1, 'annuelle_interne', '2024-05-01'),
              verif(2, 'annuelle_interne', '02/11/2025'),
              verif(3, 'triennale_externe', '2026-01-01'),
            ])
          : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
      // Dernière annuelle = 02/11/2025 : échéance 02/11/2026, à venir au 01/03/2026.
      expect(within(row).queryByText('En retard')).not.toBeInTheDocument();
    });

    it('chaineCq_echeanceStockeeImpossible_sansEffet_echeanceCalculee', async () => {
      vi.setSystemTime(new Date(2026, 11, 1, 10, 0, 0));
      const row = await ligneCq([
        cq(20, 'externe', '2026-01-15', 'realise', null),
        cq(21, 'partiel_interne', '2026-02-30', 'planifie', 20),
        cq(22, 'complet_interne', '2026-07-15', 'planifie', 20),
      ]);

      expect(within(row).getByText('En retard')).toBeInTheDocument();
      expect(within(row).getByText('Prochain 15/04/2026')).toBeInTheDocument();
    });

    it('getVerificationStatus_annuelleIllisibleTriennaleValide_aCompleter', async () => {
      const base = vi.mocked(invoke).getMockImplementation()!;
      const verif = (id: number, type_: string, date: string) => ({ ...mockVerifications[0], id, appareil_id: 2, type_, date_realisation: date });
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'verification_list'
          ? Promise.resolve([verif(1, 'annuelle_interne', 'inconnu'), verif(2, 'triennale_externe', '2026-01-01')])
          : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;

      expect(within(row).getByText('À compléter')).toBeInTheDocument();
      expect(within(row).queryByText('À jour')).not.toBeInTheDocument();
    });

    it('getVerificationStatus_triennaleEnRetardAnnuelleValide_enRetard', async () => {
      const base = vi.mocked(invoke).getMockImplementation()!;
      const verif = (id: number, type_: string, date: string) => ({ ...mockVerifications[0], id, appareil_id: 2, type_, date_realisation: date });
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'verification_list'
          ? Promise.resolve([verif(1, 'annuelle_interne', '2026-02-01'), verif(2, 'triennale_externe', '2022-06-01')])
          : base(command, args as never));
      renderWithProviders(<AppareilsList />, { route: '/appareils' });
      const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;

      expect(within(row).getByText('En retard')).toBeInTheDocument();
    });

    it('getNextControleQualite_seulExterneNonRealiseEchu_afficheLeRetard', async () => {
      const row = await ligneCq([cq(30, 'externe', '2025-06-01', 'planifie', null)]);

      expect(within(row).getByText('En retard')).toBeInTheDocument();
      expect(within(row).getByText('Prochain 01/06/2025')).toBeInTheDocument();
    });
  });

  it('marque et modèle vides : pas de « · » orphelin sous la désignation', async () => {
    const base = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
      command === 'appareil_list'
        ? Promise.resolve([{ ...mockAppareils[0], marque: null, modele: null }, { ...mockAppareils[1], modele: null }])
        : base(command, args as never));
    renderWithProviders(<AppareilsList />, { route: '/appareils' });
    const row1 = (await screen.findByText('Appareil Radiographique X100')).closest('tr')!;
    expect(row1.textContent).not.toContain('·');
    const row2 = screen.getByText('Panoramique Digital').closest('tr')!;
    expect(within(row2).getByText('Planmeca')).toBeInTheDocument();
    expect(row2.textContent).not.toContain('·');
  });

  it('should display count of appareils', async () => {
    renderWithProviders(<AppareilsList />, { route: '/appareils' });

    await waitFor(() => {
      expect(screen.getByText(/2 appareils radiologiques sous contrôle réglementaire/)).toBeInTheDocument();
    });
  });

  it('should filter appareils by search query', async () => {
    const user = userEvent.setup();
    renderWithProviders(<AppareilsList />, { route: '/appareils' });

    const searchInput = await screen.findByPlaceholderText('Rechercher un appareil');
    await user.type(searchInput, 'Panoramique');

    await waitFor(() => {
      expect(screen.getByText(/1 résultats/)).toBeInTheDocument();
    });

    expect(screen.queryByText('Appareil Radiographique X100')).not.toBeInTheDocument();
    expect(screen.getByText('Panoramique Digital')).toBeInTheDocument();
  });

  const openModal = async () => {
    const user = userEvent.setup();
    renderWithProviders(<AppareilsList />, { route: '/appareils' });
    await screen.findByText('Appareil Radiographique X100');
    await user.click(screen.getByRole('button', { name: /Ajouter un appareil/ }));
    return user;
  };

  const mockCreate = (impl: () => Promise<unknown>) => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'appareil_list') return Promise.resolve(mockAppareils);
      if (command === 'verification_list') return Promise.resolve(mockVerifications);
      if (command === 'controle_qualite_list') return Promise.resolve(mockControles);
      if (command === 'appareil_create') return impl();
      return Promise.resolve(null);
    });
  };

  it('should open add modal when button is clicked', async () => {
    await openModal();
    expect(await screen.findByLabelText(/Désignation/)).toBeInTheDocument();
    expect(screen.getByLabelText(/Numéro de série/)).toBeInTheDocument();
  });

  it('should submit form with normalized values and call api.appareil.create', async () => {
    mockCreate(() => Promise.resolve(3));
    const user = await openModal();

    await user.type(screen.getByLabelText(/Désignation/), '  Nouveau tube X  ');
    await user.type(screen.getByLabelText(/Numéro de série/), ' SN-NEW-1 ');
    await user.selectOptions(screen.getByLabelText(/Type d'installation/), 'Deplacable');
    await user.type(screen.getByLabelText(/Date de mise en service/), '15/03/2019');
    await user.type(screen.getByLabelText(/Tension nominale/), '70,5');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('appareil_create', expect.objectContaining({
        etablissementId: 1,
        designation: 'Nouveau tube X',
        numeroSerie: 'SN-NEW-1',
        type: 'Deplacable',
        dateMiseEnService: '2019-03-15',
        tensionNominaleKv: 70.5,
      }));
    });
  });

  it('shows an explicit error under the field when designation is empty', async () => {
    const user = await openModal();
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/La désignation est obligatoire/)).toBeInTheDocument();
    expect(screen.getByLabelText(/Désignation/)).toHaveAttribute('aria-invalid', 'true');
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_create', expect.anything());
  });

  it('refuses a serial number already used by another appareil', async () => {
    const user = await openModal();
    await user.type(screen.getByLabelText(/Désignation/), 'Doublon');
    await user.type(screen.getByLabelText(/Numéro de série/), 'sn-2023-001');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/déjà utilisé par l'appareil « Appareil Radiographique X100 »/)).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_create', expect.anything());
  });

  it('refuse une date de mise en service dans le futur, sans appel backend', async () => {
    const user = await openModal();
    await user.type(screen.getByLabelText(/Désignation/), 'Tube');
    await user.type(screen.getByLabelText(/Date de mise en service/), '15/03/2099');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/La date de mise en service ne peut pas être dans le futur/)).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_create', expect.anything());
  });

  it('refuse une date de mise en service antérieure à 1950', async () => {
    const user = await openModal();
    await user.type(screen.getByLabelText(/Désignation/), 'Tube');
    await user.type(screen.getByLabelText(/Date de mise en service/), '15/03/1940');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/La date de mise en service/)).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_create', expect.anything());
  });

  it('badge « AR » quand la dernière VT interne a un élément « À réaliser » non fait', async () => {
    const base = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
      if (command === 'verification_list') {
        return Promise.resolve([{ ...mockVerifications[0], id: 50, appareil_id: 2, type_: 'annuelle_interne', date_realisation: '2026-01-10' }]);
      }
      if (command === 'vt_interne_grille_list') {
        return Promise.resolve([{
          verification_id: 50, appareil_id: 2, date_realisation: '2026-01-10', intervenant: 'J. Martin', salle: 'S1',
          detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: '2025-01-01',
          reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 8, reglage_mode: 'scopie',
          dose_1m: 1, dose_paravent: 0.5, dose_poste_commande: 0.1, dose_salle_reveil: 0,
          items: [{ id: 1, code: 'voyants_lumineux', cotation: 'AR', ar_fait_le: null, ar_commentaire: null }],
        }]);
      }
      return base(command, args as never);
    });
    renderWithProviders(<AppareilsList />, { route: '/appareils' });
    const row = (await screen.findByText('Panoramique Digital')).closest('tr')!;
    expect(await within(row).findByText('AR')).toBeInTheDocument();
    const autre = screen.getByText('Appareil Radiographique X100').closest('tr')!;
    expect(within(autre).queryByText('AR')).not.toBeInTheDocument();
  });

  it('translates a backend error (string rejection) into a readable message', async () => {
    mockCreate(() => Promise.reject('UNIQUE constraint failed: appareil.numero_serie'));
    const user = await openModal();
    await user.type(screen.getByLabelText(/Désignation/), 'Tube');
    await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

    expect(await screen.findByText(/Impossible d'ajouter l'appareil : cette valeur existe déjà : le numéro de série doit être unique/)).toBeInTheDocument();
  });

  it('closes the modal with Escape', async () => {
    const user = await openModal();
    expect(screen.getByLabelText(/Désignation/)).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByLabelText(/Désignation/)).not.toBeInTheDocument());
  });
});
