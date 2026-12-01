import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { competenceDeadlines } from '../competenceDeadlines';
import type { CompetenceRef, CompetenceTravailleur, CompetenceTravailleurGeneral } from '../../types/domain';

// Aujourd'hui : 15/05/2026.
const ref = (id: number, propre: number, alerte = 3, libelle = `Compétence ${id}`): CompetenceRef => ({
  id, libelle, ordre: id, description: null, propre_appareil: propre, duree_validite_mois: 36, duree_alerte_mois: alerte,
});
const general = (refId: number, validated: number, peremption: string | null): CompetenceTravailleurGeneral => ({
  id: refId, travailleur_id: 1, competence_ref_id: refId, date_validation: '2023-01-01', date_peremption: peremption, validated,
});
const parAppareil = (refId: number, appareilId: number, validated: number, peremption: string | null): CompetenceTravailleur => ({
  id: refId, travailleur_id: 1, appareil_id: appareilId, competence_ref_id: refId, date_validation: '2023-01-01', date_peremption: peremption, validated,
});
const noLabel = () => undefined;

describe('competenceDeadlines', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('competenceDeadlines_generaleExpiree_retourneUneEcheanceExpiree', () => {
    const res = competenceDeadlines([ref(1, 0)], [general(1, 0, '2026-01-10')], [], noLabel);
    expect(res).toEqual([{ id: 'g-1', libelle: 'Compétence expirée : Compétence 1', deadline: '2026-01-10', alertMonths: 3 }]);
  });

  it('competenceDeadlines_dansLeDelaiDAlerte_retourneARenouveler', () => {
    const res = competenceDeadlines([ref(1, 0)], [general(1, 1, '2026-06-01')], [], noLabel);
    expect(res.map(r => r.libelle)).toEqual(['Compétence à renouveler : Compétence 1']);
  });

  it('competenceDeadlines_valideLoinDeLEcheance_neRetourneRien', () => {
    expect(competenceDeadlines([ref(1, 0)], [general(1, 1, '2028-01-01')], [], noLabel)).toEqual([]);
  });

  it('competenceDeadlines_permanenteOuInvalideeALaMain_neRetourneRien', () => {
    const res = competenceDeadlines([ref(1, 0), ref(2, 0)], [general(1, 1, null), general(2, 0, null)], [], noLabel);
    expect(res).toEqual([]);
  });

  it('competenceDeadlines_typeDeCompetenceChange_ignoreLaValidationObsolete', () => {
    expect(competenceDeadlines([ref(1, 1)], [general(1, 0, '2026-01-10')], [], noLabel)).toEqual([]);
    expect(competenceDeadlines([ref(2, 0)], [], [parAppareil(2, 7, 0, '2026-01-10')], noLabel)).toEqual([]);
  });

  it('competenceDeadlines_parAppareil_ajouteLaDesignationDeLAppareil', () => {
    const res = competenceDeadlines([ref(2, 1, 3, 'Mise sous tension')], [], [parAppareil(2, 7, 0, '2026-01-10')], id => (id === 7 ? 'Arceau' : undefined));
    expect(res).toEqual([{ id: 'a-7-2', libelle: 'Compétence expirée : Mise sous tension (Arceau)', deadline: '2026-01-10', alertMonths: 3 }]);
  });

  it('competenceDeadlines_parAppareilNonRequis_ignoree', () => {
    // Appareil retiré du travailleur ou n'exigeant plus la compétence : pas d'échéance (comme l'Habilitation).
    const nonRequise = { ...parAppareil(1, 10, 0, '2026-01-10'), requis: false };
    const requise = { ...parAppareil(1, 11, 0, '2026-01-10'), requis: true };
    const res = competenceDeadlines([ref(1, 1)], [], [nonRequise, requise], noLabel);
    expect(res.map(c => c.id)).toEqual(['a-11-1']);
  });

  it('competenceDeadlines_generaleNonRequise_ignoree', () => {
    // Travailleur sans appareil (décision C3) : compétence générale non exigée, comme competences_ok.
    const nonRequise = { ...general(1, 0, '2026-01-10'), requis: false };
    const requise = { ...general(2, 0, '2026-01-10'), requis: true };
    const res = competenceDeadlines([ref(1, 0), ref(2, 0)], [nonRequise, requise], [], noLabel);
    expect(res.map(c => c.id)).toEqual(['g-2']);
  });

  it('competenceDeadlines_referenceInconnue_ignoree', () => {
    expect(competenceDeadlines([], [general(9, 0, '2026-01-10')], [], noLabel)).toEqual([]);
  });

  it('competenceDeadlines_reponsesMalFormees_neLancePasDErreur', () => {
    const bad = {} as never;
    expect(competenceDeadlines(bad, bad, bad, noLabel)).toEqual([]);
  });
});
