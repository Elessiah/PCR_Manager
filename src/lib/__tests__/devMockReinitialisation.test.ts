import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { Etablissement, Travailleur } from '../../types/domain';

// Réinitialisation complète (lot L), parité avec reinitialisation.rs : mot EFFACER exigé,
// store vidé comme une installation neuve (seul l'établissement par défaut reste).

describe('dev mock — reinitialiser_application', () => {
  it('reinitialiser_motIncorrect_refuseSansRienEffacer', async () => {
    await devMockInvoke('travailleur_create', { etablissementId: 1, nom: 'Garde', prenom: 'Test' });

    await expect(devMockInvoke('reinitialiser_application', { confirmation: 'effacer' }))
      .rejects.toBe('Saisissez exactement le mot EFFACER pour confirmer la réinitialisation.');
    await expect(devMockInvoke('reinitialiser_application', {})).rejects.toMatch(/EFFACER/);

    const restants = await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: 1 });
    expect(restants.some(t => t.nom === 'Garde')).toBe(true);
  });

  it('reinitialiser_motEffacer_videLeStoreEtGardeLEtablissementParDefaut', async () => {
    await devMockInvoke('travailleur_create', { etablissementId: 1, nom: 'Efface', prenom: 'Test' });
    await devMockInvoke('appareil_create', { etablissementId: 1, designation: 'Arceau', utilisationPartagee: 0 });
    sessionStorage.setItem('pcr-dev-mock-store', '{}');

    await expect(devMockInvoke('reinitialiser_application', { confirmation: ' EFFACER ' })).resolves.toBeUndefined();

    expect(await devMockInvoke<Travailleur[]>('travailleur_list', { etablissementId: 1 })).toEqual([]);
    expect(await devMockInvoke<unknown[]>('appareil_list', { etablissementId: 1 })).toEqual([]);
    const etabs = await devMockInvoke<Etablissement[]>('etablissement_list');
    expect(etabs.map(e => e.id)).toEqual([1]);
    expect(etabs[0].denomination).toBe('Clinique Saint-Exupéry [DEV]');
    expect(sessionStorage.getItem('pcr-dev-mock-store')).toBeNull();
  });
});
