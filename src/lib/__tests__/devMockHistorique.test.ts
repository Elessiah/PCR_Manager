// Mock de la commande historique_controles (lot R) : miroir de commands::historique.
import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { HistoriqueControles } from '../../types/domain';

async function appareil(designation: string): Promise<number> {
  return devMockInvoke<number>('appareil_create', { etablissementId: 1, designation, utilisationPartagee: 0 });
}

describe('dev mock — historique_controles', () => {
  it('tous les types, triés par appareil puis du plus récent ; filtre par appareil', async () => {
    const a = await appareil('Hist mock A');
    const b = await appareil('Hist mock B');
    await devMockInvoke('verification_create', { appareilId: a, type: 'annuelle_interne', dateRealisation: '2022-03-01' });
    await devMockInvoke('verification_create', { appareilId: a, type: 'annuelle_interne', dateRealisation: '2024-03-01' });
    await devMockInvoke('verification_create', { appareilId: b, type: 'triennale_externe', dateRealisation: '2023-03-01', organisme: 'Org' });
    await devMockInvoke('panne_create', { appareilId: a, typePanne: 'Tube', datePanne: '2021-01-01', constat: 'x' });
    await devMockInvoke('preventive_create', { appareilId: b, dateMaintenance: '2020-01-01' });
    await devMockInvoke('controle_qualite_create', { appareilId: a, type: 'externe', statut: 'realise', dateRealisation: '2023-01-10', dateEcheance: '2023-01-10' });

    const tout = await devMockInvoke<HistoriqueControles>('historique_controles', { appareilId: null });
    const ids = new Set([a, b]);
    const vts = tout.verifications.filter(v => ids.has(v.appareil_id));
    expect(vts.map(v => v.date_realisation)).toEqual(['2024-03-01', '2022-03-01', '2023-03-01']);
    expect(tout.pannes.some(p => p.appareil_id === a)).toBe(true);
    expect(tout.preventives.some(p => p.appareil_id === b)).toBe(true);
    expect(tout.controles.filter(c => c.appareil_id === a)).toHaveLength(4);
    const posA = tout.appareils.findIndex(x => x.id === a);
    expect(tout.appareils[posA + 1]?.id).toBe(b);

    const seulB = await devMockInvoke<HistoriqueControles>('historique_controles', { appareilId: b });
    expect(seulB.appareils.map(x => x.id)).toEqual([b]);
    expect(seulB.verifications.every(v => v.appareil_id === b)).toBe(true);
    expect(seulB.controles).toEqual([]);
  });

  it('appareil supprimé : son historique disparaît', async () => {
    const a = await appareil('Hist mock supprimé');
    await devMockInvoke('verification_create', { appareilId: a, type: 'annuelle_interne', dateRealisation: '2022-03-01' });
    await devMockInvoke('panne_create', { appareilId: a, typePanne: 'Tube', datePanne: '2021-01-01', constat: 'x' });
    await devMockInvoke('appareil_delete', { id: a });
    const h = await devMockInvoke<HistoriqueControles>('historique_controles', { appareilId: null });
    expect(h.appareils.some(x => x.id === a)).toBe(false);
    expect(h.verifications.some(v => v.appareil_id === a)).toBe(false);
    expect(h.pannes.some(p => p.appareil_id === a)).toBe(false);
  });

  it('historique_pdf_enregistrer : refuse ce qui n\'est pas un PDF', async () => {
    await expect(devMockInvoke('historique_pdf_enregistrer', { nomFichier: 'x.pdf', fileB64: btoa('pas un pdf') })).rejects.toBeTruthy();
    await expect(devMockInvoke('historique_pdf_enregistrer', { nomFichier: 'x.pdf', fileB64: btoa('%PDF-1.3 ...') })).resolves.toBe(true);
  });
});
