import { describe, it, expect } from 'vitest';
import {
  appareilAlertDelay,
  appareilEcheances,
  chaineCq,
  derniereVerification,
  echeanceVt,
  elementsJamaisFaits,
  estAction,
  prioriteEcheances,
  statutAppareil,
  urlFicheAppareil,
  type AppareilEcheance,
  type DonneesAppareils,
} from '../appareilEcheances';
import { splitCqCycles } from '../cqCycles';
import { addMonthsIso, todayIso } from '../dates';
import type { ControleQualite, Document, VerificationTechnique, VtInterneGrille } from '../../types/domain';

const APPAREIL = { id: 1, designation: 'Arceau bloc', date_mise_en_service: null as string | null };

function verif(over: Partial<VerificationTechnique>): VerificationTechnique {
  return { id: 1, appareil_id: 1, type_: 'annuelle_interne', date_realisation: '2025-03-10', realise_par: null, organisme: null, observations: null, created_at: '', ...over };
}
function cq(over: Partial<ControleQualite>): ControleQualite {
  return { id: 10, appareil_id: 1, type_: 'externe', date_realisation: '2025-01-10', date_echeance: '2025-01-10', controle_externe_id: null, organisme: null, realise_par: null, statut: 'realise', observations: null, created_at: '', ...over };
}
function doc(entity_type: string, entity_id: number): Document {
  return { id: 99, entity_type, entity_id, type_document: 'rapport', nom_fichier: 'r.pdf', chemin_relatif: 'x', uploaded_at: '2025-01-01' };
}
function grille(over: Partial<VtInterneGrille>): VtInterneGrille {
  return {
    verification_id: 1, appareil_id: 1, date_realisation: '2025-03-10', intervenant: 'PCR', salle: 'Salle 1',
    detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: '2025-01-01',
    reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 5, reglage_mode: 'Scopie',
    dose_1m: 1, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0, items: [], ...over,
  };
}
function donnees(over: Partial<DonneesAppareils> = {}): DonneesAppareils {
  return { verifications: [], controles: [], grilles: [], documents: [], pannes: [], preventives: [], ...over };
}
function echeance(over: Partial<AppareilEcheance>): AppareilEcheance {
  return { id: 'x', appareilId: 1, kind: 'vt_interne', categorie: 'verification', libelle: '', deadline: null, alertMonths: 1, status: 'valide', ...over };
}
const parId = (list: AppareilEcheance[], id: string) => list.find(e => e.id === id);

describe('appareilAlertDelay', () => {
  it('appareilAlertDelay_configValue_returnsConfigured', () => {
    expect(appareilAlertDelay('vt_interne', { vt_interne: 4 })).toBe(4);
  });

  it('appareilAlertDelay_missingOrZero_returnsDefault', () => {
    expect(appareilAlertDelay('controle_qualite', { controle_qualite: 0 })).toBe(2);
    expect(appareilAlertDelay('vt_interne', {})).toBe(1);
    expect(appareilAlertDelay('vt_externe', null)).toBe(3);
  });
});

describe('echeanceVt / derniereVerification', () => {
  it('echeanceVt_lastInterne_plus12Months', () => {
    expect(echeanceVt([verif({ date_realisation: '2025-03-10' })], 'annuelle_interne', null)).toEqual({ derniere: '2025-03-10', deadline: '2026-03-10' });
  });

  it('echeanceVt_noVt_miseEnServicePlusPeriod', () => {
    expect(echeanceVt([], 'annuelle_interne', '2025-01-15').deadline).toBe('2026-01-15');
    expect(echeanceVt([], 'triennale_externe', '2025-01-15').deadline).toBe('2028-01-15');
  });

  it('echeanceVt_noVtNoMiseEnService_null', () => {
    expect(echeanceVt([], 'triennale_externe', null)).toEqual({ derniere: null, deadline: null });
  });

  it('derniereVerification_sameDay_highestIdWins', () => {
    const v = [verif({ id: 3 }), verif({ id: 7 }), verif({ id: 5, date_realisation: '2024-01-01' })];
    expect(derniereVerification(v, 'annuelle_interne')?.id).toBe(7);
  });
});

