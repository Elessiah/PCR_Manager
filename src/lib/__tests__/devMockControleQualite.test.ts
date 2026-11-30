import { describe, it, expect } from 'vitest';
import { devMockInvoke, seraitUnDoublonMock, NOTE_ANCIEN_REALISE } from '../__mocks__/dev-data';
import type { ControleQualite } from '../../types/domain';

const list = () => devMockInvoke<ControleQualite[]>('controle_qualite_list');

async function creerExterne(dateEcheance: string, appareilId = 1): Promise<number> {
  return devMockInvoke<number>('controle_qualite_create', {
    appareilId,
    type: 'externe',
    dateRealisation: dateEcheance,
    dateEcheance,
    statut: 'realise',
  });
}

describe('dev mock — contrôles qualité', () => {
  it('génère exactement 3 internes par CQ externe (miroir du trigger)', async () => {
    const id = await creerExterne('2026-01-15');
    const internes = (await list()).filter(c => c.controle_externe_id === id);
    expect(internes.map(c => [c.type_, c.date_echeance])).toEqual([
      ['partiel_interne', '2026-04-15'],
      ['complet_interne', '2026-07-15'],
      ['partiel_interne', '2026-10-15'],
    ]);
  });

  it('borne les échéances au dernier jour du mois (31/05 → 31/08, 30/11, 28/02)', async () => {
    const id = await creerExterne('2025-05-31');
    const dates = (await list()).filter(c => c.controle_externe_id === id).map(c => c.date_echeance);
    expect(dates).toEqual(['2025-08-31', '2025-11-30', '2026-02-28']);
  });

  it('supprime un CQ externe : cascade des internes non réalisés, détache les réalisés', async () => {
    const id = await creerExterne('2026-02-01');
    const internes = (await list()).filter(c => c.controle_externe_id === id);
    const realise = internes[0];
    await devMockInvoke('controle_qualite_update', {
      id: realise.id,
      appareilId: 1,
      type: realise.type_,
      controleExterneId: id,
      dateRealisation: '2026-04-30',
      dateEcheance: realise.date_echeance,
      statut: 'realise',
    });

    await devMockInvoke('controle_qualite_delete', { id });

    const apres = await list();
    expect(apres.find(c => c.id === id)).toBeUndefined();
    expect(apres.filter(c => c.controle_externe_id === id)).toEqual([]);
    const garde = apres.find(c => c.id === realise.id);
    expect(garde).toMatchObject({ statut: 'realise', controle_externe_id: null });
    expect(apres.find(c => c.id === internes[1].id)).toBeUndefined();
    expect(apres.find(c => c.id === internes[2].id)).toBeUndefined();
  });

  it("réalisation d'un interne : date, réalisé par, résultat ; type et rattachement figés ; pas de date future", async () => {
    const id = await creerExterne('2026-02-01');
    const [p3] = (await list()).filter(c => c.controle_externe_id === id);
    const base = { id: p3.id, appareilId: 1, type: p3.type_, controleExterneId: id, dateEcheance: p3.date_echeance };
    await devMockInvoke('controle_qualite_update', { ...base, statut: 'realise', dateRealisation: '2026-05-02', realisePar: 'J. Martin', observations: 'Conforme' });
    expect((await list()).find(c => c.id === p3.id)).toMatchObject({ statut: 'realise', date_realisation: '2026-05-02', realise_par: 'J. Martin', observations: 'Conforme', controle_externe_id: id });
    await expect(devMockInvoke('controle_qualite_update', { ...base, statut: 'realise', dateRealisation: '2199-01-01' })).rejects.toMatch(/futur/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, statut: 'realise' })).rejects.toMatch(/date de réalisation/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, type: 'complet_interne', statut: 'planifie' })).rejects.toMatch(/ne se modifient pas/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, controleExterneId: null, statut: 'planifie' })).rejects.toMatch(/ne se modifient pas/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-12-31', statut: 'planifie' })).rejects.toMatch(/fixée par le cycle/);
    await expect(devMockInvoke('controle_qualite_create', { appareilId: 1, type: 'autre', dateEcheance: '2026-01-01', statut: 'planifie' })).rejects.toMatch(/Type de contrôle qualité inconnu/);
    expect((await list()).filter(c => c.controle_externe_id === id)).toHaveLength(3);
  });

  it("refuse une réalisation d'interne antérieure au CQ externe du cycle (miroir Rust)", async () => {
    const id = await creerExterne('2026-02-01');
    const [p3] = (await list()).filter(c => c.controle_externe_id === id);
    const base = { id: p3.id, appareilId: 1, type: p3.type_, controleExterneId: id, dateEcheance: p3.date_echeance, statut: 'realise' };
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-01-31' })).rejects.toMatch(/avant le contrôle externe/);
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-02-01' });
    expect((await list()).find(c => c.id === p3.id)).toMatchObject({ date_realisation: '2026-02-01' });
  });

  it('refuse « En retard » avec une échéance future (même règle que statusFromDate)', async () => {
    const id = await creerExterne('2026-02-01');
    const [, , p9] = (await list()).filter(c => c.controle_externe_id === id);
    const base = { id: p9.id, appareilId: 1, type: p9.type_, controleExterneId: id, dateEcheance: p9.date_echeance };
    await expect(devMockInvoke('controle_qualite_update', { ...base, statut: 'en_retard', dateEcheance: '2199-01-01' })).rejects.toMatch(/« Planifié »|fixée par le cycle/);
    await expect(devMockInvoke('controle_qualite_create', { appareilId: 1, type: 'externe', dateEcheance: '2199-01-01', statut: 'en_retard' })).rejects.toMatch(/« Planifié »/);
    await expect(devMockInvoke('controle_qualite_create', { appareilId: 1, type: 'externe', dateEcheance: '2020-01-01', statut: 'en_retard' })).resolves.toEqual(expect.any(Number));
  });

  it("fige les dates d'un CQ externe (les jalons des internes en dépendent)", async () => {
    const id = await creerExterne('2026-02-01');
    const base = { id, appareilId: 1, type: 'externe', controleExterneId: null, statut: 'realise' };
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-06-01', dateRealisation: '2026-02-01' })).rejects.toMatch(/dates d'un contrôle qualité externe/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-02-01', dateRealisation: '2026-01-15' })).rejects.toMatch(/dates d'un contrôle qualité externe/);
    await devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-02-01', dateRealisation: '2026-02-01', organisme: 'Org' });
    expect((await list()).find(c => c.id === id)).toMatchObject({ organisme: 'Org' });
  });
  it('supprime un CQ externe : interne non réalisé mais renseigné conservé, détaché', async () => {
    const id = await creerExterne('2026-03-01');
    const [renseigne, vierge] = (await list()).filter(c => c.controle_externe_id === id);
    (await list()).find(c => c.id === renseigne.id)!.observations = 'Conforme';

    await devMockInvoke('controle_qualite_delete', { id });

    const apres = await list();
    expect(apres.find(c => c.id === renseigne.id)).toMatchObject({ statut: 'planifie', controle_externe_id: null, observations: 'Conforme' });
    expect(apres.find(c => c.id === vierge.id)).toBeUndefined();
  });

  it("ligne héritée datée avant l'externe : modifiable tant que la date ne change pas", async () => {
    const id = await creerExterne('2026-02-01');
    const [p3] = (await list()).filter(c => c.controle_externe_id === id);
    const base = { id: p3.id, appareilId: 1, type: p3.type_, controleExterneId: id, dateEcheance: p3.date_echeance, statut: 'realise' };
    // Simule une ligne héritée (ancien formulaire) datée avant l'externe.
    const store = await list();
    store.find(c => c.id === p3.id)!.date_realisation = '2026-01-20';
    store.find(c => c.id === p3.id)!.statut = 'realise';
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-01-20', observations: 'ok' })).resolves.toBeUndefined();
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-01-21' })).rejects.toMatch(/avant le contrôle externe/);
  });

  it("seraitUnDoublonMock : partiel du formulaire (+180 j) et doublon exact (miroir Rust)", () => {
    const cq = (id: number, type_: string, date_echeance: string, extra: Partial<ControleQualite> = {}) =>
      ({ id, appareil_id: 1, type_, date_echeance, date_realisation: null, controle_externe_id: 1, statut: 'planifie', ...extra }) as ControleQualite;
    const externe = cq(1, 'externe', '2026-01-15', { controle_externe_id: null, statut: 'realise', date_realisation: '2026-01-15' });
    const generes = [cq(2, 'partiel_interne', '2026-04-15'), cq(3, 'complet_interne', '2026-07-15'), cq(4, 'partiel_interne', '2026-10-15')];
    const formulaire = cq(5, 'partiel_interne', '2026-07-14', { statut: 'realise', date_realisation: '2026-07-10' });
    const tous = [externe, ...generes, formulaire];
    expect(seraitUnDoublonMock(formulaire, tous)).toBe(true);
    expect(seraitUnDoublonMock(generes[0], tous)).toBe(false);
    const exact = cq(6, 'complet_interne', '2026-07-15', { statut: 'realise', date_realisation: '2026-07-10' });
    expect(seraitUnDoublonMock(exact, [externe, ...generes, exact])).toBe(true);
    expect(seraitUnDoublonMock(generes[1], [externe, ...generes])).toBe(false);
  });
  it("externe « Réalisé » sans date : la date se complète, l'échéance et une date valide restent figées", async () => {
    const id = await devMockInvoke<number>('controle_qualite_create', { appareilId: 1, type: 'externe', dateEcheance: '2026-03-10', statut: 'planifie' });
    const base = { id, appareilId: 1, type: 'externe', controleExterneId: null, dateEcheance: '2026-03-10' };
    // « Réalisé » hérité sans date (le mock normalise au chargement ; on le fabrique ici directement).
    const c = (await list()).find(x => x.id === id)!;
    c.statut = 'realise';
    c.date_realisation = null;
    await devMockInvoke('controle_qualite_update', { ...base, statut: 'realise', dateRealisation: '2026-03-01' });
    expect((await list()).find(x => x.id === id)?.date_realisation).toBe('2026-03-01');
    await expect(devMockInvoke('controle_qualite_update', { ...base, statut: 'realise', dateRealisation: '2026-03-05' })).rejects.toMatch(/dates d'un contrôle qualité externe/);
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-04-10', statut: 'realise', dateRealisation: '2026-03-01' })).rejects.toMatch(/dates d'un contrôle qualité externe/);
  });
  it("externe dont la date complétée suivrait un interne déjà réalisé : refusé ; date future corrigeable même « planifié »", async () => {
    const id = await creerExterne('2026-02-01', 901);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;
    await devMockInvoke('controle_qualite_update', {
      id: interne.id, appareilId: 901, type: interne.type_, controleExterneId: id,
      dateRealisation: '2026-04-30', dateEcheance: interne.date_echeance, statut: 'realise',
    });
    const externe = (await list()).find(c => c.id === id)!;
    externe.date_realisation = null;
    const base = { id, appareilId: 901, type: 'externe', controleExterneId: null, dateEcheance: '2026-02-01', statut: 'realise' };
    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-05-15' })).rejects.toMatch(/postérieur à un contrôle interne/);
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-04-30' });
    const complete = (await list()).find(c => c.id === id)!;
    complete.date_realisation = '2099-02-01';
    complete.statut = 'planifie';
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-02-01' });
    expect((await list()).find(c => c.id === id)).toMatchObject({ statut: 'realise', date_realisation: '2026-02-01' });
  });

  it('externe « Réalisé » sans date : ne repasse pas planifié', async () => {
    const id = await creerExterne('2026-02-01', 911);
    (await list()).find(c => c.id === id)!.date_realisation = null;

    const res = devMockInvoke('controle_qualite_update', { id, appareilId: 911, type: 'externe', controleExterneId: null, dateEcheance: '2026-02-01', dateRealisation: null, statut: 'planifie' });

    await expect(res).rejects.toMatch(/ne repasse pas/);
  });

  it("date complétée d'un ancien externe qui deviendrait le cycle courant : refusée", async () => {
    const ancien = await creerExterne('2024-01-15', 912);
    (await list()).find(c => c.id === ancien)!.date_realisation = null;
    await creerExterne('2025-01-10', 912);
    const base = { id: ancien, appareilId: 912, type: 'externe', controleExterneId: null, dateEcheance: '2024-01-15', statut: 'realise' };

    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2025-06-01' })).rejects.toMatch(/changerait l'ordre/);
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2024-01-10' });
  });

  it("suppression d'un interne rattaché ou réalisé : refusée", async () => {
    const id = await creerExterne('2026-02-01', 913);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;

    await expect(devMockInvoke('controle_qualite_delete', { id: interne.id })).rejects.toMatch(/ne se supprime pas/);
    interne.controle_externe_id = null;
    interne.date_realisation = '2026-03-01';
    await expect(devMockInvoke('controle_qualite_delete', { id: interne.id })).rejects.toMatch(/ne se supprime pas/);
    interne.date_realisation = null;
    await devMockInvoke('controle_qualite_delete', { id: interne.id });
    expect((await list()).some(c => c.id === interne.id)).toBe(false);
  });

  it('réalisation saisie : la consigne de la migration 4 ne reste pas comme résultat', async () => {
    const id = await creerExterne('2026-02-01', 914);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;

    await devMockInvoke('controle_qualite_update', {
      id: interne.id, appareilId: 914, type: interne.type_, controleExterneId: id,
      dateRealisation: '2026-04-30', dateEcheance: interne.date_echeance, statut: 'realise', observations: NOTE_ANCIEN_REALISE,
    });

    expect((await list()).find(c => c.id === interne.id)!.observations).toBeNull();
  });

  it("date future d'un ancien externe : corrigée à la place de son échéance, pas au-delà de l'externe suivant", async () => {
    const ancien = await creerExterne('2024-01-15', 921);
    (await list()).find(c => c.id === ancien)!.date_realisation = '2042-01-15';
    await creerExterne('2025-01-10', 921);
    const base = { id: ancien, appareilId: 921, type: 'externe', controleExterneId: null, dateEcheance: '2024-01-15', statut: 'realise' };

    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2025-06-01' })).rejects.toMatch(/changerait l'ordre/);
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2024-01-15' });
    expect((await list()).find(c => c.id === ancien)!.date_realisation).toBe('2024-01-15');
  });

  it('interne « Réalisé » sans date : ne repasse pas planifié', async () => {
    const id = await creerExterne('2026-02-01', 922);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;
    interne.statut = 'realise';
    interne.date_realisation = '  ';

    const res = devMockInvoke('controle_qualite_update', {
      id: interne.id, appareilId: 922, type: interne.type_, controleExterneId: id,
      dateRealisation: null, dateEcheance: interne.date_echeance, statut: 'planifie',
    });

    await expect(res).rejects.toMatch(/sans date de réalisation/);
  });

  it("interne rattaché à une ligne qui n'est pas un externe de l'appareil : supprimable (détaché)", async () => {
    const id = await creerExterne('2026-02-01', 923);
    const [premier, second] = (await list()).filter(c => c.controle_externe_id === id);
    second.controle_externe_id = premier.id;

    await devMockInvoke('controle_qualite_delete', { id: second.id });

    expect((await list()).some(c => c.id === second.id)).toBe(false);
  });

  it("externe daté avec une heure : même jour accepté, autre jour refusé (comme Rust)", async () => {
    const id = await creerExterne('2026-03-05', 931);
    (await list()).find(c => c.id === id)!.date_realisation = '2026-03-05T10:00:00';
    const base = { id, appareilId: 931, type: 'externe', controleExterneId: null, dateEcheance: '2026-03-05', statut: 'realise' };

    await expect(devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-03-04' })).rejects.toMatch(/ne se modifient pas/);
    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-03-05' });
  });

  it('externe dont la date future a des blancs autour : se corrige', async () => {
    const id = await creerExterne('2026-03-10', 932);
    (await list()).find(c => c.id === id)!.date_realisation = ' 2042-01-01';
    const base = { id, appareilId: 932, type: 'externe', controleExterneId: null, dateEcheance: '2026-03-10', statut: 'realise' };

    await devMockInvoke('controle_qualite_update', { ...base, dateRealisation: '2026-03-10' });

    expect((await list()).find(c => c.id === id)!.date_realisation).toBe('2026-03-10');
  });
});

describe('dev mock — échéance héritée avec une heure (cycle 8)', () => {
  it('interne « Réalisé » sans date, échéance avec heure : la date se complète (échéance envoyée au jour)', async () => {
    const id = await creerExterne('2026-01-15', 941);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;
    Object.assign(interne, { date_echeance: '2026-04-15T00:00:00', statut: 'realise', date_realisation: null });
    const base = { id: interne.id, appareilId: 941, type: 'partiel_interne', controleExterneId: id, statut: 'realise', dateRealisation: '2026-04-10' };

    await devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-04-15' });

    expect((await list()).find(c => c.id === interne.id)!.date_realisation).toBe('2026-04-10');
  });

  it('échéance avec heure : un autre jour reste refusé', async () => {
    const id = await creerExterne('2026-01-15', 942);
    const interne = (await list()).find(c => c.controle_externe_id === id)!;
    interne.date_echeance = '2026-04-15T00:00:00';
    const base = { id: interne.id, appareilId: 942, type: 'partiel_interne', controleExterneId: id, statut: 'realise', dateRealisation: '2026-04-10' };

    await expect(devMockInvoke('controle_qualite_update', { ...base, dateEcheance: '2026-04-16' })).rejects.toMatch(/ne se modifie pas/);
  });
});
