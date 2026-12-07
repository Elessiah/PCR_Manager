// Jeu de données de démonstration pour l'aperçu navigateur (`npm run dev:demo`).
// Uniquement en mode mock (sans backend Rust) : rien n'est jamais écrit dans une vraie base.
//
// Toutes les données sont FICTIVES (noms inventés, aucun n° de sécurité sociale, aucun
// n° ADELI/RPPS réel). Les dates sont calculées par rapport au jour courant pour montrer
// chaque statut : à jour, échéance proche (alerte), échue, incomplet.
//
// Les données passent par les commandes du mock (mêmes validations que l'application).

import { devMockInvoke } from './dev-data';
import { ITEMS_GRILLE } from '../evaluationGrille';
import { VT_ITEMS } from '../vtInterne';
import { addMonthsIso, todayIso } from '../dates';

const SEEDED_KEY = 'pcr-dev-demo-seeded';

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
const call: Invoke = (cmd, args) => devMockInvoke(cmd, args);

/** Date relative au jour : mois (négatif = passé) puis jours. */
function rel(months: number, days = 0): string {
  const base = addMonthsIso(todayIso(), months);
  const d = new Date(`${base}T12:00:00Z`);
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}

interface DemoTravailleur {
  nom: string;
  prenom: string;
  sexe: 'M' | 'F';
  fonction: string;
  categorie: 'A' | 'B';
  debut: string;
  appareils: number[]; // indices dans DEMO_APPAREILS
  habilitation: Record<string, unknown> | null;
  competences: 'toutes' | 'partielles' | 'aucune';
}

const DEMO_APPAREILS = [
  { designation: 'Salle 1 – Arceau fixe [DEMO]', marque: 'Marque A', modele: 'Arc-3000', numeroSerie: 'DEMO-SN-0001', type: 'Fixe', dateMiseEnService: '2018-03-12', lieuUtilisation: 'Salle de coronarographie 1', tensionNominaleKv: 125, intensiteMaximaleMa: 1000 },
  { designation: 'Salle 2 – Arceau fixe [DEMO]', marque: 'Marque B', modele: 'Vision 2', numeroSerie: 'DEMO-SN-0002', type: 'Fixe', dateMiseEnService: '2021-06-01', lieuUtilisation: 'Salle de rythmologie', tensionNominaleKv: 125, intensiteMaximaleMa: 800 },
  { designation: 'Bloc – Amplificateur mobile [DEMO]', marque: 'Marque C', modele: 'Mobile C9', numeroSerie: 'DEMO-SN-0003', type: 'Deplacable', dateMiseEnService: '2015-09-21', lieuUtilisation: 'Bloc opératoire', tensionNominaleKv: 110, intensiteMaximaleMa: 150 },
  { designation: 'Réserve – Arceau de secours [DEMO]', marque: 'Marque A', modele: 'Arc-2000', numeroSerie: 'DEMO-SN-0004', type: 'Deplacable', dateMiseEnService: '2012-01-16', lieuUtilisation: 'Réserve', tensionNominaleKv: 100, intensiteMaximaleMa: 100 },
];

function habilitationAJour(): Record<string, unknown> {
  return {
    dosimetriePassiveDate: rel(-4),
    dosimetrieOperationnelleDate: rel(-4),
    formationRpTravailleursDate: rel(-10),
    formationRpPatientsDate: rel(-24),
    visiteMedicaleDate: rel(-6),
    visiteMedicaleDureeMois: 24,
  };
}

