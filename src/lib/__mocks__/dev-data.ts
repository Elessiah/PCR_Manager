// Mock invoke handler — uniquement actif en mode browser sans backend Tauri.
// Store stateful + persistance sessionStorage : survit aux navigations Puppeteer.
// Auth bypass : session_check retourne toujours { authenticated: true }.

import type {
  Etablissement,
  Travailleur,
  Habilitation,
  HabilitationStatus,
  HabilitationConfig,
  Appareil,
  VerificationTechnique,
  ControleQualite,
  CompetenceRef,
  CompetenceTravailleur,
  Document,
  Evaluation,
  LogoEtablissement,
} from '../../types/domain';
import {
  EvaluationMockError,
  creerEvaluation,
  dernieresEvaluations,
  evaluationOk,
  listerEvaluations,
  logoRecu,
  modifierEvaluation,
  supprimerEvaluation,
  verifierExportable,
} from './evaluationMock';
import { normalizeNss, validateNss, normalizeSiret, validateSiret, validateEmail, validateCodePostal, validatePhone, normalizePhone } from '../formats';
import { STATUTS_JURIDIQUES, validateSiteInternet } from '../../modules/etablissement/validation';
import { ETABLISSEMENT_MODIFIE } from '../../modules/dashboard/dataTransfer';
import { addMonthsIso, isValidIsoDate, todayIso } from '../dates';
import { irsnEcheanceParDefaut } from '../etablissementEcheances';
import { aDesDonnees, dateSaisie, dateVide, externeDate, isInterne, isRealise, latestExterne, NOTE_ANCIEN_REALISE, observationsEnregistrees } from '../cqCycles';

// ── Stores ────────────────────────────────────────────────────────────────────

let nextId = 100;

const etablissements: Etablissement[] = [
  {
    id: 1,
    denomination: 'Clinique Saint-Exupéry [DEV]',
    statut_juridique: 'SAS',
    siret: '12345678900015',
    adresse: '42 rue de la Paix',
    code_postal: '75001',
    ville: 'Paris',
    telephone: '01 23 45 67 89',
    email: 'contact@clinique-dev.fr',
    site_internet: null,
    kbis_chemin: null,
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
    numero_enregistrement: null,
    enregistrement_date_echeance: null,
    irsn_date_envoi: null,
    irsn_date_echeance: null,
  },
];

const travailleurs: Travailleur[] = [];
const habilitationsMap = new Map<number, Habilitation>();
const appareils: Appareil[] = [];
const verifications: VerificationTechnique[] = [];
const controles: ControleQualite[] = [];
// Documents joints (K-bis, numéro d'enregistrement, inventaire IRSN…) : persistés avec le reste du store ;
// le sélecteur de fichier natif n'existe pas dans le navigateur (nom de fichier simulé).
const documents: Document[] = [];
const travailleurAppareils = new Map<number, Set<number>>();
const competencesTravailleur = new Map<string, CompetenceTravailleur>();
// Évaluations des compétences (lot F) et logos des établissements (dans la base chiffrée côté Rust).
const evaluations: Evaluation[] = [];
const logos = new Map<number, LogoEtablissement>();
const appareilCompetenceRefs = new Map<number, Set<number>>();

const habilitationConfig: HabilitationConfig[] = [
  { item_type: 'dosimetrie_passive',        delai_alerte_mois: 1 },
  { item_type: 'dosimetrie_operationnelle', delai_alerte_mois: 1 },
  { item_type: 'formation_rp_travailleur',  delai_alerte_mois: 1 },
  { item_type: 'formation_rp_patient',      delai_alerte_mois: 1 },
  { item_type: 'visite_medicale',           delai_alerte_mois: 3 },
];

const competenceRefs: CompetenceRef[] = [
  { id: 1, libelle: "Mise sous tension de l'appareil",               ordre: 1, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 2, libelle: "Mise en marche de l'appareil",                  ordre: 2, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 3, libelle: 'Enregistrement patient (vérification identité)', ordre: 3, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 4, libelle: 'Détection patients à risque',                    ordre: 4, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 5, libelle: 'Compétence 5',                                   ordre: 5, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 6, libelle: 'Compétence 6',                                   ordre: 6, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 7, libelle: 'Compétence 7',                                   ordre: 7, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 8, libelle: 'Compétence 8',                                   ordre: 8, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
  { id: 9, libelle: 'Compétence 9',                                   ordre: 9, description: null, propre_appareil: 1, duree_validite_mois: null, duree_alerte_mois: 3 },
];

// ── Persistance sessionStorage ────────────────────────────────────────────────

const STORAGE_KEY = 'pcr-dev-mock-store';

function saveStore(): void {
  try {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify({
      nextId,
      etablissements,
      travailleurs,
      habilitations: Array.from(habilitationsMap.entries()),
      appareils,
      verifications,
      controles,
      documents,
      travailleurAppareils: Array.from(travailleurAppareils.entries()).map(([k, v]) => [k, Array.from(v)]),
      competencesTravailleur: Array.from(competencesTravailleur.entries()),
      evaluations,
      logos: Array.from(logos.entries()),
      appareilCompetenceRefs: Array.from(appareilCompetenceRefs.entries()).map(([k, v]) => [k, Array.from(v)]),
      competenceRefs,
    }));
  } catch { /* storage indisponible (SSR, test) */ }
}

function loadStore(): void {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY);
    if (!raw) return;
    const data = JSON.parse(raw) as Record<string, unknown>;

    nextId = (data.nextId as number) ?? 100;

    const replace = <T>(arr: T[], src: T[]) => { arr.length = 0; arr.push(...src); };

    replace(etablissements, data.etablissements as Etablissement[]);
    replace(travailleurs, data.travailleurs as Travailleur[]);
    replace(appareils, data.appareils as Appareil[]);
    replace(verifications, data.verifications as VerificationTechnique[]);
    replace(controles, data.controles as ControleQualite[]);
    if (Array.isArray(data.documents)) replace(documents, data.documents as Document[]);
    // Store d'une version antérieure : même normalisation que la migration 4 / l'import.
    normaliserStatutsCqMock(controles);
    replace(competenceRefs, data.competenceRefs as CompetenceRef[]);

    habilitationsMap.clear();
    for (const [k, v] of (data.habilitations as [number, Habilitation][])) habilitationsMap.set(k, v);

    travailleurAppareils.clear();
    for (const [k, v] of (data.travailleurAppareils as [number, number[]][])) travailleurAppareils.set(k, new Set(v));

    competencesTravailleur.clear();
    for (const [k, v] of (data.competencesTravailleur as [string, CompetenceTravailleur][])) competencesTravailleur.set(k, v);

    if (Array.isArray(data.evaluations)) replace(evaluations, data.evaluations as Evaluation[]);
    logos.clear();
    if (Array.isArray(data.logos)) for (const [k, v] of (data.logos as [number, LogoEtablissement][])) logos.set(k, v);

    appareilCompetenceRefs.clear();
    for (const [k, v] of (data.appareilCompetenceRefs as [number, number[]][])) appareilCompetenceRefs.set(k, new Set(v));
  } catch { /* JSON corrompu ou store absent */ }
}

// Chargement au démarrage du module
loadStore();

// ── Helpers ───────────────────────────────────────────────────────────────────

const newId = () => nextId++;

// Miroirs de check_date_with_months / check_date_within_years / check_date_not_expired
// (habilitation.rs) : jour local du Mac, date ISO réelle exigée, fin de mois bornée
// (31/01 + 1 mois = 29/02), date pas dans le futur. Aucun calcul de fuseau.
function checkDateWithMonths(dateStr: string, months: number): boolean {
  if (!isValidIsoDate(dateStr)) return false;
  const today = todayIso();
  return dateStr <= today && today <= addMonthsIso(dateStr, months);
}

function checkDateWithinYears(dateStr: string, years: number): boolean {
  return checkDateWithMonths(dateStr, 12 * years);
}

function checkDateNotExpired(dateStr: string): boolean {
  return isValidIsoDate(dateStr) && todayIso() <= dateStr;
}

// Péremption d'une validation (comme calc_date_peremption côté Rust) : null si non validée ou sans durée.
function competencePeremption(competenceRefId: number, validated: number, dateValidation: string | null): string | null {
  if (validated !== 1) return null;
  const months = competenceRefs.find(c => c.id === competenceRefId)?.duree_validite_mois;
  if (months == null) return null;
  return addMonthsIso(dateValidation ?? todayIso(), months);
}

// Comme maj_liens_competence (décision C4) : seul le lien est retiré ; les validations des
// travailleurs pour ce couple sont conservées (plus exigées, `requis` faux) et retrouvées telles
// quelles si l'appareil est coché de nouveau.
function retirerLienCompetence(appareilId: number, competenceRefId: number) {
  appareilCompetenceRefs.get(appareilId)?.delete(competenceRefId);
}

// Comme desactiver_competences_perimees : une validation périmée passe à validated = 0, date conservée.
function withExpiry<T extends { validated: number; date_peremption: string | null }>(ct: T): T {
  if (ct.validated === 1 && ct.date_peremption && ct.date_peremption <= todayIso()) return { ...ct, validated: 0 };
  return ct;
}

function computeHabilitation(travailleurId: number): HabilitationStatus {
  const hab = habilitationsMap.get(travailleurId);
  const { competences_appareils_ok, evaluation_ok } = competencesEtEvaluation(travailleurId);
  if (!hab) {
    // Comme habilitation_compute sans ligne d'habilitation : détail des compétences quand même.
    return {
      statut: 'non_validee',
      details: {
        formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: false,
        evaluation_ok, competences_appareils_ok,
      },
    };
  }

  // Lot E (dosimetries_inscrites) : inscrit aux deux dosimétries, sans échéance.
  const inscrit = (d: string | null) => d != null && d.trim() !== '';
  const dosimetries_ok = inscrit(hab.dosimetrie_passive_date) && inscrit(hab.dosimetrie_operationnelle_date);

  const formation_rp_ok = hab.formation_rp_travailleurs_date != null
    ? checkDateWithinYears(hab.formation_rp_travailleurs_date, 3) : false;

  const formation_rp_patients_ok = hab.formation_rp_patients_date != null
    ? checkDateWithinYears(hab.formation_rp_patients_date, 7) : false;

  let visite_med_ok: boolean;
  if (hab.visite_medicale_date_peremption != null) {
    visite_med_ok = checkDateNotExpired(hab.visite_medicale_date_peremption);
  } else if (hab.visite_medicale_duree_mois != null && hab.visite_medicale_date != null) {
    visite_med_ok = checkDateWithMonths(hab.visite_medicale_date, hab.visite_medicale_duree_mois);
  } else if (hab.visite_medicale_date != null) {
    visite_med_ok = checkDateWithinYears(hab.visite_medicale_date, 1);
  } else {
    visite_med_ok = false;
  }

  const competences_ok = competences_appareils_ok && evaluation_ok;

  const okCount = [formation_rp_ok, formation_rp_patients_ok, dosimetries_ok, competences_ok, visite_med_ok].filter(Boolean).length;
  const statut: HabilitationStatus['statut'] =
    okCount === 5 ? 'validee' : okCount > 0 ? 'partielle' : 'non_validee';

  return { statut, details: { formation_rp_ok, formation_rp_patients_ok, dosimetries_ok, competences_ok, visite_med_ok, evaluation_ok, competences_appareils_ok } };
}

/** verify_competences_ok et evaluation_ok (lot F : évaluation exigée dès qu'un appareil est assigné). */
function competencesEtEvaluation(travailleurId: number): { competences_appareils_ok: boolean; evaluation_ok: boolean } {
  const appareilIds = travailleurAppareils.get(travailleurId) ?? new Set<number>();
  let competences_appareils_ok = true; // Vacuous truth: no appareils = no requirements = OK
  if (appareilIds.size > 0) {
    outer: for (const appareilId of appareilIds) {
      const requiredComps = appareilCompetenceRefs.get(appareilId) ?? new Set<number>();
      for (const compId of requiredComps) {
        // Seules les compétences propres à l'appareil se valident par appareil (cf. verify_competences_ok).
        if (competenceRefs.find(c => c.id === compId)?.propre_appareil !== 1) continue;
        const ct = withExpiry(competencesTravailleur.get(`${travailleurId}_${appareilId}_${compId}`) ?? { validated: 0, date_peremption: null });
        if (ct.validated !== 1) { competences_appareils_ok = false; break outer; }
      }
    }
  }
  return { competences_appareils_ok, evaluation_ok: evaluationOk(evaluations, travailleurId, appareilIds.size > 0) };
}

