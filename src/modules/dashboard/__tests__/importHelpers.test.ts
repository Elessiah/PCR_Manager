import { describe, it, expect } from 'vitest';
import { choixDelais, choixEvaluations, texteDelai } from '../ImportConflitsEtablissement';
import { DELAIS_MODIFIES, ETABLISSEMENT_MODIFIE, EVALUATIONS_MODIFIEES, messageAnalysePerimee } from '../dataTransfer';
import { verifierFichierLogo } from '../../etablissement/LogoSection';
import type { ConflitDelai, ConflitEvaluation } from '../../../types/domain';

const delai = (cle: string, actuelle: number | null, importee: number | null): ConflitDelai => ({
  cle,
  libelle: cle,
  valeur_actuelle: actuelle,
  valeur_importee: importee,
});

describe('choix des conflits de délais et d\'évaluations', () => {
  it('choixDelais_unDelaiRetenu_importeSeulementCeluiLaEtVoitTout', () => {
    const conflits = [delai('config:visite_med', 2, 3), delai('travailleur:1:delai_alerte_visite_med', null, 4)];

    expect(choixDelais(conflits, new Set(['config:visite_med']))).toEqual({
      delaisImportes: ['config:visite_med'],
      delaisVus: [
        { cle: 'config:visite_med', valeurActuelle: 2, valeurImportee: 3 },
        { cle: 'travailleur:1:delai_alerte_visite_med', valeurActuelle: null, valeurImportee: 4 },
      ],
    });
  });

  it('choixEvaluations_aucunRetenu_gardeCePosteEtVoitTout', () => {
    const conflits: ConflitEvaluation[] = [{
      cle: 'e1', travailleur: 'Alice Durand', date_evaluation: '2026-01-05',
      resume_actuel: 'Habilité au poste', resume_importe: 'Non évalué', empreinte_actuelle: 'a', empreinte_importee: 'b',
    }];

    expect(choixEvaluations(conflits, new Set())).toEqual({
      evaluationsImportees: [],
      evaluationsVues: [{ cle: 'e1', empreinteActuelle: 'a', empreinteImportee: 'b' }],
    });
  });

  it('texteDelai_null_delaiParDefaut', () => {
    expect(texteDelai(null)).toBe('délai par défaut');
  });

  it('texteDelai_nombre_enMois', () => {
    expect(texteDelai(3)).toBe('3 mois');
  });
});

describe('messageAnalysePerimee', () => {
  it('messageAnalysePerimee_etablissementModifie_messageEtablissement', () => {
    expect(messageAnalysePerimee(ETABLISSEMENT_MODIFIE)).toBe(ETABLISSEMENT_MODIFIE);
  });

  it('messageAnalysePerimee_delaisModifies_messageDelais', () => {
    expect(messageAnalysePerimee(new Error(DELAIS_MODIFIES))).toBe(DELAIS_MODIFIES);
  });

  it('messageAnalysePerimee_evaluationsModifiees_messageEvaluations', () => {
    expect(messageAnalysePerimee(EVALUATIONS_MODIFIEES)).toBe(EVALUATIONS_MODIFIEES);
  });

  it('messageAnalysePerimee_autreErreur_null', () => {
    expect(messageAnalysePerimee('Code incorrect')).toBeNull();
  });
});

describe('verifierFichierLogo', () => {
  const fichier = (name: string, type: string, size: number) => ({ name, type, size });

  it('verifierFichierLogo_png_accepte', () => {
    expect(verifierFichierLogo(fichier('logo.png', 'image/png', 1000))).toBeNull();
  });

  it('verifierFichierLogo_jpegReconnuParExtension_accepte', () => {
    expect(verifierFichierLogo(fichier('LOGO.JPG', '', 1000))).toBeNull();
  });

  it('verifierFichierLogo_autreType_refuse', () => {
    expect(verifierFichierLogo(fichier('logo.gif', 'image/gif', 1000))).toBe('Le logo doit être une image PNG ou JPEG. Choisissez un autre fichier.');
  });

  it('verifierFichierLogo_exactement512Ko_accepte', () => {
    expect(verifierFichierLogo(fichier('logo.png', 'image/png', 512 * 1024))).toBeNull();
  });

  it('verifierFichierLogo_512KoPlusUnOctet_refuse', () => {
    expect(verifierFichierLogo(fichier('logo.png', 'image/png', 512 * 1024 + 1))).toBe('Le logo est trop volumineux (512 Ko au plus). Choisissez une image plus légère.');
  });

  it('verifierFichierLogo_fichierVide_refuse', () => {
    expect(verifierFichierLogo(fichier('logo.png', 'image/png', 0))).toBe('Ce fichier est vide. Choisissez une image PNG ou JPEG.');
  });
});
