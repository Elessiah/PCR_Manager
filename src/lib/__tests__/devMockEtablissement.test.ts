import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { Document, Etablissement } from '../../types/domain';

// Mock navigateur : numéro d'enregistrement / inventaire IRSN et documents joints de l'établissement.

const echeances = {
  id: 1,
  numeroEnregistrement: null,
  enregistrementDateEcheance: null,
  irsnDateEnvoi: null,
  irsnDateEcheance: null,
};

describe('devMockInvoke — etablissement_update_echeances', () => {
  it('etablissementUpdateEcheances_validValues_storedTrimmed', async () => {
    await devMockInvoke('etablissement_update_echeances', {
      ...echeances,
      numeroEnregistrement: '  CODEP-LYO-2024-012345 ',
      enregistrementDateEcheance: '2029-03-31',
      irsnDateEnvoi: '2026-01-15',
      irsnDateEcheance: '2026-12-31',
    });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.numero_enregistrement).toBe('CODEP-LYO-2024-012345');
    expect(e.enregistrement_date_echeance).toBe('2029-03-31');
    expect(e.irsn_date_envoi).toBe('2026-01-15');
    expect(e.irsn_date_echeance).toBe('2026-12-31');
  });

  it('etablissementUpdateEcheances_envoiWithoutEcheance_defaultsToOneYear', async () => {
    await devMockInvoke('etablissement_update_echeances', { ...echeances, irsnDateEnvoi: '2026-01-15' });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.irsn_date_echeance).toBe('2027-01-15');
  });

  it('etablissementUpdateEcheances_envoi2200WithoutEcheance_noOutOfBoundsDefault', async () => {
    // Parité Rust : l'échéance par défaut (2201) serait refusée au ré-enregistrement.
    await devMockInvoke('etablissement_update_echeances', { ...echeances, irsnDateEnvoi: '2200-06-01' });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.irsn_date_envoi).toBe('2200-06-01');
    expect(e.irsn_date_echeance).toBeNull();
  });

  it('etablissementUpdateEcheances_echeanceNotAfterEnvoi_rejectsString', async () => {
    const err = await devMockInvoke('etablissement_update_echeances', {
      ...echeances,
      irsnDateEnvoi: '2026-01-15',
      irsnDateEcheance: '2026-01-15',
    }).catch((x: unknown) => x);
    expect(typeof err).toBe('string');
    expect(err).toContain("doit être postérieure à sa date d'envoi (15/01/2026)");
  });

  it('etablissementUpdateEcheances_numeroTooLong_rejects', async () => {
    await expect(devMockInvoke('etablissement_update_echeances', { ...echeances, numeroEnregistrement: 'A'.repeat(101) }))
      .rejects.toContain('100 caractères maximum');
  });

  it('etablissementUpdateEcheances_invalidDate_rejectsNamingField', async () => {
    await expect(devMockInvoke('etablissement_update_echeances', { ...echeances, enregistrementDateEcheance: '2029-02-30' }))
      .rejects.toMatch(/^Date d'échéance du numéro d'enregistrement/);
  });

  it('etablissementUpdateEcheances_unknownId_rejects', async () => {
    await expect(devMockInvoke('etablissement_update_echeances', { ...echeances, id: 999 }))
      .rejects.toContain('Établissement introuvable');
  });
});

describe('devMockInvoke — documents', () => {
  it('documentPickAndUpload_replaceDocumentId_replacesPreviousDocument', async () => {
    const first = await devMockInvoke<Document>('document_pick_and_upload', {
      entityType: 'etablissement', entityId: 1, typeDocument: 'inventaire_irsn',
    });
    const second = await devMockInvoke<Document>('document_pick_and_upload', {
      entityType: 'etablissement', entityId: 1, typeDocument: 'inventaire_irsn', replaceDocumentId: first.id,
    });
    const docs = await devMockInvoke<Document[]>('document_list_for_entity', { entityType: 'etablissement', entityId: 1 });
    expect(docs.filter(d => d.type_document === 'inventaire_irsn').map(d => d.id)).toEqual([second.id]);
    expect(second.nom_fichier).toBe('inventaire_irsn-dev.pdf');
  });

  it('documentDelete_existingDocument_removedFromList', async () => {
    const doc = await devMockInvoke<Document>('document_pick_and_upload', {
      entityType: 'etablissement', entityId: 1, typeDocument: 'inventaire_irsn',
    });
    await devMockInvoke('document_delete', { id: doc.id });
    const list = await devMockInvoke<Document[]>('document_list_for_entity', { entityType: 'etablissement', entityId: 1 });
    expect(list.find(d => d.id === doc.id)).toBeUndefined();
  });

  it('documentPickAndUpload_afterUpload_documentsPersistedInSessionStore', async () => {
    const doc = await devMockInvoke<Document>('document_pick_and_upload', {
      entityType: 'etablissement', entityId: 1, typeDocument: 'enregistrement',
    });
    const raw = JSON.parse(sessionStorage.getItem('pcr-dev-mock-store') ?? '{}') as { documents?: Document[] };
    expect(raw.documents?.some(d => d.id === doc.id)).toBe(true);
  });

  it('documentListForEntity_otherEntity_excluded', async () => {
    await devMockInvoke('document_pick_and_upload', { entityType: 'appareil', entityId: 1, typeDocument: 'rapport' });
    const docs = await devMockInvoke<Document[]>('document_list_for_entity', { entityType: 'etablissement', entityId: 1 });
    expect(docs.length).toBeGreaterThan(0);
    expect(docs.every(d => d.entity_type === 'etablissement')).toBe(true);
  });
});
