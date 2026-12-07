import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import Dashboard from '../Dashboard';
import { invoke } from '@tauri-apps/api/core';
import userEvent from '@testing-library/user-event';

const mockInvoke = vi.mocked(invoke);

const mockData = {
  travailleurs: [
    {
      id: 1,
      etablissement_id: 1,
      nom: 'Dupont',
      prenom: 'Jean',
      sexe: 'M',
      date_naissance: '1985-01-15',
      lieu_naissance: 'Paris',
      pays_naissance: 'France',
      fonction: 'Médecin',
      date_debut_activite: '2020-01-01',
      categorie_reglementaire: 'A',
      numero_adeli_rpps: 'ADELI123',
      email: 'jean@example.com',
      telephone: '0123456789',
      numero_securite_sociale: '1850115123456',
      numero_porteur_dosimetrie_passive: 'PORT001',
      numero_suivi_medical: 'SUIVI001',
      numero_dosimetrie_operationnelle: null,
      created_at: '2020-01-01',
      updated_at: '2024-01-01',
    },
  ],
  appareils: [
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
  ],
  verifications: [],
  controles: [],
};

beforeEach(() => {
  mockInvoke.mockImplementation(async (cmd, args) => {
    switch (cmd) {
      case 'travailleur_list':
        return mockData.travailleurs;
      case 'appareil_list':
        return mockData.appareils;
      case 'verification_list':
        return mockData.verifications;
      case 'controle_qualite_list':
        return mockData.controles;
      case 'habilitation_compute': {
        const travailleurId = (args as { travailleurId: number }).travailleurId;
        return {
          statut: travailleurId === 1 ? 'validee' : 'partielle',
          details: {
            formation_rp_ok: true,
            dosimetries_ok: true,
            competences_ok: travailleurId === 1,
            visite_med_ok: true,
          },
        };
      }
      default:
        return [];
    }
  });
});

