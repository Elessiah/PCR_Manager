import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { AffectationFormation, AFormer, FormationAppareil, HabilitationStatus } from '../../types/domain';

// Formation aux appareils (lot G), parité avec formation.rs. Le store du mock est partagé par
// le fichier : chaque test crée ses propres travailleurs et appareils.

const DATE = '2025-03-10';

async function creerTravailleur(nom: string): Promise<number> {
  return devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom, prenom: 'Test' });
}

async function creerAppareil(designation: string): Promise<number> {
  return devMockInvoke<number>('appareil_create', { etablissementId: 1, designation, utilisationPartagee: 0 });
}

const formationsDe = (travailleurId: number) =>
  devMockInvoke<FormationAppareil[]>('formation_list_for_travailleur', { travailleurId });

describe('dev mock — formation_set', () => {
  it('formationSet_appareilNonAssigne_assigneEtEnregistreLaDate', async () => {
    const t = await creerTravailleur('Assigne');
    const a = await creerAppareil('Arceau assigné');

    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    expect(await devMockInvoke<number[]>('travailleur_appareil_list', { travailleurId: t })).toEqual([a]);
    expect(await formationsDe(t)).toEqual([{ travailleur_id: t, appareil_id: a, date_formation: DATE }]);
  });

  it('formationSet_dateExistante_remplaceLaDate', async () => {
    const t = await creerTravailleur('Remplace');
    const a = await creerAppareil('Arceau remplacé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: '2024-01-01' });

    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    expect(await formationsDe(t)).toEqual([{ travailleur_id: t, appareil_id: a, date_formation: DATE }]);
  });

  it('formationSet_appareilInconnu_refuseSansRienEnregistrer', async () => {
    const t = await creerTravailleur('AppareilInconnu');

    await expect(devMockInvoke('formation_set', { travailleurIds: [t], appareilId: 999_001, dateFormation: DATE }))
      .rejects.toMatch(/l'appareil n'existe plus/);
    expect(await formationsDe(t)).toEqual([]);
  });

  it('formationSet_unTravailleurInconnu_toutOuRien', async () => {
    const t = await creerTravailleur('ToutOuRien');
    const a = await creerAppareil('Arceau tout ou rien');

    await expect(devMockInvoke('formation_set', { travailleurIds: [t, 999_002], appareilId: a, dateFormation: DATE }))
      .rejects.toMatch(/un travailleur sélectionné n'existe plus/);
    expect(await formationsDe(t)).toEqual([]);
    expect(await devMockInvoke<number[]>('travailleur_appareil_list', { travailleurId: t })).toEqual([]);
  });

  it('formationSet_idsEnDouble_uneSeuleLigne', async () => {
    const t = await creerTravailleur('Doublon');
    const a = await creerAppareil('Arceau doublon');

    await devMockInvoke('formation_set', { travailleurIds: [t, t], appareilId: a, dateFormation: DATE });

    expect(await formationsDe(t)).toHaveLength(1);
  });
});

describe('dev mock — formation_delete', () => {
  it('formationDelete_existante_supprimeEtRepasseAFormer', async () => {
    const t = await creerTravailleur('Efface');
    const a = await creerAppareil('Arceau effacé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    await devMockInvoke('formation_delete', { travailleurId: t, appareilId: a });

    expect(await formationsDe(t)).toEqual([]);
    expect(await devMockInvoke<AFormer[]>('formation_a_former')).toContainEqual({ travailleur_id: t, appareil_id: a });
  });

  it('formationDelete_inexistante_refuse', async () => {
    const t = await creerTravailleur('EffaceAbsente');
    const a = await creerAppareil('Arceau sans formation');

    await expect(devMockInvoke('formation_delete', { travailleurId: t, appareilId: a }))
      .rejects.toMatch(/^Impossible d'effacer la formation : cette formation n'existe plus/);
  });
});

describe('dev mock — listes et compteur', () => {
  it('formationListForAppareil_affectesAvecEtSansDate_dateNullPourAFormer', async () => {
    const forme = await creerTravailleur('ListeForme');
    const aFormer = await creerTravailleur('ListeAFormer');
    const a = await creerAppareil('Arceau liste');
    await devMockInvoke('formation_set', { travailleurIds: [forme], appareilId: a, dateFormation: DATE });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: aFormer, appareilId: a });

    const liste = await devMockInvoke<AffectationFormation[]>('formation_list_for_appareil', { appareilId: a });

    expect(liste).toEqual([
      { travailleur_id: forme, date_formation: DATE, affecte: true },
      { travailleur_id: aFormer, date_formation: null, affecte: true },
    ]);
  });

  it('formationListForTravailleur_appareilRetire_dateConservee', async () => {
    const t = await creerTravailleur('Retire');
    const a = await creerAppareil('Arceau retiré');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    await devMockInvoke('travailleur_appareil_remove', { travailleurId: t, appareilId: a });

    expect(await formationsDe(t)).toEqual([{ travailleur_id: t, appareil_id: a, date_formation: DATE }]);
    expect(await devMockInvoke<AffectationFormation[]>('formation_list_for_appareil', { appareilId: a })).toEqual([
      { travailleur_id: t, date_formation: DATE, affecte: false },
    ]);
  });

  it('formationAFormer_seulementAffectesSansDate', async () => {
    const t = await creerTravailleur('AFormer');
    const forme = await creerAppareil('Arceau formé');
    const nonForme = await creerAppareil('Arceau non formé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: forme, dateFormation: DATE });
    await devMockInvoke('travailleur_appareil_add', { travailleurId: t, appareilId: nonForme });

    const liste = await devMockInvoke<AFormer[]>('formation_a_former');

    expect(liste.filter(f => f.travailleur_id === t)).toEqual([{ travailleur_id: t, appareil_id: nonForme }]);
  });

  it('formationCountForAppareil_compteLesFormationsDeLAppareil', async () => {
    const t1 = await creerTravailleur('Compte1');
    const t2 = await creerTravailleur('Compte2');
    const a = await creerAppareil('Arceau compté');
    await devMockInvoke('formation_set', { travailleurIds: [t1, t2], appareilId: a, dateFormation: DATE });

    expect(await devMockInvoke<number>('formation_count_for_appareil', { appareilId: a })).toBe(2);
  });
});

describe('dev mock — suppressions en cascade et statut', () => {
  it('appareilDelete_supprimeSesFormations', async () => {
    const t = await creerTravailleur('CascadeAppareil');
    const a = await creerAppareil('Arceau supprimé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    await devMockInvoke('appareil_delete', { id: a });

    expect(await devMockInvoke<number>('formation_count_for_appareil', { appareilId: a })).toBe(0);
    expect(await formationsDe(t)).toEqual([]);
  });

  it('travailleurDelete_supprimeSesFormations', async () => {
    const t = await creerTravailleur('CascadeTravailleur');
    const a = await creerAppareil('Arceau du supprimé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    await devMockInvoke('travailleur_delete', { id: t });

    expect(await devMockInvoke<number>('formation_count_for_appareil', { appareilId: a })).toBe(0);
  });

  it('habilitationCompute_appareilSansDate_formationsOkFaux', async () => {
    const t = await creerTravailleur('StatutAFormer');
    const a = await creerAppareil('Arceau statut');
    await devMockInvoke('travailleur_appareil_add', { travailleurId: t, appareilId: a });

    const statut = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: t });

    expect(statut.details.formations_ok).toBe(false);
  });

  it('habilitationCompute_dateSaisie_formationsOkVrai', async () => {
    const t = await creerTravailleur('StatutForme');
    const a = await creerAppareil('Arceau statut formé');
    await devMockInvoke('formation_set', { travailleurIds: [t], appareilId: a, dateFormation: DATE });

    const statut = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: t });

    expect(statut.details.formations_ok).toBe(true);
  });
});

