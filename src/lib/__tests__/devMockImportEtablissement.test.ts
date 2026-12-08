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

// Fichier transmis par morceaux (lot S), comme le tableau de bord : ici en un seul morceau.
const transmettre = async (fileB64: string) => {
  const f = await mock.devMockInvoke<string>('data_import_fichier_debut', {});
  await mock.devMockInvoke('data_import_fichier_ajouter', { fichier: f, morceau: fileB64 });
  return f;
};
type RattachementTest = { ligne: number; fusionnerDans?: number; denomination?: string };
const analyserFichier = (fichier: string, rattachements?: RattachementTest[]) =>
  mock.devMockInvoke<AnalyseImport>('data_import_analyser', { fichier, code: 'AB3KD7XQ2M', rattachements: rattachements ?? null });
/** Décision du 08/12/2026 : établissement sans correspondant par son nom, choix simulé de
 *  l'utilisateur (comme l'étape « Établissements » du tableau de bord) : ligne d'id 1 sans SIRET
 *  contradictoire « Fusionner dans » l'établissement n°1, sinon « Créer une nouvelle entreprise »
 *  sous le nom du fichier. */
const choixParDefaut = (a: AnalyseImport): RattachementTest[] =>
  (a.etablissements_a_rattacher ?? []).map(e => (e.siret === null || e.meme_siret === 1) && lignesFichier[e.ligne]?.id === 1
    ? { ligne: e.ligne, fusionnerDans: 1 }
    : { ligne: e.ligne, denomination: e.denomination });
let lignesFichier: Array<{ id?: unknown }> = [];
const lireLignes = (fileB64: string) => {
  try {
    const json = JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(fileB64), c => c.charCodeAt(0)))) as { etablissements?: Array<{ id?: unknown }> };
    const vus = new Set<unknown>();
    lignesFichier = (json.etablissements ?? []).filter(e => {
      if (typeof e.id !== 'number') return true;
      if (vus.has(e.id)) return false;
      vus.add(e.id);
      return true;
    });
  } catch {
    lignesFichier = [];
  }
};
/** Analyse comme le tableau de bord : première analyse, puis, si des établissements sont à placer,
 *  seconde analyse avec les choix (`rattachements`, ou le choix simulé par défaut). */
const analyserAvecChoix = async (f: string, fileB64: string, rattachements?: RattachementTest[]) => {
  lireLignes(fileB64);
  const premiere = await analyserFichier(f);
  if (!premiere.rattachements_requis) return { analyse: premiere, rattachements: [] as RattachementTest[] };
  const choix = rattachements ?? choixParDefaut(premiere);
  return { analyse: await analyserFichier(f, choix), rattachements: choix };
};
const analyser = async (fileB64: string, rattachements?: RattachementTest[]) =>
  (await analyserAvecChoix(await transmettre(fileB64), fileB64, rattachements)).analyse;
// Comme le tableau de bord : analyse puis import avec l'appariement vu.
// Les choix sont accompagnés des différences affichées (choixEtablissement de l'étape des conflits).
type ChoixTest = { etablissementId: number; champsImportes: string[]; conflitsVus?: unknown[] };
const importer = async (fileB64: string, choix: ChoixTest[] = [], rattachementsChoisis?: RattachementTest[]) => {
  const f = await transmettre(fileB64);
  const { analyse, rattachements } = await analyserAvecChoix(f, fileB64, rattachementsChoisis);
  const { appariement_etablissements: appariementVu, conflits_etablissement: conflits } = analyse;
  const existant = (id: number) => appariementVu.some(s => s.startsWith(`existant:${id}:`));
  const choixEtablissement = choix.map(c => (c.conflitsVus !== undefined || !existant(c.etablissementId) ? c : {
    ...c,
    conflitsVus: (conflits.find(x => x.etablissement_id === c.etablissementId)?.champs ?? [])
      .map(ch => ({ champ: ch.champ, valeurActuelle: ch.valeur_actuelle, valeurImportee: ch.valeur_importee })),
  }));
  return mock.devMockInvoke<ImportResultExtended>('data_import_encrypted', { fichier: f, code: 'AB3KD7XQ2M', choixEtablissement, appariementVu, rattachements });
};
const etab = () => mock.devMockInvoke<Etablissement>('etablissement_get', { id: 1 });

