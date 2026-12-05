import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { ControleQualite, Etablissement, Travailleur } from '../../types/domain';

// Le mock navigateur doit rejeter comme Tauri : avec une CHAÎNE, et les mêmes messages que le Rust.

function nirKey(body13: string): string {
  const b = body13.replace('2A', '19').replace('2B', '18');
  return String(97 - Number(BigInt(b) % 97n)).padStart(2, '0');
}

const base = { etablissementId: 1, nom: 'Dupont', prenom: 'Marie' };

describe('devMockInvoke — validations miroir du backend', () => {
  it('rejette un NSS à la clé incorrecte avec un message string', async () => {
    const err = await devMockInvoke('travailleur_create', { ...base, numeroSecuriteSociale: '185037512345600' })
      .catch((e: unknown) => e);
    expect(typeof err).toBe('string');
    expect(err).toContain('clé du n° de sécurité sociale');
  });

  it('stocke le NSS normalisé (sans espaces)', async () => {
    const body = '1850375123456';
    const id = await devMockInvoke<number>('travailleur_create', {
      ...base,
      numeroSecuriteSociale: `1 85 03 75 123 456 ${nirKey(body)}`,
    });
    const t = await devMockInvoke<Travailleur>('travailleur_get', { id });
    expect(t.numero_securite_sociale).toBe(`${body}${nirKey(body)}`);
  });

  it('rejette une date inexistante en nommant le champ', async () => {
    await expect(devMockInvoke('travailleur_create', { ...base, dateNaissance: '1985-02-30' }))
      .rejects.toMatch(/^Date de naissance : le 30\/02\/1985 n'existe pas/);
    await expect(devMockInvoke('travailleur_create', { ...base, dateNaissance: '0985-02-03' }))
      .rejects.toMatch(/l'année 985 n'est pas plausible/);
  });

  it('rejette un SIRET dont la clé de Luhn est fausse', async () => {
    await expect(devMockInvoke('etablissement_create', { denomination: 'Clinique', siret: '123 456 789 00016' }))
      .rejects.toMatch(/clé de contrôle incorrecte/);
  });

  it('rejette un email sans domaine', async () => {
    await expect(devMockInvoke('travailleur_create', { ...base, email: 'marie@clinique' }))
      .rejects.toMatch(/il manque le domaine/);
  });

  it('refuse un numéro de série déjà utilisé', async () => {
    await devMockInvoke('appareil_create', { etablissementId: 1, designation: 'Salle 1', numeroSerie: 'SN-42', utilisationPartagee: 0 });
    await expect(devMockInvoke('appareil_create', { etablissementId: 1, designation: 'Salle 2', numeroSerie: ' sn-42 ', utilisationPartagee: 0 }))
      .rejects.toMatch(/^Un appareil avec ce numéro de série existe déjà/);
  });
});

describe('devMockInvoke — contrôle qualité externe (miroir du trigger trg_generer_cq_internes)', () => {
  it('créer un CQ externe produit exactement 3 internes : partiel (+3), complet (+6), partiel (+9)', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau CQ', utilisationPartagee: 0 });
    const externeId = await devMockInvoke<number>('controle_qualite_create', {
      appareilId, type: 'externe', dateRealisation: '2025-01-15', dateEcheance: '2025-01-15', statut: 'realise',
    });
    const all = await devMockInvoke<ControleQualite[]>('controle_qualite_list');
    const mine = all.filter(c => c.appareil_id === appareilId);
    expect(mine).toHaveLength(4);
    const internes = mine.filter(c => c.type_ !== 'externe').sort((a, b) => a.date_echeance.localeCompare(b.date_echeance));
    expect(internes.map(c => [c.type_, c.date_echeance, c.statut, c.controle_externe_id])).toEqual([
      ['partiel_interne', '2025-04-15', 'planifie', externeId],
      ['complet_interne', '2025-07-15', 'planifie', externeId],
      ['partiel_interne', '2025-10-15', 'planifie', externeId],
    ]);
  });

  it('fin de mois : échéances bornées au dernier jour du mois (30/11 → 28/02, 30/05, 30/08)', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau fin de mois', utilisationPartagee: 0 });
    await devMockInvoke('controle_qualite_create', {
      appareilId, type: 'externe', dateRealisation: '2026-11-30', dateEcheance: '2026-11-30', statut: 'realise',
    });
    const all = await devMockInvoke<ControleQualite[]>('controle_qualite_list');
    const echeances = all
      .filter(c => c.appareil_id === appareilId && c.type_ !== 'externe')
      .map(c => c.date_echeance)
      .sort();
    expect(echeances).toEqual(['2027-02-28', '2027-05-30', '2027-08-30']);
  });

  it('un CQ interne ne se crée pas à la main (exactement 3 internes par cycle)', async () => {
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau CQ 2', utilisationPartagee: 0 });
    await expect(devMockInvoke('controle_qualite_create', { appareilId, type: 'partiel_interne', dateEcheance: '2025-04-15', statut: 'planifie' }))
      .rejects.toMatch(/planifiés automatiquement/);
    const all = await devMockInvoke<ControleQualite[]>('controle_qualite_list');
    expect(all.filter(c => c.appareil_id === appareilId)).toHaveLength(0);
  });

  it("refuse un CQ sans date d'échéance ; supprimer un externe supprime ses internes non réalisés", async () => {
    await expect(devMockInvoke('controle_qualite_create', { appareilId: 1, type: 'externe', statut: 'realise' }))
      .rejects.toMatch(/^La date d'échéance est obligatoire/);
    const appareilId = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'Arceau CQ 3', utilisationPartagee: 0 });
    const externeId = await devMockInvoke<number>('controle_qualite_create', { appareilId, type: 'externe', dateEcheance: '2025-01-15', dateRealisation: '2025-01-15', statut: 'realise' });
    await devMockInvoke('controle_qualite_delete', { id: externeId });
    const all = await devMockInvoke<ControleQualite[]>('controle_qualite_list');
    expect(all.filter(c => c.appareil_id === appareilId)).toHaveLength(0);
  });
});

