import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import AppareilFiche from '../AppareilFiche';
import { renderWithProviders } from '../../../test/test-utils';
import { NOTE_ANCIEN_REALISE } from '../../../lib/cqCycles';
import type { Appareil, VerificationTechnique, ControleQualite, Panne, MaintenancePreventive, VtInterneGrille, Document } from '../../../types/domain';
import { ONGLETS } from '../AppareilFiche';
import { grille as grilleVt } from '../../../lib/__tests__/historiqueFixtures';

vi.mock('@tauri-apps/api/core');

describe('AppareilFiche', () => {
  const mockAppareil: Appareil = {
    id: 1,
    etablissement_id: 1,
    designation: 'Appareil Radiographique X100',
    marque: 'Siemens',
    modele: 'AXIOM Alpha',
    numero_serie: 'SN-2023-001',
    type_: 'Radiographe dentaire',
    annee_mise_en_service: 2023,
    lieu_utilisation: 'Cabinet dentaire principal',
    utilisation_partagee: 0,
    tension_nominale_kv: 70,
    intensite_maximale_ma: 10,
    created_at: '2023-01-01T00:00:00Z',
    updated_at: '2023-01-01T00:00:00Z',
  };

  const mockVerifications: VerificationTechnique[] = [
    {
      id: 1,
      appareil_id: 1,
      type_: 'annuelle_interne',
      date_realisation: '2024-01-15',
      realise_par: 'Technicien PCR',
      organisme: 'PCR Interne',
      observations: 'Vérification annuelle OK',
      created_at: '2024-01-15T00:00:00Z',
    },
    {
      id: 2,
      appareil_id: 1,
      type_: 'triennale_externe',
      date_realisation: '2023-06-20',
      realise_par: 'Bureau technique externe',
      organisme: 'Organisme agréé XYZ',
      observations: 'Vérification triennale conforme',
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
      organisme: 'Labo contrôle qualité',
      realise_par: 'Labo',
      statut: 'realise',
      observations: 'Contrôle externe conforme',
      created_at: '2024-01-10T00:00:00Z',
    },
    {
      id: 2,
      appareil_id: 1,
      type_: 'partiel_interne',
      date_realisation: null,
      date_echeance: '2024-04-10',
      controle_externe_id: 1,
      organisme: null,
      realise_par: null,
      statut: 'planifie',
      observations: null,
      created_at: '2024-01-10T00:00:00Z',
    },
    {
      id: 3,
      appareil_id: 1,
      type_: 'complet_interne',
      date_realisation: null,
      date_echeance: '2024-07-10',
      controle_externe_id: 1,
      organisme: null,
      realise_par: null,
      statut: 'planifie',
      observations: null,
      created_at: '2024-01-10T00:00:00Z',
    },
    {
      id: 4,
      appareil_id: 1,
      type_: 'partiel_interne',
      date_realisation: null,
      date_echeance: '2025-01-10',
      controle_externe_id: 1,
      organisme: null,
      realise_par: null,
      statut: 'planifie',
      observations: null,
      created_at: '2024-01-10T00:00:00Z',
    },
  ];

  beforeEach(() => {
    vi.clearAllMocks();
    const invoiceMock = vi.mocked(invoke);
    invoiceMock.mockImplementation((command: string, args?: unknown) => {
      switch (command) {
        case 'appareil_get':
          if ((args as { id?: number })?.id === 1) {
            return Promise.resolve(mockAppareil);
          }
          return Promise.reject(new Error('Not found'));
        case 'verification_list':
          return Promise.resolve(mockVerifications);
        case 'controle_qualite_list':
          return Promise.resolve(mockControles);
        default:
          return Promise.resolve(null);
      }
    });
  });

  it('should render appareil details', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });

    // La désignation peut apparaître dans le breadcrumb ET dans le titre/header.
    await waitFor(() => {
      expect(screen.getAllByText('Appareil Radiographique X100').length).toBeGreaterThan(0);
    });

    // "AXIOM Alpha" et "SN-2023-001" peuvent apparaître plusieurs fois (header + section technique).
    expect(screen.getAllByText('AXIOM Alpha').length).toBeGreaterThan(0);
    expect(screen.getAllByText('SN-2023-001').length).toBeGreaterThan(0);
  });

  it('should display general information section', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });

    await waitFor(() => {
      expect(screen.getByText('Informations générales')).toBeInTheDocument();
    });

    // "Siemens" peut apparaître plusieurs fois (label marque + valeur d'affichage compacte).
    expect(screen.getAllByText('Siemens').length).toBeGreaterThan(0);
    expect(screen.getByText('Cabinet dentaire principal')).toBeInTheDocument();
  });

  it('should display technical characteristics section', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });

    await waitFor(() => {
      expect(screen.getByText('Caractéristiques techniques')).toBeInTheDocument();
    });

    expect(screen.getByText('70 kV')).toBeInTheDocument();
    expect(screen.getByText('10 mA')).toBeInTheDocument();
  });

  it('should display verification technique section', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    // Lot H : « Vérification technique interne / externe », périodicité « 1 an » / « 3 ans ».
    expect((await screen.findAllByText('Vérification technique interne')).length).toBeGreaterThan(0);
    expect(screen.getAllByText('Vérification technique externe').length).toBeGreaterThan(0);
    expect(screen.getByText(/^Périodicité : 1 an/)).toBeInTheDocument();
    expect(screen.getByText(/^Périodicité : 3 ans/)).toBeInTheDocument();
  });

  it('should display controle qualite section with multiple items', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    await waitFor(() => {
      expect(screen.getByText('Contrôle qualité')).toBeInTheDocument();
      expect(screen.getByText('Contrôle qualité externe — point de départ du cycle')).toBeInTheDocument();
      expect(screen.getByText('Contrôle qualité partiel interne (3 mois)')).toBeInTheDocument();
      expect(screen.getByText('Contrôle qualité complet interne (6 mois)')).toBeInTheDocument();
      expect(screen.getByText('Contrôle qualité partiel interne (9 mois)')).toBeInTheDocument();
    });
  });

  it('should display button to add verification', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    const saisirButton = await screen.findByRole('button', { name: /^Saisir$/ });
    expect(saisirButton).toBeInTheDocument();
  });

  it('should display button to add controle qualite externe', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    await waitFor(() => {
      expect(screen.getByText('Saisir CQ externe')).toBeInTheDocument();
    });
  });

  it('should allow clicking Saisir button for verification', async () => {
    const user = userEvent.setup();
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    const saisirButton = await screen.findByRole('button', { name: /^Saisir$/ });
    await user.click(saisirButton);

    expect(await screen.findByRole('dialog', { name: 'Vérification technique externe — saisie simple' })).toBeInTheDocument();
  });

  it('should allow clicking Saisir CQ externe button', async () => {
    const user = userEvent.setup();
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    const saisirCQButton = await screen.findByText('Saisir CQ externe');
    await user.click(saisirCQButton);

    await waitFor(() => {
      expect(screen.getByText('Nouveau contrôle qualité externe')).toBeInTheDocument();
    });
  });

  it('affiche « Saisir la réalisation » pour les contrôles internes planifiés', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    await waitFor(() => {
      const marquerButtons = screen.queryAllByText('Saisir la réalisation');
      expect(marquerButtons.length).toBeGreaterThan(0);
    });
  });

  it('should display verification dates from mock data', async () => {
    renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

    // Dernière vérification (ligne de statut) et historique.
    await waitFor(() => {
      expect(screen.getAllByText('15/01/2024').length).toBeGreaterThan(0);
      expect(screen.getAllByText('20/06/2023').length).toBeGreaterThan(0);
    });
  });

  describe('formulaires', () => {
    it('vérification : refuse une date de réalisation future, avec un message explicite', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir$/ }));

      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '15/03/2099');
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

      expect(await screen.findByText(/La date de réalisation ne peut pas être dans le futur/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('verification_create', expect.anything());
    });

    it('VT interne, saisie simple : échéance « réalisation + 1 an », type imposé, date ISO', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /Saisie simple/ }));
      expect(screen.queryByLabelText(/Type de vérification/)).not.toBeInTheDocument();

      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '15/03/2025');
      expect(screen.getByText(/Prochaine échéance : 15\/03\/2026 \(réalisation \+ 1 an\)/)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('verification_create', expect.objectContaining({
          appareilId: 1, type: 'annuelle_interne', dateRealisation: '2025-03-15',
        }));
      });
    });

    it('vérification externe : propose l\'échéance (réalisation + 3 ans) et envoie la date ISO', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir$/ }));

      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '15/03/2025');
      expect(screen.getByText(/Prochaine échéance : 15\/03\/2028 \(réalisation \+ 3 ans\)/)).toBeInTheDocument();

      await user.type(screen.getByLabelText(/Organisme/), '  Bureau Veritas ');
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('verification_create', expect.objectContaining({
          appareilId: 1,
          type: 'triennale_externe',
          dateRealisation: '2025-03-15',
          organisme: 'Bureau Veritas',
        }));
      });
    });

    it('CQ externe : crée uniquement le contrôle externe (les internes viennent du trigger SQL)', async () => {
      const user = userEvent.setup();
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'controle_qualite_create' ? Promise.resolve(42) : base(command, args as never));
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByText('Saisir CQ externe'));

      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '31/05/2025');
      expect(screen.getByText(/en chaîne \(chacun 3 mois après le précédent\) : premier vers le 31\/08\/2025/)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));

      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_create', expect.objectContaining({
          type: 'externe', statut: 'realise', dateRealisation: '2025-05-31',
        }));
      });
      const creations = vi.mocked(invoke).mock.calls.filter(([c]) => c === 'controle_qualite_create');
      expect(creations).toHaveLength(1);
    });

    it('modification : affiche le message backend traduit (rejet en chaîne)', async () => {
      const user = userEvent.setup();
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'appareil_update'
          ? Promise.reject('CHECK constraint failed: type IN (\'Fixe\', \'Deplacable\')')
          : base(command, args as never));
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await user.click(await screen.findByRole('button', { name: 'Modifier — Informations générales' }));

      // Valeur héritée hors liste → le select repart sur « Non précisé » au lieu d'envoyer une valeur refusée.
      expect(screen.getByLabelText(/Type d'installation/)).toHaveValue('');
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }));

      expect(await screen.findByText(/Impossible d'enregistrer les modifications : valeur non autorisée pour le type/)).toBeInTheDocument();
    });
  });
  // ── Statut global, libellés et textes d'aide (« aujourd'hui » figé au 01/03/2026) ──
  describe('statut global et libellés', () => {
    const verif = (id: number, type_: string, date_realisation: string): VerificationTechnique => ({
      id, appareil_id: 1, type_, date_realisation, realise_par: null, organisme: null, observations: null, created_at: '',
    });
    const cq = (id: number, type_: string, date_echeance: string, statut: string, extra: Partial<ControleQualite> = {}): ControleQualite => ({
      id, appareil_id: 1, type_, date_realisation: statut === 'realise' ? date_echeance : null, date_echeance,
      controle_externe_id: type_ === 'externe' ? null : 10, organisme: null, realise_par: null, statut, observations: null, created_at: '',
      ...extra,
    });
    const externeOk = cq(10, 'externe', '2026-01-10', 'realise');
    const internesOk = [
      cq(11, 'partiel_interne', '2026-04-10', 'realise', { date_realisation: '2026-02-20' }),
      cq(12, 'complet_interne', '2026-07-10', 'planifie'),
      cq(13, 'partiel_interne', '2026-10-10', 'planifie'),
    ];

    interface FicheMock {
      appareil?: Appareil;
      verifs?: VerificationTechnique[];
      controles?: ControleQualite[];
      pannes?: Panne[];
      preventives?: MaintenancePreventive[];
      grilles?: VtInterneGrille[];
      documents?: Document[];
      extra?: Record<string, (args: unknown) => unknown>;
    }

    function mockFiche({ appareil = mockAppareil, verifs = [], controles = [], pannes = [], preventives = [], grilles = [], documents = [], extra = {} }: FicheMock = {}) {
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
        if (extra[command]) return Promise.resolve().then(() => extra[command](args));
        switch (command) {
          case 'appareil_get': return Promise.resolve(appareil);
          case 'verification_list': return Promise.resolve(verifs);
          case 'controle_qualite_list': return Promise.resolve(controles);
          case 'panne_list': return Promise.resolve(pannes);
          case 'preventive_list': return Promise.resolve(preventives);
          case 'vt_interne_grille_list': return Promise.resolve(grilles);
          case 'document_list': return Promise.resolve(documents);
          case 'formation_list_for_appareil':
          case 'travailleur_list': return Promise.resolve([]);
          case 'appareil_list': return Promise.resolve([appareil]);
          default: return Promise.resolve(null);
        }
      });
    }

    async function headerBadge(text: string) {
      const title = await screen.findByRole('heading', { name: mockAppareil.designation });
      const header = title.closest('div')!.parentElement!;
      return within(header).getByText(text);
    }

    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date('2026-03-01T10:00:00'));
    });
    afterEach(() => { vi.useRealTimers(); });

    it("rien de saisi : badge neutre « À compléter » listant ce qui n'a jamais été saisi", async () => {
      mockFiche();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      const badge = await screen.findByText('À compléter');
      expect(badge).toHaveClass('bg-neutralBg');
      expect(badge).toHaveAttribute('title', 'Jamais saisi : vérification technique interne, vérification technique externe, contrôle qualité externe');
      expect(screen.queryByText('À jour')).not.toBeInTheDocument();
      // Libellés des lignes non saisies (sans date de mise en service) : « Non renseignée »
      // (VT interne, VT externe et prochain CQ externe).
      expect(screen.getAllByText('Non renseignée')).toHaveLength(3);
      expect(screen.queryByText('N/A')).not.toBeInTheDocument();
      // Bloc CQ vide : texte d'aide.
      expect(screen.getByText(/Aucun contrôle qualité enregistré\. Cliquez sur « Saisir CQ externe »/)).toBeInTheDocument();
    });

    it('seul le CQ externe manque : « À compléter » avec title « Jamais saisi : contrôle qualité externe »', async () => {
      mockFiche({ verifs: [verif(1, 'annuelle_interne', '2025-12-01'), verif(2, 'triennale_externe', '2025-12-01')] });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await screen.findByText('À compléter')).toHaveAttribute('title', 'Jamais saisi : contrôle qualité externe');
    });

    it("tout saisi et valide : « À jour », sans title, et sans texte d'aide CQ", async () => {
      // Chaque élément suivi a été réalisé au moins une fois (CQ complet interne compris).
      mockFiche({
        verifs: [verif(1, 'annuelle_interne', '2025-12-01'), verif(2, 'triennale_externe', '2024-06-01')],
        controles: [externeOk, internesOk[0], cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-02-25' }), internesOk[2]],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      const badge = await headerBadge('À jour');
      expect(badge).not.toHaveAttribute('title');
      expect(badge).toHaveClass('bg-okBg');
      expect(screen.queryByText('À compléter')).not.toBeInTheDocument();
      expect(screen.queryByText(/Aucun contrôle qualité enregistré/)).not.toBeInTheDocument();
    });

    it('un élément jamais réalisé (CQ complet interne à venir) : « À venir », pas « À jour »', async () => {
      mockFiche({
        verifs: [verif(1, 'annuelle_interne', '2025-12-01'), verif(2, 'triennale_externe', '2024-06-01')],
        controles: [externeOk, ...internesOk],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      const badge = await headerBadge('À venir');
      expect(badge).toHaveClass('bg-accentSoft');
      expect(badge).toHaveAttribute('title', 'Jamais réalisé : Contrôle qualité complet interne');
      expect(screen.queryByTestId('statut-appareil')).toHaveTextContent('À venir');
    });

    it('VT jamais réalisée, échéance depuis la mise en service lointaine : « À venir »', async () => {
      // Mise en service récente : la VT externe (3 ans) n'a jamais été faite, son échéance est loin.
      mockFiche({
        appareil: { ...mockAppareil, date_mise_en_service: '2025-12-01' },
        verifs: [verif(1, 'annuelle_interne', '2025-12-01')],
        controles: [externeOk, internesOk[0], cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-02-25' }), internesOk[2]],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await headerBadge('À venir')).toHaveAttribute('title', 'Jamais réalisé : Vérification technique externe');
    });

    it('« En retard » est prioritaire sur « À compléter »', async () => {
      // Annuelle du 01/02/2025 → échue le 01/02/2026 ; triennale et CQ externe jamais saisis.
      mockFiche({ verifs: [verif(1, 'annuelle_interne', '2025-02-01')] });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await headerBadge('En retard')).toHaveClass('bg-dangerBg');
      expect(screen.queryByText('À compléter')).not.toBeInTheDocument();
    });

    it('« À prévoir » quand une échéance tombe dans le délai de rappel (VT interne : 1 mois)', async () => {
      mockFiche({
        verifs: [verif(1, 'annuelle_interne', '2025-03-20'), verif(2, 'triennale_externe', '2024-06-01')],
        controles: [externeOk, ...internesOk],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await headerBadge('À prévoir')).toHaveClass('bg-warnBg');
    });

    it("un CQ interne réalisé dont l'échéance est passée n'est pas affiché « En retard »", async () => {
      mockFiche({
        verifs: [verif(1, 'annuelle_interne', '2025-12-01'), verif(2, 'triennale_externe', '2024-06-01')],
        controles: [
          cq(10, 'externe', '2025-09-10', 'realise'),
          cq(11, 'partiel_interne', '2025-12-10', 'realise', { date_realisation: '2025-12-05' }),
          cq(12, 'complet_interne', '2026-03-10', 'planifie'),
          cq(13, 'partiel_interne', '2026-06-10', 'planifie'),
        ],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      const row = (await screen.findByText('Contrôle qualité partiel interne (3 mois)')).parentElement!.parentElement!;
      expect(within(row).getByText('Réalisé')).toBeInTheDocument();
      expect(within(row).getByText('Réalisé le 05/12/2025')).toBeInTheDocument();
      expect(within(row).queryByText('En retard')).not.toBeInTheDocument();
      expect(within(row).queryByText(/jour\(s\) passé\(s\)/)).not.toBeInTheDocument();
      expect(within(row).queryByRole('button', { name: /^Saisir la réalisation/ })).not.toBeInTheDocument();
      expect(within(row).getByRole('button', { name: /^Modifier la réalisation/ })).toBeInTheDocument();
    });

    it('plusieurs CQ externes : « Dernier contrôle externe » affiche le plus récent', async () => {
      mockFiche({
        controles: [
          cq(10, 'externe', '2024-01-10', 'realise'),
          cq(20, 'externe', '2025-01-10', 'realise'),
        ],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await screen.findByText(/Dernier contrôle externe : 10\/01\/2025/)).toBeInTheDocument();
    });

    describe('cycles de CQ et historique', () => {
      // Ancien cycle (externe 1 du 10/01/2025) : 3 mois réalisé, 6 mois jamais fait (échu le 10/07/2025,
      // avant l'externe suivant du 01/09/2025 → manqué), 9 mois du 10/10/2025 (après → clos).
      const ancienCycle = [
        cq(1, 'externe', '2025-01-10', 'realise'),
        cq(2, 'partiel_interne', '2025-04-10', 'realise', { controle_externe_id: 1, date_realisation: '2025-04-08' }),
        cq(3, 'complet_interne', '2025-07-10', 'planifie', { controle_externe_id: 1 }),
        cq(4, 'partiel_interne', '2025-10-10', 'planifie', { controle_externe_id: 1 }),
      ];
      // Aucun CQ complet interne jamais réalisé : statut global « À venir » (décision du 07/12/2026).
      const cycleCourant = [
        cq(10, 'externe', '2025-09-01', 'realise'),
        // Lot H, en chaîne : 6 mois = réalisation du 3 mois (20/02/2026) + 3 mois = 20/05/2026.
        cq(11, 'partiel_interne', '2025-12-01', 'realise', { date_realisation: '2026-02-20' }),
        cq(12, 'complet_interne', '2026-09-01', 'planifie'),
        cq(13, 'partiel_interne', '2026-12-01', 'planifie'),
      ];
      const verifsOk = [verif(1, 'annuelle_interne', '2025-12-01'), verif(2, 'triennale_externe', '2024-06-01')];

      it("le statut ignore un interne en retard d'un ancien cycle ; le bloc CQ n'affiche que le cycle courant", async () => {
        mockFiche({ verifs: verifsOk, controles: [...ancienCycle, ...cycleCourant] });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        expect(await headerBadge('À venir')).toHaveClass('bg-accentSoft');
        expect(screen.getByText(/Dernier contrôle externe : 01\/09\/2025/)).toBeInTheDocument();
        expect(screen.queryByText('En retard')).not.toBeInTheDocument();
        expect(screen.getByText('Contrôle qualité partiel interne (3 mois)')).toBeInTheDocument();
        expect(screen.getByText('Contrôle qualité complet interne (6 mois)')).toBeInTheDocument();
        expect(screen.getByText('Contrôle qualité partiel interne (9 mois)')).toBeInTheDocument();
        expect(screen.queryByText('10/07/2025')).not.toBeInTheDocument();
      });

      const entree = (cle: string) => {
        const el = document.querySelector(`[data-entree="${cle}"]`);
        if (!el) throw new Error(`entrée ${cle} absente`);
        return el as HTMLElement;
      };

      it("onglet « Historique » : ancien cycle avec Réalisé / Manqué / Non réalisé (cycle clos), sans alerte globale", async () => {
        mockFiche({ verifs: verifsOk, controles: [...ancienCycle, ...cycleCourant] });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        expect(await screen.findByRole('tab', { name: 'Historique', selected: true })).toBeInTheDocument();
        await waitFor(() => expect(document.querySelector('[data-entree="cq-3"]')).not.toBeNull());
        expect(within(entree('cq-2')).getByText('Réalisé')).toBeInTheDocument();
        expect(within(entree('cq-2')).getByText('08/04/2025')).toBeInTheDocument();
        const manque = within(entree('cq-3')).getByText('Manqué');
        expect(manque).toHaveClass('bg-dangerBg', 'opacity-70');
        expect(manque).toHaveAttribute('title', 'Échéance du 08/07/2025 dépassée avant le contrôle externe suivant du 01/09/2025' /* échéance en chaîne : réalisé le 08/04 + 3 mois */);
        expect(within(entree('cq-4')).getByText('Non réalisé (cycle clos)')).toBeInTheDocument();
        // Ancien cycle : pas de saisie de réalisation (seule une date manquante se complète).
        expect(within(entree('cq-3')).queryByRole('button', { name: /réalisation/ })).not.toBeInTheDocument();
        expect(within(entree('cq-4')).queryByRole('button', { name: /réalisation/ })).not.toBeInTheDocument();
        // Cycle courant : seuls les contrôles réalisés y figurent (le reste est « à venir », sur la carte).
        expect(document.querySelector('[data-entree="cq-11"]')).not.toBeNull();
        expect(document.querySelector('[data-entree="cq-12"]')).toBeNull();
        // Toujours aucune alerte globale.
        expect(await headerBadge('À venir')).toBeInTheDocument();
      });

      it("carte CQ : seulement le cycle courant et le lien « Voir tout l'historique » vers l'onglet", async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        mockFiche({ verifs: verifsOk, controles: [...ancienCycle, ...cycleCourant] });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        await headerBadge('À venir');
        expect(screen.queryByText('Manqué')).not.toBeInTheDocument();
        const cartes = screen.getAllByTestId('lien-historique');
        const lienCq = cartes.find(l => /contrôle qualité/.test(l.getAttribute('aria-label') ?? ''))!;
        expect(lienCq).toHaveTextContent("Voir tout l'historique (4 plus anciennes)");
        await user.click(lienCq);
        expect(await screen.findByRole('tab', { name: 'Historique', selected: true })).toBeInTheDocument();
        await waitFor(() => expect(document.querySelector('[data-entree="cq-3"]')).not.toBeNull());
      });

      it('internes détachés (externe supprimé) : dans l\'onglet « Historique », hors statut', async () => {
        mockFiche({
          verifs: verifsOk,
          controles: [...cycleCourant, cq(5, 'partiel_interne', '2025-01-01', 'planifie', { controle_externe_id: null })],
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        expect(await headerBadge('À venir')).toBeInTheDocument();
        await waitFor(() => expect(document.querySelector('[data-entree="cq-5"]')).not.toBeNull());
        expect(within(entree('cq-5')).getByText(/\(détaché\)/)).toBeInTheDocument();
        expect(within(entree('cq-5')).getByText('Non réalisé (cycle clos)')).toBeInTheDocument();
      });

      it('statut : seul CQ externe, non réalisé (ancienne saisie) et échu → « En retard »', async () => {
        mockFiche({ verifs: verifsOk, controles: [cq(30, 'externe', '2025-06-01', 'planifie')] });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

        expect(await headerBadge('En retard')).toHaveClass('bg-dangerBg');
      });

      it('contrôle détaché non réalisé : « Supprimer » avec confirmation, focus rendu à l\'historique', async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        const supprimer = vi.fn(() => undefined);
        mockFiche({
          verifs: verifsOk,
          controles: [...cycleCourant, cq(5, 'partiel_interne', '2025-01-01', 'planifie', { controle_externe_id: null, observations: 'Note' })],
          extra: { controle_qualite_delete: supprimer },
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await user.click(await screen.findByRole('button', { name: /^Supprimer le contrôle détaché : Contrôle qualité partiel interne.* non réalisé, échéance du 01\/01\/2025$/ }));
        const confirmation = screen.getByRole('group', { name: /Confirmer la suppression du contrôle détaché/ });
        expect(within(confirmation).getByText(/seront perdues/)).toBeInTheDocument();
        expect(confirmation).toContainElement(document.activeElement as HTMLElement);
        await user.click(within(confirmation).getByRole('button', { name: 'Confirmer la suppression' }));

        await waitFor(() => expect(supprimer).toHaveBeenCalledWith({ id: 5 }));
        await waitFor(() => expect(screen.getByTestId('historique-resume')).toHaveFocus());
      });

      it('contrôle détaché non réalisé : « Annuler » ne supprime rien', async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        const supprimer = vi.fn(() => undefined);
        mockFiche({
          verifs: verifsOk,
          controles: [...cycleCourant, cq(5, 'partiel_interne', '2025-01-01', 'planifie', { controle_externe_id: null })],
          extra: { controle_qualite_delete: supprimer },
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        const bouton = await screen.findByRole('button', { name: /^Supprimer le contrôle détaché/ });
        await user.click(bouton);

        await user.click(screen.getByRole('button', { name: 'Annuler' }));

        expect(screen.queryByRole('group', { name: /Confirmer la suppression/ })).not.toBeInTheDocument();
        await waitFor(() => expect(bouton).toHaveFocus());
        expect(supprimer).not.toHaveBeenCalled();
      });

      it('contrôle détaché réalisé : aucun bouton « Supprimer » (trace conservée)', async () => {
        mockFiche({
          verifs: verifsOk,
          controles: [...cycleCourant, cq(5, 'partiel_interne', '2025-01-01', 'realise', { controle_externe_id: null })],
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await waitFor(() => expect(document.querySelector('[data-entree="cq-5"]')).not.toBeNull());

        expect(within(entree('cq-5')).queryByRole('button', { name: /Supprimer/ })).not.toBeInTheDocument();
      });

      describe('dates à compléter / à vérifier (H3)', () => {
        const sansDate = { date_realisation: null };

        it('interne « Réalisé » sans date : pastille, « Compléter la date », champ vide, enregistrement', async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          const update = vi.fn(() => undefined);
          mockFiche({
            verifs: verifsOk,
            // En chaîne, sans date : 3 mois = 15/02/2026, 6 mois = 15/05/2026 (hors rappel au 01/03/2026).
            controles: [cq(10, 'externe', '2025-11-15', 'realise'), cq(11, 'partiel_interne', '2026-02-15', 'realise', sansDate), cq(12, 'complet_interne', '2026-09-01', 'planifie'), cq(13, 'partiel_interne', '2026-12-01', 'planifie')],
            extra: { controle_qualite_update: update },
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await screen.findByText('Date à compléter')).toBeInTheDocument();
          expect(screen.getByText('Date de réalisation non saisie')).toBeInTheDocument();
          await headerBadge('À venir');
          await user.click(screen.getByRole('button', { name: /^Compléter la date : Contrôle qualité partiel interne/ }));
          const date = screen.getByLabelText(/Date de réalisation/);
          expect(date).toHaveValue('');
          await user.type(date, '28112025');
          await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
          await waitFor(() => expect(update).toHaveBeenCalledWith(expect.objectContaining({
            id: 11, statut: 'realise', dateRealisation: '2025-11-28', dateEcheance: '2026-02-15', controleExterneId: 10,
          })));
        });

        it("externe « Réalisé » sans date : seule la date se saisit, le reste est conservé, pas d'annulation", async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          const update = vi.fn(() => undefined);
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise', { date_realisation: null, organisme: 'Apave', observations: 'RAS' })],
            extra: { controle_qualite_update: update },
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await screen.findByText(/Contrôle externe réalisé, date non saisie \(échéance le 01\/09\/2025\)/)).toBeInTheDocument();
          await user.click(screen.getByRole('button', { name: /^Compléter la date : contrôle qualité externe/ }));
          expect(screen.getByRole('heading', { name: 'Compléter la date du contrôle externe' })).toBeInTheDocument();
          expect(screen.queryByLabelText(/Réalisé par/)).not.toBeInTheDocument();
          expect(screen.queryByRole('button', { name: 'Annuler la réalisation' })).not.toBeInTheDocument();
          await user.type(screen.getByLabelText(/Date de réalisation/), '20082025');
          await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
          await waitFor(() => expect(update).toHaveBeenCalledWith(expect.objectContaining({
            id: 10, type: 'externe', statut: 'realise', dateRealisation: '2025-08-20', dateEcheance: '2025-09-01',
            organisme: 'Apave', observations: 'RAS',
          })));
        });

        it('date de réalisation dans le futur : « Date à vérifier » et « Corriger la date »', async () => {
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise'), cq(11, 'partiel_interne', '2025-12-01', 'realise', { date_realisation: '2099-01-01' })],
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await screen.findByText('Date à vérifier')).toBeInTheDocument();
          expect(screen.queryByText('Date à compléter')).not.toBeInTheDocument();
          expect(screen.getByRole('button', { name: /^Corriger la date : Contrôle qualité partiel interne/ })).toBeInTheDocument();
        });

        it("historique : le résumé compte les dates à compléter, la ligne de l'ancien cycle ouvre la modale avec le minimum de son externe", async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          const update = vi.fn(() => undefined);
          mockFiche({
            verifs: verifsOk,
            controles: [cq(1, 'externe', '2025-01-10', 'realise'), cq(2, 'partiel_interne', '2025-04-10', 'realise', { controle_externe_id: 1, ...sansDate }), ...cycleCourant],
            extra: { controle_qualite_update: update },
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
          await waitFor(() => expect(document.querySelector('[data-entree="cq-2"]')).not.toBeNull());
          const ligne = entree('cq-2');
          expect(within(ligne).getByText('Date à compléter')).toBeInTheDocument();
          await user.click(within(ligne).getByRole('button', { name: /^Compléter la date/ }));
          const date = screen.getByLabelText(/Date de réalisation/);
          await user.type(date, '01012025');
          await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
          expect(await screen.findByText(/ne peut pas précéder le contrôle externe du cycle \(du 10\/01\/2025\)/)).toBeInTheDocument();
          expect(update).not.toHaveBeenCalled();
          await user.clear(date);
          await user.type(date, '15042025');
          await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
          await waitFor(() => expect(update).toHaveBeenCalledWith(expect.objectContaining({ id: 2, dateRealisation: '2025-04-15' })));
        });

        it('interne détaché « Réalisé » sans date : « Compléter la date » sans minimum', async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          const update = vi.fn(() => undefined);
          mockFiche({
            verifs: verifsOk,
            controles: [...cycleCourant, cq(5, 'partiel_interne', '2025-01-01', 'realise', { controle_externe_id: null, ...sansDate })],
            extra: { controle_qualite_update: update },
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
          await waitFor(() => expect(document.querySelector('[data-entree="cq-5"]')).not.toBeNull());
          await user.click(within(entree('cq-5')).getByRole('button', { name: /^Compléter la date/ }));
          await user.type(screen.getByLabelText(/Date de réalisation/), '05012025');
          await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
          await waitFor(() => expect(update).toHaveBeenCalledWith(expect.objectContaining({ id: 5, dateRealisation: '2025-01-05', controleExterneId: null })));
        });

        it("interne « Réalisé » sans date : pas d'« Annuler la réalisation » (la ligne reste réalisée)", async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise'), cq(11, 'partiel_interne', '2025-12-01', 'realise', { ...sansDate, realise_par: 'J. Martin' }), cq(12, 'complet_interne', '2026-09-01', 'planifie'), cq(13, 'partiel_interne', '2026-12-01', 'planifie')],
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

          await user.click(await screen.findByRole('button', { name: /^Compléter la date : Contrôle qualité partiel interne/ }));

          expect(screen.getByLabelText(/Réalisé par/)).toHaveValue('J. Martin');
          expect(screen.queryByRole('button', { name: 'Annuler la réalisation' })).not.toBeInTheDocument();
        });

        it('interne repassé planifié par la migration 4 : « Résultat / observations » vide, pas la consigne', async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise'), cq(11, 'partiel_interne', '2025-12-01', 'planifie', { observations: NOTE_ANCIEN_REALISE }), cq(12, 'complet_interne', '2026-09-01', 'planifie'), cq(13, 'partiel_interne', '2026-12-01', 'planifie')],
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

          await user.click(await screen.findByRole('button', { name: /^Saisir la réalisation : Contrôle qualité partiel interne \(3 mois\)/ }));

          expect(screen.getByLabelText(/Résultat \/ observations/)).toHaveValue('');
        });

        it('interne « Réalisé » dont la date est faite de blancs : champ de date vide', async () => {
          const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise'), cq(11, 'partiel_interne', '2025-12-01', 'realise', { date_realisation: ' \t' }), cq(12, 'complet_interne', '2026-09-01', 'planifie'), cq(13, 'partiel_interne', '2026-12-01', 'planifie')],
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await screen.findByText('Date de réalisation non saisie')).toBeInTheDocument();

          await user.click(screen.getByRole('button', { name: /^Compléter la date : Contrôle qualité partiel interne/ }));

          expect(screen.getByLabelText(/Date de réalisation/)).toHaveValue('');
        });

        it("ne compte pas comme en retard : l'appareil reste « À jour » avec des dates à compléter", async () => {
          mockFiche({
            verifs: verifsOk,
            controles: [cq(10, 'externe', '2025-09-01', 'realise', sansDate), cq(11, 'partiel_interne', '2025-12-01', 'realise', sansDate)],
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await headerBadge('À jour')).toBeInTheDocument();
          expect(screen.getAllByText('Date à compléter')).toHaveLength(2);
        });
      });

      it("sans ancien cycle ni orphelin : pas de section Historique", async () => {
        mockFiche({ verifs: verifsOk, controles: cycleCourant });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        await headerBadge('À venir');
        expect(screen.queryByRole('button', { name: /Historique/ })).not.toBeInTheDocument();
      });

      it("l'externe le plus récent supprimé : l'ancien cycle redevient courant (et son retard compte)", async () => {
        mockFiche({ verifs: verifsOk, controles: ancienCycle });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        expect(await headerBadge('En retard')).toHaveClass('bg-dangerBg');
        expect(screen.getByText(/Dernier contrôle externe : 10\/01\/2025/)).toBeInTheDocument();
        expect(screen.queryByRole('button', { name: /Historique/ })).not.toBeInTheDocument();
      });

      describe('suppression d\'un CQ externe', () => {
        const nomBouton = (date: string) => ({ name: `Supprimer le contrôle qualité externe du ${date}` });

        it('cycle courant : la confirmation annonce le sort des internes, puis controle_qualite_delete', async () => {
          const user = userEvent.setup();
          const supprimer = vi.fn(() => undefined);
          mockFiche({ verifs: verifsOk, controles: [...ancienCycle, ...cycleCourant], extra: { controle_qualite_delete: supprimer } });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });

          await user.click(await screen.findByRole('button', nomBouton('01/09/2025')));

          const confirmation = screen.getByRole('group', { name: 'Confirmer la suppression du contrôle qualité externe du 01/09/2025' });
          expect(within(confirmation).getByText('Ses 2 contrôles internes non réalisés seront supprimés.')).toBeInTheDocument();
          expect(within(confirmation).getByText("Son contrôle interne réalisé sera conservé, détaché, dans l'onglet « Historique ».")).toBeInTheDocument();
          expect(within(confirmation).getByText(/Le contrôle externe du 10\/01\/2025 redevient la référence du cycle/)).toBeInTheDocument();
          expect(within(confirmation).getByText('Cette action est irréversible.')).toBeInTheDocument();
          expect(within(confirmation).getByRole('button', { name: 'Annuler' })).toHaveFocus();
          expect(supprimer).not.toHaveBeenCalled();

          await user.click(within(confirmation).getByRole('button', { name: 'Confirmer la suppression' }));

          await waitFor(() => expect(supprimer).toHaveBeenCalledWith({ id: 10 }));
          await waitFor(() => expect(screen.getByRole('button', { name: /Saisir CQ externe/ })).toHaveFocus());
          const listes = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'controle_qualite_list');
          expect(listes.length).toBeGreaterThan(1);
        });

        it('« Annuler » ou Échap : aucune suppression, focus rendu au bouton', async () => {
          const user = userEvent.setup();
          const supprimer = vi.fn(() => undefined);
          mockFiche({ verifs: verifsOk, controles: [cycleCourant[0]], extra: { controle_qualite_delete: supprimer } });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          const bouton = await screen.findByRole('button', nomBouton('01/09/2025'));

          await user.click(bouton);
          expect(screen.getByText('Aucun contrôle interne ne lui est rattaché.')).toBeInTheDocument();
          await user.click(screen.getByRole('button', { name: 'Annuler' }));
          await waitFor(() => expect(bouton).toHaveFocus());
          await user.click(bouton);
          await user.keyboard('{Escape}');

          expect(screen.queryByRole('group', { name: /Confirmer la suppression/ })).not.toBeInTheDocument();
          expect(supprimer).not.toHaveBeenCalled();
        });

        it('erreur backend affichée dans la confirmation', async () => {
          const user = userEvent.setup();
          mockFiche({
            verifs: verifsOk,
            controles: cycleCourant,
            extra: { controle_qualite_delete: () => Promise.reject('Impossible de supprimer le contrôle qualité : conflit de données.') },
          });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          await user.click(await screen.findByRole('button', nomBouton('01/09/2025')));

          await user.click(screen.getByRole('button', { name: 'Confirmer la suppression' }));

          expect(await screen.findByText(/conflit de données/)).toBeInTheDocument();
        });

        it("ancien cycle de l'historique : supprimable, sans changer la référence", async () => {
          const user = userEvent.setup();
          const supprimer = vi.fn(() => undefined);
          mockFiche({ verifs: verifsOk, controles: [...ancienCycle, ...cycleCourant], extra: { controle_qualite_delete: supprimer } });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
          await user.click(await screen.findByRole('button', nomBouton('10/01/2025')));
          const section = entree('cq-1');

          expect(within(section).getByText('Ses 2 contrôles internes non réalisés seront supprimés.')).toBeInTheDocument();
          expect(within(section).queryByText(/redevient la référence/)).not.toBeInTheDocument();
          await user.click(within(section).getByRole('button', { name: 'Confirmer la suppression' }));
          await waitFor(() => expect(supprimer).toHaveBeenCalledWith({ id: 1 }));
          // Le focus reste dans l'historique.
          await waitFor(() => expect(screen.getByTestId('historique-resume')).toHaveFocus());
        });

        it('ancien CQ externe non réalisé (seul) : bannière explicite et supprimable', async () => {
          mockFiche({ verifs: verifsOk, controles: [cq(30, 'externe', '2025-06-01', 'planifie')] });
          renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
          expect(await screen.findByText(/Contrôle externe non réalisé \(ancienne saisie\), échéance le 01\/06\/2025/)).toBeInTheDocument();
          expect(screen.getByRole('button', nomBouton('01/06/2025'))).toBeInTheDocument();
        });
      });
    });

    describe('onglet « Historique » (lot R, décisions du 07/12/2026)', () => {
      const vtsAnnees = [
        verif(1, 'annuelle_interne', '2025-12-01'),
        verif(3, 'annuelle_interne', '2024-12-01'),
        verif(4, 'annuelle_interne', '2023-12-01'),
        verif(2, 'triennale_externe', '2024-06-01'),
        verif(5, 'triennale_externe', '2021-06-01'),
      ];
      const pannesAnnees: Panne[] = [
        { id: 50, appareil_id: 1, type_panne: 'Générateur', date_panne: '2025-11-02', constat: 'Remplacé', created_at: '' },
        { id: 51, appareil_id: 1, type_panne: 'Écran', date_panne: '2022-02-02', constat: 'Réparé', created_at: '' },
      ];
      const preventivesAnnees: MaintenancePreventive[] = [
        { id: 60, appareil_id: 1, date_maintenance: '2025-10-01', constat: null, intervenant: 'Fournisseur récent', created_at: '' },
        { id: 61, appareil_id: 1, date_maintenance: '2023-10-01', constat: null, intervenant: 'Fournisseur ancien', created_at: '' },
      ];

      it("cartes vides : pas de lien « Voir tout l'historique », message vide seulement", async () => {
        // Une seule VT interne : la carte VT externe (vide) n'a pas de lien.
        mockFiche({ verifs: [vtsAnnees[0]] });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        const vtInterne = await screen.findByRole('region', { name: /Vérification technique interne/ });
        expect(within(vtInterne).getByTestId('lien-historique')).toHaveTextContent(/^Voir tout l'historique$/);
        const vtExterne = screen.getByRole('region', { name: /Vérification technique externe/ });
        expect(within(vtExterne).queryByTestId('lien-historique')).toBeNull();
        expect(within(vtExterne).getByText(/Aucune vérification enregistrée/)).toBeInTheDocument();
      });

      it("maintenances vides : aucun lien vers l'historique", async () => {
        mockFiche();
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=maintenances' });
        expect(await screen.findByText('Aucune panne enregistrée.')).toBeInTheDocument();
        expect(screen.getByText('Aucune maintenance préventive enregistrée.')).toBeInTheDocument();
        expect(screen.queryByTestId('lien-historique')).toBeNull();
      });

      it('onglet à droite de « Maintenances », flèches du clavier', async () => {
        expect(ONGLETS.map(o => o.id)).toEqual(['informations', 'controles', 'maintenances', 'historique']);
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        mockFiche({ verifs: vtsAnnees });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=maintenances' });
        const onglets = await screen.findAllByRole('tab');
        expect(onglets.map(o => o.textContent)).toEqual(['Informations', 'Contrôles', 'Maintenances', 'Historique']);
        screen.getByRole('tab', { name: 'Maintenances' }).focus();
        await user.keyboard('{ArrowRight}');
        await waitFor(() => expect(screen.getByRole('tab', { name: 'Historique' })).toHaveAttribute('aria-selected', 'true'));
        await waitFor(() => expect(screen.getByRole('tab', { name: 'Historique' })).toHaveFocus());
        expect(screen.getByRole('tabpanel')).toHaveAttribute('id', 'panneau-historique');
        await user.keyboard('{ArrowRight}');
        await waitFor(() => expect(screen.getByRole('tab', { name: 'Informations' })).toHaveAttribute('aria-selected', 'true'));
      });

      it('contenu : toutes les années, plus récente d\'abord ; lien vers la page avec cet appareil ouvert', async () => {
        mockFiche({ verifs: vtsAnnees, pannes: pannesAnnees, preventives: preventivesAnnees });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await waitFor(() => expect(document.querySelector('[data-verification="4"]')).not.toBeNull());
        const annees = within(screen.getByRole('tabpanel')).getAllByRole('heading', { level: 3 }).map(h => h.textContent);
        expect(annees).toEqual(['2025', '2024', '2023', '2022', '2021']);
        for (const sel of ['[data-verification="5"]', '[data-panne="51"]', '[data-preventive="61"]']) expect(document.querySelector(sel)).not.toBeNull();
        expect(screen.getByTestId('historique-resume')).toHaveTextContent('9 entrées');
        expect(screen.getByRole('link', { name: "Voir l'historique de tous les appareils" })).toHaveAttribute('href', '/historique?ouvrir=1');
        // Aucun sélecteur d'appareil dans la fiche.
        expect(screen.queryByLabelText('Appareil')).not.toBeInTheDocument();
      });

      it('lignes modifiables (mêmes actions que les cartes) : modifier une ancienne panne et une ancienne VT', async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        mockFiche({ verifs: vtsAnnees, pannes: pannesAnnees, preventives: preventivesAnnees });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await user.click(await screen.findByRole('button', { name: 'Modifier : panne « Écran » réparée le 02/02/2022' }));
        expect(screen.getByLabelText(/Date de la réparation/)).toHaveValue('02/02/2022');
        await user.click(screen.getByRole('button', { name: 'Annuler' }));
        const ancienneVt = document.querySelector('[data-verification="4"]') as HTMLElement;
        expect(within(ancienneVt).getByText('Vérification technique interne')).toBeInTheDocument();
        expect(within(ancienneVt).getByRole('button', { name: /^Modifier/ })).toBeInTheDocument();
        expect(within(ancienneVt).getByRole('button', { name: /^Supprimer/ })).toBeInTheDocument();
        expect(within(ancienneVt).getByRole('button', { name: /^Joindre/ })).toBeInTheDocument();
        const anciennePrev = document.querySelector('[data-preventive="61"]') as HTMLElement;
        expect(within(anciennePrev).getByRole('button', { name: /^Modifier/ })).toBeInTheDocument();
      });

      it('VT à grille : l\'« À réaliser » d\'une ancienne grille est clôturé par la plus récente', async () => {
        mockFiche({
          verifs: [verif(1, 'annuelle_interne', '2025-12-01'), verif(3, 'annuelle_interne', '2024-12-01')],
          grilles: [grilleVt(1, 1, '2025-12-01', ['C', 'AR']), grilleVt(3, 1, '2024-12-01', ['C', 'AR'])],
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await waitFor(() => expect(document.querySelector('[data-verification="3"]')).not.toBeNull());
        expect(within(document.querySelector('[data-verification="1"]') as HTMLElement).getByText(/À réaliser :/)).toHaveTextContent('non marqué fait');
        expect(within(document.querySelector('[data-verification="3"]') as HTMLElement).getByText(/À réaliser :/)).toHaveTextContent('clôturé par une vérification technique interne plus récente');
      });

      it('cartes : seulement les dernières entrées ; statut et échéances calculés sur toutes les données', async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        // Cycle CQ courant avec un interne 3 mois en retard (échéance 10/02/2026 < 01/03/2026).
        mockFiche({
          verifs: vtsAnnees,
          controles: [cq(10, 'externe', '2025-11-10', 'realise'), cq(11, 'partiel_interne', '2026-02-10', 'planifie'), cq(12, 'complet_interne', '2026-05-10', 'planifie'), cq(13, 'partiel_interne', '2026-08-10', 'planifie')],
          pannes: pannesAnnees,
          preventives: preventivesAnnees,
        });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
        expect(await headerBadge('En retard')).toHaveClass('bg-dangerBg');
        const vtInterne = screen.getByRole('region', { name: /Vérification technique interne/ });
        expect(within(vtInterne).getAllByText('01/12/2025').length).toBeGreaterThan(0);
        expect(vtInterne.querySelectorAll('[data-verification]')).toHaveLength(1);
        expect(within(vtInterne).queryByText('01/12/2024')).not.toBeInTheDocument();
        expect(within(vtInterne).getByTestId('lien-historique')).toHaveTextContent('(2 plus anciennes)');
        // L'interne en retard reste sur la carte CQ (à réaliser), pas dans l'historique.
        expect(screen.getByText('Contrôle qualité partiel interne (3 mois)')).toBeInTheDocument();
        await user.click(screen.getByRole('tab', { name: 'Historique' }));
        await waitFor(() => expect(document.querySelector('[data-entree="cq-10"]')).not.toBeNull());
        expect(document.querySelector('[data-entree="cq-11"]')).toBeNull();
        expect(await headerBadge('En retard')).toBeInTheDocument();
      });

      it('filtre sans résultat dans la fiche : message et réinitialisation', async () => {
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        mockFiche({ verifs: vtsAnnees });
        renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=historique' });
        await waitFor(() => expect(document.querySelector('[data-verification="4"]')).not.toBeNull());
        await user.selectOptions(screen.getByLabelText('Type'), 'panne');
        expect(screen.getByTestId('historique-aucun-resultat')).toBeInTheDocument();
        await user.click(screen.getByRole('button', { name: 'Réinitialiser les filtres' }));
        expect(document.querySelector('[data-verification="4"]')).not.toBeNull();
      });
    });

    it('sous-titre : pas de « · · » quand marque et modèle sont vides', async () => {
      mockFiche({ appareil: { ...mockAppareil, marque: null, modele: null, numero_serie: 'SN-9' } });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await screen.findByRole('heading', { name: mockAppareil.designation });
      const sub = screen.getAllByText('SN-9').find(el => el.tagName === 'SPAN' && el.classList.contains('text-[13px]'))!;
      expect(sub.textContent).toBe('SN-9');
      expect(document.body.textContent).not.toMatch(/·\s*·/);
    });

    it('sous-titre : texte de repli quand marque, modèle et n° de série sont vides', async () => {
      mockFiche({ appareil: { ...mockAppareil, marque: null, modele: '', numero_serie: null } });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      expect(await screen.findByText('Marque, modèle et n° de série non renseignés')).toBeInTheDocument();
    });

    it("n'affiche plus les compétences requises : carte « Travailleurs affectés » à la place (lot G)", async () => {
      mockFiche();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await screen.findByRole('heading', { name: mockAppareil.designation });
      expect(screen.queryByText('Compétences requises')).not.toBeInTheDocument();
      expect(await screen.findByText('Travailleurs affectés')).toBeInTheDocument();
      const commands = vi.mocked(invoke).mock.calls.map(c => c[0]);
      expect(commands).not.toContain('competence_list');
      expect(commands).not.toContain('appareil_competence_list');
    });

    it('« Saisir la réalisation » : date choisie, réalisé par, résultat ; champs du cycle conservés', async () => {
      const user = userEvent.setup();
      mockFiche({ controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'planifie', { organisme: 'PCR' })] });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir la réalisation : Contrôle qualité complet interne/ }));
      const date = screen.getByLabelText(/Date de réalisation/);
      expect(date).toHaveValue('01/03/2026');
      await user.clear(date);
      await user.type(date, '20022026');
      await user.type(screen.getByLabelText(/Réalisé par/), ' J. Martin ');
      await user.type(screen.getByLabelText(/Résultat/), 'Conforme');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_update', expect.objectContaining({
          id: 12, appareilId: 1, type: 'complet_interne', statut: 'realise', dateRealisation: '2026-02-20', dateEcheance: '2026-07-10',
          controleExterneId: 10, organisme: 'PCR', realisePar: 'J. Martin', observations: 'Conforme',
        }));
      });
    });

    it('« Saisir la réalisation » : date future refusée sans appel ; erreur backend traduite', async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'planifie')],
        extra: { controle_qualite_update: () => Promise.reject('database is locked') },
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir la réalisation/ }));
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '01012099');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      expect(await screen.findByText(/ne peut pas être dans le futur/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
      await user.clear(date);
      await user.type(date, '20022026');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      expect(await screen.findByText(/Impossible d'enregistrer la réalisation du contrôle : la base de données est occupée/)).toBeInTheDocument();
    });

    it('interne réalisé : « Modifier » préremplit, « Annuler la réalisation » repasse en planifié', async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-02-15', realise_par: 'A. B.', observations: 'Conforme' })],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Modifier la réalisation/ }));
      expect(screen.getByLabelText(/Date de réalisation/)).toHaveValue('15/02/2026');
      expect(screen.getByLabelText(/Réalisé par/)).toHaveValue('A. B.');
      await user.click(screen.getByRole('button', { name: 'Annuler la réalisation' }));
      // Confirmation avant d'effacer : aucun appel tant qu'on n'a pas confirmé.
      expect(screen.getByRole('alert')).toHaveTextContent(/seront effacés/);
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
      await user.click(screen.getByRole('button', { name: 'Non, conserver' }));
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: 'Annuler la réalisation' }));
      await user.click(screen.getByRole('button', { name: 'Oui, annuler la réalisation' }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_update', expect.objectContaining({
          id: 12, statut: 'planifie', dateRealisation: null, controleExterneId: 10, realisePar: null, observations: null,
        }));
      });
    });

    it("interne hérité « en retard » mais daté : traité comme réalisé ; « Enregistrer » désactivé pendant la confirmation", async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'en_retard', { date_realisation: '2026-02-15' })],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Modifier la réalisation/ }));
      expect(screen.getByRole('button', { name: 'Enregistrer' })).toBeEnabled();
      await user.click(screen.getByRole('button', { name: 'Annuler la réalisation' }));
      expect(screen.getByRole('button', { name: 'Enregistrer' })).toBeDisabled();
      await user.click(screen.getByRole('button', { name: 'Non, conserver' }));
      expect(screen.getByRole('button', { name: 'Enregistrer' })).toBeEnabled();
    });

    it("Entrée pendant la confirmation d'annulation n'enregistre pas la réalisation", async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-02-15', realise_par: 'A. B.' })],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Modifier la réalisation/ }));
      await user.click(screen.getByRole('button', { name: 'Annuler la réalisation' }));
      await user.type(screen.getByLabelText(/Réalisé par/), '{Enter}');
      expect(screen.getByRole('alert')).toHaveTextContent(/seront effacés/);
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
    });

    it('« Saisir la réalisation » : date antérieure au CQ externe refusée ; nom accessible avec échéance ; focus rendu', async () => {
      const user = userEvent.setup();
      mockFiche({ controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'planifie')] });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      // Lot H : seul interne du cycle → externe (10/01/2026) + 3 mois.
      const btn = await screen.findByRole('button', { name: /^Saisir la réalisation : Contrôle qualité complet interne.*échéance le 10\/04\/2026/ });
      await user.click(btn);
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '15012020');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      expect(await screen.findByText(/ne peut pas précéder le contrôle externe du cycle \(du 10\/01\/2026\)/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
      await user.click(screen.getByRole('button', { name: 'Annuler' }));
      await waitFor(() => expect(btn).toHaveFocus());
    });

    it('interne hérité daté avant son externe : « Modifier » enregistre sans changer la date', async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-01-05' })],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Modifier la réalisation/ }));
      await user.type(screen.getByLabelText(/Réalisé par/), 'Dr X');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_update', expect.objectContaining({
          id: 12, statut: 'realise', dateRealisation: '2026-01-05', realisePar: 'Dr X',
        }));
      });
    });

    it('interne hérité daté avant son externe : une nouvelle date antérieure reste refusée', async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [externeOk, cq(12, 'complet_interne', '2026-07-10', 'realise', { date_realisation: '2026-01-05' })],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Modifier la réalisation/ }));
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '06012026');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      expect(await screen.findByText(/ne peut pas précéder le contrôle externe du cycle \(du 10\/01\/2026\)/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
    });

    it('externe de référence non réalisé (ancienne saisie) : la date minimale est son échéance', async () => {
      const user = userEvent.setup();
      mockFiche({
        controles: [
          cq(10, 'externe', '2026-03-01', 'planifie'),
          cq(12, 'complet_interne', '2026-09-01', 'planifie'),
        ],
      });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir la réalisation/ }));
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '10022026');
      await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
      expect(await screen.findByText(/ne peut pas précéder le contrôle externe du cycle \(du 01\/03\/2026\)/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_update', expect.anything());
    });

    it('suppression : erreur backend traduite dans la confirmation', async () => {
      const user = userEvent.setup();
      mockFiche({ extra: { appareil_delete: () => Promise.reject('FOREIGN KEY constraint failed') } });
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: 'Supprimer' }));
      const dialog = screen.getByText(/Cette action est irréversible/).parentElement!;
      await waitFor(() => expect(within(dialog).getByRole('button', { name: 'Supprimer' })).toBeEnabled());
      await user.click(within(dialog).getByRole('button', { name: 'Supprimer' }));
      expect(await screen.findByText(/Impossible de supprimer l'appareil : opération impossible/)).toBeInTheDocument();
    });
  });

  describe('formulaire CQ externe', () => {
    async function openCq() {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByText('Saisir CQ externe'));
      return user;
    }

    it('date obligatoire et non future, sans appel backend', async () => {
      const user = await openCq();
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      expect(await screen.findByText(/La date de réalisation est obligatoire/)).toBeInTheDocument();
      expect(date).toHaveFocus();
      await user.type(date, '01/01/2099');
      expect(screen.getByText(/ne peut pas être dans le futur/)).toBeInTheDocument();
      // L'aide du cycle disparaît tant que la date est invalide.
      expect(screen.queryByText(/Contrôles internes planifiés automatiquement/)).not.toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('controle_qualite_create', expect.anything());
    });

    it('nettoie organisme / observations et envoie échéance = réalisation', async () => {
      const user = await openCq();
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '15/01/2025');
      expect(screen.getByText(/premier vers le 15\/04\/2025/)).toBeInTheDocument();
      await user.type(screen.getByLabelText(/Organisme/), '  Apave  ');
      await user.type(screen.getByLabelText(/Observations/), '   ');
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('controle_qualite_create', expect.objectContaining({
          appareilId: 1, type: 'externe', statut: 'realise', dateRealisation: '2025-01-15', dateEcheance: '2025-01-15', organisme: 'Apave', observations: null,
        }));
      });
    });

    it('erreur backend traduite dans la modale', async () => {
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'controle_qualite_create' ? Promise.reject('FOREIGN KEY constraint failed') : base(command, args as never));
      const user = await openCq();
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      expect(await screen.findByText(/Impossible d'enregistrer le contrôle qualité : opération impossible/)).toBeInTheDocument();
      expect(screen.getByRole('dialog', { name: 'Nouveau contrôle qualité externe' })).toBeInTheDocument();
    });
  });

  describe('formulaire vérification', () => {
    it('jour/mois inversés : message explicite', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir$/ }));
      const date = screen.getByLabelText(/Date de réalisation/);
      await user.clear(date);
      await user.type(date, '03252025');
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      expect(await screen.findByText(/Jour et mois semblent inversés — saisissez 25\/03\/2025/)).toBeInTheDocument();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('verification_create', expect.anything());
    });

    it('erreur backend traduite', async () => {
      const user = userEvent.setup();
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'verification_create' ? Promise.reject("CHECK constraint failed: type IN ('annuelle_interne','triennale_externe')") : base(command, args as never));
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1?onglet=controles' });
      await user.click(await screen.findByRole('button', { name: /^Saisir$/ }));
      await user.click(screen.getByRole('button', { name: /^Ajouter$/ }));
      expect(await screen.findByText(/Impossible d'enregistrer la vérification : valeur non autorisée pour le type/)).toBeInTheDocument();
    });
  });

  describe('formulaire modification appareil', () => {
    it('préremplit (décimales à la française) et envoie les valeurs normalisées', async () => {
      const user = userEvent.setup();
      const base = vi.mocked(invoke).getMockImplementation()!;
      vi.mocked(invoke).mockImplementation((command: string, args?: unknown) =>
        command === 'appareil_get'
          ? Promise.resolve({ ...mockAppareil, type_: 'Fixe', tension_nominale_kv: 70.5, date_mise_en_service: '2023-04-01' })
          : base(command, args as never));
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      // Lot O2 : une section à la fois (Informations générales, puis Caractéristiques techniques).
      await user.click(await screen.findByRole('button', { name: 'Modifier — Informations générales' }));
      expect(screen.getByLabelText(/Type d'installation/)).toHaveValue('Fixe');
      expect(screen.getByLabelText(/Date de mise en service/)).toHaveValue('01/04/2023');
      const modele = screen.getByLabelText(/^Modèle/);
      await user.clear(modele);
      await user.type(modele, '   ');
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('appareil_update', expect.objectContaining({
          id: 1, etablissementId: 1, modele: null, type: 'Fixe', tensionNominaleKv: 70.5, intensiteMaximaleMa: 10, dateMiseEnService: '2023-04-01',
        }));
      });

      await waitFor(() => expect(screen.getByRole('button', { name: 'Modifier — Caractéristiques techniques' })).toBeEnabled());
      await user.click(screen.getByRole('button', { name: 'Modifier — Caractéristiques techniques' }));
      expect(screen.getByLabelText(/Tension nominale/)).toHaveValue('70,5');
      const kv = screen.getByLabelText(/Tension nominale/);
      await user.clear(kv);
      await user.type(kv, '80,5');
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }));
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('appareil_update', expect.objectContaining({
          id: 1, etablissementId: 1, tensionNominaleKv: 80.5, intensiteMaximaleMa: 10, dateMiseEnService: '2023-04-01',
        }));
      });
    });

    it('désignation vidée : message sous le champ, focus sur la désignation', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await user.click(await screen.findByRole('button', { name: 'Modifier — Informations générales' }));
      await user.clear(screen.getByLabelText(/Désignation/));
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }));
      expect(await screen.findByText(/La désignation est obligatoire/)).toBeInTheDocument();
      expect(screen.getByLabelText(/Désignation/)).toHaveFocus();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_update', expect.anything());
    });

    it('tension invalide : message sous le champ, focus sur la tension', async () => {
      const user = userEvent.setup();
      renderWithProviders(<AppareilFiche />, { route: '/appareils/1' });
      await user.click(await screen.findByRole('button', { name: 'Modifier — Caractéristiques techniques' }));
      const kv = screen.getByLabelText(/Tension nominale/);
      await user.clear(kv);
      await user.type(kv, '70kV');
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }));
      expect(await screen.findByText(/Saisissez la tension en kV/)).toBeInTheDocument();
      expect(kv).toHaveFocus();
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('appareil_update', expect.anything());
    });
  });
});
