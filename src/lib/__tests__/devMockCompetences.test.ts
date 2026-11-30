import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { AppareilCompetenceLink, CompetenceTravailleur, HabilitationStatus } from '../../types/domain';

// Le store du mock est partagé par le fichier : chaque test utilise ses propres identifiants.

describe('dev mock — compétences requises par appareil', () => {
  it('appareil_competence_links renvoie tous les liens, triés par compétence puis appareil', async () => {
    await devMockInvoke('appareil_competence_add', { appareilId: 902, competenceRefId: 2 });
    await devMockInvoke('appareil_competence_add', { appareilId: 901, competenceRefId: 2 });
    await devMockInvoke('appareil_competence_add', { appareilId: 902, competenceRefId: 1 });

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');

    expect(links.filter(l => l.appareil_id >= 901 && l.appareil_id <= 902)).toEqual([
      { appareil_id: 902, competence_ref_id: 1 },
      { appareil_id: 901, competence_ref_id: 2 },
      { appareil_id: 902, competence_ref_id: 2 },
    ]);
  });

  it('appareil_competence_remove supprime les validations de ce couple uniquement (comme le backend)', async () => {
    await devMockInvoke('appareil_competence_add', { appareilId: 911, competenceRefId: 1 });
    await devMockInvoke('appareil_competence_add', { appareilId: 911, competenceRefId: 2 });
    await devMockInvoke('competence_set', { travailleurId: 811, appareilId: 911, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    await devMockInvoke('competence_set', { travailleurId: 811, appareilId: 911, competenceRefId: 2, dateValidation: '2026-01-15', validated: 1 });

    await devMockInvoke('appareil_competence_remove', { appareilId: 911, competenceRefId: 1 });

    const restantes = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: 811 });
    expect(restantes.map(c => c.competence_ref_id)).toEqual([2]);
  });

  it('habilitation_compute ignore un lien appareil vers une compétence générale', async () => {
    const ref = await devMockInvoke<{ id: number }>('competence_ref_create', {
      libelle: 'Générale liée mock', ordre: 921, description: null, propreAppareil: 0, dureeValiditeMois: null, dureeAlerteMois: 0,
    });
    await devMockInvoke('competence_general_set', { travailleurId: 821, competenceRefId: ref.id, dateValidation: '2026-01-15', validated: 1 });
    await devMockInvoke('habilitation_update', { travailleurId: 821 });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: 821, appareilId: 931 });
    await devMockInvoke('appareil_competence_add', { appareilId: 931, competenceRefId: ref.id });

    const status = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: 821 });

    expect(status.details.competences_ok).toBe(true);
  });
});
