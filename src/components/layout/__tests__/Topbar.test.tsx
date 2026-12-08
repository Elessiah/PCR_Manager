import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import userEvent from '@testing-library/user-event';
import Topbar from '../Topbar';
import { invoke } from '@tauri-apps/api/core';

const mockInvoke = vi.mocked(invoke);

describe('Topbar', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInvoke.mockImplementation((command: string) => {
      if (command === 'etablissement_get') {
        return Promise.resolve({
          id: 1,
          denomination: 'Centre Hospitalier Universitaire',
          ville: 'Paris',
          siret: '12345678900012',
          statut_juridique: null,
          adresse: null,
          code_postal: null,
          telephone: null,
          email: null,
          site_internet: null,
          kbis_chemin: null,
          created_at: '2024-01-01',
          updated_at: '2024-01-01',
        });
      }
      if (command === 'verification_list') {
        const today = new Date();
        const futureDate = new Date(today);
        futureDate.setDate(futureDate.getDate() + 100);
        return Promise.resolve([
          { id: 1, appareil_id: 1, type_: 'annuelle_interne', date_realisation: futureDate.toISOString().split('T')[0] },
        ]);
      }
      if (command === 'controle_qualite_list') {
        const today = new Date();
        const futureDate = new Date(today);
        futureDate.setDate(futureDate.getDate() + 100);
        return Promise.resolve([
          { id: 1, appareil_id: 1, type_: 'externe', date_echeance: futureDate.toISOString().split('T')[0] },
        ]);
      }
      if (command === 'travailleur_list') return Promise.resolve([]);
      if (command === 'travailleur_get') {
        return Promise.resolve({
          id: 1,
          nom: 'Dupont',
          prenom: 'Jean',
          etablissement_id: 1,
        });
      }
      if (command === 'appareil_get') {
        return Promise.resolve({
          id: 1,
          designation: 'Appareil X-Ray',
          etablissement_id: 1,
        });
      }
      return Promise.resolve({});
    });
  });

  it('should render notification bell button', async () => {
    renderWithProviders(<Topbar />);

    await waitFor(() => {
      const bellButton = screen.getByRole('button');
      expect(bellButton).toBeInTheDocument();
    });
  });

  it('should display establishment denomination in breadcrumb', async () => {
    renderWithProviders(<Topbar />);

    await waitFor(() => {
      expect(screen.getByText('Centre Hospitalier Universitaire')).toBeInTheDocument();
    });
  });

  it('should display Tableau de bord on root path', async () => {
    renderWithProviders(<Topbar />, { route: '/' });

    await waitFor(() => {
      expect(screen.getByText('Tableau de bord')).toBeInTheDocument();
    });
  });

  it('should display Établissement on establishment path', async () => {
    renderWithProviders(<Topbar />, { route: '/etablissement' });

    await waitFor(() => {
      expect(screen.getByText('Établissement')).toBeInTheDocument();
    });
  });

  it('should display Travailleurs on travailleurs list path', async () => {
    renderWithProviders(<Topbar />, { route: '/travailleurs' });

    await waitFor(() => {
      expect(screen.getByText('Travailleurs')).toBeInTheDocument();
    });
  });

  it('should display Appareils on appareils list path', async () => {
    renderWithProviders(<Topbar />, { route: '/appareils' });

    await waitFor(() => {
      expect(screen.getByText('Appareils')).toBeInTheDocument();
    });
  });

  it('should display Actions on actions path', async () => {
    renderWithProviders(<Topbar />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getByText('Actions')).toBeInTheDocument();
    });
  });

  it('affiche « Évaluations » (et non « PCR Manager ») sur /evaluations', async () => {
    renderWithProviders(<Topbar />, { route: '/evaluations' });

    // Attendre l'établissement : avant son chargement, le 1er segment affiche « PCR Manager ».
    await screen.findByText('Centre Hospitalier Universitaire');
    expect(screen.getByText('Évaluations')).toHaveClass('font-semibold');
    expect(screen.queryByText('PCR Manager')).not.toBeInTheDocument();
  });

  it('garde « PCR Manager » pour une route inconnue', async () => {
    renderWithProviders(<Topbar />, { route: '/inconnue' });

    await waitFor(() => {
      expect(screen.getByText('PCR Manager')).toBeInTheDocument();
    });
  });

  it('should display travailleur name on detail path', async () => {
    renderWithProviders(<Topbar />, { route: '/travailleurs/1', path: '/travailleurs/:id' });

    await waitFor(() => {
      expect(screen.getByText('Jean Dupont')).toBeInTheDocument();
    });
  });

  it('should display appareil designation on detail path', async () => {
    renderWithProviders(<Topbar />, { route: '/appareils/1', path: '/appareils/:id' });

    await waitFor(() => {
      expect(screen.getByText('Appareil X-Ray')).toBeInTheDocument();
    });
  });

  it('should open notification panel when bell button is clicked', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Topbar />, { route: '/appareils' });

    await waitFor(() => {
      expect(screen.getByText('Appareils')).toBeInTheDocument();
    });

    const buttons = screen.getAllByRole('button');
    const bellButton = buttons[buttons.length - 1];
    await user.click(bellButton);

    await waitFor(() => {
      expect(screen.getByText('Actions en retard')).toBeInTheDocument();
    });
  });

  it('should close panel after clicking an overdue action', async () => {
    const user = userEvent.setup();
    mockInvoke.mockImplementation((command: string) => {
      if (command === 'etablissement_get') {
        return Promise.resolve({
          id: 1,
          denomination: 'Centre Hospitalier Universitaire',
          ville: 'Paris',
          siret: '12345678900012',
          statut_juridique: null,
          adresse: null,
          code_postal: null,
          telephone: null,
          email: null,
          site_internet: null,
          kbis_chemin: null,
          created_at: '2024-01-01',
          updated_at: '2024-01-01',
        });
      }
      if (command === 'verification_list') {
        const pastDate = new Date();
        pastDate.setDate(pastDate.getDate() - 400);
        return Promise.resolve([
          { id: 1, appareil_id: 42, type_: 'annuelle_interne', date_realisation: pastDate.toISOString().split('T')[0] },
        ]);
      }
      // Lot H : la cloche part des appareils (échéances calculées par appareil).
      if (command === 'appareil_list') return Promise.resolve([{ id: 42, designation: 'Arceau bloc', etablissement_id: 1 }]);
      if (command === 'controle_qualite_list') return Promise.resolve([]);
      if (command === 'travailleur_list') return Promise.resolve([]);
      return Promise.resolve({});
    });

    renderWithProviders(<Topbar />, { route: '/' });

    await waitFor(() => {
      expect(screen.getByText('Tableau de bord')).toBeInTheDocument();
    });

    const buttons = screen.getAllByRole('button');
    const bellButton = buttons[buttons.length - 1];
    await user.click(bellButton);

    await waitFor(() => {
      expect(screen.getByText(/Vérification/i)).toBeInTheDocument();
    });

    const actionButton = screen.getByText(/Vérification/i).closest('button')!;
    await user.click(actionButton);

    await waitFor(() => {
      expect(screen.queryByText('Actions en retard')).not.toBeInTheDocument();
    });
  });

  it("ne liste pas un CQ interne hérité daté (statut « en retard » mais réalisé) ; liste l'interne non réalisé échu", async () => {
    const user = userEvent.setup();
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation((command: string, args?: unknown) => {
      if (command === 'controle_qualite_list') {
        return Promise.resolve([
          { id: 1, appareil_id: 1, type_: 'externe', date_echeance: '2025-01-10', date_realisation: '2025-01-10', statut: 'realise', controle_externe_id: null },
          { id: 2, appareil_id: 1, type_: 'partiel_interne', date_echeance: '2025-04-10', date_realisation: '2025-04-12', statut: 'en_retard', controle_externe_id: 1 },
          { id: 3, appareil_id: 1, type_: 'complet_interne', date_echeance: '2025-07-10', date_realisation: null, statut: 'planifie', controle_externe_id: 1 },
        ]);
      }
      if (command === 'appareil_list') return Promise.resolve([{ id: 1, designation: 'Arceau', etablissement_id: 1 }]);
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);
    expect(await screen.findByText(/Contrôle qualité complet interne \(6 mois\) — Arceau/)).toBeInTheDocument();
    expect(screen.queryByText(/Contrôle qualité partiel interne/)).not.toBeInTheDocument();
  });

  it('bell_evaluationManquante_absenteDeLaCloche (décision lot F : seulement Actions, tableau de bord et barre latérale)', async () => {
    const user = userEvent.setup();
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation((command: string, args?: unknown) => {
      if (command === 'travailleur_list') return Promise.resolve([{ id: 7, nom: 'Martin', prenom: 'Anne', etablissement_id: 1 }]);
      if (command === 'habilitation_compute') {
        return Promise.resolve({ statut: 'partielle', details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true,
          competences_ok: false, visite_med_ok: true, evaluation_ok: false, formations_ok: true } });
      }
      if (command === 'evaluation_dernieres') return Promise.resolve([]);
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('travailleur_list', { etablissementId: 1 }));
    expect(screen.queryByText(/Non évalué/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Évaluation à compléter/)).not.toBeInTheDocument();
  });

  it('bell_appareilAFormer_rienDansLaCloche', async () => {
    // Lot G : la formation aux appareils n'a pas d'échéance, jamais dans la cloche.
    const user = userEvent.setup();
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation((command: string, args?: unknown) => {
      if (command === 'travailleur_list') return Promise.resolve([{ id: 7, nom: 'Martin', prenom: 'Anne', etablissement_id: 1 }]);
      if (command === 'appareil_list') return Promise.resolve([{ id: 5, designation: 'Arceau bloc', etablissement_id: 1 }]);
      if (command === 'formation_a_former') return Promise.resolve([{ travailleur_id: 7, appareil_id: 5 }]);
      if (command === 'habilitation_compute') {
        return Promise.resolve({ statut: 'partielle', details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true,
          competences_ok: false, visite_med_ok: true, evaluation_ok: true, formations_ok: false } });
      }
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('travailleur_list', { etablissementId: 1 }));
    expect(screen.queryByText(/Arceau bloc/)).not.toBeInTheDocument();
    expect(screen.queryByText(/À former/)).not.toBeInTheDocument();
    expect(mockInvoke).not.toHaveBeenCalledWith('formation_a_former');
  });

  it('should not display alert badge when count is 0', async () => {
    renderWithProviders(<Topbar />);

    await waitFor(() => {
      expect(screen.getByText('Centre Hospitalier Universitaire')).toBeInTheDocument();
    });

    const badges = screen.queryAllByText(/^\d+$/);
    expect(badges).toHaveLength(0);
  });

  it('should display alert badge with count when alerts exist', async () => {
    mockInvoke.mockImplementation((command: string) => {
      if (command === 'etablissement_get') {
        return Promise.resolve({
          id: 1,
          denomination: 'Centre Hospitalier Universitaire',
          ville: 'Paris',
          siret: '12345678900012',
          statut_juridique: null,
          adresse: null,
          code_postal: null,
          telephone: null,
          email: null,
          site_internet: null,
          kbis_chemin: null,
          created_at: '2024-01-01',
          updated_at: '2024-01-01',
        });
      }
      if (command === 'verification_list') {
        const pastDate = new Date();
        pastDate.setDate(pastDate.getDate() - 400);
        return Promise.resolve([
          { id: 1, appareil_id: 1, type_: 'annuelle_interne', date_realisation: pastDate.toISOString().split('T')[0] },
        ]);
      }
      if (command === 'controle_qualite_list') {
        return Promise.resolve([]);
      }
      // Lot H : VT externe à 1 an d'une mise en service récente : seule la VT interne est échue.
      if (command === 'appareil_list') return Promise.resolve([{ id: 1, designation: 'Appareil X-Ray', etablissement_id: 1, date_mise_en_service: new Date().toISOString().split('T')[0] }]);
      if (command === 'travailleur_list') return Promise.resolve([]);
      if (command === 'travailleur_get') {
        return Promise.resolve({
          id: 1,
          nom: 'Dupont',
          prenom: 'Jean',
          etablissement_id: 1,
        });
      }
      if (command === 'appareil_get') {
        return Promise.resolve({
          id: 1,
          designation: 'Appareil X-Ray',
          etablissement_id: 1,
        });
      }
      return Promise.resolve({});
    });

    renderWithProviders(<Topbar />);

    await waitFor(() => {
      const badge = screen.queryByText('1');
      expect(badge).toBeInTheDocument();
    });
  });
});
