// Étape « Établissements » de l'import (décision utilisateur du 08/12/2026).
import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { render } from '@testing-library/react';
import { renderWithProviders, screen, within } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Dashboard from '../Dashboard';
import { ImportRattachementEtablissements, erreursRattachement, rattachements } from '../ImportRattachementEtablissements';
import { RATTACHEMENT_INVALIDE, messageAnalysePerimee } from '../dataTransfer';
import type { EtablissementARattacher, EtablissementPoste } from '../../../types/domain';

const poste: EtablissementPoste[] = [{ id: 1, denomination: 'Clinique Locale' }, { id: 4, denomination: 'Cabinet Nord' }];
const ligne = (l: number, denomination: string, extra: Partial<EtablissementARattacher> = {}): EtablissementARattacher =>
  ({ ligne: l, denomination, siret: null, meme_siret: null, meme_nom: null, ...extra });

describe('erreursRattachement / rattachements', () => {
  it('sansChoix_erreurSurChaqueLigne', () => {
    const e = erreursRattachement([ligne(0, 'A'), ligne(2, 'B')], poste, {});
    expect(Object.keys(e)).toEqual(['0', '2']);
    expect(e[0]).toMatch(/Fusionner dans/);
  });

  it('creation_nomVideOuPrisRefuse_casseEtEspacesIgnores', () => {
    const e = erreursRattachement([ligne(0, 'A'), ligne(1, 'B')], poste, {
      0: { action: 'creer', cible: null, nom: '   ' },
      1: { action: 'creer', cible: null, nom: '  clinique   LOCALE ' },
    });
    expect(e[0]).toMatch(/Saisissez la dénomination/);
    expect(e[1]).toMatch(/s'appelle déjà « clinique {3}LOCALE »/);
  });

  it('creation_deuxLignesMemeNom_secondeRefusee', () => {
    const e = erreursRattachement([ligne(0, 'A'), ligne(1, 'B')], poste, {
      0: { action: 'creer', cible: null, nom: 'Site Sud' },
      1: { action: 'creer', cible: null, nom: 'site sud' },
    });
    expect(e[0]).toBeUndefined();
    expect(e[1]).toMatch(/s'appelle déjà/);
  });

  it('fusion_cibleInconnueRefusee', () => {
    expect(erreursRattachement([ligne(0, 'A')], poste, { 0: { action: 'fusionner', cible: 99, nom: 'A' } })[0]).toMatch(/Choisissez l'établissement/);
  });

  it('rattachements_fusionEtCreationEnvoyes', () => {
    expect(rattachements([ligne(0, 'A'), ligne(3, 'B')], {
      0: { action: 'fusionner', cible: 4, nom: 'A' },
      3: { action: 'creer', cible: 1, nom: '  Site Sud ' },
    })).toEqual([{ ligne: 0, fusionnerDans: 4 }, { ligne: 3, denomination: 'Site Sud' }]);
  });

  it('messageAnalysePerimee_choixPerimes_retourAuFormulaire', () => {
    expect(messageAnalysePerimee(RATTACHEMENT_INVALIDE)).toBe(RATTACHEMENT_INVALIDE);
    const pris = "Import interrompu, aucune donnée n'a été modifiée : un autre établissement s'appelle déjà « X ». Choisissez une dénomination différente (ex. ajoutez la ville).";
    expect(messageAnalysePerimee(pris)).toBe(pris);
  });
});

describe('ImportRattachementEtablissements', () => {
  const afficher = (aRattacher = [ligne(0, 'Autre Société', { siret: '12345678900015', meme_siret: 4 })]) => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(<ImportRattachementEtablissements aRattacher={aRattacher} poste={poste} loading={false} error="" onConfirm={onConfirm} onCancel={onCancel} />);
    return { onConfirm, onCancel, user: userEvent.setup() };
  };

  it('aucunChoixParDefaut_continuerRefuseAvecMessage', async () => {
    const { onConfirm, user } = afficher();
    expect(screen.getByRole('radio', { name: 'Fusionner dans' })).not.toBeChecked();
    expect(screen.getByRole('radio', { name: 'Créer une nouvelle entreprise' })).not.toBeChecked();
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(onConfirm).not.toHaveBeenCalled();
    expect(screen.getByText(/Choisissez « Fusionner dans »/)).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Fusionner dans' })).toHaveFocus();
  });

  it('indiqueLeMemeSiretEtProposeCetEtablissement', async () => {
    const { onConfirm, user } = afficher();
    expect(screen.getByText(/Même SIRET que « Cabinet Nord »/)).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Fusionner dans' }));
    expect(screen.getByRole('combobox')).toHaveValue('4');
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ ligne: 0, fusionnerDans: 4 }]);
  });

  it('fusionDansUnAutreEtablissementChoisiAuClavier', async () => {
    const { onConfirm, user } = afficher();
    await user.click(screen.getByRole('radio', { name: 'Fusionner dans' }));
    await user.selectOptions(screen.getByRole('combobox'), '1');
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ ligne: 0, fusionnerDans: 1 }]);
  });

  it('creation_nomPreRempliModifiable', async () => {
    const { onConfirm, user } = afficher();
    await user.click(screen.getByRole('radio', { name: 'Créer une nouvelle entreprise' }));
    const nom = screen.getByRole('textbox');
    expect(nom).toHaveValue('Autre Société');
    await user.clear(nom);
    await user.type(nom, 'Autre Société Lyon');
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ ligne: 0, denomination: 'Autre Société Lyon' }]);
  });

  it('annuler_appelleOnCancel', async () => {
    const { onConfirm, onCancel, user } = afficher();
    await user.click(screen.getByRole('button', { name: "Annuler l'import" }));
    expect(onCancel).toHaveBeenCalled();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('plusieursLignes_unFieldsetParEtablissement', () => {
    afficher([ligne(0, 'A'), ligne(1, 'B')]);
    expect(screen.getByText('Établissements à placer')).toBeInTheDocument();
    expect(within(screen.getByTestId('rattachement-1')).getByText('« B »')).toBeInTheDocument();
  });
});

