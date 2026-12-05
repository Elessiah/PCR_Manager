import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import { VT_ITEMS } from '../vtInterne';
import type { VtInterneGrille } from '../../types/domain';

// Grille de VT interne du mock (lot H) : la liste renvoie des copies, comme le backend
// (JSON neuf à chaque appel), pour que React Query voie les changements faits sur place.

async function creerGrilleAvecAr(): Promise<{ verificationId: number; itemId: number }> {
  const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau grille mock', utilisationPartagee: 0 });
  const verificationId = await devMockInvoke<number>('vt_interne_grille_create', {
    appareilId,
    grille: {
      date_realisation: '2025-03-10', intervenant: 'PCR', salle: 'Bloc 1',
      detecteur_marque: 'Marque', detecteur_type: 'Type', detecteur_numero: 'N1',
      detecteur_date_etalonnage: '2025-01-10', reglage_distance: '1 m', reglage_kv: 80, reglage_ma: 2, reglage_mode: 'Scopie',
      dose_1m: 1, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
      items: VT_ITEMS.map((it, k) => ({ code: it.code, cotation: k === 0 ? 'AR' : 'C' })),
    },
  });
  const grille = (await devMockInvoke<VtInterneGrille[]>('vt_interne_grille_list')).find(g => g.verification_id === verificationId)!;
  return { verificationId, itemId: grille.items.find(i => i.cotation === 'AR')!.id };
}

describe('dev mock — vt_interne_grille_list', () => {
  it('grilleList_apresArFait_renvoieDeNouveauxItems', async () => {
    const { verificationId, itemId } = await creerGrilleAvecAr();
    const avant = (await devMockInvoke<VtInterneGrille[]>('vt_interne_grille_list')).find(g => g.verification_id === verificationId)!;

    await devMockInvoke('vt_interne_ar_fait', { itemId, date: '2025-03-12', commentaire: 'Fait' });

    const apres = (await devMockInvoke<VtInterneGrille[]>('vt_interne_grille_list')).find(g => g.verification_id === verificationId)!;
    expect(avant.items.find(i => i.id === itemId)!.ar_fait_le).toBeNull();
    expect(apres.items.find(i => i.id === itemId)).toMatchObject({ ar_fait_le: '2025-03-12', ar_commentaire: 'Fait' });
    expect(apres.items).not.toBe(avant.items);
  });
});
