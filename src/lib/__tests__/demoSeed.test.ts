import { describe, it, expect, vi, beforeEach } from 'vitest';
import type { Appareil, ControleQualite, Habilitation, HabilitationStatus, Travailleur, VerificationTechnique } from '../../types/domain';

// Module neuf à chaque test : le store mock et le drapeau « déjà rempli » repartent de zéro.
async function charger() {
  vi.resetModules();
  const mock = await import('../__mocks__/dev-data');
  const { ensureDemoData } = await import('../__mocks__/demo-seed');
  return { invoke: mock.devMockInvoke, ensureDemoData };
}

describe('données de démonstration (npm run dev:demo)', () => {
  beforeEach(() => sessionStorage.clear());

  it('remplit le store sans aucune erreur de validation', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { invoke, ensureDemoData } = await charger();
    await ensureDemoData();
    expect(warn).not.toHaveBeenCalled();
    warn.mockRestore();

    const travailleurs = await invoke<Travailleur[]>('travailleur_list');
    const appareils = await invoke<Appareil[]>('appareil_list');
    const verifs = await invoke<VerificationTechnique[]>('verification_list');
    const controles = await invoke<ControleQualite[]>('controle_qualite_list');
    expect(travailleurs).toHaveLength(8);
    expect(appareils).toHaveLength(4);
    // 7 vérifications du jour + 6 de l'historique sur plusieurs années (lot R).
    expect(verifs).toHaveLength(13);
    // Lot H : date de mise en service, une grille avec un item « À réaliser », une panne, une préventive.
    expect(appareils.every(a => /^\d{4}-\d{2}-\d{2}$/.test(a.date_mise_en_service ?? ''))).toBe(true);
    const grilles = await invoke<Array<{ items: Array<{ cotation: string }> }>>('vt_interne_grille_list');
    expect(grilles).toHaveLength(1);
    expect(grilles[0].items.filter(i => i.cotation === 'AR')).toHaveLength(1);
    expect(await invoke<unknown[]>('panne_list')).toHaveLength(3);
    expect(await invoke<unknown[]>('preventive_list')).toHaveLength(5);
    // 3 externes du jour + 3 anciens cycles clos (lot R), chacun avec ses 3 internes générés.
    expect(controles.filter(c => c.type_ === 'externe')).toHaveLength(6);
    // Lot R : l'historique couvre plusieurs années.
    const h = await invoke<{ verifications: VerificationTechnique[] }>('historique_controles', { appareilId: null });
    expect(new Set(h.verifications.map(v => v.date_realisation.slice(0, 4))).size).toBeGreaterThanOrEqual(4);
    expect(controles.some(c => c.type_ !== 'externe' && c.statut === 'realise')).toBe(true);
  }, 30_000);

  it('montre les trois statuts d\'habilitation', async () => {
    const { invoke, ensureDemoData } = await charger();
    await ensureDemoData();
    const travailleurs = await invoke<Travailleur[]>('travailleur_list');
    const statuts = new Set<string>();
    for (const t of travailleurs) {
      statuts.add((await invoke<HabilitationStatus>('habilitation_compute', { travailleurId: t.id })).statut);
    }
    expect(statuts).toEqual(new Set(['validee', 'partielle', 'non_validee']));
  }, 30_000);

  it('ne contient aucun numéro de sécurité sociale et ne remplit qu\'une fois par onglet', async () => {
    const { invoke, ensureDemoData } = await charger();
    await ensureDemoData();
    await ensureDemoData();
    const travailleurs = await invoke<Travailleur[]>('travailleur_list');
    expect(travailleurs).toHaveLength(8);
    expect(travailleurs.every(t => t.numero_securite_sociale === null && t.numero_adeli_rpps === null)).toBe(true);
  }, 30_000);

  it("un travailleur non inscrit à une dosimétrie n'a pas de numéro pour cette dosimétrie", async () => {
    const { invoke, ensureDemoData } = await charger();
    await ensureDemoData();
    const travailleurs = await invoke<Travailleur[]>('travailleur_list');
    const incoherents: string[] = [];
    for (const t of travailleurs) {
      const h = await invoke<Habilitation>('habilitation_get_for_travailleur', { travailleurId: t.id });
      if (!h.dosimetrie_passive_date && t.numero_porteur_dosimetrie_passive) incoherents.push(`${t.nom} passive`);
      if (!h.dosimetrie_operationnelle_date && t.numero_dosimetrie_operationnelle) incoherents.push(`${t.nom} opérationnelle`);
    }
    expect(incoherents).toEqual([]);
    expect(travailleurs.some(t => t.numero_dosimetrie_operationnelle)).toBe(true);
  }, 30_000);
});
