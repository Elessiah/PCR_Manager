import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { Habilitation, HabilitationStatus, Travailleur } from '../../types/domain';

// Le mock navigateur calcule l'habilitation comme habilitation.rs (check_date_*) : jour local,
// comparaison de dates ISO, fin de mois bornée, date future refusée, sans calcul de fuseau.

let travailleurId = 9100;

async function statut(dates: Record<string, unknown>): Promise<HabilitationStatus> {
  travailleurId += 1;
  await devMockInvoke('habilitation_update', { travailleurId, ...dates });
  return devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId });
}

/** Dosimétries (lot E) : inscription par habilitation_dosimetrie_set, pour un travailleur créé. */
async function statutDosimetries(passive: string | null, operationnelle: string | null): Promise<HabilitationStatus> {
  const id = await devMockInvoke<number>('travailleur_create', { nom: 'Dosi', prenom: 'Statut' });
  // Non inscrit (null) : aucun appel, l'inscription est définitive (décision E3).
  if (passive) await devMockInvoke('habilitation_dosimetrie_set', { travailleurId: id, typeDosimetrie: 'passive', dateInscription: passive });
  if (operationnelle) await devMockInvoke('habilitation_dosimetrie_set', { travailleurId: id, typeDosimetrie: 'operationnelle', dateInscription: operationnelle });
  return devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: id });
}

describe('devMockInvoke habilitation_compute — miroir des contrôles de date Rust', () => {
  afterEach(() => { vi.useRealTimers(); });

  describe('le 01/12/2026 à 23h30 (heure locale)', () => {
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date(2026, 11, 1, 23, 30, 0));
    });

    it('habilitationCompute_peremptionAujourdhui_visiteOk', async () => {
      const s = await statut({ visiteMedicaleDate: '2025-12-01', visiteMedicaleDatePeremption: '2026-12-01' });

      expect(s.details.visite_med_ok).toBe(true);
    });

    it('habilitationCompute_peremptionHier_visiteKo', async () => {
      const s = await statut({ visiteMedicaleDate: '2025-11-30', visiteMedicaleDatePeremption: '2026-11-30' });

      expect(s.details.visite_med_ok).toBe(false);
    });

    // Lot E : dosimétrie sans échéance — inscrit aux deux dosimétries, quelle que soit l'ancienneté.
    it('habilitationCompute_dosimetriesInscritesIlYaPlusDe2Ans_dosimetriesOk', async () => {
      const s = await statutDosimetries('2020-01-15', '2019-06-01');

      expect(s.details.dosimetries_ok).toBe(true);
    });

    it('habilitationCompute_uneSeuleDosimetrieInscrite_dosimetriesKo', async () => {
      const s = await statutDosimetries('2026-11-01', null);

      expect(s.details.dosimetries_ok).toBe(false);
    });

    it('habilitationCompute_dosimetriesDuJour_dosimetriesOk', async () => {
      const s = await statutDosimetries('2026-12-01', '2024-12-01');

      expect(s.details.dosimetries_ok).toBe(true);
    });
  });

  it('habilitationCompute_visite31JanvierPlus1Mois_okLe29Fevrier', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2024, 1, 29, 12, 0, 0));

    const s = await statut({ visiteMedicaleDate: '2024-01-31', visiteMedicaleDureeMois: 1 });

    expect(s.details.visite_med_ok).toBe(true);
  });

  it('habilitationCompute_visite31JanvierPlus1Mois_koLe01Mars', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2024, 2, 1, 0, 30, 0));

    const s = await statut({ visiteMedicaleDate: '2024-01-31', visiteMedicaleDureeMois: 1 });

    expect(s.details.visite_med_ok).toBe(false);
  });
});