const DEMO_TRAVAILLEURS: DemoTravailleur[] = [
  // Tout est à jour.
  { nom: 'Demo-Martin', prenom: 'Claire', sexe: 'F', fonction: 'Cardiologue', categorie: 'A', debut: '2012-09-01', appareils: [0, 1], habilitation: habilitationAJour(), competences: 'toutes' },
  { nom: 'Demo-Bernard', prenom: 'Lucas', sexe: 'M', fonction: 'MERM', categorie: 'A', debut: '2016-03-14', appareils: [0, 2], habilitation: habilitationAJour(), competences: 'toutes' },
  // Visite médicale qui expire dans moins d'un mois (alerte).
  { nom: 'Demo-Petit', prenom: 'Sophie', sexe: 'F', fonction: 'Infirmier', categorie: 'B', debut: '2019-01-07', appareils: [0], habilitation: { ...habilitationAJour(), visiteMedicaleDate: rel(-23, -10), visiteMedicaleDureeMois: 24 }, competences: 'toutes' },
  // Formation RP travailleurs échue (plus de 3 ans).
  { nom: 'Demo-Durand', prenom: 'Hugo', sexe: 'M', fonction: 'Cardiologue_liberal', categorie: 'A', debut: '2010-05-03', appareils: [1], habilitation: { ...habilitationAJour(), formationRpTravailleursDate: rel(-37) }, competences: 'toutes' },
  // Non inscrite à la dosimétrie opérationnelle (sans échéance, lot E) + formation RP patients bientôt échue.
  { nom: 'Demo-Leroy', prenom: 'Emma', sexe: 'F', fonction: 'MERM', categorie: 'B', debut: '2020-10-12', appareils: [2], habilitation: { ...habilitationAJour(), dosimetriePassiveDate: rel(-25), dosimetrieOperationnelleDate: null, formationRpPatientsDate: rel(-83, -15) }, competences: 'toutes' },
  // Pas encore formé à l'un de ses appareils (« À former ») et évaluation à compléter.
  { nom: 'Demo-Moreau', prenom: 'Nathan', sexe: 'M', fonction: 'Infirmier', categorie: 'B', debut: '2023-02-01', appareils: [0, 1], habilitation: habilitationAJour(), competences: 'partielles' },
  // Nouvel arrivant : rien de renseigné.
  { nom: 'Demo-Simon', prenom: 'Léa', sexe: 'F', fonction: 'Infirmier', categorie: 'B', debut: rel(-1), appareils: [2], habilitation: null, competences: 'aucune' },
  // Visite médicale échue, sans appareil affecté.
  { nom: 'Demo-Laurent', prenom: 'Paul', sexe: 'M', fonction: 'Cardiologue', categorie: 'A', debut: '2008-06-30', appareils: [], habilitation: { ...habilitationAJour(), visiteMedicaleDate: rel(-26), visiteMedicaleDureeMois: 24 }, competences: 'aucune' },
];

/** Années passées : VT, maintenances et cycles CQ clos (internes réalisés ou manqués). */
async function historiqueDemo(appareilIds: number[]): Promise<void> {
  for (const mois of [-17, -29, -41, -53]) {
    await call('verification_create', {
      appareilId: appareilIds[0], type: 'annuelle_interne', dateRealisation: rel(mois),
      realisePar: "PCR de l'établissement", organisme: null, observations: 'Vérification annuelle sans remarque.',
    });
    await call('preventive_create', {
      appareilId: appareilIds[0], dateMaintenance: rel(mois + 2), constat: 'Maintenance annuelle sans remarque.', intervenant: 'Fournisseur DEMO',
    });
  }
  await call('verification_create', {
    appareilId: appareilIds[0], type: 'triennale_externe', dateRealisation: rel(-56),
    realisePar: 'Technicien DEMO', organisme: 'Organisme agréé DEMO', observations: 'Organisme agréé – conforme.',
  });
  await call('verification_create', {
    appareilId: appareilIds[2], type: 'annuelle_interne', dateRealisation: rel(-26),
    realisePar: "PCR de l'établissement", organisme: null, observations: null,
  });
  await call('panne_create', {
    appareilId: appareilIds[0], typePanne: 'Défaut du capteur', datePanne: rel(-22),
    constat: 'Capteur remplacé par le fournisseur.',
  });
  await call('panne_create', {
    appareilId: appareilIds[2], typePanne: 'Écran de contrôle', datePanne: rel(-38),
    constat: 'Écran remplacé.',
  });
  // Cycles CQ clos de la salle 1 : premier interne réalisé, les autres manqués.
  for (const mois of [-41, -29, -17]) {
    const ext = await call<number>('controle_qualite_create', {
      appareilId: appareilIds[0], type: 'externe', statut: 'realise',
      dateRealisation: rel(mois), dateEcheance: rel(mois),
      organisme: 'Organisme CQ DEMO', realisePar: 'Technicien DEMO', observations: null,
    });
    const tous = await call<Array<{ id: number; controle_externe_id: number | null; type_: string; date_echeance: string }>>('controle_qualite_list');
    const premier = tous
      .filter(c => c.controle_externe_id === ext)
      .sort((x, y) => x.date_echeance.localeCompare(y.date_echeance))[0];
    if (premier) {
      await call('controle_qualite_update', {
        id: premier.id, appareilId: appareilIds[0], type: premier.type_,
        controleExterneId: ext, statut: 'realise', dateRealisation: premier.date_echeance,
        dateEcheance: premier.date_echeance, organisme: null,
        realisePar: "PCR de l'établissement", observations: null,
      });
    }
  }
}