const SIRET_B = '44332108900007';

describe('devMockInvoke — data_import_analyser', () => {
  it('analyser_valeursDifferentes_listeLesConflitsSeulement', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: '12345678900015', ville: ' Paris ', site_internet: 'www.a.fr' }]);
    const r = await analyser(f);
    expect(r.conflits_etablissement).toEqual([{
      etablissement_id: 1,
      denomination: 'Clinique Saint-Exupéry [DEV]',
      champs: [
        { champ: 'denomination', libelle: 'Dénomination', est_date: false, groupe: null, valeur_actuelle: 'Clinique Saint-Exupéry [DEV]', valeur_importee: 'Clinique Importée' },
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
    // SIRET renseignés des deux côtés et différents : un autre établissement (règle du lot A).
    const r = await analyser(fichier([{ id: 1, denomination: 'Autre', siret: SIRET_B }]));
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
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: '12345678900015' }]);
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

  it('analyser_envoiIrsnSeul_listeAussiLEcheanceParDefaut', async () => {
    await mock.devMockInvoke('etablissement_update_echeances', {
      id: 1, numeroEnregistrement: null, enregistrementDateEcheance: null, irsnDateEnvoi: '2025-01-10', irsnDateEcheance: '2026-01-10',
    });
    const r = await analyser(fichier([{ id: 1, irsn_date_envoi: '2026-06-01' }]));
    expect(r.conflits_etablissement[0].champs.map(c => [c.champ, c.groupe, c.valeur_importee])).toEqual([
      ['irsn_date_envoi', 'irsn', '2026-06-01'],
      ['irsn_date_echeance', 'irsn', '2027-06-01'],
    ]);
  });

  it('importer_choixEnvoiIrsnSeul_groupeEntier', async () => {
    await mock.devMockInvoke('etablissement_update_echeances', {
      id: 1, numeroEnregistrement: null, enregistrementDateEcheance: null, irsnDateEnvoi: '2025-01-10', irsnDateEcheance: '2026-01-10',
    });
    await importer(fichier([{ id: 1, irsn_date_envoi: '2026-06-01' }]), [{ etablissementId: 1, champsImportes: ['irsn_date_envoi'] }]);
    const e = await etab();
    expect(e.irsn_date_envoi).toBe('2026-06-01');
    expect(e.irsn_date_echeance).toBe('2027-06-01');
  });

  it('importer_champVideValeurInvalide_nonReprise', async () => {
    const r = await importer(fichier([{ id: 1, site_internet: 'site sans point' }]));
    expect(r.etablissement_champs_modifies).toBe(0);
    expect((await etab()).site_internet).toBeNull();
  });

  it('importer_idEnDouble_premiereLigneSeulement', async () => {
    await importer(fichier([{ id: 1, denomination: 'X' }, { id: 1, denomination: 'Y' }]), [{ etablissementId: 1, champsImportes: ['denomination'] }]);
    expect((await etab()).denomination).toBe('X');
  });

  it('importer_etablissementNouveau_ajoute', async () => {
    const r = await importer(fichier([{ id: 7, denomination: 'Autre', siret: SIRET_B, numero_enregistrement: 'N-7' }]));
    expect(r.etablissements_added).toBe(1);
    const e = await mock.devMockInvoke<Etablissement>('etablissement_get', { id: 7 });
    expect(e.numero_enregistrement).toBe('N-7');
  });

  // ── Appariement commun à l'analyse et à l'import (miroir de apparier_etablissements) ──

  it('importer_memeNomSiretContradictoire_creationChoisieSousUnAutreNom', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Saint-Exupéry [DEV]', siret: SIRET_B, adresse: '9 rue Neuve' }]);
    const premiere = await analyser(f, []);
    expect(premiere.rattachements_requis).toBe(true);
    expect(premiere.etablissements_a_rattacher).toEqual([{ ligne: 0, denomination: 'Clinique Saint-Exupéry [DEV]', siret: SIRET_B, meme_siret: null, meme_nom: 1 }]);
    const creation = [{ ligne: 0, denomination: 'Clinique Saint-Exupéry (Lyon)' }];
    expect((await analyser(f, creation)).conflits_etablissement).toEqual([]);
    const r = await importer(f, [{ etablissementId: 1, champsImportes: ['adresse'] }], creation);
    expect(r.etablissements_added).toBe(1);
    expect((await etab()).siret).toBe('12345678900015');
    const liste = await mock.devMockInvoke<Etablissement[]>('etablissement_list', {});
    expect(liste.find(e => e.siret === SIRET_B)?.id).not.toBe(1);
    expect(liste.find(e => e.siret === SIRET_B)?.denomination).toBe('Clinique Saint-Exupéry (Lyon)');
  });

  it('importer_memeNomQueLePosteCreationRefusee', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Saint-Exupéry [DEV]', siret: SIRET_B }]);
    await expect(importer(f, [], [{ ligne: 0, denomination: ' clinique saint-exupéry [dev] ' }])).rejects.toThrow(/s'appelle déjà/);
    expect((await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length).toBe(1);
  });

  it('importer_sansChoix_refuseRienNEstEcrit', async () => {
    const f = fichier([{ id: 1, denomination: 'Autre Société', ville: 'Lyon' }]);
    const t = await transmettre(f);
    const { appariement_etablissements: appariementVu } = await analyserFichier(t);
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: t, code: 'AB3KD7XQ2M', choixEtablissement: [], appariementVu, rattachements: [] }))
      .rejects.toThrow(mock.RATTACHEMENT_REQUIS);
    expect((await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length).toBe(1);
    expect((await etab()).ville).toBe('Paris');
  });

  it('importer_idFichierDifferentMemeSiret_conflitSurIdBase', async () => {
    const f = fichier([{ id: 9, denomination: 'Clinique Renommée', siret: '12345678900015' }]);
    // Même SIRET, autre nom : jamais fusionné sans le choix de l'utilisateur (décision du 08/12/2026).
    expect((await analyser(f, []))['etablissements_a_rattacher']?.[0].meme_siret).toBe(1);
    const fusion = [{ ligne: 0, fusionnerDans: 1 }];
    const a = await analyser(f, fusion);
    expect(a.conflits_etablissement.map(c => c.etablissement_id)).toEqual([1]);
    const r = await importer(f, [{ etablissementId: 1, champsImportes: ['denomination'] }], fusion);
    expect(r.etablissements_added).toBe(0);
    expect((await etab()).denomination).toBe('Clinique Renommée');
  });

  it('importer_deuxLignesMemeEtablissement_secondeSansFusion', async () => {
    const f = fichier([
      { id: 1, denomination: 'Clinique Saint-Exupéry [DEV]', siret: '12345678900015', site_internet: 'www.a.fr' },
      { id: 2, denomination: 'Clinique Importée', siret: '12345678900015', telephone: '01 23 45 67 89' },
    ]);
    // Seconde ligne d'un autre nom : l'utilisateur la fusionne dans le même établissement.
    const fusion = [{ ligne: 1, fusionnerDans: 1 }];
    expect((await analyser(f, fusion)).conflits_etablissement).toEqual([]);
    const r = await importer(f, [], fusion);
    expect(r.etablissements_added).toBe(0);
    expect((await etab()).denomination).toBe('Clinique Saint-Exupéry [DEV]');
  });

  it('importer_fichierIllisible_rienImporte', async () => {
    const r = await importer(btoa('PCREXP01 binaire'));
    expect(r.etablissements_added).toBe(0);
    expect(r.etablissement_champs_modifies).toBe(0);
  });
});

