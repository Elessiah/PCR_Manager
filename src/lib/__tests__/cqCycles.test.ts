import { describe, it, expect } from 'vitest';
import {
  aDesDonnees,
  currentCycleControles,
  dateACompleter,
  dateAVerifier,
  dateSaisie,
  echeancesInternesEnChaine,
  externeDate,
  NOTE_ANCIEN_REALISE,
  observationsEnregistrees,
  cycleMilestoneMonths,
  cycleOffsetMonths,
  filterCurrentCycles,
  interneLabel,
  isRealise,
  latestExterne,
  splitCqCycles,
} from '../cqCycles';
import { latestExterne as latestExterneLabels } from '../../modules/appareils/labels';
import type { ControleQualite } from '../../types/domain';

const base = { appareil_id: 1, organisme: null, realise_par: null, observations: null, created_at: '' };
const ext = (id: number, date: string, appareil_id = 1): ControleQualite =>
  ({ ...base, appareil_id, id, type_: 'externe', date_realisation: date, date_echeance: date, controle_externe_id: null, statut: 'realise' });
const int = (id: number, type_: string, date: string, externeId: number | null, statut = 'planifie', appareil_id = 1): ControleQualite =>
  ({ ...base, appareil_id, id, type_, date_realisation: statut === 'realise' ? date : null, date_echeance: date, controle_externe_id: externeId, statut });

/** Cycle complet généré par le trigger : +3 / +6 / +9 mois. */
const cycle = (externeId: number, d3: string, d6: string, d9: string, statuts: [string, string, string] = ['planifie', 'planifie', 'planifie']) => [
  int(externeId + 1, 'partiel_interne', d3, externeId, statuts[0]),
  int(externeId + 2, 'complet_interne', d6, externeId, statuts[1]),
  int(externeId + 3, 'partiel_interne', d9, externeId, statuts[2]),
];

