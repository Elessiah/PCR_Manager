// Historique des contrôles (lot R) : regroupement, tri, filtres, comptes, contenu du PDF.
import { describe, it, expect } from 'vitest';
import {
  FILTRES_PAR_DEFAUT,
  anneesDisponibles,
  comptes,
  correspond,
  filtrerSections,
  parAnnee,
  sectionsHistorique,
  texteComptes,
  texteComptesLong,
  textePeriode,
  estFiltreType,
  compareDesignation,
  libelleFiltreType,
  etablissementUnique,
} from '../historique';
import { historiquePdfInput, buildHistoriquePdf, nomFichierHistorique } from '../pdf/historiquePdf';
import { donneesMultiAnnees, appareil, cq, vt, panne, grille } from './historiqueFixtures';

const cles = (s: ReturnType<typeof sectionsHistorique>[number]) => s.entrees.map(e => e.cle);

describe('sectionsHistorique', () => {
  it('une section par appareil, dans l\'ordre reçu, entrées de la plus récente à la plus ancienne', () => {
    const sections = sectionsHistorique(donneesMultiAnnees());
    expect(sections.map(s => s.appareil.designation)).toEqual(['Arceau A', 'Mobile B']);
    const dates = sections[0].entrees.map(e => e.date);
    expect(dates).toEqual([...dates].sort().reverse());
    expect(cles(sections[1])).toEqual(['panne-30', 'vt-20']);
  });

  it('cycle CQ courant : seulement le réalisé ; anciens cycles : réalisé / manqué / clos', () => {
    const [a] = sectionsHistorique(donneesMultiAnnees());
    const parCle = new Map(a.entrees.map(e => [e.cle, e]));
    expect(parCle.has('cq-200')).toBe(true);
    expect(parCle.has('cq-201')).toBe(true);
    // À venir du cycle en cours : ni historique ni statut ici (fiche et Actions).
    expect(parCle.has('cq-202')).toBe(false);
    expect(parCle.has('cq-203')).toBe(false);
    expect(parCle.get('cq-101')?.resultat.kind).toBe('realise');
    expect(parCle.get('cq-102')?.resultat.kind).toBe('manque');
    expect(parCle.get('cq-103')?.resultat.kind).toBe('clos');
    expect(parCle.get('cq-100')?.cq?.position).toBe('clos');
    expect(parCle.get('cq-200')?.cq?.position).toBe('courant');
    expect(parCle.get('cq-200')?.cq?.referenceSuivanteDate).toBe('2023-01-10');
  });

  it('CQ détaché (externe supprimé) : libellé « (détaché) », position détachée', () => {
    const d = donneesMultiAnnees();
    d.controles.push(cq(300, 1, 'partiel_interne', '2020-01-01', 'planifie', { controle_externe_id: null }));
    const [a] = sectionsHistorique(d);
    const e = a.entrees.find(x => x.cle === 'cq-300')!;
    expect(e.libelle).toMatch(/\(détaché\)$/);
    expect(e.cq?.position).toBe('detache');
  });

  it('VT : résumé de grille, « À réaliser » ouvert seulement sur la dernière interne', () => {
    const [a] = sectionsHistorique(donneesMultiAnnees());
    const recente = a.entrees.find(e => e.cle === 'vt-10')!;
    const ancienne = a.entrees.find(e => e.cle === 'vt-11')!;
    expect(recente.resultat).toEqual({ kind: 'grille', resume: '1 C · 1 NC · 1 AR' });
    expect(recente.derniereDeSonType).toBe(true);
    expect(recente.ar[0].etat).toBe('non marqué fait');
    expect(ancienne.derniereDeSonType).toBe(false);
    expect(ancienne.ar[0].etat).toBe('clôturé par une vérification technique interne plus récente');
    expect(a.entrees.find(e => e.cle === 'vt-12')?.resultat.kind).toBe('saisie_simple');
  });

  it('date illisible : classée en dernier, année inconnue', () => {
    const sections = sectionsHistorique({
      appareils: [appareil(1, 'A')], controles: [], grilles: [], preventives: [], documents: [],
      verifications: [vt(1, 1, 'annuelle_interne', 'pas une date'), vt(2, 1, 'annuelle_interne', '2020-01-01')],
      pannes: [],
    });
    expect(cles(sections[0])).toEqual(['vt-2', 'vt-1']);
    expect(sections[0].entrees[1].annee).toBeNull();
    expect(parAnnee(sections[0].entrees).map(g => g.annee)).toEqual([2020, null]);
  });

  it('appareil sans aucune entrée : section présente, vide', () => {
    const sections = sectionsHistorique({ appareils: [appareil(9, 'Vide')], controles: [], verifications: [], grilles: [], pannes: [], preventives: [], documents: [] });
    expect(sections).toHaveLength(1);
    expect(sections[0].entrees).toEqual([]);
  });

  it('beaucoup d\'années : regroupement par année dans l\'ordre, sans doublon de groupe', () => {
    const verifications = Array.from({ length: 30 }, (_, k) => vt(k + 1, 1, 'annuelle_interne', `${1996 + k}-03-01`));
    const pannes = Array.from({ length: 30 }, (_, k) => panne(k + 100, 1, `${1996 + k}-09-01`));
    const [s] = sectionsHistorique({ appareils: [appareil(1, 'A')], controles: [], verifications, grilles: [], pannes, preventives: [], documents: [] });
    const groupes = parAnnee(s.entrees);
    expect(groupes).toHaveLength(30);
    expect(groupes[0].annee).toBe(2025);
    expect(groupes[29].annee).toBe(1996);
    expect(groupes.every(g => g.entrees.length === 2)).toBe(true);
  });
});