describe('chaineCq', () => {
  const externe = cq({ id: 10, date_realisation: '2025-01-10' });
  const interne = (id: number, date: string | null, mois: number) =>
    cq({ id, type_: mois === 6 ? 'complet_interne' : 'partiel_interne', controle_externe_id: 10, date_realisation: date, date_echeance: addMonthsIso('2025-01-10', mois), statut: date ? 'realise' : 'planifie' });

  it('chaineCq_externeNotRealised_noProchainExterne', () => {
    const planifie = cq({ id: 10, date_realisation: null, statut: 'planifie' });
    expect(chaineCq(splitCqCycles([planifie]).current).prochainExterne).toBeNull();
  });

  it('chaineCq_ninthMonthInterneRealised_prochainExterneIsItsDatePlus3', () => {
    const cycle = splitCqCycles([externe, interne(11, '2025-04-10', 3), interne(12, '2025-07-10', 6), interne(13, '2025-10-20', 9)]).current;
    expect(chaineCq(cycle).prochainExterne).toBe('2026-01-20');
  });

  it('chaineCq_ninthMonthNotRealised_prochainExterneIsExternePlus12', () => {
    const cycle = splitCqCycles([externe, interne(11, '2025-04-10', 3), interne(12, null, 6), interne(13, null, 9)]).current;
    expect(chaineCq(cycle).prochainExterne).toBe('2026-01-10');
  });
});

describe('appareilEcheances', () => {
  it('appareilEcheances_noControleWithMiseEnService_cqExternePlus12Months', () => {
    const list = appareilEcheances({ ...APPAREIL, date_mise_en_service: '2025-02-01' }, donnees(), {});
    expect(parId(list, 'cq_externe_suivant-1')?.deadline).toBe('2026-02-01');
  });

  it('appareilEcheances_noControleNoMiseEnService_cqExterneNonRenseigne', () => {
    const list = appareilEcheances(APPAREIL, donnees(), {});
    expect(list.filter(e => e.kind === 'cq_externe' || e.kind === 'cq_interne')).toEqual([
      expect.objectContaining({ id: 'cq_externe_suivant-1', kind: 'cq_externe', deadline: null, status: 'non_applicable' }),
    ]);
    expect(estAction(parId(list, 'cq_externe_suivant-1')!)).toBe(true);
  });

  it('appareilEcheances_configuredDelay_appliesToStatus', () => {
    const v = verif({ date_realisation: addMonthsIso(todayIso(), -10) });
    const defaut = appareilEcheances(APPAREIL, donnees({ verifications: [v], documents: [doc('verification', 1)] }), {});
    const trois = appareilEcheances(APPAREIL, donnees({ verifications: [v], documents: [doc('verification', 1)] }), { vt_interne: 3 });
    expect(parId(defaut, 'vt_interne-1')?.status).toBe('valide');
    expect(parId(trois, 'vt_interne-1')?.status).toBe('a_prevoir');
  });

  it('appareilEcheances_openArItem_aPrevoirWithLibelleAndDepuis', () => {
    const g = grille({ items: [{ id: 50, code: 'affichages', cotation: 'AR', ar_fait_le: null, ar_commentaire: null }] });
    const ar = parId(appareilEcheances(APPAREIL, donnees({ verifications: [verif({})], grilles: [g] }), {}), 'ar-50');
    expect(ar).toMatchObject({
      kind: 'ar', status: 'a_prevoir', itemId: 50, depuis: '2025-03-10', deadline: null,
      libelle: "À réaliser : Affichages (consignes d'accès, zonage, signalisation source) — Arceau bloc",
    });
  });

  it('appareilEcheances_arItemDone_ignored', () => {
    const g = grille({ items: [{ id: 50, code: 'affichages', cotation: 'AR', ar_fait_le: '2025-04-01', ar_commentaire: null }] });
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({})], grilles: [g] }), {});
    expect(list.some(e => e.kind === 'ar')).toBe(false);
  });

  it('appareilEcheances_arOfOlderVt_closedByNewerVtInterne', () => {
    const g = grille({ items: [{ id: 50, code: 'affichages', cotation: 'AR', ar_fait_le: null, ar_commentaire: null }] });
    const recente = verif({ id: 2, date_realisation: '2025-09-01' });
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({}), recente], grilles: [g] }), {});
    expect(list.some(e => e.kind === 'ar')).toBe(false);
  });

  it('appareilEcheances_simpleVtWithoutDocument_rapportManquant', () => {
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({})] }), {});
    expect(parId(list, 'rapport-verification-1')).toMatchObject({ kind: 'rapport_manquant', status: 'non_applicable', libelle: 'Rapport manquant : VT interne du 10/03/2025' });
  });

  it('appareilEcheances_gridVt_noRapportManquant', () => {
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({})], grilles: [grille({})] }), {});
    expect(parId(list, 'rapport-verification-1')).toBeUndefined();
  });

  it('appareilEcheances_documentPresent_noRapportManquant', () => {
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({})], documents: [doc('verification', 1)] }), {});
    expect(list.some(e => e.kind === 'rapport_manquant')).toBe(false);
  });

  it('appareilEcheances_realisedCqAndPanneAndPreventive_rapportManquantEach', () => {
    const list = appareilEcheances(APPAREIL, donnees({
      controles: [cq({ id: 10 }), cq({ id: 11, type_: 'partiel_interne', controle_externe_id: 10, date_realisation: null, date_echeance: '2025-04-10', statut: 'planifie' })],
      pannes: [{ id: 20, appareil_id: 1, type_panne: 'Générateur', date_panne: '2025-05-02', constat: 'x', created_at: '' }],
      preventives: [{ id: 30, appareil_id: 1, date_maintenance: '2025-06-03', constat: null, intervenant: null, created_at: '' }],
    }), {});
    const rapports = list.filter(e => e.kind === 'rapport_manquant').map(e => e.libelle);
    expect(rapports).toEqual([
      'Rapport manquant : CQ externe du 10/01/2025',
      'Rapport manquant : panne « Générateur » réparée le 02/05/2025',
      'Rapport manquant : maintenance préventive du 03/06/2025',
    ]);
  });

  it('appareilEcheances_otherAppareilData_filteredOut', () => {
    const list = appareilEcheances(APPAREIL, donnees({
      verifications: [verif({ appareil_id: 2 })],
      pannes: [{ id: 20, appareil_id: 2, type_panne: 'X', date_panne: '2025-05-02', constat: 'x', created_at: '' }],
    }), {});
    expect(list.filter(e => e.kind === 'rapport_manquant')).toEqual([]);
    expect(parId(list, 'vt_interne-1')?.deadline).toBeNull();
  });
});

