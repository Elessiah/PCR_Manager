import { describe, it, expect } from 'vitest';
import { ajouterJours, ajouterMois, allerA, borner, horsBornes, semainesDuMois } from '../calendrier';

describe('calendrier — semainesDuMois (lundi en premier)', () => {
  it('semainesDuMois_moisCommencantUnLundi_premiereCaseEstLe1er', () => {
    const semaines = semainesDuMois(2024, 0);
    expect(semaines[0][0]).toBe('2024-01-01');
  });

  it('semainesDuMois_moisCommencantUnDimanche_completeAvecLeMoisPrecedent', () => {
    const semaines = semainesDuMois(2024, 8);
    expect(semaines[0]).toEqual([
      '2024-08-26', '2024-08-27', '2024-08-28', '2024-08-29', '2024-08-30', '2024-08-31', '2024-09-01',
    ]);
    expect(semaines).toHaveLength(6);
    expect(semaines[5][6]).toBe('2024-10-06');
  });

  it('semainesDuMois_fevrier28JoursDebutantUnLundi_quatreSemaines', () => {
    expect(semainesDuMois(2021, 1)).toHaveLength(4);
  });
});

describe('calendrier — arithmétique de dates', () => {
  it('ajouterMois_31JanvierAnneeBissextile_rameneAu29Fevrier', () => {
    expect(ajouterMois('2024-01-31', 1)).toBe('2024-02-29');
  });

  it('ajouterMois_versLAnneePrecedente_changeDAnnee', () => {
    expect(ajouterMois('2024-01-15', -1)).toBe('2023-12-15');
  });

  it('allerA_31VersMoisCourt_rameneAuDernierJour', () => {
    expect(allerA('2024-03-31', 2023, 1)).toBe('2023-02-28');
  });

  it('ajouterJours_finDeMois_passeAuMoisSuivant', () => {
    expect(ajouterJours('2024-02-28', 2)).toBe('2024-03-01');
  });
});

describe('calendrier — bornes min / max (incluses)', () => {
  it('horsBornes_veilleDuMin_vrai', () => {
    expect(horsBornes('2024-01-09', '2024-01-10', '2024-01-20')).toBe(true);
  });

  it('horsBornes_egalAuMin_faux', () => {
    expect(horsBornes('2024-01-10', '2024-01-10', '2024-01-20')).toBe(false);
  });

  it('horsBornes_egalAuMax_faux', () => {
    expect(horsBornes('2024-01-20', '2024-01-10', '2024-01-20')).toBe(false);
  });

  it('horsBornes_lendemainDuMax_vrai', () => {
    expect(horsBornes('2024-01-21', '2024-01-10', '2024-01-20')).toBe(true);
  });

  it('horsBornes_borneIllisible_ignoree', () => {
    expect(horsBornes('1900-01-01', 'abc', '')).toBe(false);
  });

  it('borner_avantLeMin_renvoieLeMin', () => {
    expect(borner('2024-01-01', '2024-01-10', '2024-01-20')).toBe('2024-01-10');
  });

  it('borner_apresLeMax_renvoieLeMax', () => {
    expect(borner('2024-02-01', '2024-01-10', '2024-01-20')).toBe('2024-01-20');
  });

  it('borner_dansLesBornes_inchange', () => {
    expect(borner('2024-01-15', '2024-01-10', '2024-01-20')).toBe('2024-01-15');
  });
});