describe('Dashboard - Menu Données', () => {
  it('le menu Données affiche les entrées Exporter et Importer', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });

    // Attendre que le bouton Données soit affiché
    const dataMenuButton = await screen.findByRole('button', { name: /Données/i });
    expect(dataMenuButton).toBeInTheDocument();

    // Cliquer sur le menu
    await user.click(dataMenuButton);

    // Vérifier que les deux options sont visibles
    expect(screen.getByText('Exporter (chiffré)')).toBeInTheDocument();
    expect(screen.getByText('Importer (chiffré)')).toBeInTheDocument();
  });

  it('exportModal_opened_saysAttachedDocumentsIncludedWithLimits', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });

    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));

    expect(await screen.findByTestId('export-documents-inclus')).toHaveTextContent(
      'sont inclus dans la sauvegarde chiffrée, sans limite de taille totale. Seul un document de plus de 50 Mo',
    );
    expect(screen.getByTestId('export-documents-inclus')).not.toHaveTextContent('150 Mo');
  });

  it('exportGenere_enregistre_puis_fermeture_sauvegardePrepareeEnregistreeEtSupprimee', async () => {
    const courant = mockInvoke.getMockImplementation();
    mockInvoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'data_export_encrypted') {
        return { code: 'AB3K-D7XQ-2MPR-9TW4', fichier: 'f'.repeat(32), taille: 1234, documents_manquants: 0, documents_trop_volumineux: 0, documents_exclus: [] };
      }
      if (cmd === 'choose_save_path') return '/Users/x/pcr.pcrexp';
      if (cmd === 'save_export_file') return '/Users/x/pcr.pcrexp';
      if (cmd === 'data_export_abandonner') return undefined;
      return courant?.(cmd, args);
    });
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    await screen.findByText('AB3K-D7XQ-2MPR-9TW4');

    await user.click(screen.getByRole('button', { name: /Télécharger le fichier/i }));
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('save_export_file', { fichier: 'f'.repeat(32), destPath: '/Users/x/pcr.pcrexp' }));
    // Jamais le contenu du fichier dans un échange avec la fenêtre.
    expect(mockInvoke.mock.calls.some(([, a]) => JSON.stringify(a ?? {}).includes('file_b64'))).toBe(false);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('data_export_abandonner', { fichier: 'f'.repeat(32) }));
  });

  it('exportEnregistrementEnCours_echapIgnore_sauvegardePrepareeGardee', async () => {
    const courant = mockInvoke.getMockImplementation();
    let finirEnregistrement: (v: string) => void = () => undefined;
    mockInvoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'data_export_encrypted') {
        return { code: 'AB3K-D7XQ-2MPR-9TW4', fichier: 'e'.repeat(32), taille: 1234, documents_manquants: 0, documents_trop_volumineux: 0, documents_exclus: [] };
      }
      if (cmd === 'choose_save_path') return '/Users/x/pcr.pcrexp';
      if (cmd === 'save_export_file') return new Promise<string>(r => { finirEnregistrement = r; });
      if (cmd === 'data_export_abandonner') return undefined;
      return courant?.(cmd, args);
    });
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    await screen.findByText('AB3K-D7XQ-2MPR-9TW4');
    await user.click(screen.getByRole('button', { name: /Télécharger le fichier/i }));
    await screen.findByRole('button', { name: /Enregistrement du fichier/i });

    // Échap pendant la copie : la fenêtre reste ouverte et la sauvegarde n'est pas supprimée.
    await user.keyboard('{Escape}');
    expect(mockInvoke).not.toHaveBeenCalledWith('data_export_abandonner', expect.anything());
    expect(screen.getByText('AB3K-D7XQ-2MPR-9TW4')).toBeInTheDocument();

    finirEnregistrement('/Users/x/pcr.pcrexp');
    await screen.findByRole('button', { name: /Télécharger le fichier/i });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('data_export_abandonner', { fichier: 'e'.repeat(32) }));
  });

  it('pageQuitteePendantLExport_sauvegardePrepareeSupprimeeDesSonRetour', async () => {
    const courant = mockInvoke.getMockImplementation();
    let finirExport: (v: unknown) => void = () => undefined;
    mockInvoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'data_export_encrypted') return new Promise(r => { finirExport = r; });
      if (cmd === 'data_export_abandonner') return undefined;
      return courant?.(cmd, args);
    });
    const user = userEvent.setup();
    const { unmount } = renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    await waitFor(() => expect(mockInvoke.mock.calls.some(([c]) => c === 'data_export_encrypted')).toBe(true));
    expect(mockInvoke).not.toHaveBeenCalledWith('data_export_abandonner', expect.anything());

    unmount();
    finirExport({ code: 'AB3K-D7XQ-2MPR-9TW4', fichier: 'd'.repeat(32), taille: 1, documents_manquants: 0, documents_trop_volumineux: 0, documents_exclus: [] });
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith('data_export_abandonner', { fichier: 'd'.repeat(32) }));
  });

  it('exportGenere_documentsTropVolumineux_listeChaqueDocumentExclu', async () => {
    const courant = mockInvoke.getMockImplementation();
    mockInvoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'data_export_encrypted') {
        return {
          code: 'AB3K-D7XQ-2MPR-9TW4', fichier: '0'.repeat(32), taille: 1, documents_manquants: 0, documents_trop_volumineux: 2,
          documents_exclus: ['notice.pdf — Appareil Arceau (Bloc 2) (60,0 Mo)', 'rapport.pdf — Contrôle qualité du 31/03/2026 — Arceau (Bloc 2) (12,5 Mo)'],
        };
      }
      return courant?.(cmd, args);
    });
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));

    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));

    // Code de 16 caractères affiché par groupes de 4.
    expect(await screen.findByText('AB3K-D7XQ-2MPR-9TW4')).toBeInTheDocument();
    expect(screen.getByTestId('export-version-requise')).toHaveTextContent('PCR Manager 1.8 ou plus récent');
    const alerte = await screen.findByTestId('export-documents-volumineux');
    expect(alerte).toHaveTextContent('2 document(s) joint(s) trop volumineux');
    const lignes = screen.getAllByRole('listitem');
    expect(lignes.map(l => l.textContent)).toEqual([
      'notice.pdf — Appareil Arceau (Bloc 2) (60,0 Mo)',
      'rapport.pdf — Contrôle qualité du 31/03/2026 — Arceau (Bloc 2) (12,5 Mo)',
    ]);
  });

  it('le menu Données se ferme quand on clique en dehors', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });

    const dataMenuButton = await screen.findByRole('button', { name: /Données/i });
    await user.click(dataMenuButton);

    expect(screen.getByText('Exporter (chiffré)')).toBeInTheDocument();

    // Cliquer en dehors du menu (sur le titre par exemple)
    const title = screen.getByText('Tableau de bord');
    await user.click(title);

    // Attendre que le menu se ferme
    await waitFor(() => {
      expect(screen.queryByText('Exporter (chiffré)')).not.toBeInTheDocument();
    });
  });

  it('le menu Données se ferme après avoir cliqué sur Exporter', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });

    const dataMenuButton = await screen.findByRole('button', { name: /Données/i });
    await user.click(dataMenuButton);

    const exportButton = screen.getByText('Exporter (chiffré)');
    await user.click(exportButton);

    // Attendre que le menu se ferme
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /Exporter \(chiffré\)/i })).not.toBeInTheDocument();
    });
  });

  it('le menu Données se ferme après avoir cliqué sur Importer', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });

    const dataMenuButton = await screen.findByRole('button', { name: /Données/i });
    await user.click(dataMenuButton);

    const importButton = screen.getByText('Importer (chiffré)');
    await user.click(importButton);

    // Attendre que le menu se ferme
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /Importer \(chiffré\)/i })).not.toBeInTheDocument();
    });
  });
});

