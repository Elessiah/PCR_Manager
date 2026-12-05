import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import { VT_ITEMS } from '../vtInterne';
import type { VtInterneGrille } from '../../types/domain';

// Grille de VT interne du mock (lot H) : la liste renvoie des copies, comme le backend
// (JSON neuf à chaque appel), pour que React Query voie les changements faits sur place.

function saisie(date: string) {
  return {
    date_realisation: date, intervenant: 'PCR', salle: 'Bloc 1',
    detecteur_marque: 'Marque', detecteur_type: 'Type', detecteur_numero: 'N1',
    detecteur_date_etalonnage: '2025-01-10', reglage_distance: '1 m', reglage_kv: 80, reglage_ma: 2, reglage_mode: 'Scopie',
    dose_1m: 1, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
    items: VT_ITEMS.map((it, k) => ({ code: it.code, cotation: k === 0 ? 'AR' : 'C' })),
  };
}

async function creerGrilleAvecAr(): Promise<{ appareilId: number; verificationId: number; itemId: number }> {
  const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau grille mock', utilisationPartagee: 0 });
  const verificationId = await devMockInvoke<number>('vt_interne_grille_create', { appareilId, grille: saisie('2025-03-10') });
  const grille = (await devMockInvoke<VtInterneGrille[]>('vt_interne_grille_list')).find(g => g.verification_id === verificationId)!;
  return { appareilId, verificationId, itemId: grille.items.find(i => i.cotation === 'AR')!.id };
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

describe('dev mock — règles des éléments « À réaliser »', () => {
  it('grilleUpdate_dateApresUnFaitLeConserve_refuse', async () => {
    const { verificationId, itemId } = await creerGrilleAvecAr();
    await devMockInvoke('vt_interne_ar_fait', { itemId, date: '2025-03-12', commentaire: null });

    await expect(devMockInvoke('vt_interne_grille_update', { verificationId, grille: saisie('2025-03-20') })).rejects.toMatch(/fait le 12\/03\/2025/);
  });

  it('arFait_itemCloseParUneVtPlusRecente_refuse', async () => {
    const { appareilId, itemId } = await creerGrilleAvecAr();
    await devMockInvoke('vt_interne_grille_create', { appareilId, grille: saisie('2025-04-10') });

    await expect(devMockInvoke('vt_interne_ar_fait', { itemId, date: '2025-04-12', commentaire: null })).rejects.toMatch(/plus récente/);
  });
});

describe('dev mock — observations d\'une VT interne à grille (cycle 4)', () => {
  async function observationsDe(id: number) {
    const vs = await devMockInvoke<Array<{ id: number; observations: string | null }>>('verification_list');
    return vs.find(v => v.id === id)!.observations;
  }

  it('grilleCreate_avecObservations_enregistrees', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau obs 1', utilisationPartagee: 0 });

    const id = await devMockInvoke<number>('vt_interne_grille_create', { appareilId, grille: saisie('2025-05-10'), observations: ' RAS ' });

    expect(await observationsDe(id)).toBe('RAS');
  });

  it('grilleUpdate_observationsRemplacees', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau obs 2', utilisationPartagee: 0 });
    const id = await devMockInvoke<number>('vt_interne_grille_create', { appareilId, grille: saisie('2025-05-10'), observations: 'RAS\n\nAutre saisie' });

    await devMockInvoke('vt_interne_grille_update', { verificationId: id, grille: saisie('2025-05-10'), observations: 'RAS' });

    expect(await observationsDe(id)).toBe('RAS');
  });

  it('grilleUpdate_observationsTropLongues_refusee', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau obs 3', utilisationPartagee: 0 });
    const id = await devMockInvoke<number>('vt_interne_grille_create', { appareilId, grille: saisie('2025-05-10') });

    await expect(devMockInvoke('vt_interne_grille_update', { verificationId: id, grille: saisie('2025-05-10'), observations: 'x'.repeat(2001) }))
      .rejects.toMatch(/2000 caractères/);
  });
});

describe('dev mock — caractères de contrôle des observations (cycle 5, miroir de texte_saisi)', () => {
  async function nouvelAppareil() {
    return devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau contrôle mock', utilisationPartagee: 0 });
  }

  it('grilleCreate_observationsAvecCaractereDeControle_refuse', async () => {
    const appareilId = await nouvelAppareil();

    await expect(devMockInvoke('vt_interne_grille_create', { appareilId, grille: saisie('2025-06-10'), observations: 'RAS\u0007' }))
      .rejects.toMatch('Les observations contient un caractère non autorisé.');
  });

  it('grilleCreate_observationsAvecControleC1_refuse', async () => {
    const appareilId = await nouvelAppareil();

    await expect(devMockInvoke('vt_interne_grille_create', { appareilId, grille: saisie('2025-06-10'), observations: 'RAS\u0085x' }))
      .rejects.toMatch('caractère non autorisé');
  });

  it('grilleCreate_observationsMultiLignesEtTabulation_acceptees', async () => {
    const appareilId = await nouvelAppareil();

    const id = await devMockInvoke<number>('vt_interne_grille_create', { appareilId, grille: saisie('2025-06-10'), observations: 'L1\r\nL2\tfin' });

    const vs = await devMockInvoke<Array<{ id: number; observations: string | null }>>('verification_list');
    expect(vs.find(v => v.id === id)!.observations).toBe('L1\r\nL2\tfin');
  });
});
