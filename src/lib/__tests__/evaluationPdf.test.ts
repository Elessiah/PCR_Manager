import { describe, it, expect } from 'vitest';
import { buildGridPdf, latin1, versBase64, type GridPdfInput } from '../pdf/gridPdf';
import { buildEvaluationPdf, evaluationPdfInput } from '../pdf/evaluationPdf';
import { ITEMS_GRILLE } from '../evaluationGrille';
import type { Evaluation } from '../../types/domain';

const etab = { denomination: 'Clinique du Parc', adresse: '1 rue des Lilas', code_postal: '14000', ville: 'Caen' };
const travailleur = {
  nom: 'Durand',
  prenom: 'Alice',
  date_naissance: '1990-04-12',
  date_debut_activite: '2015-09-01',
  fonction: null,
};
const evaluation: Pick<Evaluation, 'date_evaluation' | 'items'> = {
  date_evaluation: '2026-03-04',
  items: [{ code: ITEMS_GRILLE[0].code, section: ITEMS_GRILLE[0].section, libelle: ITEMS_GRILLE[0].libelle, ordre: 1, cotation: 'E' }],
};

const enTexte = (octets: ArrayBuffer) => new TextDecoder('latin1').decode(octets);

const grille = (lignes: number): GridPdfInput => ({
  entete: { logo: null, ligne1: 'Établissement', ligne2: null },
  titre: ['Titre'],
  bloc: { titre: 'Bloc', champs: [['Nom', 'Durand']] },
  legende: '',
  colonnes: ['A', 'E', 'N', 'NV'],
  sections: [{ titre: 'Section', lignes: Array.from({ length: lignes }, (_, i) => ({ libelle: `Item ${i}`, coche: i % 4 })) }],
  validations: { titre: 'Validations', signataires: ['Travailleur', 'Formateur'] },
});

describe('latin1', () => {
  it('latin1_tiretsGuillemetsEtOe_remplaces', () => {
    expect(latin1('Poste — cœur “ok” l’œil…')).toBe('Poste - coeur "ok" l\'oeil...');
  });

  it('latin1_accentsLatin1_conserves', () => {
    expect(latin1('Évaluation à réaliser')).toBe('Évaluation à réaliser');
  });

  it('latin1_caractereHorsLatin1_pointInterrogation', () => {
    expect(latin1('Dose ≤ seuil')).toBe('Dose ? seuil');
  });

  it('latin1_tabulationEtControle_espaceOuSupprime', () => {
    expect(latin1('a\tb\u0007c')).toBe('a bc');
  });
});

describe('buildGridPdf', () => {
  it('buildGridPdf_grilleSimple_documentPdf', () => {
    const texte = enTexte(buildGridPdf(grille(3)));
    expect(texte.startsWith('%PDF-')).toBe(true);
  });

  it('buildGridPdf_grilleLongue_plusieursPages', () => {
    const texte = enTexte(buildGridPdf(grille(80)));
    expect(texte).toMatch(/\/Count [2-9]/);
  });

  it('buildGridPdf_valeursLonguesDansLeBloc_renvoiALaLigne_pasDeCoupure', () => {
    const longue = 'Salle de radiologie interventionnelle - bloc operatoire 2 - aile nord - niveau 3 - '.repeat(2);
    const champs: [string, string][] = Array.from({ length: 12 }, (_, i) => [`Champ ${i}`, longue] as [string, string]);
    const base = grille(1);
    const court = enTexte(buildGridPdf({ ...base, bloc: { titre: 'Bloc', champs: champs.map(([l]) => [l, 'Court'] as [string, string]) } }));
    const long = enTexte(buildGridPdf({ ...base, bloc: { titre: 'Bloc', champs } }));
    expect(long.startsWith('%PDF-')).toBe(true);
    // Les lignes plus hautes débordent sur davantage de pages que les mêmes champs courts.
    const pages = (t: string) => Number(/\/Count (\d+)/.exec(t)?.[1] ?? 0);
    expect(pages(long)).toBeGreaterThanOrEqual(pages(court));
    expect(long.length).toBeGreaterThan(court.length);
  });

  it('buildGridPdf_logoIllisible_pdfQuandMeme', () => {
    const input = { ...grille(2), entete: { logo: { mime: 'image/png' as const, base64: 'AAAA' }, ligne1: 'X', ligne2: null } };
    expect(enTexte(buildGridPdf(input)).startsWith('%PDF-')).toBe(true);
  });
});

