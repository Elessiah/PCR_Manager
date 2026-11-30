import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { ControleQualite } from '../../types/domain';

const list = () => devMockInvoke<ControleQualite[]>('controle_qualite_list');

async function creerExterne(dateEcheance: string): Promise<number> {
  return devMockInvoke<number>('controle_qualite_create', {
    appareilId: 1,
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
});