// ── Validations (miroir de src-tauri/src/validators.rs et des commandes) ──────
// Les commandes Tauri rejettent avec une CHAÎNE : le mock fait de même, avec les
// mêmes messages que le backend Rust, pour tester l'UX d'erreur dans le navigateur.
// NSS / SIRET / email : mêmes règles et mêmes messages dans src/lib/formats.ts.

class MockCommandError {
  constructor(readonly message: string) {}
}

function fail(message: string): never {
  throw new MockCommandError(message);
}

/** `valider_statut_competence` (validators.rs) : 0 ou 1 ; absent → 0 (non validée). */
function statutCompetence(v: unknown): number {
  const validated = (v as number | undefined) ?? 0;
  if (validated !== 0 && validated !== 1) {
    fail('Statut de compétence invalide : validée ou non validée attendu. Rechargez la page.');
  }
  return validated;
}

/** `LIENS_COMPETENCE_MAX` (validators.rs). */
const LIENS_COMPETENCE_MAX = 10_000;

/** `valider_liens_competence` (validators.rs) : mêmes contrôles, mêmes messages. */
function validerLiensCompetence(competenceRefId: number, ajouts: number[], retraits: number[]): void {
  const msg = "Impossible d'enregistrer les appareils concernés";
  if (ajouts.length > LIENS_COMPETENCE_MAX || retraits.length > LIENS_COMPETENCE_MAX) {
    fail(`${msg} : trop d'appareils en une seule fois (${LIENS_COMPETENCE_MAX} au plus).`);
  }
  const positif = (id: number) => Number.isInteger(id) && id >= 1;
  if (!positif(competenceRefId) || ![...ajouts, ...retraits].every(positif)) {
    fail(`${msg} : identifiant invalide. Rechargez la page.`);
  }
  if (retraits.some(id => ajouts.includes(id))) {
    fail(`${msg} : un même appareil est à la fois ajouté et retiré. Rechargez la page.`);
  }
}

const ANNEE_MIN = 1900;
const ANNEE_MAX = 2200;

/** Valeur optionnelle : vide / espaces → null, sinon valeur nettoyée. */
function nonVide(v: unknown): string | null {
  if (typeof v !== 'string') return null;
  const s = v.trim();
  return s ? s : null;
}

/** NSS optionnel → valeur normalisée (validators::opt_nss). */
function optNss(v: unknown): string | null {
  const s = nonVide(v);
  if (s === null) return null;
  const err = validateNss(s);
  if (err) fail(err);
  return normalizeNss(s);
}

/** SIRET optionnel → valeur normalisée (validators::opt_siret). */
function optSiret(v: unknown): string | null {
  const s = nonVide(v);
  if (s === null) return null;
  const err = validateSiret(s);
  if (err) fail(err);
  return normalizeSiret(s);
}

/** Email optionnel → valeur nettoyée (validators::opt_email). */
function optEmail(v: unknown): string | null {
  const s = nonVide(v);
  if (s === null) return null;
  const err = validateEmail(s);
  if (err) fail(err);
  return s;
}

/** validators::apercu_saisie : sans caractères de contrôle, 20 caractères au plus. */
export function apercuSaisie(s: string): string {
  const propre = [...s].filter(c => { const n = c.charCodeAt(0); return n > 0x1f && (n < 0x7f || n > 0x9f); });
  return propre.length > 20 ? `${propre.slice(0, 20).join('')}…` : propre.join('');
}

/** validators::validate_date_field */
function validateDateField(label: string, raw: string): void {
  const s = raw.trim();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s)) {
    fail(`${label} : « ${apercuSaisie(s)} » n'est pas une date valide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/1985.`);
  }
  const [y, m, d] = s.split('-').map(Number);
  const dt = new Date(Date.UTC(2000, m - 1, d));
  dt.setUTCFullYear(y);
  if (m < 1 || m > 12 || dt.getUTCFullYear() !== y || dt.getUTCMonth() !== m - 1 || dt.getUTCDate() !== d) {
    fail(`${label} : le ${s.slice(8, 10)}/${s.slice(5, 7)}/${s.slice(0, 4)} n'existe pas dans le calendrier. Vérifiez le jour et le mois (format JJ/MM/AAAA, ex. 15/03/1985).`);
  }
  if (y < ANNEE_MIN || y > ANNEE_MAX) {
    fail(`${label} : l'année ${y} n'est pas plausible (attendue entre ${ANNEE_MIN} et ${ANNEE_MAX}). Vérifiez la saisie, ex. 15/03/1985.`);
  }
}

/** validators::opt_date_field */
function optDate(label: string, v: unknown): string | null {
  const s = nonVide(v);
  if (s === null) return null;
  validateDateField(label, s);
  return s;
}

/** validators::required_date_field */
function requiredDate(label: string, v: unknown): string {
  const s = nonVide(v);
  if (s === null) fail(`${label} est obligatoire. Ex. 15/03/2025.`);
  validateDateField(label, s);
  return s;
}

/** validators::NUMERO_DOSIMETRIE_MAX */
const NUMERO_DOSIMETRIE_MAX = 50;

/** validators::numero_dosimetrie_nettoye : espaces de bord retirés, vide → null. */
function numeroDosimetrieNettoye(v: unknown): string | null {
  return typeof v === 'string' && v.trim() !== '' ? v.trim() : null;
}

/** validators::numero_dosimetrie_valide : au plus 50 caractères, sans caractère de contrôle,
 *  sauf valeur inchangée (ancienne saisie). Le message ne reprend jamais la valeur. */
function checkNumeroDosimetrie(type: 'passive' | 'operationnelle', v: unknown, actuel: string | null = null): void {
  if (typeof v !== 'string') return;
  const n = v.trim();
  if (actuel !== null && actuel.trim() === n) return;
  const libelle = type === 'passive' ? 'dosimétrie passive' : 'dosimétrie opérationnelle';
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f]/.test(n)) {
    fail(`Le numéro de ${libelle} contient un caractère non autorisé (tabulation ou retour à la ligne).`);
  }
  if ([...n].length > NUMERO_DOSIMETRIE_MAX) {
    fail(`Le numéro de ${libelle} ne doit pas dépasser ${NUMERO_DOSIMETRIE_MAX} caractères.`);
  }
}

function required(v: unknown, message: string): string {
  const s = nonVide(v);
  if (s === null) fail(message);
  return s;
}

function checkRange(v: unknown, min: number, max: number, message: (n: number) => string): void {
  if (typeof v === 'number' && (v < min || v > max)) fail(message(v));
}

/** commands::etablissement::valider_echeances (numéro d'enregistrement, inventaire IRSN) */
/** validators::TYPES_DOCUMENT_ETABLISSEMENT */
const TYPES_DOCUMENT_ETABLISSEMENT = ['kbis', 'enregistrement', 'inventaire_irsn'];

export function checkEcheancesEtablissement(a: Record<string, unknown> | undefined) {
  const numero = nonVide(a?.numeroEnregistrement);
  if (numero && [...numero].length > 100) {
    fail("Le numéro d'enregistrement est trop long (100 caractères maximum). Ex. CODEP-LYO-2024-012345.");
  }
  const enregistrementEcheance = optDate("Date d'échéance du numéro d'enregistrement", a?.enregistrementDateEcheance);
  const irsnEnvoi = optDate("Date d'envoi de l'inventaire IRSN", a?.irsnDateEnvoi);
  let irsnEcheance = optDate("Date d'échéance de l'inventaire IRSN", a?.irsnDateEcheance);
  if (irsnEnvoi && !irsnEcheance) irsnEcheance = irsnEcheanceParDefaut(irsnEnvoi);
  if (irsnEnvoi && irsnEcheance && irsnEcheance <= irsnEnvoi) {
    const fr = (iso: string) => `${iso.slice(8, 10)}/${iso.slice(5, 7)}/${iso.slice(0, 4)}`;
    fail(`La date d'échéance de l'inventaire IRSN (${fr(irsnEcheance)}) doit être postérieure à sa date d'envoi (${fr(irsnEnvoi)}). Par défaut : date d'envoi + 1 an.`);
  }
  return {
    numero_enregistrement: numero,
    enregistrement_date_echeance: enregistrementEcheance,
    irsn_date_envoi: irsnEnvoi,
    irsn_date_echeance: irsnEcheance,
  };
}

/** commands::appareil::check_appareil_fields + check_numero_serie_unique */
function checkAppareil(a: Record<string, unknown> | undefined, excludeId: number | null): string | null {
  required(a?.designation, 'La désignation de l\'appareil est obligatoire. Ex. Salle 2 – Arceau Philips Allura.');
  const max = new Date().getFullYear() + 1;
  checkRange(a?.anneeMiseEnService, 1950, max, n => `L'année de mise en service doit être comprise entre 1950 et ${max} (saisi : ${n}). Ex. 2018.`);
  const kv = a?.tensionNominaleKv;
  if (typeof kv === 'number' && !(Number.isFinite(kv) && kv > 0)) fail('La tension nominale doit être un nombre positif, en kV. Ex. 125.');
  const ma = a?.intensiteMaximaleMa;
  if (typeof ma === 'number' && !(Number.isFinite(ma) && ma > 0)) fail('L\'intensité maximale doit être un nombre positif, en mA. Ex. 1000.');
  const ns = nonVide(a?.numeroSerie);
  if (ns !== null) {
    const dup = appareils.find(ap => ap.id !== excludeId && (ap.numero_serie ?? '').trim().toLowerCase() === ns.toLowerCase());
    if (dup) fail(`Un appareil avec ce numéro de série existe déjà (« ${ns} » : ${dup.designation}). Vérifiez le numéro sur la plaque signalétique.`);
  }
  return ns;
}

/** commands::competence::check_competence_ref_fields + contrainte UNIQUE(ordre) */
function checkCompetenceRef(a: Record<string, unknown> | undefined, action: string, excludeId: number | null): void {
  // Lot F (verifier_propre_appareil) : plus de compétence générale.
  if (a?.propreAppareil !== undefined && a?.propreAppareil !== 1) {
    fail("Les compétences générales sont remplacées par l'évaluation des compétences (« Rédiger une évaluation ») : seule une compétence propre à l'appareil peut être enregistrée.");
  }
  required(a?.libelle, 'Le libellé de la compétence est obligatoire. Ex. Mise sous tension de l\'appareil.');
  const ordre = a?.ordre;
  if (typeof ordre === 'number' && ordre < 1) fail(`Le numéro d'ordre doit être un entier positif (saisi : ${ordre}). Ex. 10.`);
  checkRange(a?.dureeValiditeMois, 1, 600, n => `La durée de validité doit être comprise entre 1 et 600 mois (saisi : ${n}). Ex. 36. Laissez vide si la compétence n'expire pas.`);
  checkRange(a?.dureeAlerteMois, 0, 120, n => `Le délai d'alerte doit être compris entre 0 et 120 mois (saisi : ${n}). Ex. 3.`);
  if (competenceRefs.some(c => c.id !== excludeId && c.ordre === ordre)) {
    fail(`${action} : une compétence porte déjà ce numéro d'ordre. Choisissez un autre numéro.`);
  }
}

/** commands::habilitation::habilitation_update (contrôles de saisie) */
function checkHabilitation(a: Record<string, unknown> | undefined) {
  const dates = {
    formation_rp_travailleurs_date: optDate('Date de formation RP travailleurs', a?.formationRpTravailleursDate),
    formation_rp_patients_date: optDate('Date de formation RP patients', a?.formationRpPatientsDate),
    visite_medicale_date: optDate('Date de visite médicale', a?.visiteMedicaleDate),
    visite_medicale_date_peremption: optDate('Date de péremption de la visite médicale', a?.visiteMedicaleDatePeremption),
  };
  if (dates.visite_medicale_date && dates.visite_medicale_date_peremption
      && dates.visite_medicale_date_peremption < dates.visite_medicale_date) {
    fail('La date de péremption de la visite médicale doit être postérieure à la date de la visite.');
  }
  checkRange(a?.visiteMedicaleDureeMois, 1, 120, n => `La durée de validité de la visite médicale doit être comprise entre 1 et 120 mois (saisi : ${n}). Ex. 24.`);
  const delais: Array<[string, unknown]> = [
    ['formation RP travailleurs', a?.delaiAlerteFormationRpTrav],
    ['formation RP patients', a?.delaiAlerteFormationRpPat],
    ['visite médicale', a?.delaiAlerteVisiteMed],
  ];
  for (const [label, d] of delais) {
    checkRange(d, 1, 120, n => `Délai d'alerte « ${label} » : doit être compris entre 1 et 120 mois (saisi : ${n}). Ex. 3.`);
  }
  return dates;
}

