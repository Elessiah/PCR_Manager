import { describe, it, expect } from 'vitest';
import { validatePanne, validatePreventive } from '../MaintenanceModals';
import { validateArFait } from '../ArFaitModal';
import { completerDepuisPrecedente, validateGrille, valeursInitiales, versSaisie, type GrilleValeurs } from '../VtGrilleModal';
import { VT_ITEMS } from '../../../lib/vtInterne';
import { addMonthsIso, todayIso } from '../../../lib/dates';
import type { VtInterneGrille } from '../../../types/domain';

const DEMAIN = (() => { const d = new Date(`${todayIso()}T12:00:00Z`); d.setUTCDate(d.getUTCDate() + 1); return d.toISOString().slice(0, 10); })();

const panne = (over: Partial<{ typePanne: string; datePanne: string; constat: string }> = {}) =>
  ({ typePanne: 'Défaut du générateur', datePanne: '2025-03-10', constat: 'Arrêt', ...over });
const preventive = (over: Partial<{ dateMaintenance: string; constat: string; intervenant: string }> = {}) =>
  ({ dateMaintenance: '2025-03-10', constat: '', intervenant: '', ...over });

function grilleValeurs(over: Partial<GrilleValeurs> = {}): GrilleValeurs {
  return {
    date_realisation: '2025-03-10', intervenant: 'PCR', salle: 'Salle 1', detecteur_marque: 'M', detecteur_type: 'T',
    detecteur_numero: 'N1', detecteur_date_etalonnage: '2025-01-05', reglage_distance: '1 m', reglage_kv: '70',
    reglage_ma: '2,5', reglage_mode: 'Scopie', dose_1m: '0,5', dose_paravent: '0', dose_poste_commande: '0', dose_salle_reveil: '0',
    cotations: Object.fromEntries(VT_ITEMS.map(i => [i.code, 'C'])),
    ...over,
  };
}

describe('validatePanne', () => {
  it('validatePanne_valid_noErrors', () => {
    expect(validatePanne(panne())).toEqual({});
  });
  it('validatePanne_blankType_error', () => {
    expect(validatePanne(panne({ typePanne: '   ' })).typePanne).toMatch(/obligatoire/);
  });
  it('validatePanne_type100_ok', () => {
    expect(validatePanne(panne({ typePanne: 'x'.repeat(100) })).typePanne).toBeUndefined();
  });
  it('validatePanne_type101_error', () => {
    expect(validatePanne(panne({ typePanne: 'x'.repeat(101) })).typePanne).toMatch(/100 caractères/);
  });
  it('validatePanne_futureDate_error', () => {
    expect(validatePanne(panne({ datePanne: DEMAIN })).datePanne).toBeTruthy();
  });
  it('validatePanne_blankConstat_error', () => {
    expect(validatePanne(panne({ constat: ' ' })).constat).toMatch(/obligatoire/);
  });
  it('validatePanne_constat2001_error', () => {
    expect(validatePanne(panne({ constat: 'x'.repeat(2001) })).constat).toMatch(/2000 caractères/);
  });
});

describe('validatePreventive', () => {
  it('validatePreventive_onlyDate_valid', () => {
    expect(validatePreventive(preventive())).toEqual({});
  });
  it('validatePreventive_futureDate_error', () => {
    expect(validatePreventive(preventive({ dateMaintenance: DEMAIN })).dateMaintenance).toBeTruthy();
  });
  it('validatePreventive_constat2001_error', () => {
    expect(validatePreventive(preventive({ constat: 'x'.repeat(2001) })).constat).toMatch(/2000 caractères/);
  });
  it('validatePreventive_intervenant200_ok', () => {
    expect(validatePreventive(preventive({ intervenant: 'x'.repeat(200) })).intervenant).toBeUndefined();
  });
  it('validatePreventive_intervenant201_error', () => {
    expect(validatePreventive(preventive({ intervenant: 'x'.repeat(201) })).intervenant).toMatch(/200 caractères/);
  });
});

describe('validateArFait', () => {
  it('validateArFait_beforeVerification_error', () => {
    expect(validateArFait('2025-03-09', '2025-03-10')).toBe('La date de réalisation ne peut pas précéder la vérification du 10/03/2025.');
  });
  it('validateArFait_sameDayAsVerification_ok', () => {
    expect(validateArFait('2025-03-10', '2025-03-10')).toBeNull();
  });
  it('validateArFait_future_error', () => {
    expect(validateArFait(DEMAIN, '2025-03-10')).toBeTruthy();
  });
  it('validateArFait_empty_error', () => {
    expect(validateArFait('', '2025-03-10')).toBeTruthy();
  });
});