// Miroir de commands::habilitation::enregistrer_dosimetrie (lot E).
describe('devMockInvoke habilitation_dosimetrie_set — miroir de enregistrer_dosimetrie', () => {
  async function creerTravailleur(numeroPassif: string | null = null): Promise<{ id: number }> {
    const id = await devMockInvoke<number>('travailleur_create', {
      nom: 'Dosi', prenom: 'Test', numeroPorteurDosimetriePassive: numeroPassif,
    });
    return { id };
  }
  const relire = (id: number) => devMockInvoke<Travailleur>('travailleur_get', { id });
  const habilitation = (id: number) => devMockInvoke<Habilitation>('habilitation_get_for_travailleur', { travailleurId: id });

  it('habilitationDosimetrieSet_passiveInscrit_enregistreDateEtNumeroNettoye', async () => {
    const t = await creerTravailleur();

    await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2025-02-10', numero: '  FOUR-1  ',
    });

    expect((await habilitation(t.id)).dosimetrie_passive_date).toBe('2025-02-10');
    expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBe('FOUR-1');
  });

  it('habilitationDosimetrieSet_operationnelleNumeroVide_stockeNull', async () => {
    const t = await creerTravailleur();

    await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'operationnelle', dateInscription: '2024-03-01', numero: '   ',
    });

    expect((await habilitation(t.id)).dosimetrie_operationnelle_date).toBe('2024-03-01');
    expect((await relire(t.id)).numero_dosimetrie_operationnelle).toBeNull();
  });

  it('habilitationDosimetrieSet_dateNulle_refuseeInscriptionConservee', async () => {
    const t = await creerTravailleur('P-9');
    await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2025-02-10', numero: 'P-9',
    });

    await expect(devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: null, numero: 'P-10',
    })).rejects.toBe("Date d'inscription à la dosimétrie passive est obligatoire. Ex. 15/03/2025.");

    expect((await habilitation(t.id)).dosimetrie_passive_date).toBe('2025-02-10');
    expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBe('P-9');
  });

  it('habilitationDosimetrieSet_dateVide_refuseeSansCreerHabilitation', async () => {
    const t = await creerTravailleur(null);

    await expect(devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'operationnelle', dateInscription: '   ', numero: 'OP-1',
    })).rejects.toMatch(/opérationnelle est obligatoire/);

    expect((await relire(t.id)).numero_dosimetrie_operationnelle ?? null).toBeNull();
  });

  it('habilitationDosimetrieSet_numeroAbsent_conserveLeNumero', async () => {
    const t = await creerTravailleur('P-9');

    await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2025-02-10',
    });

    expect((await habilitation(t.id)).dosimetrie_passive_date).toBe('2025-02-10');
    expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBe('P-9');
  });

  it('habilitationUpdate_formationSeule_neReecritPasLesDosimetries', async () => {
    const t = await creerTravailleur();
    await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2025-02-10', numero: 'P-1',
    });

    await devMockInvoke('habilitation_update', {
      travailleurId: t.id, dosimetriePassiveDate: null, formationRpTravailleursDate: '2025-03-01',
    });

    const h = await habilitation(t.id);
    expect(h.dosimetrie_passive_date).toBe('2025-02-10');
    expect(h.formation_rp_travailleurs_date).toBe('2025-03-01');
  });

  it('habilitationDosimetrieSet_typeInconnu_erreur', async () => {
    const t = await creerTravailleur();

    await expect(devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'xyz', dateInscription: '2025-02-10', numero: null,
    })).rejects.toBe('Type de dosimétrie inconnu.');
  });

  it('habilitationDosimetrieSet_travailleurInexistant_erreurSansNumero', async () => {
    const err = await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: 987654, typeDosimetrie: 'passive', dateInscription: '2025-02-10', numero: 'SECRET-9',
    }).catch((e: unknown) => String(e));

    expect(err).toContain("le travailleur n'existe plus");
    expect(err).not.toContain('SECRET-9');
  });

  it('habilitationDosimetrieSet_dateFuture_refuseeSansEcriture', async () => {
    const t = await creerTravailleur();
    const demain = new Date();
    demain.setDate(demain.getDate() + 1);
    const iso = `${demain.getFullYear()}-${String(demain.getMonth() + 1).padStart(2, '0')}-${String(demain.getDate()).padStart(2, '0')}`;

    const err = await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: iso, numero: 'P-1',
    }).catch((e: unknown) => String(e));

    expect(err).toContain("Date d'inscription à la dosimétrie passive ne peut pas être dans le futur.");

    expect((await habilitation(t.id)).dosimetrie_passive_date).toBeNull();
    expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBeNull();
  });

  it('habilitationDosimetrieSet_numero51Caracteres_refuseSansReprendreLaValeur', async () => {
    const t = await creerTravailleur('P-1');

    const err = await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'operationnelle', dateInscription: '2025-02-10', numero: `SECRET${'9'.repeat(45)}`,
    }).catch((e: unknown) => String(e));

    expect(err).toContain('Le numéro de dosimétrie opérationnelle ne doit pas dépasser 50 caractères.');
    expect(err).not.toContain('SECRET');
    expect((await habilitation(t.id)).dosimetrie_operationnelle_date).toBeNull();
  });

  it('habilitationDosimetrieSet_numeroAvecTabulation_refuseSansReprendreLaValeur', async () => {
    const t = await creerTravailleur('P-1');

    const err = await devMockInvoke('habilitation_dosimetrie_set', {
      travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2025-02-10', numero: 'SECRET\t42',
    }).catch((e: unknown) => String(e));

    expect(err).toContain('Le numéro de dosimétrie passive contient un caractère non autorisé (tabulation ou retour à la ligne).');
    expect(err).not.toContain('SECRET');
  });

  it('travailleurCreate_numerosAvecEspacesDeBord_enregistresNettoyes', async () => {
    const id = await devMockInvoke<number>('travailleur_create', {
      nom: 'Dosi', prenom: 'Test', numeroPorteurDosimetriePassive: '  P-9  ', numeroDosimetrieOperationnelle: '   ',
    });

    const t = await relire(id);

    expect(t.numero_porteur_dosimetrie_passive).toBe('P-9');
    expect(t.numero_dosimetrie_operationnelle).toBeNull();
  });

  it('travailleurUpdate_numeroOperationnel51Caracteres_refuse', async () => {
    const t = await creerTravailleur();

    const err = await devMockInvoke('travailleur_update', {
      id: t.id, nom: 'Dosi', prenom: 'Test', numeroDosimetrieOperationnelle: 'O'.repeat(51),
    }).catch((e: unknown) => String(e));

    expect(err).toContain('Le numéro de dosimétrie opérationnelle ne doit pas dépasser 50 caractères.');
    expect((await relire(t.id)).numero_dosimetrie_operationnelle).toBeNull();
  });
  // Data-integrity cycle 2 : date d'inscription enregistrée devenue « future » (ancienne saisie,
  // import) — simulée en inscrivant le 01/06/2027 puis en revenant au 01/01/2026.
  describe('date future déjà enregistrée', () => {
    afterEach(() => { vi.useRealTimers(); });

    async function inscritLe01062027(): Promise<{ id: number }> {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date(2027, 5, 1, 12, 0, 0));
      const t = await creerTravailleur();
      await devMockInvoke('habilitation_dosimetrie_set', { travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2027-06-01' });
      vi.setSystemTime(new Date(2026, 0, 1, 12, 0, 0));
      return t;
    }

    it('habilitationDosimetrieSet_dateFutureEnregistreeInchangee_numeroEnregistre', async () => {
      const t = await inscritLe01062027();

      await devMockInvoke('habilitation_dosimetrie_set', {
        travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2027-06-01', numero: 'FOUR-3',
      });

      expect((await habilitation(t.id)).dosimetrie_passive_date).toBe('2027-06-01');
      expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBe('FOUR-3');
    });

    it('habilitationDosimetrieSet_autreDateFuture_refusee', async () => {
      const t = await inscritLe01062027();

      const err = await devMockInvoke('habilitation_dosimetrie_set', {
        travailleurId: t.id, typeDosimetrie: 'passive', dateInscription: '2027-06-02', numero: 'FOUR-3',
      }).catch((e: unknown) => String(e));

      expect(err).toContain('ne peut pas être dans le futur.');
      expect((await habilitation(t.id)).dosimetrie_passive_date).toBe('2027-06-01');
      expect((await relire(t.id)).numero_porteur_dosimetrie_passive).toBeNull();
    });

    it('habilitationDosimetrieSet_dateFutureDeLAutreDosimetrie_refusee', async () => {
      const t = await inscritLe01062027();

      const err = await devMockInvoke('habilitation_dosimetrie_set', {
        travailleurId: t.id, typeDosimetrie: 'operationnelle', dateInscription: '2027-06-01',
      }).catch((e: unknown) => String(e));

      expect(err).toContain("Date d'inscription à la dosimétrie opérationnelle ne peut pas être dans le futur.");
      expect((await habilitation(t.id)).dosimetrie_operationnelle_date).toBeNull();
    });
  });
});