describe('versBase64', () => {
  it('versBase64_octets_decodableALidentique', () => {
    const octets = new Uint8Array([0, 37, 80, 68, 70, 255]);
    expect(Array.from(atob(versBase64(octets.buffer)), (c) => c.charCodeAt(0))).toEqual([0, 37, 80, 68, 70, 255]);
  });
});

describe('evaluationPdfInput', () => {
  it('evaluationPdfInput_etablissementComplet_enteteDenominationEtAdresse', () => {
    const input = evaluationPdfInput(etab, null, travailleur, evaluation);
    expect(input.entete).toEqual({ logo: null, ligne1: 'Clinique du Parc', ligne2: '1 rue des Lilas, 14000 Caen' });
  });

  it('evaluationPdfInput_sansAdresse_ligne2Nulle', () => {
    const input = evaluationPdfInput({ denomination: 'Clinique', adresse: null, code_postal: null, ville: null }, null, travailleur, evaluation);
    expect(input.entete.ligne2).toBeNull();
  });

  it('evaluationPdfInput_etablissementAbsent_ligne1ParDefaut', () => {
    expect(evaluationPdfInput(null, null, travailleur, evaluation).entete.ligne1).toBe('Établissement');
  });

  it('evaluationPdfInput_logoFourni_reprisDansLEntete', () => {
    const logo = { mime: 'image/png' as const, base64: 'iVBORw0KGgo=' };
    expect(evaluationPdfInput(etab, logo, travailleur, evaluation).entete.logo).toBe(logo);
  });

  it('evaluationPdfInput_sansFonction_titreSansSuffixe', () => {
    expect(evaluationPdfInput(etab, null, travailleur, evaluation).titre).toEqual(["Certificat d'habilitation au poste de travail"]);
  });

  it('evaluationPdfInput_avecFonction_titreSuffixeParLaFonction', () => {
    const input = evaluationPdfInput(etab, null, { ...travailleur, fonction: 'Manipulateur' }, evaluation);
    expect(input.titre[0]).toMatch(/^Certificat d'habilitation au poste de travail — \S/);
  });

  it('evaluationPdfInput_travailleur_champsSansSecuriteSocialeDatesJJMMAAAA', () => {
    const champs = evaluationPdfInput(etab, null, travailleur, evaluation).bloc.champs;
    expect(champs).toEqual([
      ['Nom', 'Durand'],
      ['Prénom', 'Alice'],
      ['Date de naissance', '12/04/1990'],
      ["Date de début d'activité", '01/09/2015'],
      ['Fonction', ''],
      ["Date de l'évaluation", '04/03/2026'],
    ]);
  });

  it('evaluationPdfInput_cotations_colonneCocheeOuNulle', () => {
    const lignes = evaluationPdfInput(etab, null, travailleur, evaluation).sections.flatMap((s) => s.lignes);
    expect(lignes).toHaveLength(14);
    expect(lignes[0]).toEqual({ libelle: ITEMS_GRILLE[0].libelle, coche: 1 });
    expect(lignes[1].coche).toBeNull();
  });

  it('evaluationPdfInput_validations_troisSignataires', () => {
    expect(evaluationPdfInput(etab, null, travailleur, evaluation).validations.signataires)
      .toEqual(['Travailleur', 'Formateur', 'Cardiologue référent']);
  });

  it('buildEvaluationPdf_evaluation_documentPdf', () => {
    expect(enTexte(buildEvaluationPdf(etab, null, travailleur, evaluation)).startsWith('%PDF-')).toBe(true);
  });
});