describe('devMockInvoke — import établissement (revue data-integrity 2)', () => {
  it('importer_conflitsVusDifferents_refuseSansEcrire', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: '12345678900015', site_internet: 'www.a.fr' }]);
    const vus = [{ champ: 'denomination', valeurActuelle: 'Ancien nom', valeurImportee: 'Clinique Importée' }];
    await expect(importer(f, [{ etablissementId: 1, champsImportes: ['denomination'], conflitsVus: vus }]))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    const e = await etab();
    expect(e.denomination).toBe('Clinique Saint-Exupéry [DEV]');
    expect(e.site_internet).toBeNull();
  });

  it('importer_conflitsVusIdentiques_choixApplique', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée', siret: '12345678900015' }]);
    const vus = [{ champ: 'denomination', valeurActuelle: 'Clinique Saint-Exupéry [DEV]', valeurImportee: 'Clinique Importée' }];
    await importer(f, [{ etablissementId: 1, champsImportes: ['denomination'], conflitsVus: vus }]);
    expect((await etab()).denomination).toBe('Clinique Importée');
  });

  it('analyser_statutHorsListe_nonPropose', async () => {
    const r = await analyser(fichier([{ id: 1, siret: '12345678900015', statut_juridique: 'SNC' }]));
    expect(r.conflits_etablissement).toEqual([]);
  });

  it('analyser_telephoneEtEmailAutreForme_aucunConflit', async () => {
    const r = await analyser(fichier([{ id: 1, siret: '12345678900015', telephone: '0123456789', email: 'Contact@Clinique-Dev.FR' }]));
    expect(r.conflits_etablissement).toEqual([]);
  });

  it('importer_nouveauNomVide_creeSousNomParDefautSansKbis', async () => {
    const f = fichier([{ id: 7, denomination: ' ', siret: SIRET_B, kbis_chemin: 'documents/kbis.pdf', telephone: '+33 4 72 12 34 56' }]);
    const r = await importer(f);
    expect(r.etablissements_added).toBe(1);
    const e = await mock.devMockInvoke<Etablissement>('etablissement_get', { id: 7 });
    expect(e.denomination).toBe(mock.DENOMINATION_PAR_DEFAUT);
    expect(e.kbis_chemin).toBeNull();
    expect(e.telephone).toBe('04 72 12 34 56');
  });

  it('importer_nouveauSansDenomination_demandeALUtilisateur', async () => {
    // Dénomination absente : l'utilisateur la place (aucune perte de ses données).
    const f = fichier([{ id: 7, siret: SIRET_B }]);
    expect((await analyser(f, [])).etablissements_a_rattacher?.[0].denomination).toBe(mock.DENOMINATION_PAR_DEFAUT);
    const r = await importer(f, [], [{ ligne: 0, denomination: 'Cabinet Sud' }]);
    expect(r.etablissements_added).toBe(1);
    expect((await mock.devMockInvoke<Etablissement>('etablissement_get', { id: 7 })).denomination).toBe('Cabinet Sud');
  });
});