describe('revue data-integrity cycle 1', () => {
  it('CQ réalisé à date héritée avec heure (non complétée de zéros) : année lisible, pas « Date illisible »', () => {
    const d = donneesMultiAnnees();
    d.controles.push(cq(400, 2, 'externe', '2019-01-05', 'realise', { date_realisation: ' 2019-1-5 10:30 ' }));
    const b = sectionsHistorique(d).find(s => s.appareil.id === 2)!;
    const e = b.entrees.find(x => x.cle === 'cq-400')!;
    expect(e.date).toBe('2019-01-05');
    expect(e.annee).toBe(2019);
    expect(e.dateBrute).toBe('2019-1-5 10:30');
  });

  it("appareils dans l'ordre alphabétique français (accents), quel que soit l'ordre reçu", () => {
    const d = donneesMultiAnnees();
    d.appareils = [appareil(3, 'Zeta'), appareil(4, 'Échographe'), appareil(1, 'arceau A'), appareil(2, 'Mobile B')];
    expect(sectionsHistorique(d).map(s => s.appareil.id)).toEqual([1, 4, 2, 3]);
    expect(compareDesignation(appareil(5, 'Salle'), appareil(6, 'salle'))).toBeLessThan(0);
  });
});

describe('filtres', () => {
  const sections = sectionsHistorique(donneesMultiAnnees());

  it('sans filtre : toutes les sections, même vides', () => {
    expect(filtrerSections(sections, FILTRES_PAR_DEFAUT)).toHaveLength(2);
  });

  it('par catégorie et par sous-type ; un appareil sans correspondance disparaît', () => {
    const maintenances = filtrerSections(sections, { ...FILTRES_PAR_DEFAUT, type: 'maintenance' });
    expect(maintenances.flatMap(s => s.entrees.map(e => e.categorie))).toEqual(['maintenance', 'maintenance']);
    const pannes = filtrerSections(sections, { ...FILTRES_PAR_DEFAUT, type: 'panne' });
    expect(pannes.map(s => s.appareil.designation)).toEqual(['Mobile B']);
    const vtExterne = filtrerSections(sections, { ...FILTRES_PAR_DEFAUT, type: 'vt_externe' });
    expect(vtExterne.flatMap(s => s.entrees.map(e => e.cle))).toEqual(['vt-12']);
    const cqInterne = filtrerSections(sections, { ...FILTRES_PAR_DEFAUT, type: 'cq_interne' });
    expect(cqInterne.flatMap(s => s.entrees).every(e => e.sousType === 'cq_interne')).toBe(true);
  });

  it('par période (bornes incluses) ; date illisible exclue dès qu\'une borne est posée', () => {
    const f = { type: 'tous' as const, anneeMin: 2023, anneeMax: 2024 };
    const r = filtrerSections(sections, f);
    expect(r.flatMap(s => s.entrees).every(e => e.annee !== null && e.annee >= 2023 && e.annee <= 2024)).toBe(true);
    expect(r.flatMap(s => s.entrees.map(e => e.cle))).toContain('panne-30');
    const illisible = { ...sections[0].entrees[0], annee: null };
    expect(correspond(illisible, f)).toBe(false);
    expect(correspond(illisible, FILTRES_PAR_DEFAUT)).toBe(true);
  });

  it('années disponibles décroissantes', () => {
    expect(anneesDisponibles(sections)).toEqual([2025, 2024, 2023, 2022, 2021]);
  });

  it('type inconnu refusé ; libellés', () => {
    expect(estFiltreType('vt_interne')).toBe(true);
    expect(estFiltreType('drop table')).toBe(false);
    expect(libelleFiltreType('panne')).toBe('Pannes');
    expect(textePeriode({ anneeMin: 2020, anneeMax: 2022 })).toBe('de 2020 à 2022');
    expect(textePeriode({ anneeMin: 2020, anneeMax: 2020 })).toBe('année 2020');
    expect(textePeriode({ anneeMin: null, anneeMax: null })).toBe('toutes les années');
  });
});

describe('comptes par type', () => {
  it('en-tête de section : abrégé et version longue', () => {
    const [a, b] = sectionsHistorique(donneesMultiAnnees());
    const c = comptes(a.entrees);
    expect(c).toEqual({ cq: 6, vt: 3, maintenance: 1 });
    expect(texteComptes(c)).toBe('6 CQ · 3 VT · 1 maintenance');
    expect(texteComptesLong(comptes(b.entrees))).toBe('1 vérification technique, 1 maintenance');
    expect(texteComptes(comptes([]))).toBe('Aucune entrée');
  });
});

