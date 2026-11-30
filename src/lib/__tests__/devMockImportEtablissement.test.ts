import { describe, it, expect, beforeEach, vi } from 'vitest';
import type { AnalyseImport, Etablissement, ImportResultExtended } from '../../types/domain';

// Mock navigateur : import d'un établissement existant (miroir de commands::import_etablissement).
// Le « fichier » du mock est le JSON en clair { etablissements: [...] }, encodé en base64.

type DevMock = typeof import('../__mocks__/dev-data');
let mock: DevMock;

beforeEach(async () => {
  sessionStorage.clear();
  vi.resetModules();
  mock = await import('../__mocks__/dev-data');
});

const fichier = (etablissements: unknown[]) =>
  btoa(String.fromCharCode(...new TextEncoder().encode(JSON.stringify({ etablissements }))));

const analyser = (fileB64: string) => mock.devMockInvoke<AnalyseImport>('data_import_analyser', { fileB64, code: 'AB3KD7XQ2M' });
const importer = (fileB64: string, choixEtablissement: unknown[] = []) =>
  mock.devMockInvoke<ImportResultExtended>('data_import_encrypted', { fileB64, code: 'AB3KD7XQ2M', choixEtablissement });
const etab = () => mock.devMockInvoke<Etablissement>('etablissement_get', { id: 1 });

const SIRET_B = '44332108900007';

describe('devMockInvoke — data_import_analyser', () => {
  it('analyser_valeursDifferentes_listeLesConflitsSeulement', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: SIRET_B, ville: ' Paris ', site_internet: 'www.a.fr' }]);
    const r = await analyser(f);
    expect(r.conflits_etablissement).toEqual([{
      etablissement_id: 1,
      denomination: 'Clinique Saint-Exupéry [DEV]',
      champs: [
        { champ: 'denomination', libelle: 'Dénomination', est_date: false, valeur_actuelle: 'Clinique Saint-Exupéry [DEV]', valeur_importee: 'Clinique Importée' },
        { champ: 'siret', libelle: 'SIRET', est_date: false, valeur_actuelle: '12345678900015', valeur_importee: SIRET_B },
      ],
    }]);
  });

  it('analyser_siretImporteInvalide_nonPropose', async () => {
    const r = await analyser(fichier([{ id: 1, siret: '12345678900000' }]));
    expect(r.conflits_etablissement).toEqual([]);
  });

  it('analyser_fichierIllisible_aucunConflit', async () => {
    const r = await analyser(btoa('PCREXP01 binaire'));
    expect(r.conflits_etablissement).toEqual([]);
  });

  it('analyser_etablissementNouveau_aucunConflit', async () => {
    const r = await analyser(fichier([{ id: 7, denomination: 'Autre' }]));
    expect(r.conflits_etablissement).toEqual([]);
  });
});

describe('devMockInvoke — data_import_encrypted (établissement)', () => {
  it('importer_sansChoix_gardeLesConflitsEtCompleteLesVides', async () => {
    const r = await importer(fichier([{ id: 1, denomination: 'Clinique Importée', site_internet: 'www.a.fr' }]));
    expect(r.etablissement_champs_modifies).toBe(1);
    const e = await etab();
    expect(e.denomination).toBe('Clinique Saint-Exupéry [DEV]');
    expect(e.site_internet).toBe('www.a.fr');
  });

  it('importer_champChoisi_remplace', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: SIRET_B }]);
    await importer(f, [{ etablissementId: 1, champsImportes: ['denomination'] }]);
    const e = await etab();
    expect(e.denomination).toBe('Clinique Importée');
    expect(e.siret).toBe('12345678900015');
  });

  it('importer_groupeIrsnVide_reprisAvecEcheanceParDefaut', async () => {
    await importer(fichier([{ id: 1, irsn_date_envoi: '2026-01-15' }]));
    const e = await etab();
    expect(e.irsn_date_envoi).toBe('2026-01-15');
    expect(e.irsn_date_echeance).toBe('2027-01-15');
  });

  it('importer_choixIncoherent_erreurEtStoreInchange', async () => {
    await mock.devMockInvoke('etablissement_update_echeances', {
      id: 1, numeroEnregistrement: null, enregistrementDateEcheance: null, irsnDateEnvoi: '2025-01-10', irsnDateEcheance: '2026-01-10',
    });
    const f = fichier([{ id: 1, ville: 'Lyon', denomination: 'X', irsn_date_envoi: '2026-06-01' }]);
    await expect(importer(f, [{ etablissementId: 1, champsImportes: ['irsn_date_envoi', 'denomination'] }]))
      .rejects.toMatch(/Import interrompu.*postérieure à sa date d'envoi/);
    const e = await etab();
    expect(e.denomination).toBe('Clinique Saint-Exupéry [DEV]');
    expect(e.irsn_date_envoi).toBe('2025-01-10');
  });

  it('importer_etablissementNouveau_ajoute', async () => {
    const r = await importer(fichier([{ id: 7, denomination: 'Autre', numero_enregistrement: 'N-7' }]));
    expect(r.etablissements_added).toBe(1);
    const e = await mock.devMockInvoke<Etablissement>('etablissement_get', { id: 7 });
    expect(e.numero_enregistrement).toBe('N-7');
  });

  it('importer_fichierIllisible_rienImporte', async () => {
    const r = await importer(btoa('PCREXP01 binaire'));
    expect(r.etablissements_added).toBe(0);
    expect(r.etablissement_champs_modifies).toBe(0);
  });
});