describe('devMockInvoke — rejets en chaîne (comme Tauri)', () => {
  const rejected = (p: Promise<unknown>) => p.then(() => { throw new Error('aurait dû être rejeté'); }, (e: unknown) => e);

  it('chaque rejet de validation est une chaîne, jamais une Error', async () => {
    const errs = await Promise.all([
      rejected(devMockInvoke('travailleur_create', { ...base, numeroSecuriteSociale: '12345' })),
      rejected(devMockInvoke('etablissement_create', { denomination: 'Clinique', siret: '732 829 320' })),
      rejected(devMockInvoke('etablissement_create', { denomination: 'Clinique', email: 'contact.clinique.fr' })),
      rejected(devMockInvoke('habilitation_update', { travailleurId: 1, visiteMedicaleDate: '2025-02-30' })),
      rejected(devMockInvoke('verification_create', { appareilId: 1, type: 'annuelle_interne' })),
    ]);
    for (const e of errs) expect(typeof e).toBe('string');
    expect(errs[0]).toMatch(/15 chiffres/);
    expect(errs[1]).toMatch(/14 chiffres/);
    expect(errs[2]).toMatch(/@/);
    expect(errs[3]).toMatch(/^Date de visite médicale : le 30\/02\/2025 n'existe pas/);
    expect(errs[4]).toMatch(/^La date de réalisation est obligatoire/);
  });

  it('travailleur : nom/prénom obligatoires, mise à jour soumise aux mêmes règles', async () => {
    await expect(devMockInvoke('travailleur_create', { ...base, nom: '   ' })).rejects.toMatch(/^Le nom est obligatoire/);
    await expect(devMockInvoke('travailleur_create', { ...base, prenom: '' })).rejects.toMatch(/^Le prénom est obligatoire/);
    const id = await devMockInvoke<number>('travailleur_create', { ...base });
    await expect(devMockInvoke('travailleur_update', { id, ...base, email: 'marie@clinique' })).rejects.toMatch(/domaine/);
    await expect(devMockInvoke('travailleur_update', { id, ...base, dateDebutActivite: '2024-13-01' }))
      .rejects.toMatch(/^Date de début d'activité : /);
  });

  it('établissement : dénomination obligatoire, SIRET normalisé (sans espaces)', async () => {
    await expect(devMockInvoke('etablissement_create', { denomination: ' ' })).rejects.toMatch(/dénomination .* obligatoire/);
    const id = await devMockInvoke<number>('etablissement_create', { denomination: 'Clinique', siret: '732 829 320 00074' });
    const etabs = await devMockInvoke<Etablissement[]>('etablissement_list');
    expect(etabs.find(e => e.id === id)?.siret).toBe('73282932000074');
    await expect(devMockInvoke('etablissement_update', { id, denomination: 'Clinique', siret: '73282932000075' }))
      .rejects.toMatch(/clé de contrôle incorrecte/);
  });

  it('habilitation : péremption antérieure à la visite, durée et délai hors bornes', async () => {
    await expect(devMockInvoke('habilitation_update', { travailleurId: 1, visiteMedicaleDate: '2025-06-01', visiteMedicaleDatePeremption: '2025-01-01' }))
      .rejects.toMatch(/péremption .* postérieure à la date de la visite/);
    await expect(devMockInvoke('habilitation_update', { travailleurId: 1, visiteMedicaleDureeMois: 0 }))
      .rejects.toMatch(/entre 1 et 120 mois \(saisi : 0\)/);
    await expect(devMockInvoke('habilitation_update', { travailleurId: 1, delaiAlerteVisiteMed: 121 }))
      .rejects.toMatch(/Délai d'alerte « visite médicale » .*saisi : 121/);
  });

  it('appareil : désignation obligatoire, année et tension invalides, doublon de n° de série en modification', async () => {
    await expect(devMockInvoke('appareil_create', { etablissementId: 1, designation: '', utilisationPartagee: 0 }))
      .rejects.toMatch(/désignation .* obligatoire/);
    await expect(devMockInvoke('appareil_create', { etablissementId: 1, designation: 'X', anneeMiseEnService: 1949, utilisationPartagee: 0 }))
      .rejects.toMatch(/saisi : 1949/);
    await expect(devMockInvoke('appareil_create', { etablissementId: 1, designation: 'X', tensionNominaleKv: 0, utilisationPartagee: 0 }))
      .rejects.toMatch(/tension nominale doit être un nombre positif/);

    const a = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'A', numeroSerie: 'SN-UPD-1', utilisationPartagee: 0 });
    const b = await devMockInvoke<number>('appareil_create', { etablissementId: 1, designation: 'B', numeroSerie: 'SN-UPD-2', utilisationPartagee: 0 });
    // Garder son propre numéro est autorisé.
    await expect(devMockInvoke('appareil_update', { id: a, etablissementId: 1, designation: 'A', numeroSerie: 'SN-UPD-1', utilisationPartagee: 0 })).resolves.toBeUndefined();
    await expect(devMockInvoke('appareil_update', { id: b, etablissementId: 1, designation: 'B', numeroSerie: 'sn-upd-1', utilisationPartagee: 0 }))
      .rejects.toMatch(/^Un appareil avec ce numéro de série existe déjà .*: A\)/);
  });

  it('formation : date obligatoire, jamais dans le futur, au moins un travailleur', async () => {
    await expect(devMockInvoke('formation_set', { travailleurIds: [1], appareilId: 1, dateFormation: '' }))
      .rejects.toMatch(/date de formation .*obligatoire/i);
    const apresDemain = new Date(Date.now() + 2 * 86_400_000).toISOString().slice(0, 10);
    await expect(devMockInvoke('formation_set', { travailleurIds: [1], appareilId: 1, dateFormation: apresDemain }))
      .rejects.toMatch(/ne peut pas être dans le futur/);
    await expect(devMockInvoke('formation_set', { travailleurIds: [], appareilId: 1, dateFormation: '2025-01-01' }))
      .rejects.toMatch(/^Impossible d'enregistrer la formation : cochez au moins un travailleur/);
  });
});