describe('splitCqCycles', () => {
  it('aucun CQ : pas de cycle courant, historique vide', () => {
    expect(splitCqCycles([])).toEqual({ current: null, history: [], orphans: [] });
  });

  it('un seul cycle : externe + ses 3 internes, triés par échéance', () => {
    const internes = cycle(10, '2026-04-01', '2026-07-01', '2026-10-01');
    const { current, history, orphans } = splitCqCycles([internes[2], ext(10, '2026-01-01'), internes[0], internes[1]]);
    expect(current?.externe.id).toBe(10);
    expect(current?.internes.map(c => c.id)).toEqual([11, 12, 13]);
    expect(history).toEqual([]);
    expect(orphans).toEqual([]);
  });

  it('plusieurs cycles : le plus récent est courant, les autres en historique du plus récent au plus ancien', () => {
    const controles = [
      ext(10, '2023-01-01'), ...cycle(10, '2023-04-01', '2023-07-01', '2023-10-01'),
      ext(30, '2025-01-01'), ...cycle(30, '2025-04-01', '2025-07-01', '2025-10-01'),
      ext(20, '2024-01-01'), ...cycle(20, '2024-04-01', '2024-07-01', '2024-10-01'),
    ];
    const { current, history } = splitCqCycles(controles);
    expect(current?.externe.id).toBe(30);
    expect(current?.internes.map(c => c.controle_externe_id)).toEqual([30, 30, 30]);
    expect(history.map(h => h.externe.id)).toEqual([20, 10]);
    expect(history.map(h => h.closDate)).toEqual(['2025-01-01', '2024-01-01']);
  });

  it('ordre : date d\'échéance d\'abord, id ensuite (à date égale, id max)', () => {
    expect(splitCqCycles([ext(9, '2025-01-01'), ext(3, '2026-01-01')]).current?.externe.id).toBe(3);
    expect(splitCqCycles([ext(4, '2026-01-01'), ext(7, '2026-01-01'), ext(5, '2026-01-01')]).current?.externe.id).toBe(7);
    expect(latestExterne([ext(4, '2026-01-01'), ext(7, '2026-01-01')])?.id).toBe(7);
    expect(latestExterneLabels([ext(9, '2025-01-01'), ext(3, '2026-01-01')])?.id).toBe(3);
  });

  it('historique : réalisé / manqué (échéance passée avant l\'externe suivant) / clos', () => {
    const controles = [
      ext(10, '2025-01-01'),
      ...cycle(10, '2025-04-01', '2025-07-01', '2025-10-01', ['realise', 'planifie', 'planifie']),
      ext(20, '2025-08-15'), // nouveau cycle avant l'échéance du partiel 9 mois
    ];
    const [h] = splitCqCycles(controles).history;
    expect(h.internes.map(c => [c.id, c.etat])).toEqual([[11, 'realise'], [12, 'manque'], [13, 'clos']]);
  });

  it('échéance le jour même de l\'externe suivant : clos (pas manqué)', () => {
    const controles = [ext(10, '2025-01-01'), int(11, 'partiel_interne', '2025-04-01', 10), ext(20, '2025-04-01')];
    expect(splitCqCycles(controles).history[0].internes[0].etat).toBe('clos');
  });

  it('statut « en_retard » non réalisé compte comme non réalisé (manqué)', () => {
    const controles = [ext(10, '2025-01-01'), int(11, 'partiel_interne', '2025-04-01', 10, 'en_retard'), ext(20, '2025-06-01')];
    expect(splitCqCycles(controles).history[0].internes[0].etat).toBe('manque');
  });

  it('orphelins (externe NULL ou disparu) : jamais dans le cycle courant', () => {
    const controles = [
      ext(20, '2026-01-01'), ...cycle(20, '2026-04-01', '2026-07-01', '2026-10-01'),
      int(5, 'partiel_interne', '2025-04-01', null, 'realise'),
      int(6, 'complet_interne', '2025-07-01', 999),
    ];
    const { current, orphans } = splitCqCycles(controles);
    expect(current?.internes.map(c => c.id)).toEqual([21, 22, 23]);
    expect(orphans.map(c => [c.id, c.etat])).toEqual([[5, 'realise'], [6, 'clos']]);
  });

  it('sans aucun externe : pas de cycle courant, internes orphelins', () => {
    const { current, history, orphans } = splitCqCycles([int(5, 'partiel_interne', '2025-04-01', null)]);
    expect(current).toBeNull();
    expect(history).toEqual([]);
    expect(orphans).toHaveLength(1);
  });

  it('suppression de l\'externe le plus récent : l\'ancien cycle redevient courant', () => {
    const ancien = [ext(10, '2025-01-01'), ...cycle(10, '2025-04-01', '2025-07-01', '2025-10-01')];
    const recent = [ext(20, '2025-08-15'), ...cycle(20, '2025-11-15', '2026-02-15', '2026-05-15')];
    expect(splitCqCycles([...ancien, ...recent]).current?.externe.id).toBe(20);
    const apres = splitCqCycles(ancien);
    expect(apres.current?.externe.id).toBe(10);
    expect(apres.current?.internes.map(c => c.id)).toEqual([11, 12, 13]);
    expect(apres.history).toEqual([]);
  });
});

describe('currentCycleControles / filterCurrentCycles', () => {
  it('ne garde que l\'externe et les internes du cycle courant', () => {
    const controles = [
      ext(10, '2025-01-01'), ...cycle(10, '2025-04-01', '2025-07-01', '2025-10-01'),
      ext(20, '2026-01-01'), ...cycle(20, '2026-04-01', '2026-07-01', '2026-10-01'),
      int(5, 'partiel_interne', '2024-01-01', null),
    ];
    expect(currentCycleControles(controles).map(c => c.id)).toEqual([20, 21, 22, 23]);
    expect(currentCycleControles([int(5, 'partiel_interne', '2024-01-01', null)])).toEqual([]);
  });

  it('multi-appareils : filtre par appareil et conserve l\'ordre d\'origine', () => {
    const controles = [
      ext(10, '2025-01-01', 1), int(11, 'partiel_interne', '2025-04-01', 10, 'planifie', 1),
      ext(50, '2025-02-01', 2), int(51, 'partiel_interne', '2025-05-01', 50, 'planifie', 2),
      ext(20, '2026-01-01', 1), int(21, 'partiel_interne', '2026-04-01', 20, 'planifie', 1),
    ];
    expect(filterCurrentCycles(controles).map(c => c.id)).toEqual([50, 51, 20, 21]);
  });
});

