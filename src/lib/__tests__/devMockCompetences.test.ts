import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { AppareilCompetenceLink, CompetenceTravailleur, Evaluation, HabilitationStatus } from '../../types/domain';

// Le store du mock est partagé par le fichier : chaque test utilise ses propres identifiants.

describe('dev mock — validations et requis (parité backend)', () => {
  it('travailleur_delete supprime ses validations par appareil et ses évaluations (ON DELETE CASCADE)', async () => {
    const travailleur = await devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom: 'Supprime', prenom: 'Test' });
    await devMockInvoke('competence_set', { travailleurId: travailleur, appareilId: 1, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    await devMockInvoke('evaluation_create', { travailleurId: travailleur, dateEvaluation: '2026-01-15', items: [], brouillon: true });

    await devMockInvoke('travailleur_delete', { id: travailleur });

    expect(await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: travailleur })).toEqual([]);
    expect(await devMockInvoke<Evaluation[]>('evaluation_list_for_travailleur', { travailleurId: travailleur })).toEqual([]);
  });

  it('competence_ref_create et competence_ref_update refusent une compétence générale (lot F)', async () => {
    const msg = "Les compétences générales sont remplacées par l'évaluation des compétences";
    await expect(devMockInvoke('competence_ref_create', { libelle: 'Générale refusée F', ordre: 951, propreAppareil: 0, dureeValiditeMois: null, dureeAlerteMois: 3 }))
      .rejects.toContain(msg);
    await expect(devMockInvoke('competence_ref_update', { id: 1, libelle: 'Mise sous tension', ordre: 1, propreAppareil: 0, dureeValiditeMois: null, dureeAlerteMois: 3 }))
      .rejects.toContain(msg);
  });

});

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

  it('appareil_competence_remove conserve les validations du couple, plus exigées (décision C4, comme le backend)', async () => {
    await devMockInvoke('appareil_competence_add', { appareilId: 911, competenceRefId: 1 });
    await devMockInvoke('appareil_competence_add', { appareilId: 911, competenceRefId: 2 });
    await devMockInvoke('competence_set', { travailleurId: 811, appareilId: 911, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    await devMockInvoke('competence_set', { travailleurId: 811, appareilId: 911, competenceRefId: 2, dateValidation: '2026-01-15', validated: 1 });

    await devMockInvoke('appareil_competence_remove', { appareilId: 911, competenceRefId: 1 });

    const restantes = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: 811 });
    expect(restantes.map(c => [c.competence_ref_id, c.requis])).toEqual([[1, false], [2, false]]);
  });

  it('appareil_competence_update_links ajoute et retire en un appel, sans toucher aux autres couples', async () => {
    const retire = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Lien retiré', utilisationPartagee: 0 });
    const ajoute = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Lien ajouté', utilisationPartagee: 0 });
    await devMockInvoke('appareil_competence_add', { appareilId: retire, competenceRefId: 1 });
    await devMockInvoke('competence_set', { travailleurId: 851, appareilId: retire, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    await devMockInvoke('competence_set', { travailleurId: 851, appareilId: retire, competenceRefId: 2, dateValidation: '2026-01-15', validated: 1 });

    await devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [ajoute], retraits: [retire] });

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');
    expect(links.filter(l => l.appareil_id === retire || l.appareil_id === ajoute)).toEqual([{ appareil_id: ajoute, competence_ref_id: 1 }]);
    const restantes = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: 851 });
    expect(restantes.map(c => c.competence_ref_id)).toEqual([1, 2]);
  });

  it('appareil_competence_update_links recoche un appareil retiré : validation retrouvée telle quelle et de nouveau exigée', async () => {
    const appareil = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Recoché', utilisationPartagee: 0 });
    const travailleur = await devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom: 'Recoche', prenom: 'Test' });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: travailleur, appareilId: appareil });
    await devMockInvoke('appareil_competence_add', { appareilId: appareil, competenceRefId: 1 });
    await devMockInvoke('competence_set', { travailleurId: travailleur, appareilId: appareil, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    const avant = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: travailleur });

    await devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [], retraits: [appareil] });
    const retiree = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: travailleur });
    await devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [appareil], retraits: [] });
    const apres = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: travailleur });

    expect(retiree.map(c => c.requis)).toEqual([false]);
    expect(apres).toEqual(avant);
    expect(apres.map(c => c.requis)).toEqual([true]);
  });

  it('appareil_competence_update_links refuse un appareil inconnu sans appliquer les retraits (comme la transaction Rust)', async () => {
    const lie = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Lien conservé', utilisationPartagee: 0 });
    await devMockInvoke('appareil_competence_add', { appareilId: lie, competenceRefId: 1 });
    await devMockInvoke('competence_set', { travailleurId: 852, appareilId: lie, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });

    await expect(devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [999_999], retraits: [lie] }))
      .rejects.toContain("un appareil ou la compétence n'existe plus");

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');
    expect(links.filter(l => l.appareil_id === lie || l.appareil_id === 999_999)).toEqual([{ appareil_id: lie, competence_ref_id: 1 }]);
    const validations = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: 852 });
    expect(validations.map(c => c.appareil_id)).toEqual([lie]);
  });

  it('appareil_competence_update_links refuse une compétence inconnue', async () => {
    const appareil = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Compétence inconnue', utilisationPartagee: 0 });

    await expect(devMockInvoke('appareil_competence_update_links', { competenceRefId: 999_999, ajouts: [appareil], retraits: [] }))
      .rejects.toContain("un appareil ou la compétence n'existe plus");

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');
    expect(links.filter(l => l.appareil_id === appareil)).toEqual([]);
  });

  it('appareil_competence_update_links accepte une compétence inconnue sans ajout (comme Rust : les retraits ne suppriment rien)', async () => {
    const appareil = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Retrait seul', utilisationPartagee: 0 });
    await devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [appareil], retraits: [] });

    await expect(devMockInvoke('appareil_competence_update_links', { competenceRefId: 999_999, ajouts: [], retraits: [appareil] }))
      .resolves.toBeUndefined();

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');
    expect(links.filter(l => l.appareil_id === appareil).map(l => l.competence_ref_id)).toEqual([1]);
  });

  it('competence_get_for_travailleur indique si la validation est encore exigée (requis)', async () => {
    await devMockInvoke('travailleur_appareil_add', { travailleurId: 871, appareilId: 971 });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: 871, appareilId: 972 });
    await devMockInvoke('appareil_competence_add', { appareilId: 971, competenceRefId: 1 });
    await devMockInvoke('appareil_competence_add', { appareilId: 973, competenceRefId: 1 });
    for (const appareilId of [971, 972, 973]) {
      await devMockInvoke('competence_set', { travailleurId: 871, appareilId, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });
    }

    const res = await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId: 871 });

    expect(res.map(c => [c.appareil_id, c.requis])).toEqual([[971, true], [972, false], [973, false]]);
  });

  it('appareil_delete supprime aussi ses liens, validations et affectations (comme ON DELETE CASCADE)', async () => {
    const app = await devMockInvoke<{ id: number }>('appareil_create', { etablissementId: 1, designation: 'Cascade', utilisationPartagee: 0 });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: 841, appareilId: app.id });
    await devMockInvoke('appareil_competence_add', { appareilId: app.id, competenceRefId: 1 });
    await devMockInvoke('competence_set', { travailleurId: 841, appareilId: app.id, competenceRefId: 1, dateValidation: '2026-01-15', validated: 1 });

    await devMockInvoke('appareil_delete', { id: app.id });

    const links = await devMockInvoke<AppareilCompetenceLink[]>('appareil_competence_links');
    expect(links.filter(l => l.appareil_id === app.id)).toEqual([]);
    expect(await devMockInvoke('competence_get_for_travailleur', { travailleurId: 841 })).toEqual([]);
    expect(await devMockInvoke('travailleur_appareil_list', { travailleurId: 841 })).toEqual([]);
  });

});