async function seed(): Promise<void> {
  // Établissement par défaut : échéances réglementaires.
  await call('etablissement_update_echeances', {
    id: 1,
    numeroEnregistrement: 'CODEP-DEMO-2024-000001',
    enregistrementDateEcheance: rel(2),
    irsnDateEnvoi: rel(-11),
    irsnDateEcheance: rel(1),
  });

  const appareilIds: number[] = [];
  for (const [i, ap] of DEMO_APPAREILS.entries()) {
    const id = await call<number>('appareil_create', { etablissementId: 1, utilisationPartagee: i === 2 ? 1 : 0, ...ap });
    appareilIds.push(id);
  }

  // Vérifications techniques : à jour, bientôt dues, en retard.
  const verifs: Array<[number, string, string, string]> = [
    [0, 'annuelle_interne', rel(-5), 'Vérification annuelle sans remarque.'],
    [0, 'triennale_externe', rel(-20), 'Organisme agréé – conforme.'],
    [1, 'annuelle_interne', rel(-11, -10), 'Prochaine vérification à planifier.'],
    [1, 'triennale_externe', rel(-34), 'Échéance triennale proche.'],
    [2, 'annuelle_interne', rel(-14), 'Vérification annuelle en retard.'],
    [3, 'triennale_externe', rel(-40), 'Vérification triennale échue.'],
  ];
  for (const [i, type, date, observations] of verifs) {
    await call('verification_create', {
      appareilId: appareilIds[i], type, dateRealisation: date,
      realisePar: i % 2 === 0 ? 'PCR de l\'établissement' : 'Technicien DEMO',
      organisme: type === 'triennale_externe' ? 'Organisme agréé DEMO' : null,
      observations,
    });
  }

  // Vérification technique interne saisie avec la grille (lot H) : un item « À réaliser ».
  await call('vt_interne_grille_create', {
    appareilId: appareilIds[3],
    grille: {
      date_realisation: rel(-2), intervenant: "PCR de l'établissement", salle: 'Réserve',
      detecteur_marque: 'Détecteur DEMO', detecteur_type: "Chambre d'ionisation", detecteur_numero: 'DEMO-DET-01',
      detecteur_date_etalonnage: rel(-6), reglage_distance: '1 m', reglage_kv: 80, reglage_ma: 2, reglage_mode: 'Scopie',
      dose_1m: 12.5, dose_paravent: 0.4, dose_poste_commande: 0.1, dose_salle_reveil: 0,
      items: VT_ITEMS.map((it, k) => ({ code: it.code, cotation: k === 2 ? 'AR' : 'C' })),
    },
  });

  // Maintenances (lot H) : une panne et une maintenance préventive, sans PDF (« Rapport manquant »).
  await call('panne_create', {
    appareilId: appareilIds[2], typePanne: 'Défaut du générateur', datePanne: rel(-1),
    constat: "Message d'erreur au démarrage, appareil redémarré par le fournisseur.",
  });
  await call('preventive_create', {
    appareilId: appareilIds[0], dateMaintenance: rel(-3), constat: 'Maintenance annuelle sans remarque.', intervenant: 'Fournisseur DEMO',
  });

  // Historique sur plusieurs années (lot R) : anciens cycles CQ, VT et maintenances passées.
  // Créé avant le cycle en cours : il ne change ni les dernières entrées ni les statuts. Un échec
  // n'empêche pas le reste de la démonstration.
  try {
    await historiqueDemo(appareilIds);
  } catch (e) {
    console.warn('[dev-mock] historique de démonstration incomplet :', e);
  }

  // Contrôles qualité : cycle en cours avec un interne réalisé, externe planifié, externe en retard.
  const ext0 = await call<number>('controle_qualite_create', {
    appareilId: appareilIds[0], type: 'externe', statut: 'realise',
    dateRealisation: rel(-5), dateEcheance: rel(-5),
    organisme: 'Organisme CQ DEMO', realisePar: 'Technicien DEMO', observations: null,
  });
  const internes = await call<Array<{ id: number; controle_externe_id: number | null; type_: string; date_echeance: string }>>('controle_qualite_list');
  const premierInterne = internes
    .filter(c => c.controle_externe_id === ext0)
    .sort((x, y) => x.date_echeance.localeCompare(y.date_echeance))[0];
  if (premierInterne) {
    await call('controle_qualite_update', {
      id: premierInterne.id, appareilId: appareilIds[0], type: premierInterne.type_,
      controleExterneId: ext0, statut: 'realise', dateRealisation: rel(-2),
      dateEcheance: premierInterne.date_echeance, organisme: null,
      realisePar: 'PCR de l\'établissement', observations: 'Contrôle interne partiel conforme.',
    });
  }
  await call('controle_qualite_create', {
    appareilId: appareilIds[1], type: 'externe', statut: 'planifie',
    dateRealisation: null, dateEcheance: rel(1), organisme: 'Organisme CQ DEMO', realisePar: null, observations: null,
  });
  await call('controle_qualite_create', {
    appareilId: appareilIds[2], type: 'externe', statut: 'en_retard',
    dateRealisation: null, dateEcheance: rel(0, -20), organisme: 'Organisme CQ DEMO', realisePar: null, observations: 'Relancer l\'organisme.',
  });

  // Travailleurs, affectations, habilitations, compétences.
  for (const [n, t] of DEMO_TRAVAILLEURS.entries()) {
    const tId = await call<number>('travailleur_create', {
      etablissementId: 1,
      nom: t.nom,
      prenom: t.prenom,
      sexe: t.sexe,
      fonction: t.fonction,
      categorieReglementaire: t.categorie,
      dateDebutActivite: t.debut,
      email: `${t.prenom}.${t.nom}@exemple.invalid`.toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, ''),
      paysNaissance: 'France',
    });

    if (t.habilitation) {
      const { dosimetriePassiveDate, dosimetrieOperationnelleDate, ...autres } = t.habilitation;
      await call('habilitation_update', { travailleurId: tId, ...autres });
      // Dosimétries (lot E) : inscription par habilitation_dosimetrie_set, avec le numéro du
      // travailleur (un non-inscrit n'a pas de numéro). Inscription définitive (décision E3) :
      // non inscrit = aucun appel.
      if (dosimetriePassiveDate) {
        await call('habilitation_dosimetrie_set', {
          travailleurId: tId, typeDosimetrie: 'passive', dateInscription: dosimetriePassiveDate,
          numero: `DEMO-${String(n + 1).padStart(4, '0')}`,
        });
      }
      if (dosimetrieOperationnelleDate) {
        await call('habilitation_dosimetrie_set', {
          travailleurId: tId, typeDosimetrie: 'operationnelle', dateInscription: dosimetrieOperationnelleDate,
          numero: `DEMO-OP-${String(n + 1).padStart(4, '0')}`,
        });
      }
    }

    for (const i of t.appareils) {
      const aId = appareilIds[i];
      await call('travailleur_appareil_add', { travailleurId: tId, appareilId: aId });
      // Formation aux appareils (lot G) : « partielles » : le premier appareil reste « À former » ;
      // « aucune » : tous « À former ».
      if (t.competences === 'aucune') continue;
      if (t.competences === 'partielles' && i === t.appareils[0]) continue;
      await call('formation_set', { travailleurIds: [tId], appareilId: aId, dateFormation: rel(-8) });
    }

    // Évaluation des compétences (lot F) : terminée et habilitée (« toutes »), un item en cours
    // (« partielles »), aucune (« aucune » : « Non évalué ») ; un brouillon pour le premier.
    if (t.competences !== 'aucune') {
      const items = ITEMS_GRILLE.map((i, k) => ({
        code: i.code,
        cotation: t.competences === 'partielles' && k === ITEMS_GRILLE.length - 1 ? 'E' : 'A',
      }));
      await call('evaluation_create', { travailleurId: tId, dateEvaluation: rel(-12), items, brouillon: false });
      if (n === 0) {
        await call('evaluation_create', { travailleurId: tId, dateEvaluation: rel(0, -3), items: items.slice(0, 5), brouillon: true });
      }
    }
  }
}

/**
 * Remplit le store mock une seule fois par onglet (sessionStorage).
 * Sans effet hors mode `demo` ou en contexte Tauri (vrai backend).
 */
export async function ensureDemoData(): Promise<void> {
  try {
    if (sessionStorage.getItem(SEEDED_KEY)) return;
    sessionStorage.setItem(SEEDED_KEY, '1');
  } catch {
    return;
  }
  try {
    await seed();
  } catch (e) {
    console.warn('[dev-mock] données de démonstration incomplètes :', e);
  }
}