describe('devMockInvoke — import établissement (revue data-integrity 3)', () => {
  const nbEtabs = async () => (await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length;

  it('importer_denominationVide_reimportAucunDoublon', async () => {
    await mock.devMockInvoke('etablissement_create', { denomination: 'Cabinet Voisin' });
    const f = fichier([{ id: 2, denomination: '' }]);
    const premier = await importer(f);
    const second = await importer(f);
    expect(premier.etablissements_added).toBe(1);
    expect(second.etablissements_added).toBe(0);
    expect(await nbEtabs()).toBe(3);
  });

  it('importer_conflitsVusEtablissementPlusApparie_refuseSansEcrire', async () => {
    // SIRET du fichier ≠ SIRET de la base : l'établissement 1 n'est plus apparié (créé à part).
    const f = fichier([{ id: 1, denomination: 'Autre', siret: SIRET_B, ville: 'Lyon' }]);
    const vus = [{ champ: 'ville', valeurActuelle: null, valeurImportee: 'Lyon' }];
    await expect(importer(f, [{ etablissementId: 1, champsImportes: ['ville'], conflitsVus: vus }]))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    expect(await nbEtabs()).toBe(1);
  });
});

describe('devMockInvoke — import établissement (revue data-integrity 4)', () => {
  const nbEtabs = async () => (await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length;

  it('importer_deuxLignesNomVideSansSiret_deuxEtablissementsCrees', async () => {
    const r = await importer(fichier([{ id: 5, denomination: '' }, { id: 6, denomination: '' }]), [], [{ ligne: 0, denomination: 'Sans nom 1' }, { ligne: 1, denomination: 'Sans nom 2' }]);
    expect(r.etablissements_added).toBe(2);
    expect(await nbEtabs()).toBe(3);
  });

  it('analyser_renvoieAppariementParLigne', async () => {
    const r = await analyser(fichier([{ id: 1, denomination: 'Clinique Saint-Exupéry [DEV]' }, { id: 7, denomination: 'Autre' }]));
    expect(r.appariement_etablissements).toHaveLength(2);
    expect(r.appariement_etablissements[0]).toMatch(/^existant:1:\[/);
    expect(r.appariement_etablissements[1]).toBe('nouveau');
  });

  it('importer_appariementVuDifferent_refuseSansEcrire', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Saint-Exupéry [DEV]' }, { id: 7, denomination: 'Autre' }]);
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: await transmettre(f), code: 'AB3KD7XQ2M', choixEtablissement: [], appariementVu: ['nouveau', 'nouveau'], rattachements: [{ ligne: 1, denomination: 'Autre' }] }))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    expect(await nbEtabs()).toBe(1);
  });
});

