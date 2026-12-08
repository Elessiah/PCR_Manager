import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const FIXED_DATE = new Date('2026-05-27T00:00:00');
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import Actions from '../Actions';
import { invoke } from '@tauri-apps/api/core';
import type { Travailleur, Habilitation } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');

const mockTravailleur1: Travailleur = {
  id: 1,
  etablissement_id: 1,
  nom: 'Dupont',
  prenom: 'Jean',
  sexe: 'M',
  date_naissance: '1980-01-15',
  lieu_naissance: 'Paris',
  pays_naissance: 'France',
  fonction: 'Radiologiste',
  date_debut_activite: '2010-06-01',
  categorie_reglementaire: 'A',
  numero_adeli_rpps: '12345678',
  email: 'jean.dupont@example.com',
  telephone: '06 12 34 56 78',
  numero_securite_sociale: '1800112345678901',
  numero_porteur_dosimetrie_passive: 'DP001',
  numero_suivi_medical: 'SM001',
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
};

const mockTravailleur2: Travailleur = {
  id: 2,
  etablissement_id: 1,
  nom: 'Martin',
  prenom: 'Marie',
  sexe: 'F',
  date_naissance: '1990-05-20',
  lieu_naissance: 'Lyon',
  pays_naissance: 'France',
  fonction: 'Manipulatrice',
  date_debut_activite: '2015-03-01',
  categorie_reglementaire: 'B',
  numero_adeli_rpps: '87654321',
  email: 'marie.martin@example.com',
  telephone: '06 98 76 54 32',
  numero_securite_sociale: '2900520345678901',
  numero_porteur_dosimetrie_passive: 'DP002',
  numero_suivi_medical: 'SM002',
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
};

const mockHabilitation1: Habilitation = {
  id: 1,
  travailleur_id: 1,
  dosimetrie_passive_date: '2024-01-15',        // deadline 2026-01-15 → en_retard
  dosimetrie_operationnelle_date: '2024-02-15', // deadline 2026-02-15 → en_retard
  formation_rp_travailleurs_date: '2023-01-01', // deadline 2026-01-01 (3yr) → en_retard
  formation_rp_patients_date: '2019-01-15',     // deadline 2026-01-15 (7yr) → en_retard
  visite_medicale_date: '2025-06-01',
  visite_medicale_date_peremption: '2026-06-01', // → a_prevoir (délai visite par défaut : 3 mois)
  visite_medicale_duree_mois: 12,
  updated_at: '2025-01-01T00:00:00Z',
  delai_alerte_dosimetrie_passive: null,
  delai_alerte_dosimetrie_op: null,
  delai_alerte_formation_rp_trav: null,
  delai_alerte_formation_rp_pat: null,
  delai_alerte_visite_med: null,
};

const mockHabilitation2: Habilitation = {
  id: 2,
  travailleur_id: 2,
  // Délai d'alerte par défaut dosimétries / formations : 1 mois → « à prévoir » jusqu'au 2026-06-27.
  dosimetrie_passive_date: '2024-06-15',        // deadline 2026-06-15 → a_prevoir
  dosimetrie_operationnelle_date: '2024-07-15', // deadline 2026-07-15 → valide (hors délai d'1 mois)
  formation_rp_travailleurs_date: null,
  formation_rp_patients_date: '2019-07-01',     // deadline 2026-07-01 (7yr) → valide (hors délai d'1 mois)
  visite_medicale_date: '2024-12-15',
  visite_medicale_date_peremption: '2025-12-15', // → en_retard
  visite_medicale_duree_mois: 12,
  updated_at: '2025-01-01T00:00:00Z',
  delai_alerte_dosimetrie_passive: null,
  delai_alerte_dosimetrie_op: null,
  delai_alerte_formation_rp_trav: null,
  delai_alerte_formation_rp_pat: null,
  delai_alerte_visite_med: null,
};

