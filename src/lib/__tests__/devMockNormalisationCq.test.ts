import { describe, it, expect } from 'vitest';
import { jalonsTrigger, jalonsTriggerReels, normaliserStatutsCqMock, NOTE_ANCIEN_REALISE } from '../__mocks__/dev-data';
import type { ControleQualite } from '../../types/domain';

const AUJ = '2026-11-30';

function cq(id: number, over: Partial<ControleQualite> = {}): ControleQualite {
  return {
    id,
    appareil_id: 1,
    type_: 'partiel_interne',
    date_realisation: null,
    date_echeance: '2026-04-15',
    controle_externe_id: 1,
    organisme: null,
    realise_par: null,
    statut: 'planifie',
    observations: null,
    created_at: '2026-01-15T00:00:00Z',
    ...over,
  };
}

/** Externe 1 (15/01/2026) et ses 3 internes du trigger (ids 2, 3, 4). */
function cycle(): ControleQualite[] {
  return [
    cq(1, { type_: 'externe', controle_externe_id: null, date_echeance: '2026-01-15', date_realisation: '2026-01-15', statut: 'realise' }),
    cq(2, { date_echeance: '2026-04-15' }),
    cq(3, { type_: 'complet_interne', date_echeance: '2026-07-15' }),
    cq(4, { date_echeance: '2026-10-15' }),
  ];
}

describe('normaliserStatutsCqMock (miroir de normaliser_statuts_cq)', () => {
  it('date de réalisation passée sans statut « Réalisé » → « Réalisé »', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: AUJ };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 1, laisses: [] });
    expect(liste[1].statut).toBe('realise');
  });

  it('« En retard » avant l\'échéance → « Planifié » ; échéance atteinte : inchangé', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], statut: 'en_retard', date_echeance: AUJ };
    liste[3] = { ...liste[3], statut: 'en_retard', date_echeance: '2026-12-01' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan.corriges).toBe(1);
    expect(liste[1].statut).toBe('en_retard');
    expect(liste[3].statut).toBe('planifie');
  });

  it("« Réalisé » sans date d'un interne du cycle courant → « Planifié », date vidée", () => {
    const liste = cycle();
    liste[2] = { ...liste[2], statut: 'realise', date_realisation: '' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 1, laisses: [] });
    expect(liste[2]).toMatchObject({ statut: 'planifie', date_realisation: null });
  });

  it("« Réalisé » sans date d'un externe : laissé tel quel", () => {
    const liste = cycle();
    liste[0] = { ...liste[0], date_realisation: null };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [1] });
    expect(liste[0].statut).toBe('realise');
  });

  it("« Réalisé » sans date d'un interne d'un ancien cycle : laissé tel quel", () => {
    const liste = [
      ...cycle(),
      cq(10, { type_: 'externe', controle_externe_id: null, date_echeance: '2025-01-15', date_realisation: '2025-01-15', statut: 'realise' }),
      cq(11, { controle_externe_id: 10, date_echeance: '2025-04-15', statut: 'realise' }),
    ];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [11] });
  });

  it('« Réalisé » sans date dont une copie planifiée deviendrait un doublon : laissé tel quel', () => {
    const liste = [...cycle(), cq(5, { date_echeance: '2026-04-15' })];
    liste[1] = { ...liste[1], statut: 'realise' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [2] });
  });

  it('« Réalisé » sans date d\'un interne détaché : laissé tel quel', () => {
    const liste = [cq(7, { controle_externe_id: null, statut: 'realise' })];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [7] });
    expect(liste[0].statut).toBe('realise');
  });

  it('« Réalisé » sans date d\'un doublon exact : seul le premier repasse planifié', () => {
    const liste = [...cycle(), cq(5, { date_echeance: '2026-04-15', statut: 'realise' })];
    liste[1] = { ...liste[1], statut: 'realise' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 1, laisses: [5] });
    expect(liste.find(c => c.id === 2)?.statut).toBe('planifie');
    expect(liste.find(c => c.id === 5)?.statut).toBe('realise');
  });

  it('date de réalisation qui n’est pas une date (texte passé) : laissée et listée', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: '15/03/2025' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [2] });
    expect(liste[1].statut).toBe('planifie');
  });

  it('date de réalisation d’une année non plausible (1850) : laissée et listée, comme le backend', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: '1850-03-01' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [2] });
  });

  it('date de réalisation en 1900 (borne basse) : « Réalisé »', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: '1900-01-01' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 1, laisses: [] });
  });

  it('date de réalisation future : laissée et listée', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: '2026-12-01' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [2] });
    expect(liste[1].statut).toBe('planifie');
  });
});

describe('jalonsTrigger', () => {
  it('fin de mois : formule ancienne non bornée et formule bornée', () => {
    expect(jalonsTrigger('2025-11-30', 3)).toEqual(['2026-03-02', '2026-02-28']);
  });

  it('milieu de mois : la formule bornée retombe sur le même mois', () => {
    expect(jalonsTrigger('2026-01-15', 6)).toEqual(['2026-07-15', '2026-07-31']);
  });
});