describe('devMockInvoke — import établissement (revue data-integrity 5)', () => {
  const nbEtabs = async () => (await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length;

  it('importer_deuxLignesNomParDefaut_deuxEtablissementsCrees', async () => {
    const r = await importer(fichier([{ id: 5, denomination: mock.DENOMINATION_PAR_DEFAUT }, { id: 6, denomination: mock.DENOMINATION_PAR_DEFAUT }]), [], [{ ligne: 0, denomination: 'Sans nom 1' }, { ligne: 1, denomination: 'Sans nom 2' }]);
    expect(r.etablissements_added).toBe(2);
    expect(await nbEtabs()).toBe(3);
  });

  it('importer_sansAppariementVu_refuse', async () => {
    const f = fichier([{ id: 7, denomination: 'Autre' }]);
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: await transmettre(f), code: 'AB3KD7XQ2M', choixEtablissement: [] }))
      .rejects.toThrow(/appariementVu/);
    expect(await nbEtabs()).toBe(1);
  });

  it('importer_etablissementModifieApresAnalyse_refuse', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Saint-Exupéry [DEV]', site_internet: 'www.a.fr' }]);
    const { appariement_etablissements: appariementVu } = await analyser(f);
    await mock.devMockInvoke('etablissement_update', { id: 1, denomination: 'Clinique Saint-Exupéry [DEV]', ville: 'Lyon' });
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: await transmettre(f), code: 'AB3KD7XQ2M', choixEtablissement: [], appariementVu }))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    expect((await etab()).site_internet ?? null).toBeNull();
  });
});

