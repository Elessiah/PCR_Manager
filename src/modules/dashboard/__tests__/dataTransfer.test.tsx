import { describe, it, expect, vi, beforeEach } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Dashboard from '../Dashboard';
import {
  cleanImportCode,
  formatExportCode,
  formatImportCode,
  ETABLISSEMENT_MODIFIE,
  ETABLISSEMENTS_MODIFIES_PENDANT_IMPORT,
  estEtablissementModifie,
  importCodeLengthNotice,
  importCodeTruncationNotice,
  importErrorMessage,
  validateImportCode,
  validateImportFile,
} from '../dataTransfer';

describe('dataTransfer helpers', () => {
  it('nettoie et met en forme le code', () => {
    expect(cleanImportCode('ab3kd-7xq2m')).toBe('AB3KD7XQ2M');
    expect(cleanImportCode('ab3k d7xq-2mpr 9tw4')).toBe('AB3KD7XQ2MPR9TW4');
    // 16 caractères au plus : la suite d'un collage trop long est ignorée.
    expect(cleanImportCode('AB3KD7XQ2MPR9TW4XYZ')).toBe('AB3KD7XQ2MPR9TW4');
    expect(formatImportCode('ab3kd7xq2mpr9tw4')).toBe('AB3K-D7XQ-2MPR-9TW4');
    expect(formatImportCode('AB3K D7XQ 2MPR 9TW4')).toBe('AB3K-D7XQ-2MPR-9TW4');
    // Ancien code de 10 caractères : accepté, dans son format d'origine 5-5.
    expect(formatImportCode('ab3kd-7xq2m')).toBe('AB3KD-7XQ2M');
    expect(formatImportCode('ab3kd7xq2mp')).toBe('AB3K-D7XQ-2MP');
    expect(formatImportCode('ab3')).toBe('AB3');
    expect(formatImportCode('')).toBe('');
  });

  it("met en forme le code affiché à l'export", () => {
    expect(formatExportCode('AB3KD7XQ2MPR9TW4')).toBe('AB3K-D7XQ-2MPR-9TW4');
    expect(formatExportCode('AB3K-D7XQ-2MPR-9TW4')).toBe('AB3K-D7XQ-2MPR-9TW4');
    expect(formatExportCode('AB3KD-7XQ2M')).toBe('AB3KD-7XQ2M');
    expect(formatExportCode('AB3KD7XQ2M')).toBe('AB3KD-7XQ2M');
  });

  it('valide le code avec des messages explicites', () => {
    expect(validateImportCode('AB3K-D7XQ-2MPR-9TW4')).toBeNull();
    expect(validateImportCode('ab3k d7xq 2mpr 9tw4')).toBeNull();
    // Ancien code de 10 caractères : toujours accepté.
    expect(validateImportCode('AB3KD-7XQ2M')).toBeNull();
    // La longueur n'est jamais refusée : le déchiffrement décide.
    expect(validateImportCode('AB3KD')).toBeNull();
    expect(validateImportCode('')).toMatch(/16 caractères.*ou de 10 caractères/);
    expect(validateImportCode('AB3KD-7XQ20')).toMatch(/0, O, 1, I ni L/);
  });

  it('avertit sans bloquer sur la longueur du code', () => {
    expect(importCodeTruncationNotice('AB3K-D7XQ-2MPR-9TW4X')).toMatch(/16 premiers caractères.*saisi ou collé en comptait 17/);
    expect(importCodeTruncationNotice('AB3K-D7XQ-2MPR-9TW4')).toBeNull();
    expect(importCodeLengthNotice('AB3K-D7XQ-2MPR-9TW4')).toBeNull();
    expect(importCodeLengthNotice('AB3KD-7XQ2M')).toBeNull();
    expect(importCodeLengthNotice('')).toBeNull();
    expect(importCodeLengthNotice('AB3K-D7XQ-2MPR-9TW')).toMatch(/^15 caractères saisis : un code compte 16 caractères \(10 pour une sauvegarde plus ancienne\)/);
    expect(importCodeLengthNotice('A')).toMatch(/^1 caractère saisi :/);
  });

  it('valide le fichier (extension, vide ; aucune limite de taille)', () => {
    expect(validateImportFile(null)).toMatch(/Choisissez le fichier/);
    expect(validateImportFile(new File(['x'], 'photo.jpg'))).toMatch(/n'est pas un fichier d'export/);
    expect(validateImportFile(new File([], 'a.pcrexp'))).toMatch(/est vide/);
    // Lot S : une sauvegarde de plusieurs Go est acceptée (transmise par morceaux).
    const big = new File(['x'], 'big.pcrexp');
    Object.defineProperty(big, 'size', { value: 3 * 1024 * 1024 * 1024 });
    expect(validateImportFile(big)).toBeNull();
    expect(validateImportFile(new File(['x'], 'export.pcrexp'))).toBeNull();
  });

  it('estEtablissementModifie_messageDuRust_detecte', () => {
    expect(estEtablissementModifie(ETABLISSEMENT_MODIFIE)).toBe(true);
    expect(estEtablissementModifie(new Error(ETABLISSEMENT_MODIFIE))).toBe(true);
    expect(estEtablissementModifie("Import interrompu, aucune donnée n'a été modifiée : choix incohérent")).toBe(false);
  });

  it('reformule les erreurs backend de l\'import', () => {
    expect(importErrorMessage('Code incorrect ou fichier corrompu')).toMatch(/Code incorrect pour ce fichier.*refaites l'export/);
    expect(importErrorMessage('Fichier invalide ou corrompu')).toMatch(/pas un export PCR Manager valide/);
    expect(importErrorMessage("Le fichier d'import est trop volumineux (225 Mo maximum pour une sauvegarde produite avant la version 1.8).")).toMatch(/225 Mo maximum pour une sauvegarde produite avant la version 1\.8/);
    expect(importErrorMessage('Version non supportée: 9')).toMatch(/version plus récente/);
    expect(importErrorMessage('Erreur décompression: x')).toMatch(/illisible/);
  });
});

/** Ouvre la modale d'import. Une analyse non simulée par le test (réponse par défaut `[]`)
 *  ne signale aucun conflit d'établissement. */
const openImport = async () => {
  const courant = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    const r = courant ? await courant(cmd, args) : undefined;
    if (cmd === 'data_import_analyser' && (r === undefined || Array.isArray(r))) return { conflits_etablissement: [], appariement_etablissements: [] };
    return r;
  });
  const user = userEvent.setup({ applyAccept: false });
  renderWithProviders(<Dashboard />, { route: '/' });
  await user.click(await screen.findByRole('button', { name: /Données/i }));
  await user.click(screen.getByText('Importer (chiffré)'));
  return user;
};