describe('PDF de l\'historique', () => {
  const sections = sectionsHistorique(donneesMultiAnnees());
  const rapport = () => 'Joint';

  it('filtres appliqués : seules les entrées filtrées, groupées par année', () => {
    const filtrees = filtrerSections(sections, { type: 'vt', anneeMin: 2024, anneeMax: null });
    const input = historiquePdfInput('Clinique', filtrees, ['Type : VT'], rapport);
    expect(input.sections.map(s => s.titre)).toEqual(['Arceau A']);
    expect(input.sections[0].annees.map(a => a.annee)).toEqual(['2025', '2024']);
    const lignes = input.sections[0].annees.flatMap(a => a.lignes);
    expect(lignes.map(l => l[0])).toEqual(['01/02/2025', '01/02/2024']);
    expect(lignes[0][2]).toContain('Grille : 1 C · 1 NC · 1 AR');
  });

  it('aucun texte libre (observations, constats, commentaires) ni donnée de travailleur', () => {
    const d = donneesMultiAnnees();
    d.grilles[0].items[2].ar_fait_le = '2025-03-01';
    d.grilles[0].items[2].ar_commentaire = 'Commentaire libre';
    const input = historiquePdfInput('Clinique', sectionsHistorique(d), [], rapport);
    const texte = JSON.stringify(input);
    for (const libre of ['Observation libre', 'Constat libre', 'Commentaire libre']) expect(texte).not.toContain(libre);
    expect(texte).not.toMatch(/sécurité sociale|ADELI|RPPS|dosim/i);
    // Intervenant / organisme tels que saisis dans les contrôles.
    expect(texte).toContain('Organisme agréé');
    expect(texte).toContain('fait le 01/03/2025');
  });

  it('cycle 1 UI/UX : résultat vide (maintenance) affiché « — », jamais une cellule vide', () => {
    const input = historiquePdfInput('Clinique', filtrerSections(sections, { type: 'maintenance', anneeMin: null, anneeMax: null }), [], rapport);
    const lignes = input.sections.flatMap(s => s.annees.flatMap(a => a.lignes));
    expect(lignes.length).toBeGreaterThan(0);
    for (const l of lignes) expect(l[2]).not.toBe('');
  });

  it('cycle 1 UI/UX : un long tableau passe sur plusieurs pages sans erreur (rappel « suite »)', () => {
    const entrees = Array.from({ length: 80 }, (_, i) => ({ ...sections[0].entrees[0], cle: `x-${i}` }));
    const long = [{ ...sections[0], entrees }];
    const octets = new Uint8Array(buildHistoriquePdf(historiquePdfInput('Clinique', long, ['Filtres'], rapport)));
    const texte = new TextDecoder('latin1').decode(octets);
    expect((texte.match(/\/Type \/Page(?![a-z])/g) ?? []).length).toBeGreaterThan(2);
  });

  it('PDF produit (en-tête %PDF-) et nom de fichier sans caractère risqué', () => {
    const octets = new Uint8Array(buildHistoriquePdf(historiquePdfInput('Clinique', sections, ['Filtres'], rapport)));
    expect(String.fromCharCode(...Array.from(octets.slice(0, 5)))).toBe('%PDF-');
    expect(nomFichierHistorique('2026-12-07')).toBe('Historique_controles_2026-12-07.pdf');
    expect(nomFichierHistorique('2026-12-07', 'Salle 1 / Arceau')).toBe('Historique_Salle_1_Arceau_2026-12-07.pdf');
  });
});

describe('intervenant d’une VT interne', () => {
  const avec = (intervenantGrille: string) => {
    const g = { ...grille(7, 1, '2024-03-01', ['C']), intervenant: intervenantGrille };
    const h = { appareils: [appareil(1, 'A')], controles: [], verifications: [vt(7, 1, 'annuelle_interne', '2024-03-01', { realise_par: 'M. Durand' })], grilles: [g], pannes: [], preventives: [], documents: [] };
    return sectionsHistorique(h)[0].entrees[0].intervenants;
  };
  it('celui de la grille quand il est rempli', () => {
    expect(avec('Mme Petit')).toBe('Mme Petit');
  });
  it('grille sans intervenant (vide ou espaces) : celui de la vérification', () => {
    expect(avec('')).toBe('M. Durand');
    expect(avec('   ')).toBe('M. Durand');
  });
});

describe('etablissementUnique (revue sécurité cycle 1)', () => {
  const section = (id: number, etab: number) => ({ appareil: appareil(id, `A${id}`, { etablissement_id: etab }), entrees: [] });
  it("l'établissement commun des sections exportées", () => {
    expect(etablissementUnique([section(1, 3), section(2, 3)])).toBe(3);
  });
  it("plusieurs établissements ou aucune section : aucun (en-tête générique, jamais celui d'un autre)", () => {
    expect(etablissementUnique([section(1, 3), section(2, 4)])).toBeNull();
    expect(etablissementUnique([])).toBeNull();
  });
});
