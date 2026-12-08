import { describe, it, expect } from 'vitest';
import type { StatusColor } from '../../../lib/status';
import {
  adresseNormalisee,
  appliquerFiltres,
  correspondCategorie,
  correspondStatut,
  ecrireFiltres,
  filtresActifs,
  lireFiltres,
  FILTRES_STATUT,
  GROUPES_DOMAINES,
  type ActionCategory,
} from '../actionFilters';

const p = (q: string) => new URLSearchParams(q);

interface A { categorie: ActionCategory; status: StatusColor }
const ACTIONS: A[] = [
  { categorie: 'formation', status: 'en_retard' },
  { categorie: 'visite_med', status: 'a_prevoir' },
  { categorie: 'dosimetrie', status: 'non_applicable' },
  { categorie: 'verification', status: 'en_retard' },
  { categorie: 'controle', status: 'a_prevoir' },
  { categorie: 'rapport', status: 'a_prevoir' },
  { categorie: 'etablissement', status: 'non_applicable' },
];
const statusOf = (a: A) => a.status;

describe('lireFiltres', () => {
  it('lireFiltres_adresseVide_filtresParDefaut', () => {
    expect(lireFiltres(p(''))).toEqual({ statut: 'tout', categorie: 'toutes' });
  });

  it('lireFiltres_valeursValides_lues', () => {
    expect(lireFiltres(p('statut=en_retard&categorie=appareils'))).toEqual({ statut: 'en_retard', categorie: 'appareils' });
    expect(lireFiltres(p('statut=non_renseigne&categorie=visite_med'))).toEqual({ statut: 'non_renseigne', categorie: 'visite_med' });
    expect(lireFiltres(p('categorie=etablissement')).categorie).toBe('etablissement');
  });

  it('lireFiltres_valeursInconnues_ignorees', () => {
    expect(lireFiltres(p('statut=n_importe&categorie=<script>'))).toEqual({ statut: 'tout', categorie: 'toutes' });
    expect(lireFiltres(p('statut=valide'))).toEqual({ statut: 'tout', categorie: 'toutes' });
    expect(lireFiltres(p('statut=EN_RETARD'))).toEqual({ statut: 'tout', categorie: 'toutes' });
  });

  it('lireFiltres_clesDuPrototype_ignorees', () => {
    for (const k of ['constructor', 'toString', '__proto__', 'hasOwnProperty']) {
      expect(lireFiltres(p(`statut=${k}&categorie=${k}`))).toEqual({ statut: 'tout', categorie: 'toutes' });
    }
  });

  it('lireFiltres_anciennesValeurs_converties', () => {
    // L'ancien filtre « À venir » filtrait « à prévoir ».
    expect(lireFiltres(p('statut=a_venir')).statut).toBe('a_prevoir');
    expect(lireFiltres(p('categorie=controles')).categorie).toBe('controle');
    expect(lireFiltres(p('categorie=verifications')).categorie).toBe('verification');
  });
});

describe('lireFiltres, adresses hostiles', () => {
  it('lireFiltres_valeursEncodees_decodeesPuisListeBlanche', () => {
    // Valeur valide encodée : décodée par URLSearchParams puis acceptée.
    expect(lireFiltres(p('statut=en%5Fretard')).statut).toBe('en_retard');
    // Espaces, octet nul, balise, crochets : refusés.
    expect(lireFiltres(p('statut=en_retard%20')).statut).toBe('tout');
    expect(lireFiltres(p('statut=en_retard%00')).statut).toBe('tout');
    expect(lireFiltres(p('categorie=%3Cimg%20src%3Dx%3E')).categorie).toBe('toutes');
    expect(lireFiltres(p('statut[]=en_retard&categorie[0]=appareils'))).toEqual({ statut: 'tout', categorie: 'toutes' });
  });

  it('lireFiltres_valeurRepetee_premiereSeulement', () => {
    expect(lireFiltres(p('statut=zzz&statut=en_retard')).statut).toBe('tout');
    expect(lireFiltres(p('statut=en_retard&statut=zzz')).statut).toBe('en_retard');
  });

  it('lireFiltres_valeurTresLongue_ignoree', () => {
    const longue = 'en_retard'.repeat(20000);
    expect(lireFiltres(p(`statut=${longue}&categorie=${longue}`))).toEqual({ statut: 'tout', categorie: 'toutes' });
  });
});

describe('adresseNormalisee', () => {
  it('adresseNormalisee_dejaCanonique_null', () => {
    expect(adresseNormalisee(p(''))).toBeNull();
    expect(adresseNormalisee(p('statut=en_retard&categorie=appareils'))).toBeNull();
  });

  it('adresseNormalisee_ancienneValeur_reecrite', () => {
    expect(adresseNormalisee(p('statut=a_venir'))?.toString()).toBe('statut=a_prevoir');
    expect(adresseNormalisee(p('statut=a_venir&categorie=controles'))?.toString()).toBe('statut=a_prevoir&categorie=controle');
  });

  it('adresseNormalisee_valeurInconnueOuDoublon_retiree', () => {
    expect(adresseNormalisee(p('statut=zzz&categorie=__proto__'))?.toString()).toBe('');
    expect(adresseNormalisee(p('statut=tout&categorie=toutes'))?.toString()).toBe('');
    expect(adresseNormalisee(p('statut=en_retard&statut=zzz'))?.toString()).toBe('statut=en_retard');
  });

  it('adresseNormalisee_idempotente', () => {
    for (const q of ['statut=a_venir', 'statut=zzz&x=1', 'categorie=rapports&statut=en_retard&statut=a']) {
      const once = adresseNormalisee(p(q));
      expect(once).not.toBeNull();
      expect(adresseNormalisee(once as URLSearchParams)).toBeNull();
    }
  });
});