describe('validateGrille', () => {
  it('validateGrille_complete_noErrors', () => {
    expect(validateGrille(grilleValeurs())).toEqual({});
  });
  it('validateGrille_blankText_errorPerField', () => {
    expect(validateGrille(grilleValeurs({ intervenant: ' ' }))).toEqual({ intervenant: "L'intervenant est obligatoire." });
  });
  it('validateGrille_text201_error', () => {
    expect(validateGrille(grilleValeurs({ salle: 'x'.repeat(201) }))).toEqual({ salle: 'La salle : 200 caractères au maximum.' });
  });
  it('validateGrille_kvZero_error', () => {
    expect(validateGrille(grilleValeurs({ reglage_kv: '0' })).reglage_kv).toMatch(/nombre positif/);
  });
  it('validateGrille_kvDecimal_ok', () => {
    expect(validateGrille(grilleValeurs({ reglage_kv: '0,1' })).reglage_kv).toBeUndefined();
  });
  it('validateGrille_negativeDose_error', () => {
    expect(validateGrille(grilleValeurs({ dose_paravent: '-0,1' })).dose_paravent).toMatch(/µSv\/h/);
  });
  it('validateGrille_nonNumericDose_error', () => {
    expect(validateGrille(grilleValeurs({ dose_1m: 'abc' })).dose_1m).toMatch(/µSv\/h/);
  });
  it('validateGrille_missingCotation_errorOnItem', () => {
    const cotations = { ...grilleValeurs().cotations, affichages: undefined };
    expect(validateGrille(grilleValeurs({ cotations }))).toEqual({ item_affichages: 'Cotez cet élément : C, NC ou AR.' });
  });
  it('validateGrille_futureEtalonnage_error', () => {
    expect(validateGrille(grilleValeurs({ detecteur_date_etalonnage: DEMAIN })).detecteur_date_etalonnage).toBeTruthy();
  });
});

describe('valeursInitiales / versSaisie', () => {
  const precedente = {
    verification_id: 1, appareil_id: 1, date_realisation: addMonthsIso(todayIso(), -12), intervenant: 'Ancien', salle: 'Ancienne salle',
    detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N1', detecteur_date_etalonnage: '2025-01-05',
    reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 2.5, reglage_mode: 'Scopie',
    dose_1m: 3, dose_paravent: 1, dose_poste_commande: 0, dose_salle_reveil: 0,
    items: [{ id: 5, code: 'affichages', cotation: 'AR', ar_fait_le: null, ar_commentaire: null }],
  } as VtInterneGrille;

  it('valeursInitiales_noGrid_prefillsSalleAndDetectorFromPrevious_dosesEmpty_dateToday', () => {
    const v = valeursInitiales({ lieu_utilisation: 'Bloc 2' }, undefined, precedente);
    expect(v).toMatchObject({
      date_realisation: todayIso(), intervenant: '', salle: 'Bloc 2', detecteur_numero: 'N1', reglage_ma: '2,5', dose_1m: '', cotations: {},
    });
  });

  it('valeursInitiales_editGrid_usesGridValues', () => {
    const v = valeursInitiales({ lieu_utilisation: 'Bloc 2' }, precedente, undefined);
    expect(v).toMatchObject({ intervenant: 'Ancien', salle: 'Ancienne salle', dose_1m: '3', cotations: { affichages: 'AR' } });
  });

  it('versSaisie_trimsAndParsesDecimals_itemsInVtItemsOrder', () => {
    const s = versSaisie(grilleValeurs({ intervenant: '  PCR  ', reglage_ma: '2,5' }));
    expect(s.intervenant).toBe('PCR');
    expect(s.reglage_ma).toBe(2.5);
    expect(s.dose_1m).toBe(0.5);
    expect(s.items.map(i => i.code)).toEqual(VT_ITEMS.map(i => i.code));
  });
});

describe('completerDepuisPrecedente', () => {
  const precedente = {
    verification_id: 1, appareil_id: 1, date_realisation: '2025-03-01', intervenant: 'Ancien', salle: 'Ancienne salle',
    detecteur_marque: 'M', detecteur_type: 'T', detecteur_numero: 'N1', detecteur_date_etalonnage: '2025-01-05',
    reglage_distance: '1 m', reglage_kv: 70, reglage_ma: 2.5, reglage_mode: 'Scopie',
    dose_1m: 3, dose_paravent: 1, dose_poste_commande: 0, dose_salle_reveil: 0,
    items: [],
  } as unknown as VtInterneGrille;

  it('completerDepuisPrecedente_saisieEnCours_garde_dosesEtCotations_remplitDetecteurEtReglages', () => {
    const saisie = grilleValeurs({
      detecteur_marque: '', detecteur_type: '', detecteur_numero: '', detecteur_date_etalonnage: '',
      reglage_distance: '', reglage_kv: '', reglage_ma: '', reglage_mode: '',
      dose_1m: '0,7', intervenant: 'Moi', salle: 'Bloc', cotations: { affichages: 'C' },
    });
    const v = completerDepuisPrecedente(saisie, { lieu_utilisation: 'X' }, precedente);
    expect(v).toMatchObject({ detecteur_marque: 'M', detecteur_numero: 'N1', reglage_kv: '70', reglage_ma: '2,5', reglage_mode: 'Scopie' });
    expect(v).toMatchObject({ dose_1m: '0,7', intervenant: 'Moi', salle: 'Bloc', cotations: { affichages: 'C' } });
  });

  it('completerDepuisPrecedente_champDejaSaisi_nonEcrase', () => {
    const v = completerDepuisPrecedente(grilleValeurs({ detecteur_marque: 'Saisie', reglage_kv: '' }), { lieu_utilisation: null }, precedente);
    expect(v.detecteur_marque).toBe('Saisie');
    expect(v.reglage_kv).toBe('70');
  });
});
