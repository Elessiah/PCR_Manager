import { describe, it, expect } from 'vitest';
import { apercuSaisie, devMockInvoke } from '../__mocks__/dev-data';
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

describe('devMockInvoke — etablissement_update avec échéances', () => {
  const fiche = { id: 1, denomination: 'Clinique' };
  const vides = {
    numeroEnregistrement: null,
    enregistrementDateEcheance: null,
    irsnDateEnvoi: null,
    irsnDateEcheance: null,
  };

  it('etablissementUpdate_withEcheances_storesBoth', async () => {
    await devMockInvoke('etablissement_update', { ...fiche, echeances: { ...vides, numeroEnregistrement: 'N-7', irsnDateEnvoi: '2026-01-15' } });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.denomination).toBe('Clinique');
    expect(e.numero_enregistrement).toBe('N-7');
    expect(e.irsn_date_echeance).toBe('2027-01-15');
  });

  it('etablissementUpdate_invalidEcheances_rejectsWithoutWriting', async () => {
    await devMockInvoke('etablissement_update', { ...fiche, denomination: 'Avant' });
    await expect(devMockInvoke('etablissement_update', {
      ...fiche,
      denomination: 'Après',
      echeances: { ...vides, irsnDateEnvoi: '2026-01-15', irsnDateEcheance: '2026-01-01' },
    })).rejects.toContain('postérieure');
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.denomination).toBe('Avant');
  });

  it('etablissementUpdate_withoutEcheances_keepsExistingEcheances', async () => {
    await devMockInvoke('etablissement_update', { ...fiche, echeances: { ...vides, numeroEnregistrement: 'N-8' } });
    await devMockInvoke('etablissement_update', { ...fiche, denomination: 'Autre nom' });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.numero_enregistrement).toBe('N-8');
  });
});

describe('devMockInvoke — documents (contrôles du backend)', () => {
  const upload = (extra: Record<string, unknown> = {}) => devMockInvoke<Document>('document_pick_and_upload', {
    entityType: 'etablissement', entityId: 1, typeDocument: 'inventaire_irsn', ...extra,
  });

  it('documentPickAndUpload_replaceIdOfOtherType_rejectsAndKeepsDocument', async () => {
    const kbis = await upload({ typeDocument: 'kbis' });
    await expect(upload({ replaceDocumentId: kbis.id })).rejects.toContain('Le document à remplacer est introuvable');
    const docs = await devMockInvoke<Document[]>('document_list', {});
    expect(docs.some(d => d.id === kbis.id)).toBe(true);
  });

  it('documentPickAndUpload_replaceIdUnknown_rejects', async () => {
    await expect(upload({ replaceDocumentId: 987654 })).rejects.toContain('Le document à remplacer est introuvable');
  });

  it('documentPickAndUpload_unknownTypeForEtablissement_rejects', async () => {
    await expect(upload({ typeDocument: 'autre' })).rejects.toBe('Type de document non pris en charge.');
  });

  it('documentPickAndUpload_missingEntity_rejects', async () => {
    await expect(upload({ entityId: 999 })).rejects.toContain("n'existe plus");
  });

  it('documentDelete_unknownId_rejects', async () => {
    await expect(devMockInvoke('document_delete', { id: 987654 })).rejects.toBeTruthy();
  });
});

describe('apercuSaisie', () => {
  it('apercuSaisie_longInput_truncatedTo20WithEllipsis', () => {
    expect(apercuSaisie('x'.repeat(5000))).toBe(`${'x'.repeat(20)}…`);
  });

  it('apercuSaisie_controlChars_removed', () => {
    expect(apercuSaisie('ab\n[AUDIT]\r')).toBe('ab[AUDIT]');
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
    const autre = await devMockInvoke<number>('etablissement_create', { denomination: 'Autre établissement' });
    await devMockInvoke('document_pick_and_upload', { entityType: 'etablissement', entityId: autre, typeDocument: 'kbis' });
    const docs = await devMockInvoke<Document[]>('document_list_for_entity', { entityType: 'etablissement', entityId: 1 });
    expect(docs.length).toBeGreaterThan(0);
    expect(docs.every(d => d.entity_id === 1)).toBe(true);
  });
});

describe('devMockInvoke — etablissement_update (coordonnées, revue sécurité 2)', () => {
  const fiche = { id: 1, denomination: 'Clinique' };

  it('etablissementUpdate_statutHorsListe_refuse', async () => {
    await expect(devMockInvoke('etablissement_update', { ...fiche, statutJuridique: 'SNC' })).rejects.toThrow(/Statut juridique/);
  });

  it('etablissementUpdate_codePostalInvalide_refuse', async () => {
    await expect(devMockInvoke('etablissement_update', { ...fiche, codePostal: 'abc' })).rejects.toThrow(/5 chiffres/);
  });

  it('etablissementUpdate_telephoneInvalide_refuse', async () => {
    await expect(devMockInvoke('etablissement_update', { ...fiche, telephone: 'hello' })).rejects.toThrow(/chiffres/);
  });

  it('etablissementUpdate_siteIncomplet_refuse', async () => {
    await expect(devMockInvoke('etablissement_update', { ...fiche, siteInternet: 'clinique' })).rejects.toThrow(/site/);
  });

  it('etablissementUpdate_coordonneesValides_enregistrees', async () => {
    await devMockInvoke('etablissement_update', {
      ...fiche, statutJuridique: 'SAS', codePostal: '75015', telephone: '06 12 34 56 78', siteInternet: 'www.clinique.fr',
    });
    const e = await devMockInvoke<Etablissement>('etablissement_get', { id: 1 });
    expect(e.statut_juridique).toBe('SAS');
    expect(e.code_postal).toBe('75015');
    expect(e.telephone).toBe('06 12 34 56 78');
    expect(e.site_internet).toBe('www.clinique.fr');
  });
});