describe('Dashboard export : états et accessibilité (lot S, revue UI/UX)', () => {
  const lancerExport = async (extra?: (cmd: string, args: unknown) => unknown) => {
    const courant = mockInvoke.getMockImplementation();
    mockInvoke.mockImplementation(async (cmd, args) => {
      if (extra) {
        const r = extra(cmd, args);
        if (r !== undefined) return r;
      }
      if (cmd === 'data_export_encrypted') {
        return { code: 'AB3K-D7XQ-2MPR-9TW4', fichier: '1'.repeat(32), taille: 1, documents_manquants: 0, documents_trop_volumineux: 0, documents_exclus: [] };
      }
      if (cmd === 'choose_save_path') return '/Users/x/Documents/pcr-export.pcrexp';
      return courant?.(cmd, args);
    });
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));
    return user;
  };

  it('la fenêtre d\'export est une boîte de dialogue modale nommée', async () => {
    await lancerExport();
    const dialogue = await screen.findByRole('dialog', { name: 'Exporter les données' });
    expect(dialogue).toHaveAttribute('aria-modal', 'true');
  });

  it('exportPret_fichierNonEnregistre_avertitQueFermerSupprimeLaSauvegarde', async () => {
    const user = await lancerExport();
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    const etat = await screen.findByTestId('export-etat-fichier');
    expect(etat).toHaveTextContent("Le fichier n'est pas encore enregistré");
    expect(etat).toHaveTextContent('supprimée');
    expect(etat).not.toHaveTextContent('✓');
  });

  it('exportEnregistre_confirmeLEmplacementDansLaFenetre', async () => {
    const user = await lancerExport();
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    await user.click(await screen.findByRole('button', { name: 'Télécharger le fichier' }));
    await waitFor(() => expect(screen.getByTestId('export-etat-fichier')).toHaveTextContent('✓ Fichier enregistré : /Users/x/Documents/pcr-export.pcrexp'));
  });

  it('exportEnregistrementAnnule_neSuggerePasQueLeFichierEstEnregistre', async () => {
    const user = await lancerExport((cmd) => (cmd === 'choose_save_path' ? null : undefined));
    await user.click(await screen.findByRole('button', { name: "Générer l'export" }));
    await user.click(await screen.findByRole('button', { name: 'Télécharger le fichier' }));
    expect(screen.getByTestId('export-etat-fichier')).toHaveTextContent("Le fichier n'est pas encore enregistré");
  });

  it('exportEnCours_zoneAnnoncee_permanenteEtFermetureBloqueeParEchap', async () => {
    let finir: (v: unknown) => void = () => undefined;
    const user = await lancerExport((cmd) => (cmd === 'data_export_encrypted'
      ? new Promise(r => { finir = r; })
      : undefined));
    const zone = await screen.findByTestId('export-en-cours');
    expect(zone).toHaveAttribute('role', 'status');
    expect(zone).toBeEmptyDOMElement();
    await user.click(screen.getByRole('button', { name: "Générer l'export" }));
    await waitFor(() => expect(screen.getByTestId('export-en-cours')).toHaveTextContent('Gardez cette fenêtre ouverte'));
    expect(screen.getByTestId('export-en-cours')).toBe(zone);
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: 'Exporter les données' })).toBeInTheDocument();
    finir({ code: 'AB3K-D7XQ-2MPR-9TW4', fichier: '2'.repeat(32), taille: 1, documents_manquants: 0, documents_trop_volumineux: 0, documents_exclus: [] });
    await screen.findByTestId('export-etat-fichier');
  });
});

describe('Dashboard import : zone de progression annoncée (lot S, revue UI/UX)', () => {
  it('la zone de progression existe avant l\'import, vide, avec role=status', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Importer (chiffré)'));
    const zone = await screen.findByTestId('import-progression');
    expect(zone).toHaveAttribute('aria-live', 'polite');
    expect(zone).toBeEmptyDOMElement();
  });
});
