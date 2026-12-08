import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { Appareil, Etablissement, HabilitationConfig, Travailleur } from '../../types/domain';

// Lot T (plusieurs établissements) : parité du mock avec le Rust — chaque liste est filtrée sur
// l'établissement demandé, les délais d'alerte sont propres à chaque établissement et la
// suppression efface toutes ses données, et seulement elles.

async function creerEtab(nom: string): Promise<number> {
  return devMockInvoke<number>('etablissement_create', { denomination: nom });
}

describe('dev mock — plusieurs établissements', () => {
  it('listes_filtreesSurLEtablissementDemande', async () => {
    const b = await creerEtab('Clinique B (listes)');
    const tA = await devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom: 'DeA', prenom: 'X' });
    const tB = await devMockInvoke<number>('travailleur_create', { etablissementId: b, nom: 'DeB', prenom: 'X' });
    const aB = await devMockInvoke<number>('appareil_create', { etablissementId: b, designation: 'Arceau B', utilisationPartagee: 0 });

    const deA = await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: 1 });
    const deB = await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: b });
    expect(deA.map(t => t.id)).toContain(tA);
    expect(deA.map(t => t.id)).not.toContain(tB);
    expect(deB.map(t => t.id)).toEqual([tB]);
    expect((await devMockInvoke<Appareil[]>('appareil_list', { etablissementId: 1 })).map(x => x.id)).not.toContain(aB);
    expect((await devMockInvoke<Appareil[]>('appareil_list', { etablissementId: b })).map(x => x.id)).toEqual([aB]);
  });

  it('affectation_entreDeuxEtablissements_refusee', async () => {
    const b = await creerEtab('Clinique B (affectation)');
    const tA = await devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom: 'Aff', prenom: 'X' });
    const aB = await devMockInvoke<number>('appareil_create', { etablissementId: b, designation: 'Arceau', utilisationPartagee: 0 });
    await expect(devMockInvoke('travailleur_appareil_add', { travailleurId: tA, appareilId: aB }))
      .rejects.toMatch(/deux établissements différents/);
  });

  it('delais_propresAChaqueEtablissement', async () => {
    const b = await creerEtab('Clinique B (délais)');
    await devMockInvoke('habilitation_alerte_propagate', {
      etablissementId: b, itemType: 'formation_rp_patient', delaiMois: 7, scope: 'new',
    });
    const delai = async (e: number) => (await devMockInvoke<HabilitationConfig[]>('habilitation_config_get', { etablissementId: e }))
      .find(c => c.item_type === 'formation_rp_patient')?.delai_alerte_mois;
    expect(await delai(b)).toBe(7);
    expect(await delai(1)).not.toBe(7);
  });

  it('creation_nomDejaPris_refusee', async () => {
    await creerEtab('Clinique Doublon');
    await expect(creerEtab('  clinique doublon ')).rejects.toMatch(/s'appelle déjà/);
  });

  it('suppression_confirmationFausse_refuseeEtRienNEstEfface', async () => {
    const b = await creerEtab('Clinique C');
    await expect(devMockInvoke('etablissement_delete', { id: b, confirmation: 'Clinique' })).rejects.toMatch(/tapez exactement/);
    expect((await devMockInvoke<Etablissement[]>('etablissement_list')).map(e => e.id)).toContain(b);
  });

  it('suppression_effaceSesDonneesEtSeulementElles', async () => {
    const b = await creerEtab('Clinique D');
    const tA = await devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom: 'Reste', prenom: 'X' });
    const tB = await devMockInvoke<number>('travailleur_create', { etablissementId: b, nom: 'Part', prenom: 'X' });
    await devMockInvoke<number>('appareil_create', { etablissementId: b, designation: 'Arceau D', utilisationPartagee: 0 });

    await devMockInvoke('etablissement_delete', { id: b, confirmation: ' Clinique D ' });

    expect((await devMockInvoke<Etablissement[]>('etablissement_list')).map(e => e.id)).not.toContain(b);
    expect(await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: b })).toEqual([]);
    expect(await devMockInvoke<Appareil[]>('appareil_list', { etablissementId: b })).toEqual([]);
    const restants = (await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: 1 })).map(t => t.id);
    expect(restants).toContain(tA);
    expect(restants).not.toContain(tB);
  });

  it('suppression_seulEtablissement_refusee', async () => {
    const tous = await devMockInvoke<Etablissement[]>('etablissement_list');
    for (const e of tous.filter(x => x.id !== 1)) {
      await devMockInvoke('etablissement_delete', { id: e.id, confirmation: e.denomination.trim() || 'SUPPRIMER' });
    }
    const seul = (await devMockInvoke<Etablissement[]>('etablissement_list'))[0];
    await expect(devMockInvoke('etablissement_delete', { id: seul.id, confirmation: seul.denomination.trim() || 'SUPPRIMER' }))
      .rejects.toMatch(/seul établissement/);
  });
});