describe('dev mock — revue sécurité cycle 1 (parité Rust)', () => {
  it('formationSet_idsNonPositifs_refuse', async () => {
    const t = await creerTravailleur('IdsNonPositifs');
    const a = await creerAppareil('Arceau ids');

    await expect(devMockInvoke('formation_set', { travailleurIds: [0], appareilId: a, dateFormation: DATE }))
      .rejects.toMatch(/un travailleur sélectionné n'existe plus/);
    await expect(devMockInvoke('formation_set', { travailleurIds: [t], appareilId: -1, dateFormation: DATE }))
      .rejects.toMatch(/l'appareil n'existe plus/);
    expect(await formationsDe(t)).toEqual([]);
  });

  it('appareilDelete_dejaSupprime_refuse', async () => {
    const a = await creerAppareil('Arceau supprimé deux fois');
    await devMockInvoke('appareil_delete', { id: a });

    await expect(devMockInvoke('appareil_delete', { id: a })).rejects.toMatch(/il n'existe plus/);
  });

  it('travailleurDelete_dejaSupprime_refuse', async () => {
    const t = await creerTravailleur('SupprimeDeuxFois');
    await devMockInvoke('travailleur_delete', { id: t });

    await expect(devMockInvoke('travailleur_delete', { id: t })).rejects.toMatch(/il n'existe plus/);
  });
});