vi.mocked(invoke).mockImplementation(async (cmd, args?: unknown) => {
  switch (cmd) {
    case 'travailleur_list':
      return [mockTravailleur1, mockTravailleur2];
    case 'habilitation_get_for_travailleur': {
      const a = args as { travailleurId?: number } | undefined;
      if (a?.travailleurId === 1) return mockHabilitation1;
      if (a?.travailleurId === 2) return mockHabilitation2;
      return null;
    }
    case 'appareil_list':
      return [
        {
          id: 1,
          etablissement_id: 1,
          designation: 'Scanner X-Ray',
          marque: 'Siemens',
          modele: 'SOMATOM',
          numero_serie: 'SN001',
          type_: 'radiologie',
          annee_mise_en_service: 2018,
          lieu_utilisation: 'Bloc 1',
          utilisation_partagee: 0,
          tension_nominale_kv: 120,
          intensite_maximale_ma: 800,
          created_at: '2018-01-01',
          updated_at: '2024-01-01',
        },
      ];
    case 'verification_list':
      return [
        {
          id: 1,
          appareil_id: 1,
          type_: 'annuelle_interne',
          date_realisation: '2022-01-10',
          realise_par: 'Technicien A',
          organisme: null,
          observations: null,
          created_at: '2022-01-10',
        },
        {
          id: 2,
          appareil_id: 1,
          type_: 'annuelle_interne',
          date_realisation: '2025-06-15',
          realise_par: 'Technicien B',
          organisme: null,
          observations: null,
          created_at: '2025-06-15',
        },
      ];
    case 'controle_qualite_list':
      return [
        {
          id: 1,
          appareil_id: 1,
          type_: 'externe',
          date_realisation: null, // externe hérité « planifié » : compte comme action (H2)
          date_echeance: '2024-01-01',
          controle_externe_id: null,
          organisme: 'Bureau Veritas',
          realise_par: 'Expert externe',
          statut: 'planifie',
          observations: 'OK',
          created_at: '2023-06-15',
        },
        {
          id: 2,
          appareil_id: 1,
          type_: 'externe',
          date_realisation: null, // externe hérité « planifié » : compte comme action (H2)
          date_echeance: '2026-06-15', // a_prevoir sous 2026-05-27 (était 2027-10-15 → valide)
          controle_externe_id: null,
          organisme: 'Bureau Veritas',
          realise_par: 'Expert externe',
          statut: 'planifie',
          observations: 'OK',
          created_at: '2025-10-15',
        },
      ];
    // Lot H : rapports PDF joints aux deux VT (sinon « Rapport manquant » s'ajoute aux comptes).
    case 'document_list':
      return [1, 2].map(id => ({ id, entity_type: 'verification', entity_id: id, type_document: 'rapport', nom_fichier: `vt${id}.pdf`, chemin_relatif: `documents/vt${id}.pdf`, uploaded_at: '2025-06-15' }));
    default:
      return [];
  }
});