describe('ecrireFiltres', () => {
  it('ecrireFiltres_parDefaut_retireLesParametres', () => {
    expect(ecrireFiltres(p('statut=en_retard&categorie=formation'), { statut: 'tout', categorie: 'toutes' }).toString()).toBe('');
  });

  it('ecrireFiltres_garderAutresParametres', () => {
    const r = ecrireFiltres(p('x=1&statut=invalide'), { statut: 'a_prevoir', categorie: 'travailleurs' });
    expect(r.get('x')).toBe('1');
    expect(r.get('statut')).toBe('a_prevoir');
    expect(r.get('categorie')).toBe('travailleurs');
  });

  it('ecrireFiltres_allerRetour_identique', () => {
    const f = { statut: 'non_renseigne' as const, categorie: 'rapport' as const };
    expect(lireFiltres(ecrireFiltres(p(''), f))).toEqual(f);
  });
});

describe('filtresActifs', () => {
  it('filtresActifs_selonLesDeuxDimensions', () => {
    expect(filtresActifs({ statut: 'tout', categorie: 'toutes' })).toBe(false);
    expect(filtresActifs({ statut: 'en_retard', categorie: 'toutes' })).toBe(true);
    expect(filtresActifs({ statut: 'tout', categorie: 'appareils' })).toBe(true);
  });
});

describe('correspondances', () => {
  it('correspondStatut_aPrevoirNeGardeQueAPrevoir', () => {
    expect(correspondStatut('a_prevoir', 'a_prevoir')).toBe(true);
    expect(correspondStatut('a_prevoir', 'en_retard')).toBe(false);
    expect(correspondStatut('non_renseigne', 'non_applicable')).toBe(true);
    expect(correspondStatut('tout', 'valide')).toBe(true);
  });

  it('correspondCategorie_domaineEtCategorie', () => {
    expect(correspondCategorie('travailleurs', 'formation_appareil')).toBe(true);
    expect(correspondCategorie('travailleurs', 'evaluation')).toBe(true);
    expect(correspondCategorie('travailleurs', 'verification')).toBe(false);
    expect(correspondCategorie('appareils', 'rapport')).toBe(true);
    expect(correspondCategorie('appareils', 'etablissement')).toBe(false);
    expect(correspondCategorie('etablissement', 'etablissement')).toBe(true);
    expect(correspondCategorie('controle', 'verification')).toBe(false);
  });

  it('groupes_couvrentChaqueCategorieUneFois', () => {
    const toutes = GROUPES_DOMAINES.flatMap((g) => g.categories.map((c) => c.value));
    expect(new Set(toutes).size).toBe(toutes.length);
    expect(toutes.sort()).toEqual(['controle', 'dosimetrie', 'etablissement', 'evaluation', 'formation', 'formation_appareil', 'rapport', 'verification', 'visite_med']);
  });

  it('libelles_aPrevoirRemplaceAVenir', () => {
    expect(FILTRES_STATUT.map((f) => f.label)).toEqual(['Tout', 'En retard', 'À prévoir', 'Non renseigné']);
  });
});

describe('appliquerFiltres', () => {
  it('appliquerFiltres_sansFiltre_toutEtCompteurs', () => {
    const r = appliquerFiltres(ACTIONS, { statut: 'tout', categorie: 'toutes' }, statusOf);
    expect(r.resultat).toHaveLength(7);
    expect(r.compteStatut).toEqual({ tout: 7, en_retard: 2, a_prevoir: 3, non_renseigne: 2 });
    expect(r.compteCategorie.toutes).toBe(7);
    expect(r.compteCategorie.travailleurs).toBe(3);
    expect(r.compteCategorie.appareils).toBe(3);
    expect(r.compteCategorie.etablissement).toBe(1);
    expect(r.compteCategorie.controle).toBe(1);
  });

  it('appliquerFiltres_statutEtCategorie_combines', () => {
    const r = appliquerFiltres(ACTIONS, { statut: 'a_prevoir', categorie: 'appareils' }, statusOf);
    expect(r.resultat.map((a) => a.categorie)).toEqual(['controle', 'rapport']);
  });

  it('appliquerFiltres_compteursStatut_suiventLaCategorie', () => {
    const r = appliquerFiltres(ACTIONS, { statut: 'en_retard', categorie: 'travailleurs' }, statusOf);
    expect(r.compteStatut).toEqual({ tout: 3, en_retard: 1, a_prevoir: 1, non_renseigne: 1 });
  });

  it('appliquerFiltres_compteursCategorie_suiventLeStatut', () => {
    const r = appliquerFiltres(ACTIONS, { statut: 'en_retard', categorie: 'travailleurs' }, statusOf);
    expect(r.compteCategorie.toutes).toBe(2);
    expect(r.compteCategorie.travailleurs).toBe(1);
    expect(r.compteCategorie.appareils).toBe(1);
    expect(r.compteCategorie.etablissement).toBe(0);
    expect(r.compteCategorie.formation).toBe(1);
    expect(r.compteCategorie.rapport).toBe(0);
  });

  it('appliquerFiltres_aucuneCorrespondance_resultatVide', () => {
    const r = appliquerFiltres(ACTIONS, { statut: 'en_retard', categorie: 'etablissement' }, statusOf);
    expect(r.resultat).toEqual([]);
  });

  it('appliquerFiltres_actionValide_compteeDansToutSeulement', () => {
    const r = appliquerFiltres([{ categorie: 'formation', status: 'valide' } as A], { statut: 'tout', categorie: 'toutes' }, statusOf);
    expect(r.compteStatut).toEqual({ tout: 1, en_retard: 0, a_prevoir: 0, non_renseigne: 0 });
  });
});
