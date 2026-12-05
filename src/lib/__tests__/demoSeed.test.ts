import { describe, it, expect, vi, beforeEach } from 'vitest';
import type { Appareil, ControleQualite, HabilitationStatus, Travailleur, VerificationTechnique } from '../../types/domain';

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
    expect(verifs).toHaveLength(6);
    // 3 externes, dont 3 avec leurs 3 internes générés.
    expect(controles.filter(c => c.type_ === 'externe')).toHaveLength(3);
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
});