describe('statutAppareil / estAction', () => {
  const cqOk = echeance({ id: 'cq', kind: 'cq_externe', deadline: '2099-01-01', status: 'valide' });
  const vtOk = echeance({ id: 'vt', kind: 'vt_interne', deadline: '2099-01-01', status: 'valide' });

  it('statutAppareil_rapportManquantOnly_notAffectingStatus', () => {
    expect(statutAppareil([cqOk, vtOk, echeance({ kind: 'rapport_manquant', status: 'non_applicable' })])).toBe('valide');
  });

  it('statutAppareil_enRetardPriority_overAPrevoir', () => {
    expect(statutAppareil([cqOk, echeance({ status: 'a_prevoir' }), echeance({ status: 'en_retard' })])).toBe('en_retard');
  });

  it('statutAppareil_openAr_aPrevoir', () => {
    expect(statutAppareil([cqOk, vtOk, echeance({ kind: 'ar', status: 'a_prevoir' })])).toBe('a_prevoir');
  });

  it('statutAppareil_noCq_incomplet', () => {
    expect(statutAppareil([vtOk])).toBe('incomplet');
  });

  it('estAction_valide_false', () => {
    expect(estAction(vtOk)).toBe(false);
  });

  it('estAction_nonApplicable_true', () => {
    expect(estAction(echeance({ status: 'non_applicable' }))).toBe(true);
  });
});

