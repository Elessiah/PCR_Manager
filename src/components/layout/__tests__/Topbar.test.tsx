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

  it('affiche « Compétences » (et non « PCR Manager ») sur /competences', async () => {
    renderWithProviders(<Topbar />, { route: '/competences' });

    // Attendre l'établissement : avant son chargement, le 1er segment affiche « PCR Manager ».
    await screen.findByText('Centre Hospitalier Universitaire');
    expect(screen.getByText('Compétences')).toHaveClass('font-semibold');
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
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);
    expect(await screen.findByText(/Contrôle qualité — complet_interne/)).toBeInTheDocument();
    expect(screen.queryByText(/Contrôle qualité — partiel_interne/)).not.toBeInTheDocument();
  });

  it('liste une compétence expirée (comme Actions, tableau de bord et barre latérale) avec la date de péremption', async () => {
    const user = userEvent.setup();
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation((command: string, args?: unknown) => {
      if (command === 'travailleur_list') return Promise.resolve([{ id: 7, nom: 'Martin', prenom: 'Anne', etablissement_id: 1 }]);
      if (command === 'competence_list') {
        return Promise.resolve([{ id: 3, libelle: 'Détection patients à risque', propre_appareil: 0, duree_alerte_mois: 3 }]);
      }
      if (command === 'competence_general_get_for_travailleur') {
        return Promise.resolve([{ competence_ref_id: 3, validated: 1, date_peremption: '28/02/2025', requis: true }]);
      }
      if (command === 'competence_get_for_travailleur') return Promise.resolve([]);
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);
    expect(await screen.findByText('Compétence expirée : Détection patients à risque — Anne Martin')).toBeInTheDocument();
    expect(screen.getByText('Échue le 28/02/2025')).toBeInTheDocument();
  });

  it('bell_competenceParAppareilExpiree_afficheLaDesignation', async () => {
    const user = userEvent.setup();
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation((command: string, args?: unknown) => {
      if (command === 'travailleur_list') return Promise.resolve([{ id: 7, nom: 'Martin', prenom: 'Anne', etablissement_id: 1 }]);
      if (command === 'appareil_list') return Promise.resolve([{ id: 5, designation: 'Arceau bloc', etablissement_id: 1 }]);
      if (command === 'competence_list') {
        return Promise.resolve([{ id: 4, libelle: 'Utilisation arceau', propre_appareil: 1, duree_alerte_mois: 3 }]);
      }
      if (command === 'competence_general_get_for_travailleur') return Promise.resolve([]);
      if (command === 'competence_get_for_travailleur') {
        return Promise.resolve([{ appareil_id: 5, competence_ref_id: 4, validated: 0, date_peremption: '2025-02-28', requis: true }]);
      }
      return base(command, args as never);
    });
    renderWithProviders(<Topbar />, { route: '/' });
    await waitFor(() => expect(screen.getByText('Tableau de bord')).toBeInTheDocument());
    const buttons = screen.getAllByRole('button');
    await user.click(buttons[buttons.length - 1]);

    expect(await screen.findByText('Compétence expirée : Utilisation arceau (Arceau bloc) — Anne Martin')).toBeInTheDocument();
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