describe('libellés de cycle', () => {
  it("décalage brut en mois depuis la date de l'externe (fin de mois bornée)", () => {
    expect(cycleOffsetMonths(ext(1, '2025-11-30'), { date_echeance: '2026-02-28' })).toBe(3);
    // Date de réalisation vide (héritée) : repli sur l'échéance.
    expect(cycleOffsetMonths({ date_echeance: '2026-01-15', date_realisation: '' }, { date_echeance: '2026-04-15' })).toBe(3);
  });

  it('jalons 3 / 6 / 9 mois calculés dans le cycle (deux partiels distincts)', () => {
    const { current } = splitCqCycles([ext(10, '2025-11-30'), ...cycle(10, '2026-02-28', '2026-05-30', '2026-08-30')]);
    expect(current!.internes.map(c => interneLabel(c, current))).toEqual([
      'Contrôle qualité partiel interne (3 mois)',
      'Contrôle qualité complet interne (6 mois)',
      'Contrôle qualité partiel interne (9 mois)',
    ]);
    expect(current!.internes.map(c => cycleMilestoneMonths(c, current))).toEqual([3, 6, 9]);
  });

  it("sans complet dans le cycle : repère sur l'écart avec l'externe ; orphelin : pas de jalon", () => {
    const e = ext(1, '2025-01-01');
    const p9 = int(4, 'partiel_interne', '2025-10-01', 1);
    expect(cycleMilestoneMonths(p9, { externe: e, internes: [p9] })).toBe(9);
    expect(interneLabel(p9)).toBe('Contrôle qualité partiel interne');
    expect(cycleMilestoneMonths(p9, null)).toBeNull();
  });
});

describe('données héritées (anciennes versions)', () => {
  it('isRealise : statut « realise » ou date de réalisation saisie (comme le backend)', () => {
    expect(isRealise({ statut: 'realise', date_realisation: null })).toBe(true);
    expect(isRealise({ statut: 'en_retard', date_realisation: '2026-05-02' })).toBe(true);
    expect(isRealise({ statut: 'planifie', date_realisation: '' })).toBe(false);
    expect(isRealise({ statut: 'planifie' })).toBe(false);
  });

  it('cycle courant = externe réalisé le plus récent, pas un ancien externe planifié à échéance future', () => {
    const ancienPlanifie: ControleQualite = { ...ext(1, '2026-12-15'), date_realisation: null, statut: 'planifie' };
    const reel = ext(10, '2026-11-30');
    const { current, history } = splitCqCycles([ancienPlanifie, reel, ...cycle(10, '2027-02-28', '2027-05-30', '2027-08-30')]);
    expect(current?.externe.id).toBe(10);
    expect(current?.internes).toHaveLength(3);
    expect(history.map(h => h.externe.id)).toEqual([1]);
  });
});

describe('aDesDonnees', () => {
  it('aucun champ, null ou blancs : faux', () => {
    expect(aDesDonnees({})).toBe(false);
    expect(aDesDonnees({ realise_par: null, organisme: '', observations: '   ' })).toBe(false);
  });

  it.each(['realise_par', 'organisme', 'observations'])('%s saisi : vrai', champ => {
    expect(aDesDonnees({ [champ]: 'Dr X' })).toBe(true);
  });
});

describe('dateACompleter / dateAVerifier (H3)', () => {
  it('« Réalisé » sans date ou date blanche : à compléter', () => {
    expect(dateACompleter({ statut: 'realise', date_realisation: null })).toBe(true);
    expect(dateACompleter({ statut: 'realise' })).toBe(true);
    expect(dateACompleter({ statut: 'realise', date_realisation: '  ' })).toBe(true);
  });

  it('daté ou non réalisé : rien à compléter', () => {
    expect(dateACompleter({ statut: 'realise', date_realisation: '2026-05-02' })).toBe(false);
    expect(dateACompleter({ statut: 'planifie', date_realisation: null })).toBe(false);
  });

  it("date strictement postérieure à aujourd'hui : à vérifier", () => {
    expect(dateAVerifier({ date_realisation: '2026-12-01' }, '2026-11-30')).toBe(true);
    expect(dateAVerifier({ date_realisation: '2026-11-30' }, '2026-11-30')).toBe(false);
    expect(dateAVerifier({ date_realisation: '2026-01-01T10:00:00' }, '2026-11-30')).toBe(false);
    expect(dateAVerifier({ date_realisation: null }, '2026-11-30')).toBe(false);
  });
});