/** commands::travailleur (create/update) */
function checkTravailleur(a: Record<string, unknown> | undefined) {
  required(a?.nom, 'Le nom est obligatoire. Ex. Dupont.');
  required(a?.prenom, 'Le prénom est obligatoire. Ex. Marie.');
  return {
    numero_securite_sociale: optNss(a?.numeroSecuriteSociale),
    email: optEmail(a?.email),
    date_naissance: optDate('Date de naissance', a?.dateNaissance),
    date_debut_activite: optDate('Date de début d\'activité', a?.dateDebutActivite),
  };
}

/** commands::etablissement (create/update) */
function checkEtablissement(a: Record<string, unknown> | undefined) {
  required(a?.denomination, 'La dénomination de l\'établissement est obligatoire. Ex. Clinique du Parc.');
  const siret = optSiret(a?.siret);
  const email = optEmail(a?.email);
  // Comme validators::valider_coordonnees_etablissement (Rust).
  const statut = nonVide(a?.statutJuridique);
  if (statut !== null && !STATUTS_JURIDIQUES.includes(statut)) fail('Statut juridique non pris en charge : choisissez une valeur de la liste.');
  const cp = nonVide(a?.codePostal);
  const erreurCp = cp === null ? null : validateCodePostal(cp);
  if (erreurCp) fail(erreurCp);
  const tel = nonVide(a?.telephone);
  const erreurTel = tel === null ? null : validatePhone(tel);
  if (erreurTel) fail(erreurTel);
  const site = nonVide(a?.siteInternet);
  const erreurSite = site === null ? null : validateSiteInternet(site);
  if (erreurSite) fail(erreurSite);
  return { siret, email };
}

// ── Import : établissement existant (miroir de commands::import_etablissement) ─

type GroupeImport = 'identite' | 'enregistrement' | 'irsn';
type FormatImport = 'texte' | 'statut' | 'siret' | 'email' | 'code_postal' | 'telephone' | 'site' | 'numero' | 'date';

const CHAMPS_IMPORT_ETAB: ReadonlyArray<{ champ: string; libelle: string; groupe: GroupeImport; format: FormatImport }> = [
  { champ: 'denomination', libelle: 'Dénomination', groupe: 'identite', format: 'texte' },
  { champ: 'statut_juridique', libelle: 'Statut juridique', groupe: 'identite', format: 'statut' },
  { champ: 'siret', libelle: 'SIRET', groupe: 'identite', format: 'siret' },
  { champ: 'adresse', libelle: 'Adresse', groupe: 'identite', format: 'texte' },
  { champ: 'code_postal', libelle: 'Code postal', groupe: 'identite', format: 'code_postal' },
  { champ: 'ville', libelle: 'Ville', groupe: 'identite', format: 'texte' },
  { champ: 'telephone', libelle: 'Téléphone', groupe: 'identite', format: 'telephone' },
  { champ: 'email', libelle: 'E-mail', groupe: 'identite', format: 'email' },
  { champ: 'site_internet', libelle: 'Site internet', groupe: 'identite', format: 'site' },
  { champ: 'numero_enregistrement', libelle: "Numéro d'enregistrement", groupe: 'enregistrement', format: 'numero' },
  { champ: 'enregistrement_date_echeance', libelle: "Date d'échéance du numéro d'enregistrement", groupe: 'enregistrement', format: 'date' },
  { champ: 'irsn_date_envoi', libelle: "Date d'envoi de l'inventaire IRSN", groupe: 'irsn', format: 'date' },
  { champ: 'irsn_date_echeance', libelle: "Date d'échéance de l'inventaire IRSN", groupe: 'irsn', format: 'date' },
];
const GROUPES_ECHEANCES = ['enregistrement', 'irsn'] as const;

type ValeursImport = Array<string | null>;
type EtabFichier = Record<string, unknown>;
/** [indice dans CHAMPS_IMPORT_ETAB, valeur] */
type ApportChamp = [number, string | null];

/**
 * Le mock ne déchiffre pas : le « fichier » importé est le JSON en clair
 * `{ "etablissements": [...] }` (champs comme l'export Rust). Autre contenu → null
 * (l'import se comporte alors comme avant : rien n'est importé).
 */
/** Comme `numero_dosimetrie_fichier` (Rust) : « Prénom Nom » des travailleurs du fichier dont un
 *  numéro de dosimétrie est invalide (plus de 50 caractères ou caractère de contrôle), une fois
 *  chacun, triés. Le mock n'importe pas les travailleurs : seul le signalement est simulé. */
export function numerosDosimetrieNonReprisMock(fileB64: unknown): string[] {
  let travailleurs: unknown;
  try {
    const bin = atob(String(fileB64 ?? ''));
    travailleurs = (JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, c => c.charCodeAt(0)))) as { travailleurs?: unknown })?.travailleurs;
  } catch {
    return [];
  }
  if (!Array.isArray(travailleurs)) return [];
  const invalide = (v: unknown) => {
    if (typeof v !== 'string' || v.trim() === '') return false;
    // eslint-disable-next-line no-control-regex
    return [...v.trim()].length > NUMERO_DOSIMETRIE_MAX || /[\u0000-\u001f\u007f-\u009f]/.test(v.trim());
  };
  const noms = new Set<string>();
  for (const t of travailleurs as Record<string, unknown>[]) {
    if (!invalide(t?.numero_porteur_dosimetrie_passive) && !invalide(t?.numero_dosimetrie_operationnelle)) continue;
    const nom = [t?.prenom, t?.nom].filter((x): x is string => typeof x === 'string' && x.trim() !== '').map(x => x.trim()).join(' ');
    noms.add(nom || '(sans nom)');
  }
  return [...noms].sort();
}

export function lireFichierImportMock(fileB64: unknown): EtabFichier[] | null {
  let fichier: EtabFichier[] | null;
  try {
    const bin = atob(String(fileB64 ?? ''));
    const data = JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, c => c.charCodeAt(0)))) as { etablissements?: unknown };
    fichier = Array.isArray(data?.etablissements) ? (data.etablissements as EtabFichier[]) : null;
  } catch {
    return null;
  }
  // Comme verifier_bornes (Rust) : plus de MAX_ETABLISSEMENTS établissements, fichier refusé.
  if (fichier && fichier.length > MAX_ETABLISSEMENTS) fail(TROP_D_ETABLISSEMENTS);
  return fichier;
}

/** Miroirs de MAX_ETABLISSEMENTS / TROP_D_ETABLISSEMENTS (Rust, export_import.rs). */
export const MAX_ETABLISSEMENTS = 1000;
export const TROP_D_ETABLISSEMENTS = "Import refusé : le fichier contient plus de 1000 établissements. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";

function sansErreur<T>(f: () => T): T | null {
  try {
    return f();
  } catch (e) {
    if (e instanceof MockCommandError) return null;
    throw e;
  }
}

/** Miroir de validators::TEXTE_IMPORT_MAX (Rust). */
const TEXTE_IMPORT_MAX = 500;

/** Valeur importée normalisée comme la fiche, `null` si absente ou refusée par ses validateurs. */
function valeurImportee(c: (typeof CHAMPS_IMPORT_ETAB)[number], brute: unknown): string | null {
  const v = nonVide(brute);
  if (v === null) return null;
  switch (c.format) {
    // Comme validators::texte_importe (Rust) : 500 caractères au plus, aucun caractère de contrôle.
    // eslint-disable-next-line no-control-regex
    case 'texte': return [...v].length > TEXTE_IMPORT_MAX || /[\u0000-\u001f\u007f-\u009f]/.test(v) ? null : v;
    case 'statut': return STATUTS_JURIDIQUES.includes(v) ? v : null;
    case 'siret': return sansErreur(() => optSiret(v));
    case 'email': return sansErreur(() => optEmail(v))?.toLowerCase() ?? null;
    case 'code_postal': return validateCodePostal(v) ? null : v.replace(/\s/g, '');
    case 'telephone': return validatePhone(v) ? null : normalizePhone(v);
    case 'site': return validateSiteInternet(v) ? null : v;
    case 'numero': return [...v].length > 100 ? null : v;
    case 'date': return sansErreur(() => optDate(c.libelle, v));
  }
}

const CLES_ECHEANCES: Record<string, string> = {
  numero_enregistrement: 'numeroEnregistrement',
  enregistrement_date_echeance: 'enregistrementDateEcheance',
  irsn_date_envoi: 'irsnDateEnvoi',
  irsn_date_echeance: 'irsnDateEcheance',
};

/** Groupe d'échéances du fichier validé en bloc ; null s'il est vide ou incohérent. */
function groupeImporte(e: EtabFichier, g: GroupeImport): ApportChamp[] | null {
  const saisie: Record<string, unknown> = {};
  for (const c of CHAMPS_IMPORT_ETAB) if (c.groupe === g) saisie[CLES_ECHEANCES[c.champ]] = e[c.champ];
  const v = sansErreur(() => checkEcheancesEtablissement(saisie)) as Record<string, string | null> | null;
  if (!v) return null;
  const groupe: ApportChamp[] = CHAMPS_IMPORT_ETAB.flatMap((c, i): ApportChamp[] => (c.groupe === g ? [[i, v[c.champ]]] : []));
  return groupe.some(([, x]) => x !== null) ? groupe : null;
}

const valeursActuelles = (e: Etablissement): ValeursImport =>
  CHAMPS_IMPORT_ETAB.map(c => nonVide((e as unknown as Record<string, unknown>)[c.champ]));
const groupeVide = (act: ValeursImport, g: GroupeImport) => CHAMPS_IMPORT_ETAB.every((c, i) => c.groupe !== g || act[i] === null);

function apport(act: ValeursImport, e: EtabFichier): { automatiques: ApportChamp[]; conflits: ApportChamp[] } {
  const automatiques: ApportChamp[] = [];
  const conflits: ApportChamp[] = [];
  CHAMPS_IMPORT_ETAB.forEach((c, i) => {
    if (c.groupe !== 'identite') return;
    const v = valeurImportee(c, e[c.champ]);
    if (v === null) return;
    // Nom par défaut d'un import précédent : sans nom, jamais proposé à la place du nom local.
    if (c.champ === 'denomination' && normeTexteImport(v) === DENOMINATION_PAR_DEFAUT.toLowerCase()) return;
    if (act[i] === null) automatiques.push([i, v]);
    else if (act[i] !== v && valeurImportee(c, act[i]) !== v) conflits.push([i, v]);
  });
  for (const g of GROUPES_ECHEANCES) {
    const groupe = groupeImporte(e, g);
    if (!groupe) continue;
    if (groupeVide(act, g)) automatiques.push(...groupe);
    else conflits.push(...groupe.filter(([i, v]) => v !== act[i]));
  }
  return { automatiques, conflits };
}

function fusionnerEtablissement(act: ValeursImport, e: EtabFichier, champsImportes: string[]): ValeursImport {
  const a = apport(act, e);
  const choisi = (i: number) => champsImportes.includes(CHAMPS_IMPORT_ETAB[i].champ);
  const groupesChoisis = a.conflits.filter(([i]) => CHAMPS_IMPORT_ETAB[i].groupe !== 'identite' && choisi(i)).map(([i]) => CHAMPS_IMPORT_ETAB[i].groupe);
  const v = [...act];
  for (const [i, val] of a.automatiques) v[i] = val;
  for (const [i, val] of a.conflits) {
    const g = CHAMPS_IMPORT_ETAB[i].groupe;
    if ((g === 'identite' && choisi(i)) || groupesChoisis.includes(g)) v[i] = val;
  }
  return v;
}

/** Première occurrence de chaque id (les lignes sans id sont gardées). */
function sansDoublons(fichier: EtabFichier[]): EtabFichier[] {
  const vus = new Set<number>();
  return fichier.filter(e => {
    if (typeof e.id !== 'number') return true;
    if (vus.has(e.id)) return false;
    vus.add(e.id);
    return true;
  });
}

type CibleImport =
  | { type: 'existant'; id: number }
  | { type: 'rattache'; id: number }
  | { type: 'nouveau'; id: number }
  | { type: 'refuse' };