describe('statut global « À venir » (décision du 07/12/2026)', () => {
  type Statut = AppareilEcheance['status'];
  const STATUTS: Statut[] = ['valide', 'a_prevoir', 'en_retard', 'non_applicable'];
  const KINDS = ['vt_interne', 'vt_externe', 'cq_externe', 'cq_interne'] as const;

  /** Ancienne règle (avant la décision) : référence pour prouver que seul « Valide » se répartit. */
  function ancienStatut(list: AppareilEcheance[]): string {
    const utiles = list.filter(e => e.kind !== 'rapport_manquant');
    const st = utiles.map(e => e.status);
    if (st.includes('en_retard')) return 'en_retard';
    if (st.includes('a_prevoir')) return 'a_prevoir';
    const sansCq = !utiles.some(e => e.kind === 'cq_externe' || e.kind === 'cq_interne');
    const inconnue = utiles.some(e => (e.kind === 'vt_interne' || e.kind === 'vt_externe' || e.kind === 'cq_externe') && e.status === 'non_applicable');
    return sansCq || inconnue ? 'incomplet' : 'valide';
  }

  it('toutes les combinaisons : priorité retard > à prévoir > incomplet > à venir > valide', () => {
    let n = 0;
    const vus = new Set<string>();
    // Chaque élément : présent ou non (CQ), 4 statuts, fait ou jamais fait ; AR ouvert ou non.
    const choix: Array<{ status: Statut; jamaisFait: boolean } | null> = [null];
    for (const status of STATUTS) for (const jamaisFait of [false, true]) choix.push({ status, jamaisFait });
    const recurse = (i: number, acc: AppareilEcheance[]) => {
      if (i === KINDS.length) {
        for (const ar of [false, true]) {
          const list = ar ? [...acc, echeance({ kind: 'ar', status: 'a_prevoir' })] : acc;
          const avant = ancienStatut(list);
          const apres = statutAppareil(list);
          const utiles = list.filter(e => e.kind !== 'rapport_manquant');
          let attendu: string;
          if (utiles.some(e => e.status === 'en_retard')) attendu = 'en_retard';
          else if (utiles.some(e => e.status === 'a_prevoir')) attendu = 'a_prevoir';
          else if (avant === 'incomplet' || utiles.some(e => e.kind === 'cq_interne' && e.status === 'non_applicable')) attendu = 'incomplet';
          else if (utiles.some(e => e.jamaisFait)) attendu = 'a_venir';
          else attendu = 'valide';
          expect(apres).toBe(attendu);
          // Seul l'ancien « Valide » se répartit (« À venir », ou « À compléter » pour un CQ interne
          // sans date, d'accord avec la colonne CQ de la liste) : les totaux restent égaux.
          if (avant === 'valide') expect(['valide', 'a_venir', 'incomplet']).toContain(apres);
          else expect(apres).toBe(avant);
          vus.add(apres);
          n++;
        }
        return;
      }
      for (const c of choix) {
        if (c === null && KINDS[i] !== 'cq_interne' && KINDS[i] !== 'cq_externe') continue;
        recurse(i + 1, c ? [...acc, echeance({ id: KINDS[i], kind: KINDS[i], ...c, ...(c.jamaisFait ? {} : { jamaisFait: undefined }) })] : acc);
      }
    };
    recurse(0, []);
    expect(n).toBeGreaterThan(1000);
    expect([...vus].sort()).toEqual(['a_prevoir', 'a_venir', 'en_retard', 'incomplet', 'valide']);
  });

  it('un rapport manquant marqué jamais fait ne compte pas', () => {
    const ok = [echeance({ kind: 'cq_externe' }), echeance({ kind: 'vt_interne' })];
    expect(statutAppareil([...ok, echeance({ kind: 'rapport_manquant', status: 'non_applicable', jamaisFait: true })])).toBe('valide');
  });

  it('prioriteEcheances : règle « inconnue » paramétrable (liste des appareils)', () => {
    const interneInconnu = [echeance({ kind: 'cq_interne', status: 'non_applicable' })];
    expect(prioriteEcheances(interneInconnu)).toBe('non_renseigne');
    // CQ interne jamais fait, date à compléter : « À compléter » (pas « À venir »), comme la liste.
    expect(statutAppareil([echeance({ kind: 'cq_externe' }), echeance({ kind: 'vt_interne' }), echeance({ kind: 'cq_interne', status: 'non_applicable', jamaisFait: true })])).toBe('incomplet');
    expect(prioriteEcheances(interneInconnu, e => e.status === 'non_applicable')).toBe('non_renseigne');
    expect(prioriteEcheances([echeance({ jamaisFait: true })])).toBe('a_venir');
  });

  it('appareilEcheances : jamaisFait pour une VT jamais faite, statut et échéance inchangés', () => {
    const mes = addMonthsIso(todayIso(), -2);
    const list = appareilEcheances({ ...APPAREIL, date_mise_en_service: mes }, donnees({ verifications: [verif({ date_realisation: addMonthsIso(todayIso(), -1) })] }), {});
    const externe = parId(list, 'vt_externe-1')!;
    expect(externe).toMatchObject({ jamaisFait: true, status: 'valide', deadline: addMonthsIso(mes, 36) });
    expect(estAction(externe)).toBe(false);
    expect(parId(list, 'vt_interne-1')!.jamaisFait).toBeUndefined();
    // Aucun CQ : premier externe à la mise en service + 12 mois, jamais fait.
    expect(parId(list, 'cq_externe_suivant-1')!.jamaisFait).toBe(true);
    expect(elementsJamaisFaits(list)).toEqual(['Vérification technique externe', 'Contrôle qualité externe']);
  });

  it('appareilEcheances : une VT sans date lisible ne compte pas comme réalisée', () => {
    const list = appareilEcheances(APPAREIL, donnees({ verifications: [verif({ type_: 'triennale_externe', date_realisation: '  ' })] }), {});
    expect(parId(list, 'vt_externe-1')!.jamaisFait).toBe(true);
    // Échéance incalculable : « À compléter » reste prioritaire sur « À venir ».
    expect(statutAppareil(list)).toBe('incomplet');
  });

  it('CQ interne dont la date reste à compléter : « À compléter », comme la colonne CQ de la liste (cycle 1 UI/UX)', () => {
    const base = [echeance({ kind: 'cq_externe' }), echeance({ kind: 'vt_interne' }), echeance({ kind: 'vt_externe' })];
    expect(statutAppareil([...base, echeance({ kind: 'cq_interne', status: 'non_applicable', jamaisFait: true })])).toBe('incomplet');
    expect(statutAppareil([...base, echeance({ kind: 'cq_interne', status: 'non_applicable' })])).toBe('incomplet');
    // Un retard ou un « À prévoir » reste prioritaire.
    expect(statutAppareil([...base, echeance({ kind: 'cq_interne', status: 'non_applicable' }), echeance({ kind: 'vt_interne', status: 'a_prevoir' })])).toBe('a_prevoir');
  });

  it('appareilEcheances : CQ interne jamais fait selon son type, même hors du cycle courant', () => {
    const externe = cq({ id: 10, date_echeance: addMonthsIso(todayIso(), -1), date_realisation: addMonthsIso(todayIso(), -1) });
    const partiel = cq({ id: 11, type_: 'partiel_interne', statut: 'planifie', date_realisation: null, date_echeance: addMonthsIso(todayIso(), 8), controle_externe_id: 10 });
    const complet = cq({ id: 12, type_: 'complet_interne', statut: 'planifie', date_realisation: null, date_echeance: addMonthsIso(todayIso(), 9), controle_externe_id: 10 });
    const ancienPartiel = cq({ id: 2, type_: 'partiel_interne', statut: 'realise', date_realisation: '2020-04-01', date_echeance: '2020-04-01', controle_externe_id: 1 });
    const ancienExterne = cq({ id: 1, date_echeance: '2020-01-01', date_realisation: '2020-01-01' });
    const list = appareilEcheances(APPAREIL, donnees({ controles: [ancienExterne, ancienPartiel, externe, partiel, complet] }), {});
    expect(parId(list, 'cq-11')!.jamaisFait).toBeUndefined();
    expect(parId(list, 'cq-12')!.jamaisFait).toBe(true);
    expect(elementsJamaisFaits(list.filter(e => e.kind === 'cq_interne'))).toEqual(['Contrôle qualité complet interne']);
    // Un CQ externe déjà réalisé : le suivant n'est pas « jamais fait ».
    expect(list.filter(e => e.kind === 'cq_externe').every(e => !e.jamaisFait)).toBe(true);
  });
});

describe('urlFicheAppareil', () => {
  it('urlFicheAppareil_vtCqOuAr_ongletControles', () => {
    expect(urlFicheAppareil(4)).toBe('/appareils/4?onglet=controles');
    expect(urlFicheAppareil(4, 'vt_interne-4')).toBe('/appareils/4?onglet=controles');
    expect(urlFicheAppareil(4, 'ar-12')).toBe('/appareils/4?onglet=controles');
    expect(urlFicheAppareil(4, 'rapport-verification-9')).toBe('/appareils/4?onglet=controles');
    expect(urlFicheAppareil(4, 'rapport-controle_qualite-3')).toBe('/appareils/4?onglet=controles');
  });

  it('urlFicheAppareil_rapportPanneOuPreventive_ongletMaintenances', () => {
    expect(urlFicheAppareil(4, 'rapport-panne-2')).toBe('/appareils/4?onglet=maintenances');
    expect(urlFicheAppareil(4, 'rapport-preventive-7')).toBe('/appareils/4?onglet=maintenances');
  });
});
