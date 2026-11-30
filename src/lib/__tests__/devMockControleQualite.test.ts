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
});