/** Blancs de Rust `char::is_whitespace` (`split_whitespace`) : sans U+FEFF, avec U+0085. */
const BLANCS_RUST = /[\t\n\v\f\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+/;
const normeTexteImport = (v: unknown) => {
  const t = typeof v === 'string' ? v.split(BLANCS_RUST).filter(Boolean).join(' ').toLowerCase() : '';
  return t === '' ? null : t;
};
/** Miroir de nom_appariement (Rust) : dénomination vide = DENOMINATION_PAR_DEFAUT (nom sous
 *  lequel l'import la crée, réimport idempotent) ; absente = null. */
const nomAppariementImport = (v: unknown) =>
  typeof v === 'string' ? (normeTexteImport(v) ?? DENOMINATION_PAR_DEFAUT.toLowerCase()) : null;
const normeSiretImport = (v: unknown) => {
  const t = typeof v === 'string' ? v.split(BLANCS_RUST).join('') : '';
  return t === '' ? null : t;
};

/** Miroir de `apparier_etablissements` (Rust, règles de l'import du lot A) : un seul de chaque
 *  côté = le même sauf SIRET contradictoires ; sinon même SIRET, sinon même dénomination avec
 *  SIRET non contradictoire ; sinon créé (id du fichier s'il est libre, sinon nouvel id). */
export function apparierEtablissementsMock(fichier: EtabFichier[]): Array<{ e: EtabFichier; cible: CibleImport }> {
  const lignes = sansDoublons(fichier);
  const base: Array<{ id: number; denomination: string | null; siret: string | null; existant: boolean }> = etablissements.map(x => ({
    id: x.id, denomination: nomAppariementImport(x.denomination), siret: normeSiretImport(x.siret), existant: true,
  }));
  let prochain = Math.max(0, ...base.map(b => b.id), ...lignes.flatMap(e => (typeof e.id === 'number' ? [e.id] : []))) + 1;
  const unDeChaqueCote = lignes.length === 1 && base.length === 1;
  const fusionnes = new Set<number>();
  // SIRET du fichier : l'établissement de la base qui le porte revient à cette ligne, jamais à
  // une ligne sans nom et sans SIRET placée avant elle.
  const siretsFichier = new Set(lignes.flatMap(e => { const s = normeSiretImport(e.siret); return s === null ? [] : [s]; }));
  return lignes.map(e => {
    const denomination = nomAppariementImport(e.denomination);
    // Sans nom : vide, ou nom par défaut donné par un import précédent (fichier réexporté).
    const nomVide = denomination === DENOMINATION_PAR_DEFAUT.toLowerCase();
    const siret = normeSiretImport(e.siret);
    const contradictoire = (sb: string | null) => siret !== null && sb !== null && sb !== siret;
    // Nom vide : seulement un établissement présent avant l'import et pas encore apparié.
    const correspondant = unDeChaqueCote && !contradictoire(base[0].siret)
      ? base[0]
      : base.find(b => siret !== null && b.siret === siret)
        ?? base.find(b => denomination !== null && b.denomination === denomination && (siret === null || b.siret === null)
          && (!nomVide || (b.existant && !fusionnes.has(b.id) && !(b.siret !== null && siretsFichier.has(b.siret)))));
    let cible: CibleImport;
    if (correspondant) {
      cible = correspondant.existant && !fusionnes.has(correspondant.id)
        ? { type: 'existant', id: correspondant.id }
        : { type: 'rattache', id: correspondant.id };
      if (cible.type === 'existant') fusionnes.add(correspondant.id);
    } else if (typeof e.denomination !== 'string') {
      cible = { type: 'refuse' };
    } else {
      const id = typeof e.id === 'number' && !base.some(b => b.id === e.id) ? e.id : prochain++;
      // Créé sans nom : jamais retrouvé par son nom par une ligne suivante du fichier.
      base.push({ id, denomination: nomVide ? null : denomination, siret, existant: false });
      cible = { type: 'nouveau', id };
    }
    return { e, cible };
  });
}

/** Différences entre une ligne du fichier et l'établissement `id` de la base. */
function analyserUn(e: EtabFichier, id: number) {
  const existant = etablissements.find(x => x.id === id);
  if (!existant) return [];
  const act = valeursActuelles(existant);
  return apport(act, e).conflits
    .sort(([a], [b]) => a - b)
    .map(([i, v]) => ({
      champ: CHAMPS_IMPORT_ETAB[i].champ,
      libelle: CHAMPS_IMPORT_ETAB[i].libelle,
      est_date: CHAMPS_IMPORT_ETAB[i].format === 'date',
      groupe: CHAMPS_IMPORT_ETAB[i].groupe === 'identite' ? null : CHAMPS_IMPORT_ETAB[i].groupe,
      valeur_actuelle: act[i],
      valeur_importee: v,
    }));
}

/** data_import_analyser : conflits avec les établissements existants (rien n'est écrit). */
export function analyserImportEtablissements(fichier: EtabFichier[]) {
  const conflits: Array<{ etablissement_id: number; denomination: string; champs: unknown[] }> = [];
  for (const { e, cible } of apparierEtablissementsMock(fichier)) {
    if (cible.type !== 'existant') continue;
    const existant = etablissements.find(x => x.id === cible.id);
    if (!existant) continue;
    const champs = analyserUn(e, cible.id);
    if (champs.length > 0) conflits.push({ etablissement_id: existant.id, denomination: valeursActuelles(existant)[0] ?? '', champs });
  }
  return conflits;
}

/** Miroir de DENOMINATION_PAR_DEFAUT (Rust) : établissement du fichier au nom vide. */
export const DENOMINATION_PAR_DEFAUT = 'Établissement importé (sans dénomination)';
/** Miroir de ETABLISSEMENT_MODIFIE (Rust). */
export { ETABLISSEMENT_MODIFIE };

/** Miroir de signature_appariement (Rust) : par ligne retenue, `existant:<id>:<valeurs actuelles>:<valeurs du fichier>`,
 *  `rattache:<id>`, `rattache-ligne:<k>` (créé par la ligne k), `nouveau` ou `refuse`. */
function signatureAppariementMock(appariement: Array<{ e: EtabFichier; cible: CibleImport }>): string[] {
  const crees = new Map<number, number>();
  return appariement.map(({ e, cible }, k) => {
    switch (cible.type) {
      case 'existant': {
        const existant = etablissements.find(x => x.id === cible.id);
        const importees = CHAMPS_IMPORT_ETAB.map(c => (typeof e[c.champ] === 'string' ? e[c.champ] : null));
        return `existant:${cible.id}:${JSON.stringify(existant ? valeursActuelles(existant) : null)}:${JSON.stringify(importees)}`;
      }
      case 'rattache': {
        const ligne = crees.get(cible.id);
        return ligne === undefined ? `rattache:${cible.id}` : `rattache-ligne:${ligne}`;
      }
      case 'nouveau':
        crees.set(cible.id, k);
        return 'nouveau';
      default:
        return 'refuse';
    }
  });
}

/** Miroir de appariement_vu (Rust). */
export function appariementVuMock(fichier: EtabFichier[]): string[] {
  return signatureAppariementMock(apparierEtablissementsMock(fichier));
}

type ChoixImportMock = {
  etablissementId: number;
  champsImportes: string[];
  conflitsVus?: Array<{ champ: string; valeurActuelle: string | null; valeurImportee: string | null }>;
};

/** Partie « établissements » de data_import_encrypted. */
export function importerEtablissementsMock(
  fichier: EtabFichier[],
  choix: ChoixImportMock[],
  appariementVu: string[],
): { ajoutes: number; champsModifies: number } {
  // Vérification avant toute écriture (une transaction en Rust).
  const appariement = apparierEtablissementsMock(fichier);
  // Appariement différent de celui de l'analyse : refus, comme en Rust.
  if (JSON.stringify(signatureAppariementMock(appariement)) !== JSON.stringify(appariementVu)) fail(ETABLISSEMENT_MODIFIE);
  // Différences vues pour un établissement que le fichier ne désigne plus comme existant
  // (SIRET ou nom modifié, supprimé, autre établissement ajouté) : refus, comme en Rust.
  const existants = new Set(appariement.flatMap(({ cible }) => (cible.type === 'existant' ? [cible.id] : [])));
  if (choix.some(c => c.conflitsVus !== undefined && !existants.has(c.etablissementId))) fail(ETABLISSEMENT_MODIFIE);
  // Valeur importée choisie sans les différences vues : refus, comme en Rust.
  if (choix.some(c => c.conflitsVus === undefined && c.champsImportes.length > 0 && existants.has(c.etablissementId))) fail(ETABLISSEMENT_MODIFIE);
  for (const { e, cible } of appariement) {
    if (cible.type !== 'existant') continue;
    const vus = choix.find(c => c.etablissementId === cible.id)?.conflitsVus;
    if (!vus) continue;
    const actuels = analyserUn(e, cible.id).map(c => ({ champ: c.champ, valeurActuelle: c.valeur_actuelle, valeurImportee: c.valeur_importee }));
    if (JSON.stringify(actuels) !== JSON.stringify(vus.map(v => ({ champ: v.champ, valeurActuelle: v.valeurActuelle, valeurImportee: v.valeurImportee })))) {
      fail(ETABLISSEMENT_MODIFIE);
    }
  }
  let ajoutes = 0;
  let champsModifies = 0;
  const maintenant = new Date().toISOString();
  for (const { e, cible } of appariement) {
    if (cible.type === 'refuse' || cible.type === 'rattache') continue;
    if (cible.type === 'nouveau') {
      // Aucun document : le K-bis de l'autre poste n'est pas repris.
      const etab: Record<string, unknown> = { id: cible.id, created_at: maintenant, updated_at: maintenant, kbis_chemin: null };
      CHAMPS_IMPORT_ETAB.forEach(c => { etab[c.champ] = c.groupe === 'identite' ? valeurImportee(c, e[c.champ]) : null; });
      for (const g of GROUPES_ECHEANCES) for (const [i, v] of groupeImporte(e, g) ?? []) etab[CHAMPS_IMPORT_ETAB[i].champ] = v;
      if (etab.denomination === null) etab.denomination = DENOMINATION_PAR_DEFAUT;
      etablissements.push(etab as unknown as Etablissement);
      ajoutes += 1;
      continue;
    }
    const idx = etablissements.findIndex(x => x.id === cible.id);
    if (idx < 0) continue;
    const act = valeursActuelles(etablissements[idx]);
    const champs = choix.find(c => c.etablissementId === cible.id)?.champsImportes ?? [];
    const v = fusionnerEtablissement(act, e, champs);
    const maj: Record<string, unknown> = {};
    CHAMPS_IMPORT_ETAB.forEach((c, i) => { if (v[i] !== act[i]) maj[c.champ] = v[i]; });
    const n = Object.keys(maj).length;
    if (n > 0) etablissements[idx] = { ...etablissements[idx], ...maj, updated_at: maintenant };
    champsModifies += n;
  }
  saveStore();
  return { ajoutes, champsModifies };
}

// ── Handler principal ─────────────────────────────────────────────────────────

/** Miroir de verifier_controle (Rust) : « Réalisé » ⇔ date de réalisation, jamais dans le futur,
 *  « En retard » seulement si l'échéance est atteinte (échéance ≤ aujourd'hui, comme statusFromDate). */
function verifierControleMock(type: string, statut: string, dateRealisation: string | null, dateEcheance: string): void {
  if (!['externe', 'partiel_interne', 'complet_interne'].includes(type)) {
    fail('Type de contrôle qualité inconnu : choisissez externe, partiel interne ou complet interne.');
  }
  if (!['planifie', 'realise', 'en_retard'].includes(statut)) {
    fail('Statut de contrôle qualité inconnu : choisissez « Planifié », « Réalisé » ou « En retard ».');
  }
  if (statut === 'realise' && !dateRealisation) fail('Un contrôle « Réalisé » doit avoir une date de réalisation (ex. 15/03/2025).');
  if (statut !== 'realise' && dateRealisation) fail('Une date de réalisation est saisie : le contrôle doit avoir le statut « Réalisé », ou effacez la date.');
  if (dateRealisation && dateRealisation > todayIso()) fail('La date de réalisation ne peut pas être dans le futur.');
  if (statut === 'en_retard' && dateEcheance > todayIso()) {
    fail("Un contrôle dont l'échéance n'est pas encore atteinte ne peut pas être « En retard » : choisissez « Planifié ».");
  }
}

/** Dates exclues de la règle A du nettoyage (miroir de REGLE_A, Rust) pour le jalon +`mois`
 * d'un externe : `date(e, '+n months')` (sans bornage) et dernier jour du mois. */
export function jalonsTrigger(externeEcheance: string, mois: number): string[] {
  const [y, m, d] = externeEcheance.slice(0, 10).split('-').map(Number);
  const iso = (dt: Date) => dt.toISOString().slice(0, 10);
  return [iso(new Date(Date.UTC(y, m - 1 + mois, d))), iso(new Date(Date.UTC(y, m - 1 + mois + 1, 0)))];
}

/** Échéances qu'a réellement pu produire le trigger pour le jalon +`mois` (miroir de
 * jalons_trigger, Rust) : formule actuelle `min(+n mois, dernier jour du mois)` et ancienne
 * `+n mois` non bornée. Le dernier jour du mois seul n'en fait pas partie. */
export function jalonsTriggerReels(externeEcheance: string, mois: number): string[] {
  const [ancienne, dernierJour] = jalonsTrigger(externeEcheance, mois);
  return [ancienne < dernierJour ? ancienne : dernierJour, ancienne];
}

/** Observation posée sur un interne « Réalisé » sans date repassé planifié (définie dans
 * cqCycles.ts, miroir de NOTE_ANCIEN_REALISE, Rust). */
export { NOTE_ANCIEN_REALISE };

/** Miroir de serait_un_doublon (Rust) : l'interne, redevenu planifié, serait-il supprimé
 * par nettoyer_cq_internes_doublons (règle A : partiel du formulaire, règle B : doublon exact) ? */
export function seraitUnDoublonMock(cur: ControleQualite, controles: ControleQualite[]): boolean {
  const nonRealise = (c: ControleQualite) => !isRealise(c);
  const ext = controles.find(c => c.id === cur.controle_externe_id && c.type_ === 'externe');
  if (!ext) return false;
  const freres = controles.filter(c => c.controle_externe_id === ext.id);
  if (cur.type_ === 'partiel_interne' && freres.length > 3) {
    const [y, m, d] = ext.date_echeance.slice(0, 10).split('-').map(Number);
    const generes = [...jalonsTrigger(ext.date_echeance, 3), ...jalonsTrigger(ext.date_echeance, 9)];
    const jours = (Date.parse(cur.date_echeance.slice(0, 10)) - Date.UTC(y, m - 1, d)) / 86_400_000;
    if (!generes.includes(cur.date_echeance.slice(0, 10)) && [90, 180, 270].some(j => Math.abs(jours - j) <= 1)) return true;
  }
  return freres.some(k => k.id < cur.id && k.type_ === cur.type_ && k.date_echeance === cur.date_echeance && nonRealise(k));
}

/** Miroir de normaliser_statuts_cq (Rust, migration 4 et import) : aligne le statut des CQ
 * hérités sur leur date de réalisation. Date passée sans « Réalisé » → « Réalisé » ; « En retard »
 * avant l'échéance → « Planifié » ; « Réalisé » sans date d'un interne du cycle courant, sur un
 * jalon du trigger qu'aucun autre interne du même type n'occupe → « Planifié » (observation
 * NOTE_ANCIEN_REALISE si vide). Laissés tels quels : « Réalisé » sans date d'un externe, d'un
 * interne hors cycle courant, hors jalon, dont le jalon est déjà occupé ou dont le passage en
 * planifié ferait supprimer un doublon ; date de réalisation future.
 * Modifie `liste`. */
export function normaliserStatutsCqMock(liste: ControleQualite[], today: string = todayIso()): { corriges: number; laisses: number[] } {
  let corriges = 0;
  const laisses: number[] = [];
  const jour = dateSaisie;
  liste.forEach((ligne, i) => {
    // Date faite de blancs = absente : enregistrée null ; blancs autour d'une date retirés
    // (miroir de normaliser_statuts_cq).
    const c = {
      ...ligne,
      date_realisation: dateVide(ligne.date_realisation) ? null : ligne.date_realisation!.trim(),
      date_echeance: dateVide(ligne.date_echeance) ? ligne.date_echeance : ligne.date_echeance.trim(),
    };
    liste[i] = c;
    const d = jour(c.date_realisation);
    if (c.statut !== 'realise' && d && d <= today) {
      // Seule une vraie date vaut réalisation : un texte (« 15/03/2025 ») est laissé, listé.
      // Année plausible comme le backend (validate_date : 1900 à 2200).
      if (isValidIsoDate(d) && d.slice(0, 4) >= '1900' && d.slice(0, 4) <= '2200') {
        liste[i] = { ...c, statut: 'realise' };
        corriges++;
      } else {
        laisses.push(c.id);
      }
    } else if (c.statut === 'en_retard' && !d && (jour(c.date_echeance) ?? '') > today) {
      liste[i] = { ...c, statut: 'planifie' };
      corriges++;
    }
  });
  const sansDate = liste.filter(c => c.statut === 'realise' && dateVide(c.date_realisation)).map(c => c.id).sort((a, b) => a - b);
  for (const id of sansDate) {
    const i = liste.findIndex(c => c.id === id);
    const c = liste[i];
    const interne = c.type_ === 'partiel_interne' || c.type_ === 'complet_interne';
    const reference = latestExterne(liste.filter(x => x.appareil_id === c.appareil_id));
    const duCycleCourant = interne && c.controle_externe_id != null && c.controle_externe_id === reference?.id;
    const echeance = c.date_echeance.slice(0, 10);
    const jalons = reference ? (c.type_ === 'complet_interne' ? [6] : [3, 9])
      .map(n => jalonsTriggerReels(reference.date_echeance, n))
      .find(j => j.includes(echeance)) : undefined;
    const surUnJalon = !!jalons;
    // Jalon occupé par un autre interne du même type (réalisé daté ou non réalisé), à l'une
    // ou l'autre date du jalon ; les autres « Réalisé » sans date sont candidats eux aussi.
    const jalonDejaRealise = !!jalons && liste.some(k => k.id !== c.id && k.controle_externe_id === c.controle_externe_id
      && k.type_ === c.type_ && jalons.includes(k.date_echeance.slice(0, 10))
      && !(k.statut === 'realise' && dateVide(k.date_realisation)));
    // Copie planifiée plus récente qui deviendrait un doublon exact (règle B) une fois `c` planifié.
    const feraitUnDoublon = liste.some(k => k.id > c.id && k.controle_externe_id === c.controle_externe_id
      && k.type_ === c.type_ && k.date_echeance === c.date_echeance && !isRealise(k));
    if (!duCycleCourant || !surUnJalon || jalonDejaRealise || feraitUnDoublon || seraitUnDoublonMock(c, liste)) {
      laisses.push(id);
      continue;
    }
    liste[i] = {
      ...c,
      statut: 'planifie',
      date_realisation: null,
      observations: (c.observations ?? '').trim() !== '' ? c.observations : NOTE_ANCIEN_REALISE,
    };
    corriges++;
  }
  for (const c of liste) {
    const d = jour(c.date_realisation);
    if (d && d > today) laisses.push(c.id);
  }
  laisses.sort((a, b) => a - b);
  return { corriges, laisses };
}

export async function devMockInvoke<T>(cmd: string, args?: unknown): Promise<T> {
  try {
    return await handleCommand<T>(cmd, args);
  } catch (e) {
    // Comme Tauri : rejet avec une chaîne (pas une Error).
    if (e instanceof MockCommandError || e instanceof EvaluationMockError) return Promise.reject(e.message);
    throw e;
  }
}

async function handleCommand<T>(cmd: string, args?: unknown): Promise<T> {
  const a = args as Record<string, unknown> | undefined;
  await new Promise(r => setTimeout(r, 20));

  switch (cmd) {

    // ── Auth ────────────────────────────────────────────────────────────────
    case 'startup_open_db':     return undefined as T;
    case 'session_check':       return { authenticated: true } as T;
    case 'ping':                return 'pong' as T;
    case 'mac_auth_available':  return false as T;
    case 'totp_available':      return false as T;
    case 'mac_auth_start':      return undefined as T;
    case 'mac_se_activate':     return undefined as T;
    case 'totp_login':          return undefined as T;
    case 'logout':              return undefined as T;
    case 'totp_setup_start':
      return 'otpauth://totp/PCRManager:dev@dev.local?secret=JBSWY3DPEHPK3PXP&issuer=PCRManager' as T;
    case 'totp_setup_confirm':  return undefined as T;

    // ── Établissement ───────────────────────────────────────────────────────
    case 'etablissement_list':
      return [...etablissements] as T;
    case 'etablissement_get':
      return (etablissements.find(e => e.id === a?.id) ?? etablissements[0]) as T;
    case 'etablissement_create': {
      const v = checkEtablissement(a);
      const etab: Etablissement = {
        id: newId(),
        denomination: a?.denomination as string,
        statut_juridique: (a?.statutJuridique as string | null) ?? null,
        siret: v.siret,
        adresse: (a?.adresse as string | null) ?? null,
        code_postal: (a?.codePostal as string | null) ?? null,
        ville: (a?.ville as string | null) ?? null,
        telephone: (a?.telephone as string | null) ?? null,
        email: v.email,
        site_internet: (a?.siteInternet as string | null) ?? null,
        kbis_chemin: (a?.kbisChemin as string | null) ?? null,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      };
      etablissements.push(etab);
      saveStore();
      return etab.id as T;
    }
    case 'etablissement_update': {
      const v = checkEtablissement(a);
      // Comme le Rust : toute la saisie (échéances comprises) est validée avant d'écrire.
      const ech = a?.echeances ? checkEcheancesEtablissement(a.echeances as Record<string, unknown>) : {};
      const idx = etablissements.findIndex(e => e.id === a?.id);
      if (idx >= 0) {
        etablissements[idx] = {
          ...etablissements[idx],
          ...ech,
          denomination: a?.denomination as string,
          statut_juridique: (a?.statutJuridique as string | null) ?? null,
          siret: v.siret,
          adresse: (a?.adresse as string | null) ?? null,
          code_postal: (a?.codePostal as string | null) ?? null,
          ville: (a?.ville as string | null) ?? null,
          telephone: (a?.telephone as string | null) ?? null,
          email: v.email,
          site_internet: (a?.siteInternet as string | null) ?? null,
          kbis_chemin: (a?.kbisChemin as string | null) ?? null,
          updated_at: new Date().toISOString(),
        };
        saveStore();
      }
      return undefined as T;
    }

    case 'etablissement_update_echeances': {
      const v = checkEcheancesEtablissement(a);
      const idx = etablissements.findIndex(e => e.id === a?.id);
      if (idx < 0) fail('Établissement introuvable : rechargez la page puis réessayez.');
      etablissements[idx] = { ...etablissements[idx], ...v, updated_at: new Date().toISOString() };
      saveStore();
      return undefined as T;
    }

    // ── Travailleurs ────────────────────────────────────────────────────────
    case 'travailleur_list':
      return [...travailleurs] as T;
    case 'travailleur_get':
      return (travailleurs.find(t => t.id === a?.id) ?? null) as T;
    case 'travailleur_create': {
      const v = checkTravailleur(a);
      checkNumeroDosimetrie('passive', a?.numeroPorteurDosimetriePassive);
      checkNumeroDosimetrie('operationnelle', a?.numeroDosimetrieOperationnelle);
      const t: Travailleur = {
        id: newId(),
        etablissement_id: (a?.etablissementId as number) ?? 1,
        nom: a?.nom as string,
        prenom: a?.prenom as string,
        sexe: (a?.sexe as string | null) ?? null,
        date_naissance: v.date_naissance,
        lieu_naissance: (a?.lieuNaissance as string | null) ?? null,
        pays_naissance: (a?.paysNaissance as string | null) ?? null,
        fonction: (a?.fonction as string | null) ?? null,
        date_debut_activite: v.date_debut_activite,
        categorie_reglementaire: (a?.categorieReglementaire as string | null) ?? null,
        numero_adeli_rpps: (a?.numeroAdeliRpps as string | null) ?? null,
        email: v.email,
        telephone: (a?.telephone as string | null) ?? null,
        numero_securite_sociale: v.numero_securite_sociale,
        numero_porteur_dosimetrie_passive: numeroDosimetrieNettoye(a?.numeroPorteurDosimetriePassive),
        numero_suivi_medical: (a?.numeroSuiviMedical as string | null) ?? null,
        numero_dosimetrie_operationnelle: numeroDosimetrieNettoye(a?.numeroDosimetrieOperationnelle),
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      };
      travailleurs.push(t);
      saveStore();
      return t.id as T;
    }
    case 'travailleur_update': {
      const v = checkTravailleur(a);
      const idx = travailleurs.findIndex(t => t.id === a?.id);
      checkNumeroDosimetrie('passive', a?.numeroPorteurDosimetriePassive, travailleurs[idx]?.numero_porteur_dosimetrie_passive ?? null);
      checkNumeroDosimetrie('operationnelle', a?.numeroDosimetrieOperationnelle, travailleurs[idx]?.numero_dosimetrie_operationnelle ?? null);
      if (idx >= 0) {
        travailleurs[idx] = {
          ...travailleurs[idx],
          nom: (a?.nom as string) ?? travailleurs[idx].nom,
          prenom: (a?.prenom as string) ?? travailleurs[idx].prenom,
          sexe: (a?.sexe as string | null) ?? null,
          date_naissance: v.date_naissance,
          lieu_naissance: (a?.lieuNaissance as string | null) ?? null,
          pays_naissance: (a?.paysNaissance as string | null) ?? null,
          fonction: (a?.fonction as string | null) ?? null,
          date_debut_activite: v.date_debut_activite,
          categorie_reglementaire: (a?.categorieReglementaire as string | null) ?? null,
          numero_adeli_rpps: (a?.numeroAdeliRpps as string | null) ?? null,
          email: v.email,
          telephone: (a?.telephone as string | null) ?? null,
          numero_securite_sociale: v.numero_securite_sociale,
          numero_porteur_dosimetrie_passive: numeroDosimetrieNettoye(a?.numeroPorteurDosimetriePassive),
          numero_suivi_medical: (a?.numeroSuiviMedical as string | null) ?? null,
          numero_dosimetrie_operationnelle: numeroDosimetrieNettoye(a?.numeroDosimetrieOperationnelle),
          updated_at: new Date().toISOString(),
        };
        saveStore();
      }
      return undefined as T;
    }
    case 'travailleur_delete': {
      const id = a?.id as number;
      const idx = travailleurs.findIndex(t => t.id === id);
      if (idx >= 0) travailleurs.splice(idx, 1);
      habilitationsMap.delete(id);
      travailleurAppareils.delete(id);
      // Comme SQLite (ON DELETE CASCADE) : validations par appareil et évaluations du travailleur.
      for (const [key, ct] of Array.from(competencesTravailleur.entries())) {
        if (ct.travailleur_id === id) competencesTravailleur.delete(key);
      }
      for (let i = evaluations.length - 1; i >= 0; i--) {
        if (evaluations[i].travailleur_id === id) evaluations.splice(i, 1);
      }
      saveStore();
      return undefined as T;
    }

    // ── Habilitation ────────────────────────────────────────────────────────
    case 'habilitation_get_for_travailleur': {
      const tId = a?.travailleurId as number;
      const hab = habilitationsMap.get(tId);
      if (hab) return hab as T;
      return {
        id: 0, travailleur_id: tId,
        dosimetrie_passive_date: null, dosimetrie_operationnelle_date: null,
        formation_rp_travailleurs_date: null, formation_rp_patients_date: null,
        visite_medicale_date: null, visite_medicale_date_peremption: null,
        visite_medicale_duree_mois: null, updated_at: '',
        delai_alerte_dosimetrie_passive: null, delai_alerte_dosimetrie_op: null,
        delai_alerte_formation_rp_trav: null, delai_alerte_formation_rp_pat: null,
        delai_alerte_visite_med: null,
      } as T;
    }
    case 'habilitation_compute':
      return computeHabilitation(a?.travailleurId as number) as T;
    case 'habilitation_update': {
      const tId = a?.travailleurId as number;
      const dates = checkHabilitation(a);
      const existing = habilitationsMap.get(tId);
      habilitationsMap.set(tId, {
        id: existing?.id ?? newId(),
        travailleur_id: tId,
        // Dosimétries (lot E) : jamais réécrites ici, seulement par habilitation_dosimetrie_set.
        dosimetrie_passive_date: existing?.dosimetrie_passive_date ?? null,
        dosimetrie_operationnelle_date: existing?.dosimetrie_operationnelle_date ?? null,
        ...dates,
        visite_medicale_duree_mois: (a?.visiteMedicaleDureeMois as number | null) ?? null,
        updated_at: new Date().toISOString(),
        // Délais de dosimétrie hérités : plus écrits (lot E), conservés tels quels.
        delai_alerte_dosimetrie_passive: existing?.delai_alerte_dosimetrie_passive ?? null,
        delai_alerte_dosimetrie_op: existing?.delai_alerte_dosimetrie_op ?? null,
        delai_alerte_formation_rp_trav: (a?.delaiAlerteFormationRpTrav as number | null) ?? null,
        delai_alerte_formation_rp_pat: (a?.delaiAlerteFormationRpPat as number | null) ?? null,
        delai_alerte_visite_med: (a?.delaiAlerteVisiteMed as number | null) ?? null,
      });
      saveStore();
      return undefined as T;
    }
    case 'habilitation_dosimetrie_set': {
      // commands::habilitation::enregistrer_dosimetrie
      const tId = a?.travailleurId as number;
      const type = a?.typeDosimetrie;
      if (type !== 'passive' && type !== 'operationnelle') fail('Type de dosimétrie inconnu.');
      const label = type === 'passive'
        ? "Date d'inscription à la dosimétrie passive"
        : "Date d'inscription à la dosimétrie opérationnelle";
      // Pas de désinscription (décision E3) : date obligatoire, sinon rien n'est écrit.
      const date = requiredDate(label, a?.dateInscription);
      // Numéro absent = inchangé ; présent = remplacé (vide = effacé).
      const numeroFourni = typeof a?.numero === 'string';
      const brut = numeroFourni ? (a?.numero as string).trim() : '';
      const numero = brut === '' ? null : brut;
      const tIdx = travailleurs.findIndex(t => t.id === tId);
      if (tIdx < 0) fail("Impossible d'enregistrer la dosimétrie : le travailleur n'existe plus. Rechargez la page.");
      // Date future refusée, sauf la date déjà enregistrée renvoyée inchangée (ancienne saisie).
      if (date > todayIso()) {
        const hab = habilitationsMap.get(tId);
        const actuelle = type === 'passive' ? hab?.dosimetrie_passive_date : hab?.dosimetrie_operationnelle_date;
        if ((actuelle ?? '').trim().slice(0, 10) !== date) fail(`${label} ne peut pas être dans le futur.`);
      }
      checkNumeroDosimetrie(type, a?.numero, type === 'passive'
        ? travailleurs[tIdx].numero_porteur_dosimetrie_passive
        : travailleurs[tIdx].numero_dosimetrie_operationnelle);
      const existing = habilitationsMap.get(tId);
      const base: Habilitation = existing ?? {
        id: newId(), travailleur_id: tId,
        dosimetrie_passive_date: null, dosimetrie_operationnelle_date: null,
        formation_rp_travailleurs_date: null, formation_rp_patients_date: null,
        visite_medicale_date: null, visite_medicale_date_peremption: null,
        visite_medicale_duree_mois: null, updated_at: '',
        delai_alerte_dosimetrie_passive: null, delai_alerte_dosimetrie_op: null,
        delai_alerte_formation_rp_trav: null, delai_alerte_formation_rp_pat: null,
        delai_alerte_visite_med: null,
      };
      habilitationsMap.set(tId, {
        ...base,
        ...(type === 'passive' ? { dosimetrie_passive_date: date } : { dosimetrie_operationnelle_date: date }),
        updated_at: new Date().toISOString(),
      });
      // Le numéro est enregistré avec la date (absent = inchangé).
      if (numeroFourni) {
        travailleurs[tIdx] = {
          ...travailleurs[tIdx],
          ...(type === 'passive' ? { numero_porteur_dosimetrie_passive: numero } : { numero_dosimetrie_operationnelle: numero }),
          updated_at: new Date().toISOString(),
        };
      }
      saveStore();
      return undefined as T;
    }
    case 'habilitation_config_get':
      return [...habilitationConfig] as T;
    case 'habilitation_alerte_propagate': {
      const itemType = a?.itemType as string;
      const delaiMois = a?.delaiMois as number;
      const scope = a?.scope as string;
      if (typeof delaiMois !== 'number' || delaiMois < 1 || delaiMois > 120) {
        fail(`Délai d'alerte invalide : il doit être compris entre 1 et 120 mois (saisi : ${delaiMois}). Ex. 3.`);
      }
      // La dosimétrie n'a plus de délai d'alerte (lot E) : type inconnu, comme côté Rust.
      const colMap: Record<string, keyof Habilitation> = {
        formation_rp_travailleur:  'delai_alerte_formation_rp_trav',
        formation_rp_patient:      'delai_alerte_formation_rp_pat',
        visite_medicale:           'delai_alerte_visite_med',
      };
      const col = colMap[itemType];
      if (!col) fail("Type d'item d'habilitation inconnu");
      const idx = habilitationConfig.findIndex(c => c.item_type === itemType);
      if (idx >= 0) habilitationConfig[idx].delai_alerte_mois = delaiMois;
      else habilitationConfig.push({ item_type: itemType, delai_alerte_mois: delaiMois });
      if (scope === 'all') {
        for (const [tId, hab] of habilitationsMap) {
          habilitationsMap.set(tId, { ...hab, [col]: null });
        }
      }
      saveStore();
      return undefined as T;
    }

    // ── Appareils ───────────────────────────────────────────────────────────
    case 'appareil_list':
      return [...appareils] as T;
    case 'appareil_get':
      return (appareils.find(ap => ap.id === a?.id) ?? null) as T;
    case 'appareil_create': {
      const numeroSerie = checkAppareil(a, null);
      const ap: Appareil = {
        id: newId(),
        etablissement_id: (a?.etablissementId as number) ?? 1,
        designation: a?.designation as string,
        marque: (a?.marque as string | null) ?? null,
        modele: (a?.modele as string | null) ?? null,
        numero_serie: numeroSerie,
        type_: (a?.type as string | null) ?? null,
        annee_mise_en_service: (a?.anneeMiseEnService as number | null) ?? null,
        lieu_utilisation: (a?.lieuUtilisation as string | null) ?? null,
        utilisation_partagee: (a?.utilisationPartagee as number) ?? 0,
        tension_nominale_kv: (a?.tensionNominaleKv as number | null) ?? null,
        intensite_maximale_ma: (a?.intensiteMaximaleMa as number | null) ?? null,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      };
      appareils.push(ap);
      saveStore();
      return ap.id as T;
    }
    case 'appareil_update': {
      const numeroSerie = checkAppareil(a, a?.id as number);
      const idx = appareils.findIndex(ap => ap.id === a?.id);
      if (idx >= 0) {
        appareils[idx] = {
          ...appareils[idx],
          designation: a?.designation as string,
          marque: (a?.marque as string | null) ?? null,
          modele: (a?.modele as string | null) ?? null,
          numero_serie: numeroSerie,
          type_: (a?.type as string | null) ?? null,
          annee_mise_en_service: (a?.anneeMiseEnService as number | null) ?? null,
          lieu_utilisation: (a?.lieuUtilisation as string | null) ?? null,
          utilisation_partagee: (a?.utilisationPartagee as number) ?? 0,
          tension_nominale_kv: (a?.tensionNominaleKv as number | null) ?? null,
          intensite_maximale_ma: (a?.intensiteMaximaleMa as number | null) ?? null,
          updated_at: new Date().toISOString(),
        };
        saveStore();
      }
      return undefined as T;
    }
    case 'appareil_delete': {
      const id = a?.id as number;
      const idx = appareils.findIndex(ap => ap.id === id);
      if (idx >= 0) appareils.splice(idx, 1);
      // Comme SQLite (ON DELETE CASCADE) : liens compétence, validations et affectations de l'appareil.
      appareilCompetenceRefs.delete(id);
      for (const [key, ct] of Array.from(competencesTravailleur.entries())) {
        if (ct.appareil_id === id) competencesTravailleur.delete(key);
      }
      for (const set of travailleurAppareils.values()) set.delete(id);
      saveStore();
      return undefined as T;
    }

    // ── Compétences référentiel ─────────────────────────────────────────────
    case 'competence_list':
      return [...competenceRefs] as T;
    case 'competence_ref_create': {
      checkCompetenceRef(a, 'Impossible de créer la compétence', null);
      const comp: CompetenceRef = {
        id: newId(),
        libelle: a?.libelle as string,
        ordre: a?.ordre as number,
        description: (a?.description as string | null) ?? null,
        propre_appareil: (a?.propreAppareil as number) ?? 1,
        duree_validite_mois: (a?.dureeValiditeMois as number | null) ?? null,
        duree_alerte_mois: (a?.dureeAlerteMois as number) ?? 3,
      };
      competenceRefs.push(comp);
      saveStore();
      return comp as T;
    }
    case 'competence_ref_update': {
      checkCompetenceRef(a, 'Impossible d\'enregistrer la compétence', a?.id as number);
      const idx = competenceRefs.findIndex(c => c.id === a?.id);
      if (idx >= 0) {
        competenceRefs[idx] = {
          ...competenceRefs[idx],
          libelle: a?.libelle as string,
          ordre: a?.ordre as number,
          description: (a?.description as string | null) ?? null,
          propre_appareil: (a?.propreAppareil as number) ?? 1,
          duree_validite_mois: (a?.dureeValiditeMois as number | null) ?? null,
          duree_alerte_mois: (a?.dureeAlerteMois as number) ?? 3,
        };
        saveStore();
      }
      return undefined as T;
    }
    case 'competence_ref_delete': {
      const delId = a?.id as number;
      const idx = competenceRefs.findIndex(c => c.id === delId);
      if (idx >= 0) competenceRefs.splice(idx, 1);
      // Cascade: mirror SQLite ON DELETE CASCADE
      for (const [aId, refSet] of appareilCompetenceRefs) {
        refSet.delete(delId);
        if (refSet.size === 0) appareilCompetenceRefs.delete(aId);
      }
      for (const key of Array.from(competencesTravailleur.keys())) {
        if (key.endsWith(`_${delId}`)) competencesTravailleur.delete(key);
      }
      saveStore();
      return undefined as T;
    }

    // ── Compétences travailleur (par appareil) ──────────────────────────────
    case 'competence_get_for_travailleur': {
      const tId = a?.travailleurId as number;
      // Comme list_competences_travailleur : `requis` = appareil affecté ET exigeant la compétence,
      // toujours propre à l'appareil.
      return Array.from(competencesTravailleur.values())
        .filter(ct => ct.travailleur_id === tId)
        .map(ct => ({
          ...withExpiry(ct),
          requis: (travailleurAppareils.get(tId)?.has(ct.appareil_id) ?? false)
            && (appareilCompetenceRefs.get(ct.appareil_id)?.has(ct.competence_ref_id) ?? false)
            && competenceRefs.find(c => c.id === ct.competence_ref_id)?.propre_appareil === 1,
        })) as T;
    }
    case 'competence_set': {
      const key = `${a?.travailleurId}_${a?.appareilId}_${a?.competenceRefId}`;
      const existing = competencesTravailleur.get(key);
      const dv = optDate('Date de validation', a?.dateValidation);
      const validated = statutCompetence(a?.validated);
      competencesTravailleur.set(key, {
        id: existing?.id ?? newId(),
        travailleur_id: a?.travailleurId as number,
        appareil_id: a?.appareilId as number,
        competence_ref_id: a?.competenceRefId as number,
        date_validation: dv,
        validated,
        date_peremption: competencePeremption(a?.competenceRefId as number, validated, dv),
      });
      saveStore();
      return undefined as T;
    }

    // ── Évaluations des compétences (lot F) ─────────────────────────────────
    case 'evaluation_create': {
      const tId = a?.travailleurId as number;
      const ev = creerEvaluation(evaluations, {
        travailleurId: tId, dateEvaluation: a?.dateEvaluation, items: a?.items, brouillon: a?.brouillon === true,
      }, { id: newId(), today: todayIso(), travailleurExiste: travailleurs.some(t => t.id === tId) });
      saveStore();
      return structuredClone(ev) as T;
    }
    case 'evaluation_update': {
      const ev = modifierEvaluation(evaluations, {
        id: a?.id as number, dateEvaluation: a?.dateEvaluation, items: a?.items, brouillon: a?.brouillon === true,
      }, todayIso());
      saveStore();
      return structuredClone(ev) as T;
    }
    case 'evaluation_delete':
      supprimerEvaluation(evaluations, a?.id as number);
      saveStore();
      return undefined as T;
    case 'evaluation_list_for_travailleur':
      return structuredClone(listerEvaluations(evaluations, a?.travailleurId as number)) as T;
    case 'evaluation_dernieres':
      return dernieresEvaluations(evaluations) as T;
    case 'evaluation_pdf_enregistrer': {
      // Pas de fenêtre d'enregistrement dans le navigateur : le PDF reste en mémoire pour les
      // vérifications (jamais écrit sur disque ni envoyé).
      verifierExportable(evaluations, a?.evaluationId as number);
      const b64 = String(a?.fileB64 ?? '');
      if (!atob(b64).startsWith('%PDF-')) fail("Le PDF de l'évaluation est invalide. Relancez l'export.");
      (globalThis as { __dernierPdfMock?: { nomFichier: unknown; fileB64: string } }).__dernierPdfMock = { nomFichier: a?.nomFichier, fileB64: b64 };
      return true as T;
    }

    // ── Logo de l'établissement (lot F) ─────────────────────────────────────
    case 'etablissement_logo_get':
      return (logos.get(a?.etablissementId as number) ?? null) as T;
    case 'etablissement_logo_set': {
      const id = a?.etablissementId as number;
      if (!etablissements.some(e => e.id === id)) fail("Impossible d'enregistrer le logo : l'établissement n'existe plus. Rechargez la page.");
      logos.set(id, logoRecu(a?.fileB64));
      saveStore();
      return undefined as T;
    }
    case 'etablissement_logo_delete':
      logos.delete(a?.etablissementId as number);
      saveStore();
      return undefined as T;

    // ── Travailleur ↔ Appareil ──────────────────────────────────────────────
    case 'travailleur_appareil_list': {
      const tId = a?.travailleurId as number;
      return Array.from(travailleurAppareils.get(tId) ?? []) as T;
    }
    case 'travailleur_appareil_add': {
      const tId = a?.travailleurId as number;
      const aId = a?.appareilId as number;
      if (!travailleurAppareils.has(tId)) travailleurAppareils.set(tId, new Set());
      travailleurAppareils.get(tId)!.add(aId);
      saveStore();
      return undefined as T;
    }
    case 'travailleur_appareil_remove': {
      const tId = a?.travailleurId as number;
      travailleurAppareils.get(tId)?.delete(a?.appareilId as number);
      saveStore();
      return undefined as T;
    }

    // ── Appareil ↔ Compétence ───────────────────────────────────────────────
    case 'appareil_competence_list': {
      const aId = a?.appareilId as number;
      return Array.from(appareilCompetenceRefs.get(aId) ?? []) as T;
    }
    case 'appareil_competence_links': {
      const links: { appareil_id: number; competence_ref_id: number }[] = [];
      for (const [appareil_id, refs] of appareilCompetenceRefs) {
        for (const competence_ref_id of refs) links.push({ appareil_id, competence_ref_id });
      }
      links.sort((x, y) => x.competence_ref_id - y.competence_ref_id || x.appareil_id - y.appareil_id);
      return links as T;
    }
    case 'appareil_competence_add': {
      const aId = a?.appareilId as number;
      const cId = a?.competenceRefId as number;
      if (!appareilCompetenceRefs.has(aId)) appareilCompetenceRefs.set(aId, new Set());
      appareilCompetenceRefs.get(aId)!.add(cId);
      saveStore();
      return undefined as T;
    }
    case 'appareil_competence_remove': {
      retirerLienCompetence(a?.appareilId as number, a?.competenceRefId as number);
      saveStore();
      return undefined as T;
    }
    case 'appareil_competence_update_links': {
      // Comme maj_liens_competence (une transaction) : tout est appliqué d'un coup.
      const cId = a?.competenceRefId as number;
      validerLiensCompetence(cId, (a?.ajouts as number[] | undefined) ?? [], (a?.retraits as number[] | undefined) ?? []);
      // Comme verifier_competence_liable : un appareil n'est coché que pour une compétence propre.
      const refLiee = competenceRefs.find(c => c.id === cId);
      if (((a?.ajouts as number[] | undefined) ?? []).length > 0 && refLiee && refLiee.propre_appareil !== 1) {
        fail("Impossible d'enregistrer les appareils concernés : la compétence n'est plus propre à l'appareil. Rechargez la page.");
      }
      // Clé étrangère côté Rust : seul un ajout vers un id inconnu échoue (et annule tout, retraits
      // compris) ; sans ajout, les retraits d'une compétence inconnue ne suppriment rien.
      const ajouts = (a?.ajouts as number[] | undefined) ?? [];
      if (ajouts.length > 0 && (!competenceRefs.some(c => c.id === cId)
          || ajouts.some(aId => !appareils.some(ap => ap.id === aId)))) {
        fail("Impossible d'enregistrer les appareils concernés : un appareil ou la compétence n'existe plus. Rechargez la page.");
      }
      for (const aId of (a?.ajouts as number[] | undefined) ?? []) {
        if (!appareilCompetenceRefs.has(aId)) appareilCompetenceRefs.set(aId, new Set());
        appareilCompetenceRefs.get(aId)!.add(cId);
      }
      for (const aId of (a?.retraits as number[] | undefined) ?? []) retirerLienCompetence(aId, cId);
      saveStore();
      return undefined as T;
    }

    // ── Vérifications ───────────────────────────────────────────────────────
    case 'verification_list':
      return [...verifications] as T;
    case 'verification_get':
      return (verifications.find(v => v.id === a?.id) ?? null) as T;
    case 'verification_create': {
      const v: VerificationTechnique = {
        id: newId(),
        appareil_id: a?.appareilId as number,
        type_: a?.type as string,
        date_realisation: requiredDate('La date de réalisation', a?.dateRealisation),
        realise_par: (a?.realisePar as string | null) ?? null,
        organisme: (a?.organisme as string | null) ?? null,
        observations: (a?.observations as string | null) ?? null,
        created_at: new Date().toISOString(),
      };
      verifications.push(v);
      saveStore();
      return v.id as T;
    }
    case 'verification_update': {
      const dateRealisation = requiredDate('La date de réalisation', a?.dateRealisation);
      const idx = verifications.findIndex(v => v.id === a?.id);
      if (idx >= 0) {
        verifications[idx] = { ...verifications[idx], type_: a?.type as string, date_realisation: dateRealisation, realise_par: (a?.realisePar as string | null) ?? null, organisme: (a?.organisme as string | null) ?? null, observations: (a?.observations as string | null) ?? null };
        saveStore();
      }
      return undefined as T;
    }
    case 'verification_delete': {
      const idx = verifications.findIndex(v => v.id === a?.id);
      if (idx >= 0) verifications.splice(idx, 1);
      saveStore();
      return undefined as T;
    }

    // ── Contrôles qualité ───────────────────────────────────────────────────
    case 'controle_qualite_list':
      return [...controles] as T;
    case 'controle_qualite_get':
      return (controles.find(c => c.id === a?.id) ?? null) as T;
    case 'controle_qualite_create': {
      // Miroir de verifier_creation (Rust) : seuls les CQ externes se créent à la main.
      if (a?.type === 'partiel_interne' || a?.type === 'complet_interne' || a?.controleExterneId != null) {
        fail("Les contrôles qualité internes sont planifiés automatiquement après le contrôle externe (partiel à 3 mois, complet à 6 mois, partiel à 9 mois) : saisissez leur réalisation depuis la fiche de l'appareil.");
      }
      const dateEcheanceCreation = requiredDate("La date d'échéance", a?.dateEcheance);
      verifierControleMock(a?.type as string, a?.statut as string, optDate('Date de réalisation', a?.dateRealisation), dateEcheanceCreation);
      const c: ControleQualite = {
        id: newId(),
        appareil_id: a?.appareilId as number,
        type_: a?.type as string,
        date_realisation: optDate('Date de réalisation', a?.dateRealisation),
        date_echeance: dateEcheanceCreation,
        controle_externe_id: (a?.controleExterneId as number | null) ?? null,
        organisme: (a?.organisme as string | null) ?? null,
        realise_par: (a?.realisePar as string | null) ?? null,
        statut: (a?.statut as string),
        observations: (a?.observations as string | null) ?? null,
        created_at: new Date().toISOString(),
      };
      controles.push(c);
      // Mirror SQL trigger trg_generer_cq_internes:
      // When an external CQ is created, auto-generate 3 internal CQs
      // at +3 months (partiel), +6 months (complet), +9 months (partiel)
      if (c.type_ === 'externe') {
        // Borné au dernier jour du mois (30/11 + 3 mois = 28/02), comme addMonthsIso
        // et le trigger SQL corrigé (pas de débordement au 02/03).
        const addMonths = addMonthsIso;
        const base = c.date_echeance;
        const internalTypes: Array<{ type_: string; offset: number }> = [
          { type_: 'partiel_interne', offset: 3 },
          { type_: 'complet_interne', offset: 6 },
          { type_: 'partiel_interne', offset: 9 },
        ];
        for (const { type_, offset } of internalTypes) {
          controles.push({
            id: newId(),
            appareil_id: c.appareil_id,
            type_,
            date_realisation: null,
            date_echeance: addMonths(base, offset),
            controle_externe_id: c.id,
            organisme: null,
            realise_par: null,
            statut: 'planifie',
            observations: null,
            created_at: new Date().toISOString(),
          } as ControleQualite);
        }
      }
      saveStore();
      return c.id as T;
    }
    case 'controle_qualite_update': {
      const dateEcheance = requiredDate('La date d\'échéance', a?.dateEcheance);
      const dateRealisation = optDate('Date de réalisation', a?.dateRealisation);
      verifierControleMock(a?.type as string, a?.statut as string, dateRealisation, dateEcheance);
      const idx = controles.findIndex(c => c.id === a?.id);
      if (idx < 0) fail("Ce contrôle qualité n'existe plus. Rechargez la page.");
      {
        const cur = controles[idx];
        // Miroir de verifier_modification (Rust) : type, appareil et rattachement figés.
        if (cur.type_ !== a?.type || cur.appareil_id !== a?.appareilId || (cur.controle_externe_id ?? null) !== ((a?.controleExterneId as number | null | undefined) ?? null)) {
          fail("Le type, l'appareil et le rattachement d'un contrôle qualité ne se modifient pas.");
        }
        // Échéance comparée au jour (miroir de verifier_modification).
        const echeanceChangee = cur.date_echeance.trim().slice(0, 10) !== (dateEcheance ?? '').slice(0, 10);
        if (cur.type_ === 'externe') {
          // Les jalons des internes (+3 / +6 / +9 mois) dépendent des dates de l'externe.
          // Exception (miroir de verifier_modification) : une date absente (« Réalisé » hérité) ou
          // future se complète / se corrige, l'échéance reste figée.
          // Un externe « Réalisé » (même sans date) ne repasse pas planifié / en retard.
          if (cur.statut === 'realise' && a?.statut !== 'realise') {
            fail('Un contrôle qualité externe réalisé ne repasse pas « Planifié » ou « En retard » : il fixe le cycle de ses 3 contrôles internes.');
          }
          const actuelle = dateSaisie(cur.date_realisation);
          const future = !!actuelle && actuelle > todayIso();
          const completion = (future || (!actuelle && cur.statut === 'realise')) && !!dateRealisation && !echeanceChangee;
          if (completion) {
            const nouvelle = dateRealisation!.slice(0, 10);
            const premier = controles.filter(c => c.controle_externe_id === cur.id && !dateVide(c.date_realisation)).map(c => dateSaisie(c.date_realisation)!).sort()[0];
            if (premier && nouvelle > premier) {
              fail('Le contrôle externe ne peut pas être postérieur à un contrôle interne déjà réalisé de son cycle.');
            }
            // Ni changer sa place parmi les externes réalisés de l'appareil (date effective
            // puis id, comme compareExterneDesc) : un autre cycle deviendrait le cycle courant.
            // Place de référence : celle de l'échéance (une date future met l'externe en tête à tort).
            const avant = (o: ControleQualite, date: string) => externeDate(o) < date || (externeDate(o) === date && o.id < cur.id);
            const autres = controles.filter(o => o.appareil_id === cur.appareil_id && o.type_ === 'externe' && o.id !== cur.id && isRealise(o));
            if (autres.some(o => avant(o, cur.date_echeance.slice(0, 10)) !== avant(o, nouvelle))) {
              fail("Cette date changerait l'ordre des contrôles externes de l'appareil (un autre cycle deviendrait le cycle courant) : saisissez une date comprise entre celles du contrôle externe précédent et du suivant. Si le contrôle a vraiment été réalisé à cette date, vérifiez d'abord les dates des autres contrôles externes de l'appareil.");
            }
          }
          if (!completion && (echeanceChangee || dateSaisie(cur.date_realisation) !== dateRealisation)) {
            fail("Les dates d'un contrôle qualité externe ne se modifient pas : elles fixent les échéances des 3 contrôles internes du cycle.");
          }
        } else {
          if (echeanceChangee) {
            fail("L'échéance d'un contrôle qualité interne est fixée par le cycle (3, 6 ou 9 mois après le contrôle externe) et ne se modifie pas.");
          }
          const externe = controles.find(c => c.id === cur.controle_externe_id);
          const reference = externe ? externeDate(externe) : null;
          // Contrôlé seulement si la date change (ligne héritée datée avant l'externe : modifiable).
          // « Réalisé » sans date (décision H3) : reste réalisé, seule sa date se complète.
          if (cur.statut === 'realise' && dateVide(cur.date_realisation) && a?.statut !== 'realise') {
            fail("Ce contrôle qualité est « Réalisé » sans date de réalisation : complétez la date, sa réalisation ne s'annule pas.");
          }
          const dateChange = (dateRealisation?.slice(0, 10) ?? null) !== dateSaisie(cur.date_realisation);
          if (dateChange && dateRealisation && reference && dateRealisation < reference) {
            fail('Un contrôle qualité interne ne peut pas être réalisé avant le contrôle externe de son cycle.');
          }
          const etaitRealise = isRealise(cur);
          if (etaitRealise && a?.statut !== 'realise' && seraitUnDoublonMock(cur, controles)) {
            fail("Ce contrôle qualité interne est un doublon hérité d'une ancienne version : le cycle a déjà ses 3 contrôles internes, sa réalisation ne peut pas être annulée.");
          }
        }
        controles[idx] = { ...controles[idx], type_: a?.type as string, date_realisation: dateRealisation, date_echeance: dateEcheance, organisme: (a?.organisme as string | null) ?? null, realise_par: (a?.realisePar as string | null) ?? null, statut: (a?.statut as string), observations: observationsEnregistrees(a?.statut as string, (a?.observations as string | null) ?? null) };
        saveStore();
      }
      return undefined as T;
    }
    case 'controle_qualite_delete': {
      // Miroir de supprimer_controle_qualite (Rust) : les internes rattachés non
      // réalisés et vierges sont supprimés, les internes réalisés ou renseignés sont détachés.
      const id = a?.id as number;
      const estRealise = isRealise;
      // Miroir de verifier_suppression : un interne d'un cycle ou réalisé ne se supprime pas.
      const cible = controles.find(c => c.id === id);
      if (cible && isInterne(cible) && (estRealise(cible) || controles.some(c => c.id === cible.controle_externe_id && c.type_ === 'externe' && c.appareil_id === cible.appareil_id))) {
        fail('Ce contrôle qualité interne ne se supprime pas : seul un contrôle interne détaché et non réalisé se supprime (un contrôle réalisé est une trace réglementaire, un cycle garde ses 3 contrôles internes).');
      }
      for (let i = controles.length - 1; i >= 0; i--) {
        const c = controles[i];
        if (c.id === id || (c.controle_externe_id === id && !estRealise(c) && !aDesDonnees(c))) {
          controles.splice(i, 1);
        } else if (c.controle_externe_id === id) {
          controles[i] = { ...c, controle_externe_id: null };
        }
      }
      saveStore();
      return undefined as T;
    }

    // ── Documents ───────────────────────────────────────────────────────────
    case 'document_list':
      return [...documents] as T;
    case 'document_list_for_entity':
      return documents
        .filter(d => d.entity_type === a?.entityType && d.entity_id === a?.entityId)
        .sort((x, y) => y.uploaded_at.localeCompare(x.uploaded_at) || y.id - x.id) as T;
    case 'document_pick_and_upload': {
      // Miroir de validators::valider_cible_document et du remplacement limité à la même section.
      const type = String(a?.typeDocument ?? '');
      const entityType = String(a?.entityType);
      const entityId = Number(a?.entityId);
      if (!/^[a-z0-9_]{1,50}$/.test(type)) fail('Type de document non pris en charge.');
      const entites: Record<string, { id: number }[]> = { etablissement: etablissements, travailleur: travailleurs, appareil: appareils };
      if (!entites[entityType]) fail('Type de document non pris en charge.');
      if (entityType === 'etablissement' && !TYPES_DOCUMENT_ETABLISSEMENT.includes(type)) fail('Type de document non pris en charge.');
      if (!entites[entityType].some(e => e.id === entityId)) {
        fail("L'élément auquel rattacher le document n'existe plus. Rechargez la page.");
      }
      let replaced = -1;
      if (a?.replaceDocumentId != null) {
        replaced = documents.findIndex(d => d.id === a.replaceDocumentId
          && d.entity_type === entityType && d.entity_id === entityId && d.type_document === type);
        if (replaced < 0) {
          fail('Le document à remplacer est introuvable : il a peut-être déjà été retiré. Rechargez la page puis réessayez.');
        }
      }
      const doc: Document = {
        id: newId(),
        entity_type: entityType,
        entity_id: entityId,
        type_document: type,
        nom_fichier: `${type}-dev.pdf`,
        chemin_relatif: `documents/${type}-dev.pdf`,
        uploaded_at: new Date().toISOString().slice(0, 19).replace('T', ' '),
      };
      if (replaced >= 0) documents.splice(replaced, 1);
      documents.push(doc);
      saveStore();
      return doc as T;
    }
    case 'document_delete': {
      const i = documents.findIndex(d => d.id === a?.id);
      // Comme le Rust : un id inconnu est une erreur, pas un succès silencieux.
      if (i < 0) fail('Une erreur est survenue');
      documents.splice(i, 1);
      saveStore();
      return undefined as T;
    }
    case 'document_open':
      return undefined as T;

    // ── Export / Import ─────────────────────────────────────────────────────
    // Non simulés : le fichier est chiffré et fusionné côté Rust. Les règles d'import des
    // compétences (export_import.rs : rattachement par libellé, nouvel id, type déduit, ordre)
    // sont couvertes par les tests Rust ; en mode navigateur, l'import n'ajoute rien.
    case 'data_export_encrypted':
      return { code: 'DEV-0000', file_b64: btoa('{}') } as T;
    case 'data_import_analyser': {
      const fichier = lireFichierImportMock(a?.fileB64);
      return {
        conflits_etablissement: fichier ? analyserImportEtablissements(fichier) : [],
        appariement_etablissements: fichier ? appariementVuMock(fichier) : [],
        // Délais d'alerte et évaluations : fusion simulée seulement côté Rust (tests Rust).
        conflits_delais: [],
        conflits_evaluations: [],
      } as T;
    }
    case 'data_import_encrypted': {
      const fichier = lireFichierImportMock(a?.fileB64);
      const choix = (a?.choixEtablissement as ChoixImportMock[] | undefined) ?? [];
      // Obligatoire, comme le paramètre de la commande Rust.
      const appariementVu = a?.appariementVu;
      if (!Array.isArray(appariementVu)) fail('invalid args `appariementVu` for command `data_import_encrypted`: missing required key appariementVu');
      const bilan = fichier ? importerEtablissementsMock(fichier, choix, appariementVu as string[]) : { ajoutes: 0, champsModifies: 0 };
      return {
        travailleurs_added: 0, appareils_added: 0, competences_added: 0, habilitations_added: 0,
        etablissements_added: bilan.ajoutes, etablissement_champs_modifies: bilan.champsModifies,
        verifications_added: 0, controles_added: 0, competences_type_a_verifier: 0, peremptions_recalculees: 0,
        habilitations_mises_a_jour: 0, appareils_non_rattaches: [], lignes_non_importees: 0, externes_planifies_en_double: [], controles_a_verifier: [], verifications_a_verifier: [], travailleurs_non_rattaches: [], lignes_travailleurs_non_importees: 0, lignes_orphelines: 0, appareils_hors_limites: [], dates_non_reprises: [], evaluations_added: 0, evaluations_remplacees: 0, evaluations_non_importees: 0, delais_modifies: 0, numeros_dosimetrie_non_repris: numerosDosimetrieNonReprisMock(a?.fileB64),
      } as T;
    }

    default:
      console.warn(`[dev-mock] commande non gérée : ${cmd}`, args);
      return null as T;
  }
}
