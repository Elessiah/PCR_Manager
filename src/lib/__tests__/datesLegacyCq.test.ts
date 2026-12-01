// Lot B (revue UI/UX 1) : calculs sur des dates héritées (« 2016/11/02 », « 02/11/2016 »),
// effacement d'une date collée année en tête, fuseaux explicites, bornes d'année uniques.
import { describe, it, expect } from 'vitest';
import { ANNEE_MAX, ANNEE_MIN, jourIso, maskFrDate, normalizeDateValue, validateDate } from '../dates';
import { ANNEE_MAX as ECH_MAX, ANNEE_MIN as ECH_MIN } from '../etablissementEcheances';
import { cycleOffsetMonths, externeDate, splitCqCycles } from '../cqCycles';
import { verificationDeadline } from '../deadlines';

describe('jourIso', () => {
  it('jourIso_formatsHerites_returnsIso', () => {
    expect(jourIso('2016/11/02')).toBe('2016-11-02');
    expect(jourIso('02/11/2016')).toBe('2016-11-02');
    expect(jourIso(' 2016-11-02 ')).toBe('2016-11-02');
    expect(jourIso('2016-11-02T10:00:00')).toBe('2016-11-02');
  });

  it('jourIso_illisibleOuVide_neRenvoiePasNull', () => {
    expect(jourIso(null)).toBe('');
    expect(jourIso('')).toBe('');
    expect(jourIso('2026-02-30')).toBe('2026-02-30');
  });
});

describe('calculs sur dates héritées', () => {
  it('verificationDeadline_dateAnneeEnTeteAvecSlash_ajouteLesMois', () => {
    expect(verificationDeadline({ type_: 'annuelle_interne', date_realisation: '2016/11/02' })).toBe('2017-11-02');
    expect(verificationDeadline({ type_: 'triennale_externe', date_realisation: '02/11/2016' })).toBe('2019-11-02');
  });

  it('externeDate_dateHeritee_returnsIso', () => {
    expect(externeDate({ id: 1, type_: 'externe', statut: 'realise', date_echeance: '2016-01-01', controle_externe_id: null, date_realisation: '2016/11/02' })).toBe('2016-11-02');
    expect(externeDate({ id: 1, type_: 'externe', statut: 'planifie', date_echeance: '02/11/2016', controle_externe_id: null, date_realisation: null })).toBe('2016-11-02');
  });

  it('cycleOffsetMonths_datesHeritees_calculeLEcart', () => {
    expect(cycleOffsetMonths({ date_echeance: '2016/01/15', date_realisation: '2016/01/10' }, { date_echeance: '2016/04/15' })).toBe(3);
  });

  it('splitCqCycles_echeanceInterneHeriteeAvantCloture_estManque', () => {
    const base = { statut: 'planifie' as const, controle_externe_id: null, date_realisation: null };
    const ext1 = { ...base, id: 1, type_: 'externe' as const, statut: 'realise' as const, date_echeance: '2016-01-10', date_realisation: '2016-01-10' };
    const int1 = { ...base, id: 2, type_: 'partiel_interne' as const, date_echeance: '2016/04/10', controle_externe_id: 1 };
    const ext2 = { ...base, id: 3, type_: 'externe' as const, statut: 'realise' as const, date_echeance: '2017-01-10', date_realisation: '2017-01-10' };
    const { history } = splitCqCycles([ext1, int1, ext2] as never);
    expect(history[0].internes[0].etat).toBe('manque');
  });
});

describe('maskFrDate : effacement d une date collée année en tête', () => {
  it('maskFrDate_effacementDeLaDatePastee_resteAnneeEnTete', () => {
    let t = '2016/11/02';
    const seen: string[] = [];
    while (t.length > 0) {
      t = maskFrDate(t.slice(0, -1), t);
      seen.push(t);
    }
    expect(seen).toEqual(['2016/11/0', '2016/11/', '2016/11', '2016/1', '2016/', '2016', '201', '20', '2', '']);
  });

  it('maskFrDate_saisieNormaleSansPrecedent_inchangee', () => {
    expect(maskFrDate('15031985')).toBe('15/03/1985');
    expect(maskFrDate('1503', '150')).toBe('15/03');
  });
});

describe('normalizeDateValue : fuseaux', () => {
  it('normalizeDateValue_decalageSansDeuxPoints_gardeLaDateEcrite', () => {
    expect(normalizeDateValue('1976-04-11T23:00:00+0100')).toBe('1976-04-11');
  });
});

describe('bornes d année', () => {
  it('bornes_uneSeuleDefinition', () => {
    expect([ECH_MIN, ECH_MAX]).toEqual([ANNEE_MIN, ANNEE_MAX]);
    expect(validateDate('2201-01-01')).toMatch(/n'est pas plausible/);
  });
});