describe('Dashboard — modale d\'import', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async () => []);
  });

  it('affiche les erreurs sous les champs quand rien n\'est saisi', async () => {
    const user = await openImport();
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    expect(screen.getByText(/Choisissez le fichier d'export/)).toBeInTheDocument();
    expect(screen.getByText(/Saisissez le code de 16 caractères/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'data_import_encrypted')).toBe(false);
  });

  it('texte_import_dit_que_la_sauvegarde_contient_tous_les_etablissements', async () => {
    await openImport();
    expect(screen.getByTestId('import-help')).toHaveTextContent(/tous les établissements de la sauvegarde/);
  });

  it('texte_export_dit_que_la_sauvegarde_contient_tous_les_etablissements', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Dashboard />, { route: '/' });
    await user.click(await screen.findByRole('button', { name: /Données/i }));
    await user.click(screen.getByText('Exporter (chiffré)'));
    expect(await screen.findByText(/TOUS les établissements de ce poste/)).toBeInTheDocument();
  });

  it('met le code en forme pendant la frappe et refuse un fichier non .pcrexp', async () => {
    const user = await openImport();
    const code = screen.getByLabelText(/Code d'export/);
    await user.type(code, 'ab3kd7xq2mpr9tw4');
    expect(code).toHaveValue('AB3K-D7XQ-2MPR-9TW4');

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

  it('envoie un code de 16 caractères tapé avec des espaces, sans espaces ni tirets', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') throw 'Code incorrect ou fichier corrompu';
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP02xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'ab3k d7xq 2mpr 9tw4');
    expect(screen.getByLabelText(/Code d'export/)).toHaveValue('AB3K-D7XQ-2MPR-9TW4');
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    await waitFor(() => {
      expect(screen.getByText(/Vérifiez les 16 caractères.*ou les 10 d'une sauvegarde plus ancienne/)).toBeInTheDocument();
    });
    const call = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'data_import_analyser');
    expect((call?.[1] as { code: string }).code).toBe('AB3KD7XQ2MPR9TW4');
  });

  it("n'arrête pas un code d'une longueur inattendue : le déchiffrement décide", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') throw 'Code incorrect ou fichier corrompu';
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP02xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD');
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    await waitFor(() => {
      expect(screen.getByText(/Code incorrect pour ce fichier/)).toBeInTheDocument();
    });
    const call = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'data_import_analyser');
    expect((call?.[1] as { code: string }).code).toBe('AB3KD');
  });

  it('signale un caractère interdit dès la frappe, puis le retire une fois corrigé', async () => {
    const user = await openImport();
    const code = screen.getByLabelText(/Code d'export/);
    await user.type(code, 'ab3ko');
    expect(screen.getByRole('alert')).toHaveTextContent('0, O, 1, I ni L');
    await user.type(code, '{Backspace}');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('signale un collage trop long et une longueur inattendue sans bloquer', async () => {
    const user = await openImport();
    const code = screen.getByLabelText(/Code d'export/);
    await user.click(code);
    await user.paste('AB3K-D7XQ-2MPR-9TW4X');
    expect(code).toHaveValue('AB3K-D7XQ-2MPR-9TW4');
    expect(screen.getByTestId('import-code-avis')).toHaveTextContent('le texte saisi ou collé en comptait 17');
    await user.clear(code);
    await user.type(code, 'AB3KD7XQ2MPR9TW');
    expect(screen.queryByTestId('import-code-avis')).not.toBeInTheDocument();
    await user.tab();
    expect(screen.getByTestId('import-code-avis')).toHaveTextContent('15 caractères saisis');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    await user.click(code);
    await user.type(code, '4');
    expect(screen.queryByTestId('import-code-avis')).not.toBeInTheDocument();
  });
});

describe('Dashboard — import : conflits avec l\'établissement existant', () => {
  const conflits = [{
    etablissement_id: 1,
    denomination: 'Clinique Locale',
    champs: [{ champ: 'denomination', libelle: 'Dénomination', est_date: false, groupe: null, valeur_actuelle: 'Clinique Locale', valeur_importee: 'Clinique Importée' }],
  }];
  const resultat = {
    travailleurs_added: 0, appareils_added: 0, habilitations_added: 0,
    etablissements_added: 0, etablissement_champs_modifies: 1, verifications_added: 0, controles_added: 0,
  };

  function mockImport(analyse: unknown[], importer: () => unknown = () => resultat) {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: analyse, appariement_etablissements: ['existant:1:[]'] };
      if (cmd === 'data_import_encrypted') {
        // Champ requis par la commande Rust : toujours l'appariement renvoyé par l'analyse.
        expect((args as { appariementVu: unknown }).appariementVu).toEqual(['existant:1:[]']);
        return importer();
      }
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
    await user.click(await screen.findByLabelText(/^Dénomination : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect(screen.getByText("1 champ(s) de l'établissement mis à jour")).toBeInTheDocument();
    expect((importCalls()[0][1] as { choixEtablissement: unknown[] }).choixEtablissement)
      .toEqual([{
        etablissementId: 1, champsImportes: ['denomination'],
        conflitsVus: [{ champ: 'denomination', valeurActuelle: 'Clinique Locale', valeurImportee: 'Clinique Importée' }],
      }]);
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

  it('import_sansConflits_envoieAppariementVu', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: [], appariement_etablissements: ['existant:1:[]', 'nouveau'] };
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    await lancerImport();
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { appariementVu: unknown }).appariementVu).toEqual(['existant:1:[]', 'nouveau']);
  });

  it('import_confirmerConflits_envoieAppariementVu', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: conflits, appariement_etablissements: ['existant:1:[]'] };
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { appariementVu: unknown }).appariementVu).toEqual(['existant:1:[]']);
  });

  it('import_sansConflits_envoieJourAnalyse (lot G, revue données cycle 1)', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: [], appariement_etablissements: ['nouveau'], jour_analyse: '2026-12-04' };
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    await lancerImport();
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { jourAnalyse: unknown }).jourAnalyse).toBe('2026-12-04');
  });

  it('import_confirmerConflits_envoieJourAnalyse (lot G, revue données cycle 1)', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: conflits, appariement_etablissements: ['existant:1:[]'], jour_analyse: '2026-12-04' };
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { jourAnalyse: unknown }).jourAnalyse).toBe('2026-12-04');
  });

  it('import_analyseSansJour_envoieNull', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: [], appariement_etablissements: ['nouveau'] };
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    await lancerImport();
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { jourAnalyse: unknown }).jourAnalyse).toBeNull();
  });

  it('import_seulementConflitsEvaluations_etapeAfficheePuisChoixEnvoye (revue données cycle 1)', async () => {
    const conflitEvaluation = {
      cle: 'evaluation:1:2026-03-01', travailleur: 'Jean Dupont', date_evaluation: '2026-03-01',
      resume_actuel: 'Habilité au poste', resume_importe: 'Non habilité au poste : 1 item à acquérir',
      empreinte_actuelle: 'T|a=A', empreinte_importee: 'T|a=E',
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') {
        return { conflits_etablissement: [], conflits_delais: [], conflits_evaluations: [conflitEvaluation], appariement_etablissements: ['existant:1:[]'] };
      }
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();

    await user.click(await screen.findByLabelText(/^Jean Dupont — 01\/03\/2026 : prendre la valeur importée/));
    expect(importCalls()).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));

    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { choixEvaluations: unknown }).choixEvaluations).toEqual({
      evaluationsImportees: ['evaluation:1:2026-03-01'],
      evaluationsVues: [{ cle: 'evaluation:1:2026-03-01', empreinteActuelle: 'T|a=A', empreinteImportee: 'T|a=E' }],
    });
  });

  it('import_seulementConflitsFormations_etapeAfficheePuisChoixEnvoye (lot G)', async () => {
    const conflitFormation = {
      cle: 'formation:1:2', travailleur: 'Jean Dupont', appareil: 'Arceau bloc',
      date_actuelle: '2026-01-15', date_importee: '2025-11-02',
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') {
        return { conflits_etablissement: [], conflits_delais: [], conflits_evaluations: [], conflits_formations: [conflitFormation], appariement_etablissements: ['existant:1:[]'] };
      }
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();

    await user.click(await screen.findByLabelText(/^Jean Dupont — Arceau bloc : prendre la valeur importée, Formé le 02\/11\/2025/));
    expect(importCalls()).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));

    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((importCalls()[0][1] as { choixFormations: unknown }).choixFormations).toEqual({
      formationsImportees: ['formation:1:2'],
      formationsVues: [{ cle: 'formation:1:2', dateActuelle: '2026-01-15', dateImportee: '2025-11-02' }],
    });
  });

  it('import_sansConflitsEtablissementModifie_messageSansDifferences', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') return { conflits_etablissement: [], appariement_etablissements: ['nouveau'] };
      if (cmd === 'data_import_encrypted') throw ETABLISSEMENT_MODIFIE;
      return [];
    });
    await lancerImport();
    expect(await screen.findByText(ETABLISSEMENTS_MODIFIES_PENDANT_IMPORT)).toBeInTheDocument();
    expect(screen.queryByText(/depuis l'analyse du fichier/)).not.toBeInTheDocument();
  });

  it('import_etablissementModifieDepuisAnalyse_retourFormulaireFichierEtCodeConserves', async () => {
    mockImport(conflits, () => { throw ETABLISSEMENT_MODIFIE; });
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/modifiés depuis l'analyse du fichier/)).toBeInTheDocument();
    expect(screen.queryByTestId('import-conflits')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Code d'export/)).toHaveValue('AB3KD-7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    expect(await screen.findByTestId('import-conflits')).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'data_import_analyser')).toHaveLength(2);
  });

  it('import_refusEtablissementModifie_texteSansPrefixeGenerique', async () => {
    mockImport(conflits, () => { throw ETABLISSEMENT_MODIFIE; });
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent(ETABLISSEMENT_MODIFIE);
    expect(alerte).not.toHaveTextContent("L'import a échoué");
  });

  it('import_retourAuFormulaire_fichierConserveIndiqueEtFocusSurLeChampFichier', async () => {
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Annuler l'import" }));
    expect(screen.getByText(/Fichier sélectionné : export\.pcrexp \(conservé/)).toBeInTheDocument();
    expect(screen.getByLabelText(/Fichier d'export/)).toHaveFocus();
  });

  it('import_choisirUnNouveauFichier_retireLaMentionConserve', async () => {
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Annuler l'import" }));
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01yyyy'], 'autre.pcrexp'));
    expect(screen.getByText('Fichier sélectionné : autre.pcrexp')).toBeInTheDocument();
  });

  it('import_etapeConflits_titreFocaliseEtModaleAccessible', async () => {
    mockImport(conflits);
    await lancerImport();
    const titre = await screen.findByRole('heading', { name: /valeurs différentes/ });
    expect(titre).toHaveFocus();
    expect(screen.getByRole('dialog', { name: 'Importer les données' })).toHaveAttribute('aria-modal', 'true');
  });

  it('import_annuler_statutAnnonceDansUnConteneurPermanent', async () => {
    mockImport(conflits);
    const user = await lancerImport();
    expect(screen.getByRole('status')).toBeEmptyDOMElement();
    await user.click(await screen.findByRole('button', { name: "Annuler l'import" }));
    expect(screen.getByRole('status')).toHaveTextContent("aucune donnée n'a été modifiée");
  });

  it('import_succes_invalideAussiLesFormations', async () => {
    const spy = vi.spyOn(QueryClient.prototype, 'invalidateQueries');
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    const cles = spy.mock.calls.map(([f]) => JSON.stringify((f as { queryKey?: unknown })?.queryKey));
    for (const k of ['formations', 'evaluations', 'etablissementLogo', 'habilitationConfig']) {
      expect(cles).toContain(JSON.stringify([k]));
    }
    spy.mockRestore();
  });

  it('import_succes_invalideAussiLesFichesTravailleurEtAppareil', async () => {
    // Lot O2 : une section de fiche repart du cache de la fiche ; après un import, ce cache
    // doit être invalidé, sinon un enregistrement réécrirait les valeurs d'avant l'import.
    const spy = vi.spyOn(QueryClient.prototype, 'invalidateQueries');
    mockImport(conflits);
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    const cles = spy.mock.calls.map(([f]) => JSON.stringify((f as { queryKey?: unknown })?.queryKey));
    expect(cles).toContain(JSON.stringify(['travailleur']));
    expect(cles).toContain(JSON.stringify(['appareil']));
    spy.mockRestore();
  });

  it("signale les appareils non rattachés et les lignes non importées", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: ['Scanner B'], lignes_non_importees: 3, externes_planifies_en_double: [], controles_a_verifier: [],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Appareil(s) non rattaché(s) : Scanner B');
    expect(alerte).toHaveTextContent("3 ligne(s) liée(s) (contrôles, vérifications, affectations, formations) n'ont pas été importées");
    expect(alerte).toHaveTextContent('saisissez le même numéro de série sur les deux postes');
    expect(alerte).toHaveTextContent("lieu d'utilisation et année de mise en service");
    expect(alerte).toHaveTextContent("la même désignation, marque, modèle, établissement, lieu d'utilisation");
    expect(alerte).toHaveTextContent("un établissement renommé se fusionne dans celui d'origine");
    expect(alerte).toHaveTextContent("sans numéro de série, ni lieu d'utilisation ni année de mise en service identiques des deux côtés");
  });

  it("signale les travailleurs non rattachés et leurs lignes non importées", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
          travailleurs_non_rattaches: ['Paul Martin'], lignes_travailleurs_non_importees: 2,
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Travailleur(s) non rattaché(s) : Paul Martin');
    expect(alerte).toHaveTextContent("2 ligne(s) liée(s) (habilitations, affectations, formations) n'ont pas été importées");
    expect(alerte).toHaveTextContent('nom corrigé sur un poste sans aucun de ces numéros identique des deux côtés');
    expect(alerte).toHaveTextContent('le même numéro de sécurité sociale, ADELI/RPPS, de suivi médical ou de porteur de dosimètre)');
    expect(alerte).toHaveTextContent("corrigez un numéro (sécurité sociale, ADELI/RPPS, suivi médical, porteur de dosimètre) qui diffère d'un poste à l'autre");
    expect(alerte).toHaveTextContent('un n° ADELI face à un n° RPPS, ou un n° de sécurité sociale avec ou sans sa clé, ne diffèrent pas : ne les modifiez pas');
  });

  async function importerAvec(resultat: Record<string, unknown>) {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
          ...resultat,
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));
    return screen.findByRole('alert');
  }

  it("signale les lignes orphelines même sans travailleur non rattaché", async () => {
    const alerte = await importerAvec({ travailleurs_non_rattaches: [], lignes_travailleurs_non_importees: 0, lignes_orphelines: 5 });

    expect(alerte).toHaveTextContent('5 ligne(s) du fichier non importée(s)');
    expect(alerte).toHaveTextContent("refaites un export complet depuis l'autre poste");
  });

  it("signale les appareils aux contrôles ou vérifications trop nombreux", async () => {
    const alerte = await importerAvec({ appareils_hors_limites: ['Scanner A'] });

    expect(alerte).toHaveTextContent('Appareil(s) aux contrôles ou vérifications trop nombreux : Scanner A');
    expect(alerte).toHaveTextContent("le reste du fichier l'a été");
  });

  it("signale les travailleurs dont une date n'a pas été reprise", async () => {
    const alerte = await importerAvec({ dates_non_reprises: ['Jean Dupont'] });

    expect(alerte).toHaveTextContent('Date(s) non reprise(s) pour : Jean Dupont');
    expect(alerte).toHaveTextContent('Vérifiez-la depuis la fiche du travailleur, sur les deux postes.');
  });

  it("import_numerosDosimetrieNonRepris_afficheAlerte", async () => {
    const alerte = await importerAvec({ numeros_dosimetrie_non_repris: ['Jean Dupont'] });

    expect(alerte).toHaveTextContent('Numéro(s) de dosimétrie non repris pour : Jean Dupont');
    expect(alerte).toHaveTextContent('Vérifiez-le depuis la fiche du travailleur, sur les deux postes.');
  });

  it("import_miseEnServiceNonReprise_afficheAlerteAvecLesAppareils", async () => {
    const alerte = await importerAvec({ mises_en_service_non_reprises: ['Arceau'] });

    expect(alerte).toHaveTextContent('Date(s) de mise en service non reprise(s) pour : Arceau');
    expect(alerte).toHaveTextContent("vérifiez-la depuis la fiche de l'appareil, sur les deux postes.");
  });

  it("import_numeroSerieEnDouble_afficheAlerteAvecLesAppareils", async () => {
    const alerte = await importerAvec({ appareils_numero_serie_en_double: ['Arceau', 'Scope'] });

    expect(alerte).toHaveTextContent('Appareil(s) non importé(s), numéro de série déjà attribué : Arceau, Scope');
    expect(alerte).toHaveTextContent('un numéro de série est unique sur tout le poste');
  });

  it("import_miseEnServiceInvalide_alerteMentionneLaDateInvalide", async () => {
    const alerte = await importerAvec({ mises_en_service_non_reprises: ['Arceau (Bloc 1)', 'Arceau (Bloc 2)'] });

    expect(alerte).toHaveTextContent('Date(s) de mise en service non reprise(s) pour : Arceau (Bloc 1), Arceau (Bloc 2)');
    expect(alerte).toHaveTextContent('ou invalide (dans le futur ou avant 1950)');
  });

  it("import_grilleNonRattachee_afficheAlerteAvecLesGrilles", async () => {
    const alerte = await importerAvec({ grilles_non_rattachees: ['Arceau (Bloc A) — VT interne du 02/11/2026'] });

    expect(alerte).toHaveTextContent('Grille(s) de vérification technique interne non importée(s) : Arceau (Bloc A) — VT interne du 02/11/2026');
    expect(alerte).toHaveTextContent("n'a été écrite sur aucune autre vérification");
  });

  it("import_verificationAVerifier_expliqueQueLesTextesDeLAutrePosteSontAjoutesAuxObservations", async () => {
    const alerte = await importerAvec({ verifications_a_verifier: ['Arceau — vérification annuelle interne — 02/11/2026'] });

    expect(alerte).toHaveTextContent("ceux de l'autre poste ajoutés à la suite des observations");
  });

  it("n'affiche aucune alerte sans ligne orpheline ni date non reprise", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 1, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
          lignes_orphelines: 0, appareils_hors_limites: [], dates_non_reprises: [], numeros_dosimetrie_non_repris: [],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    expect(await screen.findByText('1 travailleur(s) importé(s)')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it("annonce les habilitations mises à jour par des dates plus récentes", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 2,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    expect(await screen.findByText('2 habilitation(s) mise(s) à jour (dates plus récentes reprises du fichier)')).toBeInTheDocument();
  });

  it("signale les contrôles externes planifiés en double", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 4,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: ['Scanner A — 15/01/2026'], controles_a_verifier: [],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Contrôle(s) externe(s) en double : Scanner A — 15/01/2026');
    expect(alerte).toHaveTextContent('supprimez-le depuis la fiche de l');
  });

  it("signale les contrôles dont la réalisation du fichier n'a pas pu être reportée", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 1,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [],
          controles_a_verifier: ['Scanner A — contrôle partiel interne — 15/04/2026'],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Contrôle(s) à vérifier : Scanner A — contrôle partiel interne — 15/04/2026');
    expect(alerte).toHaveTextContent("saisissez sa réalisation depuis la fiche de l");
  });

  it("signale une vérification modifiée sur l'autre poste, date la plus ancienne retenue", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
          verifications_a_verifier: ['Scanner A — vérification annuelle interne — 20/11/2026'],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Vérification(s) à vérifier : Scanner A — vérification annuelle interne — 20/11/2026');
    expect(alerte).toHaveTextContent('Cette vérification a été modifiée');
    expect(alerte).toHaveTextContent('La plus ancienne date valide a été retenue');
    expect(alerte).toHaveTextContent("l'import ne change jamais le type");
    expect(alerte).toHaveTextContent("les textes absents ont été complétés. Si un texte est contradictoire, ceux de cette base sont gardés et ceux de l'autre poste ajoutés");
    expect(alerte).toHaveTextContent('sur les deux postes');
  });

  it("signale au pluriel plusieurs vérifications modifiées sur l'autre poste", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return {
          travailleurs_added: 0, appareils_added: 0, habilitations_added: 0, habilitations_mises_a_jour: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [],
          verifications_a_verifier: ['Scanner A — vérification annuelle interne — 20/11/2026', 'Scanner B — vérification annuelle interne — 01/03/2026'],
        };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    const alerte = await screen.findByRole('alert');
    expect(alerte).toHaveTextContent('Vérification(s) à vérifier : Scanner A — vérification annuelle interne — 20/11/2026, Scanner B — vérification annuelle interne — 01/03/2026');
    expect(alerte).toHaveTextContent('Ces vérifications ont été modifiées');
    expect(alerte).toHaveTextContent('Vérifiez-les');
  });

  it('import_formationsAjoutees_afficheLeCompteur (lot G)', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return { travailleurs_added: 0, appareils_added: 0, formations_added: 2, habilitations_added: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0 };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    expect(await screen.findByText('2 formation(s) aux appareils importée(s)')).toBeInTheDocument();
    expect(screen.queryByText(/compétence\(s\) importée\(s\)/)).not.toBeInTheDocument();
  });

  it('import_formationsRemplaceesEtNonImportees_afficheLesCompteurs (lot G)', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return { travailleurs_added: 0, appareils_added: 0, habilitations_added: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0, formations_remplacees: 3, formations_non_importees: 1 };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    expect(await screen.findByText('3 date(s) de formation aux appareils remplacée(s) par celle du fichier')).toBeInTheDocument();
    expect(screen.getByText(/1 formation\(s\) aux appareils non importée\(s\) : date absente, invalide ou future/)).toBeInTheDocument();
  });

  it('import_evaluationsEtDelais_afficheLesCompteurs (lot F, H11)', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_encrypted') {
        return { travailleurs_added: 0, appareils_added: 0, habilitations_added: 0,
          etablissements_added: 0, verifications_added: 0, controles_added: 0,
          evaluations_added: 2, evaluations_remplacees: 1, evaluations_non_importees: 1, delais_modifies: 3 };
      }
      return [];
    });
    const user = await openImport();
    await user.upload(screen.getByLabelText(/Fichier d'export/), new File(['PCREXP01xxxx'], 'export.pcrexp'));
    await user.type(screen.getByLabelText(/Code d'export/), 'AB3KD7XQ2M');
    await user.click(screen.getByRole('button', { name: 'Importer' }));

    expect(await screen.findByText('2 évaluation(s) des compétences importée(s)')).toBeInTheDocument();
    expect(screen.getByText('1 évaluation(s) des compétences remplacée(s) par la version du fichier')).toBeInTheDocument();
    expect(screen.getByText(/1 évaluation\(s\) des compétences non importée\(s\)/)).toBeInTheDocument();
    expect(screen.getByText("3 délai(s) d'alerte repris du fichier")).toBeInTheDocument();
  });
});