describe('devMockInvoke — import établissement (revue data-integrity 6)', () => {
  const nbEtabs = async () => (await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length;

  it('importer_ligneSansNomAvantLigneSiret_etablissementAuSiretReserveALaLigneSiret', async () => {
    await importer(fichier([{ id: 3, denomination: '', siret: SIRET_B }, { id: 4, denomination: 'Autre' }]));
    const r = await importer(fichier([{ id: 5, denomination: '' }, { id: 6, denomination: '', siret: SIRET_B }]), [], [{ ligne: 0, denomination: 'Sans nom' }]);
    expect(r.etablissements_added).toBe(1);
    expect(await nbEtabs()).toBe(4);
  });

  it('analyser_denominationNomParDefaut_aucunConflit', async () => {
    const r = await analyser(fichier([{ id: 4, denomination: '  établissement IMPORTÉ  (sans dénomination) ' }]));
    expect(r.conflits_etablissement).toEqual([]);
  });

  it('importer_denominationNomParDefautChoisie_nomLocalConserve', async () => {
    await importer(fichier([{ id: 4, denomination: mock.DENOMINATION_PAR_DEFAUT }]), [{ etablissementId: 1, champsImportes: ['denomination'] }]);
    expect((await etab()).denomination).toBe('Clinique Saint-Exupéry [DEV]');
  });

  it('importer_nomFaitDeFeffSeul_pasTraiteCommeSansNom', async () => {
    await importer(fichier([{ id: 3, denomination: '' }, { id: 4, denomination: 'Autre' }]));
    const r = await importer(fichier([{ id: 9, denomination: '\uFEFF' }, { id: 10, denomination: 'Autre' }]), [], [{ ligne: 0, denomination: 'Feff' }]);
    expect(r.etablissements_added).toBe(1);
    expect(await nbEtabs()).toBe(4);
  });
});

describe('devMockInvoke — import établissement (revue sécurité 2)', () => {
  it('importer_autreFichierMemeAppariement_refuseSansEcrire', async () => {
    const { appariement_etablissements: appariementVu } = await analyser(fichier([{ id: 1, ville: 'Lyon' }]));
    const autre = fichier([{ id: 1, ville: 'Nice' }]);
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: await transmettre(autre), code: 'AB3KD7XQ2M', choixEtablissement: [], appariementVu, rattachements: [{ ligne: 0, fusionnerDans: 1 }] }))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    expect((await etab()).ville).not.toBe('Nice');
  });

  it('importer_choixSansConflitsVus_refuseSansEcrire', async () => {
    const f = fichier([{ id: 1, denomination: 'Clinique Importée' }]);
    const { appariement_etablissements: appariementVu } = await analyser(f);
    const choixEtablissement = [{ etablissementId: 1, champsImportes: ['denomination'] }];
    await expect(mock.devMockInvoke('data_import_encrypted', { fichier: await transmettre(f), code: 'AB3KD7XQ2M', choixEtablissement, appariementVu, rattachements: [{ ligne: 0, fusionnerDans: 1 }] }))
      .rejects.toThrow(mock.ETABLISSEMENT_MODIFIE);
    expect((await etab()).denomination).toBe('Clinique Saint-Exupéry [DEV]');
  });

  it('analyser_1001Etablissements_refuse', async () => {
    const lignes = Array.from({ length: mock.MAX_ETABLISSEMENTS + 1 }, (_, k) => ({ denomination: `Etab ${k}` }));
    await expect(analyser(fichier(lignes))).rejects.toThrow(mock.TROP_D_ETABLISSEMENTS);
  });

  it('importer_ville501Caracteres_nonReprise', async () => {
    await importer(fichier([{ id: 1, ville: 'a'.repeat(501) }]));
    expect((await etab()).ville).not.toBe('a'.repeat(501));
  });

  it('importer_adresseAvecCaractereDeControle_nonReprise', async () => {
    await importer(fichier([{ id: 1, adresse: '12 rue\u0007de Paris' }]));
    expect((await etab()).adresse).not.toBe('12 rue\u0007de Paris');
  });
});

describe('devMockInvoke — data_import_encrypted, numéros de dosimétrie non repris', () => {
  const fichierTravailleurs = (travailleurs: unknown[]) =>
    btoa(String.fromCharCode(...new TextEncoder().encode(JSON.stringify({ etablissements: [], travailleurs }))));

  it('import_numeroTropLongOuTabulation_nomSignaleUneFoisSansLeNumero', async () => {
    const f = fichierTravailleurs([
      { nom: 'Dupont', prenom: 'Jean', numero_porteur_dosimetrie_passive: 'P'.repeat(51) },
      { nom: 'Dupont', prenom: 'Jean', numero_dosimetrie_operationnelle: 'OP\t1' },
      { nom: 'Martin', prenom: 'Léa', numero_porteur_dosimetrie_passive: ' P-1 ' },
    ]);

    const r = await importer(f);

    expect(r.numeros_dosimetrie_non_repris).toEqual(['Jean Dupont']);
  });

  it('import_sansTravailleurs_aucunSignalement', async () => {
    const r = await importer(fichier([]));

    expect(r.numeros_dosimetrie_non_repris).toEqual([]);
  });
});

