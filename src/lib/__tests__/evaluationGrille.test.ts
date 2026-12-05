import { describe, it, expect } from 'vitest';
import {
  ITEMS_GRILLE,
  SECTIONS,
  cotationsParCode,
  nomFichierPdf,
  resultatDerniere,
  resultatEvaluation,
} from '../evaluationGrille';
import { competenceActions, formationActions, libelleAFormer } from '../evaluationActions';
import type { EvaluationResume, HabilitationDetails } from '../../types/domain';

const details = (overrides: Partial<HabilitationDetails> = {}): HabilitationDetails => ({
  formation_rp_ok: true,
  formation_rp_patients_ok: true,
  dosimetries_ok: true,
  competences_ok: true,
  visite_med_ok: true,
  evaluation_ok: true,
  formations_ok: true,
  ...overrides,
});

const resume = (nonAcquis: string[]): EvaluationResume => ({
  travailleur_id: 1,
  evaluation_id: 1,
  date_evaluation: '2026-03-01',
  non_acquis: nonAcquis,
});

describe('evaluationGrille', () => {
  it('ITEMS_GRILLE_grilleFixe_quatorzeItemsTroisSectionsCodesUniques', () => {
    expect(ITEMS_GRILLE).toHaveLength(14);
    expect(new Set(ITEMS_GRILLE.map((i) => i.code)).size).toBe(14);
    expect(new Set(ITEMS_GRILLE.map((i) => i.section))).toEqual(new Set(SECTIONS));
  });

  it('resultatEvaluation_tousA_retourneHabilite', () => {
    expect(resultatEvaluation(ITEMS_GRILLE.map(() => ({ cotation: 'A' })))).toBe('Habilité au poste');
  });

  it('resultatEvaluation_unItemNonAcquis_singulier', () => {
    expect(resultatEvaluation([{ cotation: 'A' }, { cotation: 'E' }])).toBe('Non habilité au poste : 1 item à acquérir');
  });

  it('resultatEvaluation_ENetNV_comptesPluriel', () => {
    expect(resultatEvaluation([{ cotation: 'E' }, { cotation: 'N' }, { cotation: 'NV' }, { cotation: 'A' }]))
      .toBe('Non habilité au poste : 3 items à acquérir');
  });

  it('resultatDerniere_aucuneEvaluation_nonEvalue', () => {
    expect(resultatDerniere(undefined)).toBe('Non évalué');
  });

  it('resultatDerniere_aucunNonAcquis_habilite', () => {
    expect(resultatDerniere(resume([]))).toBe('Habilité au poste');
  });

  it('resultatDerniere_deuxNonAcquis_pluriel', () => {
    expect(resultatDerniere(resume(['a', 'b']))).toBe('Non habilité au poste : 2 items à acquérir');
  });

  it('cotationsParCode_evaluationAbsente_objetVide', () => {
    expect(cotationsParCode(undefined)).toEqual({});
  });

  it('cotationsParCode_items_indexeParCode', () => {
    const ev = { items: [{ code: 'epi', section: 'S', libelle: 'L', ordre: 3, cotation: 'E' as const }] };
    expect(cotationsParCode(ev)).toEqual({ epi: 'E' });
  });

  it('nomFichierPdf_accentsEspacesEtCasse_formatNOMPrenomDate', () => {
    expect(nomFichierPdf('Lefèvre Durand', ' élodie ', '2026-03-04')).toBe('Evaluation_LEFEVRE-DURAND_Elodie_2026-03-04.pdf');
  });

  it('nomFichierPdf_prenomVide_sansSegmentVide', () => {
    expect(nomFichierPdf('Martin', '', '2026-03-04')).toBe('Evaluation_MARTIN_2026-03-04.pdf');
  });
});

describe('competenceActions', () => {
  it('competenceActions_detailsAbsents_aucuneAction', () => {
    expect(competenceActions(undefined, undefined)).toEqual([]);
  });

  it('competenceActions_evaluationKoSansDerniere_nonEvalue', () => {
    expect(competenceActions(details({ evaluation_ok: false }), undefined))
      .toEqual([{ id: 'evaluation', libelle: 'Non évalué' }]);
  });

  it('competenceActions_evaluationKoAvecDerniere_evaluationACompleter', () => {
    expect(competenceActions(details({ evaluation_ok: false }), resume(['a'])))
      .toEqual([{ id: 'evaluation', libelle: 'Évaluation à compléter' }]);
  });

  it('competenceActions_formationsKo_aucuneActionCompetence', () => {
    // Lot G : la formation aux appareils a ses propres actions (formationActions).
    expect(competenceActions(details({ competences_ok: false, formations_ok: false }), resume([]))).toEqual([]);
  });

  it('competenceActions_dernieresNonLues_evaluationRequise', () => {
    // Revue données cycle 1 : sans les dernières évaluations, jamais « Non évalué ».
    expect(competenceActions(details({ evaluation_ok: false }), undefined, false))
      .toEqual([{ id: 'evaluation', libelle: 'Évaluation requise' }]);
  });

  it('competenceActions_dernieresNonLuesAvecDerniere_evaluationACompleter', () => {
    expect(competenceActions(details({ evaluation_ok: false }), resume(['a']), false))
      .toEqual([{ id: 'evaluation', libelle: 'Évaluation à compléter' }]);
  });

  it('competenceActions_toutOk_aucuneAction', () => {
    expect(competenceActions(details(), resume([]))).toEqual([]);
  });
});

describe('formationActions', () => {
  const designation = (id: number) => ({ 1: 'Arceau Siemens', 2: 'Scanner' } as Record<number, string>)[id];

  it('formationActions_listeAbsente_aucuneAction', () => {
    expect(formationActions(undefined, 1, designation)).toEqual([]);
  });

  it('formationActions_listeMalFormee_aucuneAction', () => {
    expect(formationActions({} as never, 1, designation)).toEqual([]);
  });

  it('formationActions_appareilsAFormer_uneActionParAppareilDuTravailleur', () => {
    const aFormer = [
      { travailleur_id: 1, appareil_id: 1 },
      { travailleur_id: 2, appareil_id: 1 },
      { travailleur_id: 1, appareil_id: 2 },
    ];
    expect(formationActions(aFormer, 1, designation)).toEqual([
      { id: 'formation-1', appareilId: 1, libelle: 'À former : Arceau Siemens' },
      { id: 'formation-2', appareilId: 2, libelle: 'À former : Scanner' },
    ]);
  });

  it('libelleAFormer_designationVide_libelleParDefaut', () => {
    expect(libelleAFormer('  ')).toBe('À former : (sans désignation)');
  });

  it('libelleAFormer_designationAbsente_libelleParDefaut', () => {
    expect(libelleAFormer(undefined)).toBe('À former : (sans désignation)');
  });
});
