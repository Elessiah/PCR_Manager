import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Dashboard from '../Dashboard';
import {
  IMPORT_MAX_BYTES,
  cleanImportCode,
  formatImportCode,
  importErrorMessage,
  validateImportCode,
  validateImportFile,
} from '../dataTransfer';

describe('dataTransfer helpers', () => {
  it('nettoie et met en forme le code', () => {
    expect(cleanImportCode('ab3kd-7xq2m')).toBe('AB3KD7XQ2M');
    expect(formatImportCode('ab3kd7xq2m')).toBe('AB3KD-7XQ2M');
    expect(formatImportCode('ab3')).toBe('AB3');
  });

  it('valide le code avec des messages explicites', () => {
    expect(validateImportCode('AB3KD-7XQ2M')).toBeNull();
    expect(validateImportCode('')).toMatch(/10 caractères/);
    expect(validateImportCode('AB3KD')).toMatch(/5 saisis/);
    expect(validateImportCode('AB3KD-7XQ20')).toMatch(/0, O, 1, I ni L/);
  });

  it('valide le fichier (extension, vide, taille)', () => {
    expect(validateImportFile(null)).toMatch(/Choisissez le fichier/);
    expect(validateImportFile(new File(['x'], 'photo.jpg'))).toMatch(/n'est pas un fichier d'export/);
    expect(validateImportFile(new File([], 'a.pcrexp'))).toMatch(/est vide/);
    const big = new File(['x'], 'big.pcrexp');
    Object.defineProperty(big, 'size', { value: IMPORT_MAX_BYTES + 1 });
    expect(validateImportFile(big)).toMatch(/trop volumineux.*52 Mo/);
    expect(validateImportFile(new File(['x'], 'export.pcrexp'))).toBeNull();
  });

  it('reformule les erreurs backend de l\'import', () => {
    expect(importErrorMessage('Code incorrect ou fichier corrompu')).toMatch(/Code incorrect pour ce fichier.*refaites l'export/);
    expect(importErrorMessage('Fichier invalide ou corrompu')).toMatch(/pas un export PCR Manager valide/);
    expect(importErrorMessage("Fichier d'import trop volumineux (max 70 Mo)")).toMatch(/52 Mo/);
    expect(importErrorMessage('Version non supportée: 9')).toMatch(/version plus récente/);
    expect(importErrorMessage('Erreur décompression: x')).toMatch(/illisible/);
  });
});

describe('Dashboard — modale d\'import', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async () => []);
  });

  const openImport = async () => {
    const user = userEvent.setup({ applyAccept: false });
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Importer (chiffré)'));
    return user;
  };

  it('affiche les erreurs sous les champs quand rien n\'est saisi', async () => {
    const user = await openImport();
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    expect(screen.getByText(/Choisissez le fichier d'export/)).toBeInTheDocument();
    expect(screen.getByText(/Saisissez le code de 10 caractères/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'data_import_encrypted')).toBe(false);
  });

  it('met le code en forme pendant la frappe et refuse un fichier non .pcrexp', async () => {
    const user = await openImport();
    const code = screen.getByLabelText(/Code d'export/);
    await user.type(code, 'ab3kd7xq2m');
    expect(code).toHaveValue('AB3KD-7XQ2M');

    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['x'], 'photo.jpg', { type: 'image/jpeg' }));
    expect(screen.getByText(/« photo\.jpg » n'est pas un fichier d'export/)).toBeInTheDocument();
  });

  it("reformule l'erreur « Code incorrect ou fichier corrompu »", async () => {
    // Le déchiffrement a lieu dès l'analyse (première étape) : rien n'est importé.
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') throw 'Code incorrect ou fichier corrompu';
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    await waitFor(() => {
      expect(screen.getByText(/Code incorrect pour ce fichier/)).toBeInTheDocument();
    });
    const call = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'data_import_analyser');
    expect((call?.[1] as { code: string }).code).toBe('AB3KD7XQ2M');
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'data_import_encrypted')).toBe(false);
  });
});

describe('Dashboard — import : conflits avec l\'établissement existant', () => {
  const conflits = [{
    etablissement_id: 1,
    denomination: 'Clinique Locale',
    champs: [{ champ: 'denomination', libelle: 'Dénomination', est_date: false, groupe: null, valeur_actuelle: 'Clinique Locale', valeur_importee: 'Clinique Importée' }],
  }];
  const resultat = {
    travailleurs_added: 0, appareils_added: 0, competences_added: 0, habilitations_added: 0,
    etablissements_added: 0, etablissement_champs_modifies: 1, verifications_added: 0, controles_added: 0,
  };

  function mockImport(analyse: unknown[], importer: () => unknown = () => resultat) {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: analyse };
      if (cmd === 'data_import_encrypted') return importer();
      return [];
    });
  }

  const importCalls = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'data_import_encrypted');

  const lancerImport = async () => {
    const user = userEvent.setup({ applyAccept: false });
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Importer (chiffré)'));
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    return user;
  };

  it('import_sansConflit_importeDirectementSansChoix', async () => {
    mockImport([]);
    await lancerImport();
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect(importCalls()).toHaveLength(1);
    expect((importCalls()[0][1] as { choixEtablissement: unknown[] }).choixEtablissement).toEqual([]);
  });

  it('import_avecConflits_afficheEtapeSansRienImporter', async () => {
    mockImport(conflits);
    await lancerImport();
    expect(await screen.findByTestId('import-conflits')).toBeInTheDocument();
    expect(screen.getByText('Clinique Importée')).toBeInTheDocument();
    expect(importCalls()).toHaveLength(0);
  });

  it('import_confirmerAvecChoix_envoieLesChoixEtAfficheLeBilan', async () => {
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByLabelText('Dénomination : prendre la valeur importée'));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect(screen.getByText("1 champ(s) de l'établissement mis à jour")).toBeInTheDocument();
    expect((importCalls()[0][1] as { choixEtablissement: unknown[] }).choixEtablissement)
      .toEqual([{ etablissementId: 1, champsImportes: ['denomination'] }]);
  });

  it('import_annulerLesConflits_rienImporteEtMessage', async () => {
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Annuler l'import" }));
    expect(screen.getByTestId('import-annule')).toHaveTextContent("aucune donnée n'a été modifiée");
    expect(importCalls()).toHaveLength(0);
  });

  it('import_erreurApresChoix_etapeConserveeAvecMessage', async () => {
    mockImport(conflits, () => { throw "Import interrompu, aucune donnée n'a été modifiée : choix incohérent"; });
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/choix incohérent/)).toBeInTheDocument();
    expect(screen.getByTestId('import-conflits')).toBeInTheDocument();
  });
});