// Revue sécurité du lot T, cycle 2 : dénominations validées comme le Rust
// (validators::valider_denomination, nom_fichier_affichable).
describe('devMockInvoke — dénominations (revue sécurité du lot T)', () => {
  const INTERDITS = ['Clinique‮kraP', 'Cli\nnique', 'A⁦B', 'A‏B', 'Cli\u0085nique'];

  it('creerEtModifier_caractereInterditOuTropLong_refuse', async () => {
    for (const nom of INTERDITS) {
      await expect(mock.devMockInvoke('etablissement_create', { denomination: nom })).rejects.toThrow(/caractère non autorisé/);
      await expect(mock.devMockInvoke('etablissement_update', { id: 1, denomination: nom })).rejects.toThrow(/caractère non autorisé/);
    }
    await expect(mock.devMockInvoke('etablissement_create', { denomination: 'é'.repeat(501) })).rejects.toThrow(/500 caractères/);
    await expect(mock.devMockInvoke('etablissement_create', { denomination: ' 　 ' })).rejects.toThrow(/obligatoire/);
    expect((await etab()).denomination).toBe('Clinique Saint-Exupéry [DEV]');
  });

  it('creerEtAnalyser_caractereSansLargeur_refuseEtRetireALAffichage', async () => {
    // Revue sécurité du lot T, cycle 3 (validators::caractere_invisible).
    for (const c of ['\u200b', '\u200c', '\u200d', '\u2060', '\ufeff']) {
      await expect(mock.devMockInvoke('etablissement_create', { denomination: `Cab${c}inet` })).rejects.toThrow(/caractère non autorisé/);
    }
    const f = fichier([{ id: 5, denomination: '\ufeffCab\u200binet\u2060' }]);
    const noms = ((await analyser(f, [])).etablissements_a_rattacher ?? []).map(e => e.denomination);
    expect(noms).toEqual(['Cabinet']);
  });

  it('creer_blancsAutourRetiresCommeRust', async () => {
    const id = await mock.devMockInvoke<number>('etablissement_create', { denomination: '  Cabinet Nord  ' });
    expect((await mock.devMockInvoke<Etablissement>('etablissement_get', { id })).denomination).toBe('Cabinet Nord');
    await mock.devMockInvoke('etablissement_update', { id: 1, denomination: '  Clinique Saint-Exupéry [DEV]  ' });
    expect((await etab()).denomination).toBe('Clinique Saint-Exupéry [DEV]');
  });

  it('importerCreer_nomInterdit_refuseSansEcrireNiRecopierLeNom', async () => {
    const f = fichier([{ id: 7, denomination: 'Autre Société' }]);
    for (const nom of [...INTERDITS, 'x'.repeat(501)]) {
      const err = await importer(f, [], [{ ligne: 0, denomination: nom }]).then(() => null, (e: unknown) => String(e));
      expect(err).toMatch(/Import interrompu, aucune donnée n'a été modifiée\. La dénomination/);
      expect(err).not.toContain(nom);
    }
    expect((await mock.devMockInvoke<Etablissement[]>('etablissement_list', {})).length).toBe(1);
  });

  it('analyser_nomDuFichierAfficheSansCaractereInterditNiLongueurExcessive', async () => {
    const f = fichier([
      { id: 5, denomination: 'Clinique‮kraP\nB' },
      { id: 6, denomination: 'x'.repeat(2000) },
      { id: 8, denomination: '‮⁦' },
    ]);
    const noms = ((await analyser(f, [])).etablissements_a_rattacher ?? []).map(e => e.denomination);
    expect(noms[0]).toBe('CliniquekraP B');
    expect([...noms[1]].length).toBe(500);
    expect(noms[2]).toBe(mock.DENOMINATION_PAR_DEFAUT);
  });

  it('importerConflit_denominationAvecCaractereInterdit_jamaisProposee', async () => {
    // « Fusionner dans » : la dénomination du fichier n'est proposée que si elle est valide.
    const conflits = async (nom: string) =>
      (await analyser(fichier([{ id: 7, denomination: nom }]), [{ ligne: 0, fusionnerDans: 1 }])).conflits_etablissement
        .flatMap(c => c.champs.filter(ch => ch.champ === 'denomination').map(ch => ch.valeur_importee));
    expect(await conflits('Autre Société')).toEqual(['Autre Société']);
    expect(await conflits('Autre‮Société')).toEqual([]);
  });
});