describe('dateSaisie (cycle 6)', () => {
  it('date absente ou faite de blancs : null', () => {
    expect(dateSaisie(null)).toBeNull();
    expect(dateSaisie(' \t\n')).toBeNull();
  });

  it('date saisie : jour AAAA-MM-JJ', () => {
    expect(dateSaisie('2026-03-05T10:00:00')).toBe('2026-03-05');
  });

  it("dateAVerifier : une date faite de blancs n'est pas à vérifier", () => {
    expect(dateAVerifier({ date_realisation: '   ' }, '2026-11-30')).toBe(false);
  });
});

describe('dates faites de blancs et consigne de la migration 4 (cycle 5)', () => {
  it('isRealise : un planifié dont la date est faite de blancs n\'est pas réalisé', () => {
    expect(isRealise({ statut: 'planifie', date_realisation: ' \t' })).toBe(false);
  });

  it('externeDate : une date faite de blancs retombe sur l\'échéance', () => {
    expect(externeDate({ ...ext(1, '2026-01-15'), date_realisation: '  ' })).toBe('2026-01-15');
  });

  it('observationsEnregistrees : la consigne disparaît seulement quand le contrôle est « Réalisé »', () => {
    expect(observationsEnregistrees('realise', NOTE_ANCIEN_REALISE)).toBeNull();
    expect(observationsEnregistrees('planifie', NOTE_ANCIEN_REALISE)).toBe(NOTE_ANCIEN_REALISE);
    expect(observationsEnregistrees('realise', 'Conforme')).toBe('Conforme');
  });
});

describe('dates entourées de blancs (cycle 8)', () => {
  it('externeDate : une date de réalisation entourée de blancs donne le jour', () => {
    expect(externeDate({ ...ext(1, '2026-01-15'), date_realisation: ' 2026-01-14 ' })).toBe('2026-01-14');
  });
});

describe('echeancesInternesEnChaine', () => {
  const fait = (id: number, type_: string, echeance: string, realise: string) =>
    ({ ...int(id, type_, echeance, 10, 'realise'), date_realisation: realise });

  it('echeancesInternesEnChaine_rienDeRealise_referencePlus3kSansDeriveFinDeMois', () => {
    const { current } = splitCqCycles([ext(10, '2025-11-30'), ...cycle(10, '2026-02-28', '2026-05-30', '2026-08-30')]);

    expect([...echeancesInternesEnChaine(current).values()]).toEqual(['2026-02-28', '2026-05-30', '2026-08-30']);
  });

  it('echeancesInternesEnChaine_realisationTardive_suivantsDepuisLaRealisation', () => {
    const { current } = splitCqCycles([
      ext(10, '2026-01-10'),
      fait(11, 'partiel_interne', '2026-04-10', '2026-05-20'),
      int(12, 'complet_interne', '2026-07-10', 10),
      int(13, 'partiel_interne', '2026-10-10', 10),
    ]);

    expect([...echeancesInternesEnChaine(current).values()]).toEqual(['2026-04-10', '2026-08-20', '2026-11-20']);
  });

  it('echeancesInternesEnChaine_realiseApresUnNonRealise_repartDeSaRealisation', () => {
    const { current } = splitCqCycles([
      ext(10, '2026-01-31'),
      int(11, 'partiel_interne', '2026-04-30', 10),
      fait(12, 'complet_interne', '2026-07-31', '2026-08-15'),
      int(13, 'partiel_interne', '2026-10-31', 10),
    ]);

    expect([...echeancesInternesEnChaine(current).values()]).toEqual(['2026-04-30', '2026-07-31', '2026-11-15']);
  });

  it('echeancesInternesEnChaine_sansCycle_vide', () => {
    expect(echeancesInternesEnChaine(null).size).toBe(0);
  });

  it('splitCqCycles_historique_manqueSelonEcheanceEnChaine', () => {
    // Échéance enregistrée (trigger) 2025-07-01, mais 1er interne réalisé le 2025-05-20 :
    // échéance en chaîne du complet = 2025-08-20, après l'externe suivant du 2025-08-01.
    const [h] = splitCqCycles([
      ext(10, '2025-01-01'),
      fait(11, 'partiel_interne', '2025-04-01', '2025-05-20'),
      int(12, 'complet_interne', '2025-07-01', 10),
      ext(20, '2025-08-01'),
    ]).history;

    expect(h.internes.map(c => [c.id, c.echeance, c.etat])).toEqual([[11, '2025-04-01', 'realise'], [12, '2025-08-20', 'clos']]);
  });
});