describe('jalonsTriggerReels', () => {
  it('fin de mois : formule bornée puis ancienne', () => {
    expect(jalonsTriggerReels('2026-01-31', 3)).toEqual(['2026-04-30', '2026-05-01']);
  });

  it('milieu de mois : le dernier jour du mois n\'est pas un jalon', () => {
    expect(jalonsTriggerReels('2026-01-15', 3)).toEqual(['2026-04-15', '2026-04-15']);
  });
});

describe('normaliserStatutsCqMock — cycle 4 (jalon occupé, note)', () => {
  const externe31 = () => cq(1, { type_: 'externe', controle_externe_id: null, date_echeance: '2026-01-31', date_realisation: '2026-01-31', statut: 'realise' });

  it('normaliser_dernierJourDuMoisHorsFormule_laisse', () => {
    const liste = [...cycle(), cq(5, { date_echeance: '2026-04-30', statut: 'realise' })];
    liste[1] = { ...liste[1], statut: 'realise', date_realisation: '2026-04-10' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [5] });
  });

  it('normaliser_jalonRealiseALAutreFormule_laisse', () => {
    const liste = [externe31(), cq(2, { date_echeance: '2026-04-30', statut: 'realise', date_realisation: '2026-04-20' }), cq(5, { date_echeance: '2026-05-01', statut: 'realise' })];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [5] });
  });

  it('normaliser_jalonOccupeParUnPlanifie_laisse', () => {
    const liste = [externe31(), cq(2, { date_echeance: '2026-04-30' }), cq(5, { date_echeance: '2026-05-01', statut: 'realise' })];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [5] });
  });

  it('normaliser_conversionObservationsVides_poseLaNote', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], statut: 'realise', observations: ' ' };

    normaliserStatutsCqMock(liste, AUJ);

    expect(liste[1]).toMatchObject({ statut: 'planifie', observations: NOTE_ANCIEN_REALISE });
  });

  it('normaliser_conversionObservationsSaisies_conservees', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], statut: 'realise', observations: 'Conforme' };

    normaliserStatutsCqMock(liste, AUJ);

    expect(liste[1]).toMatchObject({ statut: 'planifie', observations: 'Conforme' });
  });
});

describe('normaliserStatutsCqMock — jalons du trigger', () => {
  it('« Réalisé » sans date hors jalon (créé à la main) : laissé', () => {
    const liste = [...cycle(), cq(5, { type_: 'complet_interne', date_echeance: '2026-03-01', statut: 'realise' })];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [5] });
    expect(liste[4].statut).toBe('realise');
  });

  it('« Réalisé » sans date sur un jalon déjà réalisé avec une date : laissé', () => {
    const liste = [...cycle(), cq(5, { date_echeance: '2026-04-15', statut: 'realise' })];
    liste[1] = { ...liste[1], statut: 'realise', date_realisation: '2026-04-10' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 0, laisses: [5] });
    expect(liste[4].statut).toBe('realise');
  });

  it('« Réalisé » sans date sur le jalon ancienne formule (non borné) : planifié', () => {
    const liste = [
      cq(1, { type_: 'externe', controle_externe_id: null, date_echeance: '2025-11-30', date_realisation: '2025-11-30', statut: 'realise' }),
      cq(2, { date_echeance: '2026-03-02', statut: 'realise' }),
    ];

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(bilan).toEqual({ corriges: 1, laisses: [] });
    expect(liste[1].statut).toBe('planifie');
  });

  it('date faite de blancs (Unicode compris) → enregistrée null, statut inchangé', () => {
    const liste = cycle();
    liste[2] = { ...liste[2], date_realisation: '  ' };

    normaliserStatutsCqMock(liste, AUJ);

    expect([liste[2].date_realisation, liste[2].statut]).toEqual([null, 'planifie']);
  });
});

describe('normaliserStatutsCqMock — dates entourées de blancs (cycle 8)', () => {
  it('date future entourée de blancs : enregistrée nette, reste planifiée, laissée', () => {
    const liste = cycle();
    liste[1] = { ...liste[1], date_realisation: ' 2042-01-01' };

    const bilan = normaliserStatutsCqMock(liste, AUJ);

    expect(liste[1].date_realisation).toBe('2042-01-01');
    expect(liste[1].statut).toBe('planifie');
    expect(bilan.laisses).toContain(2);
  });

  it('échéance entourée de blancs : enregistrée nette', () => {
    const liste = cycle();
    liste[3] = { ...liste[3], date_echeance: ' 2026-10-15 ' };

    normaliserStatutsCqMock(liste, AUJ);

    expect(liste[3].date_echeance).toBe('2026-10-15');
  });
});