describe('Actions', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    vi.setSystemTime(FIXED_DATE)
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('should display actions list with correct items', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // "Scanner X-Ray" peut apparaître plusieurs fois (lignes Vérif + CQ pour le même appareil).
    await waitFor(() => {
      expect(screen.getAllByText(/Scanner X-Ray/i).length).toBeGreaterThan(0);
    });

    expect(screen.getAllByText(/Vérification/i).length).toBeGreaterThan(0);
  });

  it('should display category column as Badge with neutral variant', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getAllByText(/Scanner X-Ray/i).length).toBeGreaterThan(0);
    });

    // Cherche les badges de catégorie (pas les badges de statut)
    // Les badges de catégorie contiennent "Vérification" ou "Contrôle"
    const verificationBadges = screen.getAllByText('Vérification');
    expect(verificationBadges.length).toBeGreaterThan(0);
    // Vérifie que c'est un Badge (role="region" ou classe de badge)
    verificationBadges.forEach((badge) => {
      expect(badge).toHaveClass('bg-neutralBg');
    });
  });

  it('should display filter pills with numeric counters', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for habilitation-based actions to load (total = 8)
    // 1 vérif annuelle + 1 vérif triennale nr + 1 contrôle (cycle courant uniquement : le CQ externe
    // du 01/01/2024 appartient à un cycle clos) + 3 formations + 2 visites méd = 8
    // (formation patients de Marie « À jour » avec le délai par défaut d'1 mois ; dosimétries
    // inscrites : sans échéance depuis le lot E, absentes d'Actions)
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const toutButton = buttons.find((btn) => btn.textContent?.includes('Tout'));
      expect(toutButton?.textContent).toContain('8');
    });

    const buttons = screen.getAllByRole('button');
    const toutButton = buttons.find((btn) => btn.textContent?.includes('Tout'));
    const controleButton = buttons.find((btn) => btn.textContent?.includes('Contrôle'));

    expect(toutButton?.textContent).toContain('8');
    expect(controleButton?.textContent).toContain('1');
  });

  it('should update filter counters when filtering', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for habilitation-based actions to load (8 = 6 actionables + 2 non renseigné)
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const toutButton = buttons.find((btn) => btn.textContent?.includes('Tout'));
      expect(toutButton?.textContent).toContain('8');
    });

    const buttons = screen.getAllByRole('button');
    const enRetardButton = buttons.find((btn) => btn.textContent?.includes('En retard'));

    // CQ 1 (2024-01-01) : cycle clos (remplacé par le CQ externe du 15/10/2025) → ignoré
    // Formation trav Jean (2023-01-01 + 3yr = 2026-01-01) → en_retard
    // Formation pat Jean (2019-01-15 + 7yr = 2026-01-15) → en_retard
    // Dosimétries de Jean inscrites : sans échéance (lot E), jamais en retard
    // Visite Marie Martin (peremption 2025-12-15) → en_retard
    // Total en retard = 3
    expect(enRetardButton?.textContent).toContain('3');

    const aVenirButton = buttons.find((btn) => btn.textContent?.includes('À prévoir'));
    // Vérification (2025-06-15 + 1yr = 2026-06-15) → a_prevoir
    // CQ 2 (2026-06-15) → a_prevoir
    // Visite Jean Dupont (peremption 2026-06-01) → a_prevoir
    // Formation pat Marie (2026-07-01) : au-delà du délai d'1 mois → « À jour », comme sur la
    // fiche travailleur, donc absente. Dosimétries de Marie inscrites : sans échéance (lot E).
    // Total à venir = 3
    expect(aVenirButton?.textContent).toContain('3');
  });

  it('should filter actions by "En retard" status', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getAllByText(/Scanner X-Ray/i).length).toBeGreaterThan(0);
    });

    const initialActionCount = screen.getAllByRole('row').length - 1;

    // "En retard" apparaît dans le PillFilter ET dans les badges de statut.
    // On cible spécifiquement le bouton du filtre.
    const enRetardFilterButton = screen.getByRole('button', { name: /En retard/ });
    fireEvent.click(enRetardFilterButton);

    await waitFor(() => {
      const filteredActionCount = screen.getAllByRole('row').length - 1;
      expect(filteredActionCount).toBeLessThanOrEqual(initialActionCount);
    });

    const retardBadges = screen.getAllByText('En retard');
    expect(retardBadges.length).toBeGreaterThan(0);
  });

  it('should display filter buttons for all action categories', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for data to load
    await waitFor(() => {
      expect(screen.getAllByText(/Scanner X-Ray/i).length).toBeGreaterThan(0);
    });

    // Check for filter buttons using role to avoid ambiguity with subtitle text
    expect(screen.getByRole('button', { name: /^Tout [0-9]/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /En retard/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /À prévoir/ })).toBeInTheDocument();
  });

  it('should generate Formation action from habilitation date_formation + 1 year', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getByText(/Actions/i)).toBeInTheDocument();
    });

    // Travailleur 1 has formation_rp_travailleurs_date = 2023-01-01, so deadline should be 2026-01-01 → en_retard
    await waitFor(() => {
      const rows = screen.getAllByRole('row');
      const formationRow = rows.find(row => row.textContent?.includes('Formation radioprotection'));
      expect(formationRow).toBeTruthy();
      expect(formationRow?.textContent).toContain('Jean Dupont');
    });
  });

  it('should generate Visite medicale action from habilitation date_visite_medicale + 1 year', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getByText(/Actions/i)).toBeInTheDocument();
    });

    // Travailleur 1 has visite_medicale_date = 2025-06-01, so deadline should be 2026-06-01
    // Both travailleur 1 (Jean Dupont) and travailleur 2 (Marie Martin) have visite_medicale_date
    await waitFor(() => {
      const rows = screen.getAllByRole('row');
      const visitRows = rows.filter(row => row.textContent?.includes('Visite médicale'));
      expect(visitRows.length).toBeGreaterThan(0);
      // At least one row should contain a travailleur name
      const hasJeanOrMarie = visitRows.some(row =>
        row.textContent?.includes('Jean Dupont') || row.textContent?.includes('Marie Martin')
      );
      expect(hasJeanOrMarie).toBe(true);
    });
  });

  it('should handle null formation_rp_travailleurs_date — generates Non renseigné item', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Travailleur 2 has formation_rp_travailleurs_date = null → génère un item Non renseigné
    await waitFor(() => {
      const rows = screen.getAllByRole('row');
      const marieFormationTravRows = rows.filter(row =>
        row.textContent?.includes('Formation radioprotection travailleurs') && row.textContent?.includes('Marie Martin')
      );
      expect(marieFormationTravRows.length).toBe(1);
    });
  });

  it('should count Formation actions in pills', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // 3 Formation actions: travailleurs Jean (en_retard) + patients Jean (en_retard)
    //                    + travailleurs Marie (Non renseigné) ; patients Marie (2026-07-01) est à jour (délai 1 mois)
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const formationButton = buttons.find((btn) => btn.textContent?.includes('Formation'));
      expect(formationButton?.textContent).toContain('3');
    });

    const buttons = screen.getAllByRole('button');
    const formationButton = buttons.find((btn) => btn.textContent?.includes('Formation'));
    expect(formationButton?.textContent).toContain('3');
  });

  it('should count Visite medicale actions in pills', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for habilitation data to be loaded
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const visitButton = buttons.find((btn) => btn.textContent?.includes('Visite'));
      expect(visitButton?.textContent).toContain('2');
    });

    const buttons = screen.getAllByRole('button');
    const visitButton = buttons.find((btn) => btn.textContent?.includes('Visite'));

    // Should have 2 Visite medicale actions (travailleur 1 and 2)
    expect(visitButton?.textContent).toContain('2');
  });

  it('should include generated actions in total count', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for all actions including habilitation-based ones to load
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const toutButton = buttons.find((btn) => btn.textContent?.includes('Tout'));
      // 6 actionables (en_retard + a_prevoir) + 2 Non renseigné (verif triennale + formation_trav Marie) = 8
      expect(toutButton?.textContent).toContain('8');
    });
  });

  it('should filter actions by Formation category', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getByText(/Actions/i)).toBeInTheDocument();
    });

    const buttons = screen.getAllByRole('button');
    const formationButton = buttons.find((btn) => btn.textContent?.includes('Formation'));
    fireEvent.click(formationButton!);

    await waitFor(() => {
      const rows = screen.getAllByRole('row');
      // Header + 3 Formation actions:
      //   travailleurs Jean (en_retard), patients Jean (en_retard), travailleurs Marie (Non renseigné)
      //   (patients Marie, échéance 2026-07-01, est à jour avec le délai d'1 mois)
      expect(rows.length).toBe(4);
      for (let i = 1; i <= 3; i++) {
        expect(rows[i].textContent).toContain('Formation radioprotection');
      }
    });
  });

  it('should filter actions by Visite medicale category', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    await waitFor(() => {
      expect(screen.getByText(/Actions/i)).toBeInTheDocument();
    });

    const buttons = screen.getAllByRole('button');
    const visitButton = buttons.find((btn) => btn.textContent?.includes('Visite'));
    fireEvent.click(visitButton!);

    await waitFor(() => {
      const rows = screen.getAllByRole('row');
      // Header + 2 Visite medicale actions
      expect(rows.length).toBe(3);
      expect(rows[1].textContent).toContain('Visite médicale');
      expect(rows[2].textContent).toContain('Visite médicale');
    });
  });

  it('should display generated actions with correct categories in badge', async () => {
    renderWithProviders(<Actions />, { route: '/actions' });

    // Wait for habilitation-based actions to load (8 = 6 actionables + 2 Non renseigné)
    await waitFor(() => {
      const buttons = screen.getAllByRole('button');
      const toutButton = buttons.find((btn) => btn.textContent?.includes('Tout'));
      expect(toutButton?.textContent).toContain('8');
    });

    // Check that Formation badge (span) appears in table rows — span elements carry bg-neutralBg
    const formationElements = screen.getAllByText('Formation RP');
    // At least one span (badge in table) should have bg-neutralBg
    const formationBadgeSpans = formationElements.filter(el => el.tagName === 'SPAN');
    expect(formationBadgeSpans.length).toBeGreaterThan(0);
    formationBadgeSpans.forEach(badge => {
      expect(badge).toHaveClass('bg-neutralBg');
    });

    // Check that Visite médicale badge appears in table rows
    const visitBadges = screen.getAllByText('Visite médicale');
    const visitBadgeSpans = visitBadges.filter(el => el.tagName === 'SPAN');
    expect(visitBadgeSpans.length).toBeGreaterThan(0);
    visitBadgeSpans.forEach(badge => {
      expect(badge).toHaveClass('bg-neutralBg');
    });
  });
});