describe('dev mock — péremption des compétences', () => {
  const creer = (libelle: string, propreAppareil: number, ordre: number) =>
    devMockInvoke<{ id: number }>('competence_ref_create', {
      libelle, ordre, description: null, propreAppareil, dureeValiditeMois: 12, dureeAlerteMois: 3,
    });

  const valider = (travailleurId: number, competenceRefId: number, dateValidation: string | null, validated: number) =>
    devMockInvoke('competence_set', { travailleurId, appareilId: 1, competenceRefId, dateValidation, validated });
  const lire = async (travailleurId: number) =>
    (await devMockInvoke<CompetenceTravailleur[]>('competence_get_for_travailleur', { travailleurId }))[0];

  it('competence_set calcule date_peremption depuis la durée de validité', async () => {
    const ref = await creer('Péremption mock A', 1, 941);
    await valider(841, ref.id, '2026-01-01', 1);

    const comp = await lire(841);

    expect(comp.date_peremption).toBe('2027-01-01');
    expect(comp.validated).toBe(1);
  });

  it('une validation périmée est renvoyée désactivée avec sa date conservée (comme le backend)', async () => {
    const ref = await creer('Péremption mock B', 1, 942);
    await valider(842, ref.id, '2020-01-01', 1);

    const comp = await lire(842);

    expect(comp.validated).toBe(0);
    expect(comp.date_peremption).toBe('2021-01-01');
  });

  it('invalider à la main remet date_peremption à null', async () => {
    const ref = await creer('Péremption mock C', 1, 943);
    await valider(843, ref.id, '2026-01-01', 1);
    await valider(843, ref.id, null, 0);

    const comp = await lire(843);

    expect(comp.date_peremption).toBeNull();
  });

  it('habilitation_compute considère une compétence par appareil périmée comme non validée', async () => {
    const ref = await creer('Péremption mock D', 1, 944);
    await devMockInvoke('travailleur_appareil_add', { travailleurId: 844, appareilId: 954 });
    await devMockInvoke('appareil_competence_add', { appareilId: 954, competenceRefId: ref.id });
    await devMockInvoke('habilitation_update', { travailleurId: 844 });
    await devMockInvoke('competence_set', { travailleurId: 844, appareilId: 954, competenceRefId: ref.id, dateValidation: '2020-01-01', validated: 1 });

    const status = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: 844 });

    expect(status.details.competences_ok).toBe(false);
  });

  it('competence_set refuse un statut hors 0/1 (valider_statut_competence)', async () => {
    const msg = 'Statut de compétence invalide : validée ou non validée attendu. Rechargez la page.';

    await expect(devMockInvoke('competence_set', { travailleurId: 881, appareilId: 1, competenceRefId: 1, dateValidation: null, validated: 2 }))
      .rejects.toContain(msg);
    await expect(devMockInvoke('competence_set', { travailleurId: 881, appareilId: 1, competenceRefId: 1, dateValidation: null, validated: -1 }))
      .rejects.toContain(msg);
  });

  it('appareil_competence_update_links refuse un identifiant non positif', async () => {
    await expect(devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [0], retraits: [] }))
      .rejects.toContain("Impossible d'enregistrer les appareils concernés : identifiant invalide. Rechargez la page.");
  });

  it('appareil_competence_update_links refuse un appareil à la fois ajouté et retiré', async () => {
    const appareil = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Ajout retrait S1', utilisationPartagee: 0 });

    await expect(devMockInvoke('appareil_competence_update_links', { competenceRefId: 1, ajouts: [appareil], retraits: [appareil] }))
      .rejects.toContain("Impossible d'enregistrer les appareils concernés : un même appareil est à la fois ajouté et retiré. Rechargez la page.");
  });

});