describe('Dashboard — import : établissements à placer', () => {
  const resultat = {
    travailleurs_added: 2, appareils_added: 0, habilitations_added: 0,
    etablissements_added: 1, etablissement_champs_modifies: 0, verifications_added: 0, controles_added: 0,
  };
  const aPlacer = {
    conflits_etablissement: [],
    appariement_etablissements: ['a-decider'],
    rattachements_requis: true,
    etablissements_a_rattacher: [ligne(0, 'Autre Société')],
    etablissements_poste: [{ id: 1, denomination: 'Clinique Locale' }],
  };
  const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);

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

  it('nomInconnu_etapeAfficheeRienImporte', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === 'data_import_analyser' ? aPlacer : cmd === 'data_import_encrypted' ? resultat : []));
    await lancerImport();
    expect(await screen.findByTestId('import-rattachement')).toBeInTheDocument();
    expect(calls('data_import_encrypted')).toHaveLength(0);
  });

  it('creer_nouvelleAnalyseAvecLesChoixPuisImportAvecLesMemesChoix', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'data_import_analyser') {
        const r = (args as { rattachements: unknown }).rattachements;
        return r ? { conflits_etablissement: [], appariement_etablissements: ['nouveau'], rattachements_requis: false } : aPlacer;
      }
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('radio', { name: 'Créer une nouvelle entreprise' }));
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((calls('data_import_analyser')[1][1] as { rattachements: unknown }).rattachements).toEqual([{ ligne: 0, denomination: 'Autre Société' }]);
    const envoi = calls('data_import_encrypted')[0][1] as { rattachements: unknown; appariementVu: unknown };
    expect(envoi.rattachements).toEqual([{ ligne: 0, denomination: 'Autre Société' }]);
    expect(envoi.appariementVu).toEqual(['nouveau']);
  });

  it('fusion_puisEtapeDesDifferences_choixTransmisALaConfirmation', async () => {
    const conflits = [{
      etablissement_id: 1, denomination: 'Clinique Locale',
      champs: [{ champ: 'ville', libelle: 'Ville', est_date: false, groupe: null, valeur_actuelle: 'Paris', valeur_importee: 'Lyon' }],
    }];
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'data_import_analyser') {
        return (args as { rattachements: unknown }).rattachements
          ? { conflits_etablissement: conflits, appariement_etablissements: ['existant:1:[]'], rattachements_requis: false }
          : aPlacer;
      }
      if (cmd === 'data_import_encrypted') return resultat;
      return [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('radio', { name: 'Fusionner dans' }));
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(await screen.findByTestId('import-conflits')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(await screen.findByText(/Import réussi/)).toBeInTheDocument();
    expect((calls('data_import_encrypted')[0][1] as { rattachements: unknown }).rattachements).toEqual([{ ligne: 0, fusionnerDans: 1 }]);
  });

  it('annuler_rienImporteEtMessage', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === 'data_import_analyser' ? aPlacer : []));
    const user = await lancerImport();
    await user.click(await screen.findByRole('button', { name: "Annuler l'import" }));
    expect(screen.getByTestId('import-annule')).toHaveTextContent("aucune donnée n'a été modifiée");
    expect(screen.queryByTestId('import-rattachement')).not.toBeInTheDocument();
    expect(calls('data_import_encrypted')).toHaveLength(0);
  });

  it('nomPrisALaNouvelleAnalyse_etapeConserveeAvecMessage', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'data_import_analyser' && (args as { rattachements: unknown }).rattachements) {
        throw "Import interrompu, aucune donnée n'a été modifiée : un autre établissement s'appelle déjà « Autre Société ». Choisissez une dénomination différente (ex. ajoutez la ville).";
      }
      return cmd === 'data_import_analyser' ? aPlacer : [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('radio', { name: 'Créer une nouvelle entreprise' }));
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(await screen.findByText(/s'appelle déjà « Autre Société »/)).toBeInTheDocument();
    expect(screen.getByTestId('import-rattachement')).toBeInTheDocument();
  });

  it('etablissementChoisiSupprime_retourAuFormulaire', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'data_import_analyser' && (args as { rattachements: unknown }).rattachements) throw RATTACHEMENT_INVALIDE;
      return cmd === 'data_import_analyser' ? aPlacer : [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('radio', { name: 'Fusionner dans' }));
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(await screen.findByText(/ne correspondent plus au fichier/)).toBeInTheDocument();
    expect(screen.queryByTestId('import-rattachement')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Fichier d'export/)).toBeInTheDocument();
  });

  it('posteModifieEntreTemps_etapeReproposeeAJour', async () => {
    let n = 0;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'data_import_analyser') {
        n += 1;
        return n === 1 ? aPlacer : { ...aPlacer, etablissements_poste: [{ id: 1, denomination: 'Clinique Locale' }, { id: 2, denomination: 'Site Neuf' }] };
      }
      return [];
    });
    const user = await lancerImport();
    await user.click(await screen.findByRole('radio', { name: 'Fusionner dans' }));
    await user.click(screen.getByRole('button', { name: "Continuer l'import" }));
    expect(await screen.findByText(/ont changé : vérifiez vos choix/)).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Site Neuf' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Fusionner dans' })).toBeChecked();
    expect(calls('data_import_encrypted')).toHaveLength(0);
  });
});
