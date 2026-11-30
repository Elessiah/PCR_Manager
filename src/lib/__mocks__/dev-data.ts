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
  CompetenceTravailleurGeneral,
  Document,
} from '../../types/domain';
import { normalizeNss, validateNss, normalizeSiret, validateSiret, validateEmail, validateCodePostal, validatePhone } from '../formats';
import { validateSiteInternet } from '../../modules/etablissement/validation';
import { addMonthsIso } from '../dates';
import { irsnEcheanceParDefaut } from '../etablissementEcheances';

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
const competencesTravailleurGeneral = new Map<string, CompetenceTravailleurGeneral>();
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
      competencesTravailleurGeneral: Array.from(competencesTravailleurGeneral.entries()),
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
    replace(competenceRefs, data.competenceRefs as CompetenceRef[]);

    habilitationsMap.clear();
    for (const [k, v] of (data.habilitations as [number, Habilitation][])) habilitationsMap.set(k, v);

    travailleurAppareils.clear();
    for (const [k, v] of (data.travailleurAppareils as [number, number[]][])) travailleurAppareils.set(k, new Set(v));

    competencesTravailleur.clear();
    for (const [k, v] of (data.competencesTravailleur as [string, CompetenceTravailleur][])) competencesTravailleur.set(k, v);

    competencesTravailleurGeneral.clear();
    for (const [k, v] of (data.competencesTravailleurGeneral as [string, CompetenceTravailleurGeneral][])) competencesTravailleurGeneral.set(k, v);

    appareilCompetenceRefs.clear();
    for (const [k, v] of (data.appareilCompetenceRefs as [number, number[]][])) appareilCompetenceRefs.set(k, new Set(v));
  } catch { /* JSON corrompu ou store absent */ }
}

// Chargement au démarrage du module
loadStore();

// ── Helpers ───────────────────────────────────────────────────────────────────

const newId = () => nextId++;

function checkDateWithinYears(dateStr: string, years: number): boolean {
  const date = new Date(dateStr);
  if (isNaN(date.getTime())) return false;
  const deadline = new Date(date);
  deadline.setFullYear(deadline.getFullYear() + years);
  return new Date() <= deadline;
}

function checkDateNotExpired(dateStr: string): boolean {
  const date = new Date(dateStr);
  if (isNaN(date.getTime())) return false;
  return new Date() <= date;
}

function checkDateWithMonths(dateStr: string, months: number): boolean {
  const date = new Date(dateStr);
  if (isNaN(date.getTime())) return false;
  const deadline = new Date(date);
  deadline.setMonth(deadline.getMonth() + months);
  return new Date() <= deadline;
}

function computeHabilitation(travailleurId: number): HabilitationStatus {
  const hab = habilitationsMap.get(travailleurId);
  if (!hab) {
    return {
      statut: 'non_validee',
      details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: false },
    };
  }

  const dosimetries_ok =
    hab.dosimetrie_passive_date != null &&
    hab.dosimetrie_operationnelle_date != null &&
    checkDateWithinYears(hab.dosimetrie_passive_date, 2) &&
    checkDateWithinYears(hab.dosimetrie_operationnelle_date, 2);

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

  const appareilIds = travailleurAppareils.get(travailleurId) ?? new Set<number>();
  let competences_ok = true; // Vacuous truth: no appareils = no requirements = OK
  if (appareilIds.size > 0) {
    outer: for (const appareilId of appareilIds) {
      const requiredComps = appareilCompetenceRefs.get(appareilId) ?? new Set<number>();
      for (const compId of requiredComps) {
        const ct = competencesTravailleur.get(`${travailleurId}_${appareilId}_${compId}`);
        if (!ct || ct.validated !== 1) { competences_ok = false; break outer; }
      }
    }
    if (competences_ok) {
      for (const comp of competenceRefs.filter(c => c.propre_appareil === 0)) {
        const ctg = competencesTravailleurGeneral.get(`${travailleurId}_${comp.id}`);
        if (!ctg || ctg.validated !== 1) { competences_ok = false; break; }
      }
    }
  }

  const okCount = [formation_rp_ok, formation_rp_patients_ok, dosimetries_ok, competences_ok, visite_med_ok].filter(Boolean).length;
  const statut: HabilitationStatus['statut'] =
    okCount === 5 ? 'validee' : okCount > 0 ? 'partielle' : 'non_validee';

  return { statut, details: { formation_rp_ok, formation_rp_patients_ok, dosimetries_ok, competences_ok, visite_med_ok } };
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
    dosimetrie_passive_date: optDate('Date de dosimétrie passive', a?.dosimetriePassiveDate),
    dosimetrie_operationnelle_date: optDate('Date de dosimétrie opérationnelle', a?.dosimetrieOperationnelleDate),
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
    ['dosimétrie passive', a?.delaiAlerteDosimetriePassive],
    ['dosimétrie opérationnelle', a?.delaiAlerteDosimetrieOp],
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
  return { siret: optSiret(a?.siret), email: optEmail(a?.email) };
}

// ── Import : établissement existant (miroir de commands::import_etablissement) ─

type GroupeImport = 'identite' | 'enregistrement' | 'irsn';
type FormatImport = 'texte' | 'siret' | 'email' | 'code_postal' | 'telephone' | 'site' | 'numero' | 'date';

const CHAMPS_IMPORT_ETAB: ReadonlyArray<{ champ: string; libelle: string; groupe: GroupeImport; format: FormatImport }> = [
  { champ: 'denomination', libelle: 'Dénomination', groupe: 'identite', format: 'texte' },
  { champ: 'statut_juridique', libelle: 'Statut juridique', groupe: 'identite', format: 'texte' },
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
export function lireFichierImportMock(fileB64: unknown): EtabFichier[] | null {
  try {
    const bin = atob(String(fileB64 ?? ''));
    const data = JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, c => c.charCodeAt(0)))) as { etablissements?: unknown };
    return Array.isArray(data?.etablissements) ? (data.etablissements as EtabFichier[]) : null;
  } catch {
    return null;
  }
}

function sansErreur<T>(f: () => T): T | null {
  try {
    return f();
  } catch (e) {
    if (e instanceof MockCommandError) return null;
    throw e;
  }
}

/** Valeur importée normalisée, `null` si absente ou refusée par les validateurs de la fiche. */
function valeurImportee(c: (typeof CHAMPS_IMPORT_ETAB)[number], brute: unknown): string | null {
  const v = nonVide(brute);
  if (v === null) return null;
  switch (c.format) {
    case 'texte': return v;
    case 'siret': return sansErreur(() => optSiret(v));
    case 'email': return sansErreur(() => optEmail(v));
    case 'code_postal': return validateCodePostal(v) ? null : v.replace(/\s/g, '');
    case 'telephone': return validatePhone(v) ? null : v;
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
    if (act[i] === null) automatiques.push([i, v]);
    else if (act[i] !== v) conflits.push([i, v]);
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

/** data_import_analyser : conflits avec les établissements existants (rien n'est écrit). */
export function analyserImportEtablissements(fichier: EtabFichier[]) {
  const conflits: Array<{ etablissement_id: number; denomination: string; champs: unknown[] }> = [];
  for (const e of sansDoublons(fichier)) {
    const existant = etablissements.find(x => typeof e.id === 'number' && x.id === e.id);
    if (!existant) continue;
    const act = valeursActuelles(existant);
    const champs = apport(act, e).conflits
      .sort(([a], [b]) => a - b)
      .map(([i, v]) => ({
        champ: CHAMPS_IMPORT_ETAB[i].champ,
        libelle: CHAMPS_IMPORT_ETAB[i].libelle,
        est_date: CHAMPS_IMPORT_ETAB[i].format === 'date',
        groupe: CHAMPS_IMPORT_ETAB[i].groupe === 'identite' ? null : CHAMPS_IMPORT_ETAB[i].groupe,
        valeur_actuelle: act[i],
        valeur_importee: v,
      }));
    if (champs.length > 0) conflits.push({ etablissement_id: existant.id, denomination: act[0] ?? '', champs });
  }
  return conflits;
}

/** Partie « établissements » de data_import_encrypted. */
export function importerEtablissementsMock(
  fichier: EtabFichier[],
  choix: Array<{ etablissementId: number; champsImportes: string[] }>,
): { ajoutes: number; champsModifies: number } {
  let ajoutes = 0;
  let champsModifies = 0;
  const maintenant = new Date().toISOString();
  for (const e of sansDoublons(fichier)) {
    const idx = etablissements.findIndex(x => typeof e.id === 'number' && x.id === e.id);
    if (idx < 0) {
      const etab: Record<string, unknown> = {
        id: typeof e.id === 'number' ? e.id : newId(),
        created_at: maintenant,
        updated_at: maintenant,
        kbis_chemin: typeof e.kbis_chemin === 'string' ? e.kbis_chemin : null,
      };
      CHAMPS_IMPORT_ETAB.forEach(c => { etab[c.champ] = c.groupe === 'identite' ? valeurImportee(c, e[c.champ]) : null; });
      for (const g of GROUPES_ECHEANCES) for (const [i, v] of groupeImporte(e, g) ?? []) etab[CHAMPS_IMPORT_ETAB[i].champ] = v;
      if (etab.denomination === null) continue; // NOT NULL → rien n'est créé
      etablissements.push(etab as unknown as Etablissement);
      ajoutes += 1;
      continue;
    }
    const act = valeursActuelles(etablissements[idx]);
    const champs = choix.find(c => c.etablissementId === etablissements[idx].id)?.champsImportes ?? [];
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

export async function devMockInvoke<T>(cmd: string, args?: unknown): Promise<T> {
  try {
    return await handleCommand<T>(cmd, args);
  } catch (e) {
    // Comme Tauri : rejet avec une chaîne (pas une Error).
    if (e instanceof MockCommandError) return Promise.reject(e.message);
    throw e;
  }
}

async function handleCommand<T>(cmd: string, args?: unknown): Promise<T> {
  const a = args as Record<string, unknown> | undefined;
  await new Promise(r => setTimeout(r, 20));

  switch (cmd) {

    // ── Auth ────────────────────────────────────────────────────────────────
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
        numero_porteur_dosimetrie_passive: (a?.numeroPorteurDosimetriePassive as string | null) ?? null,
        numero_suivi_medical: (a?.numeroSuiviMedical as string | null) ?? null,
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
          numero_porteur_dosimetrie_passive: (a?.numeroPorteurDosimetriePassive as string | null) ?? null,
          numero_suivi_medical: (a?.numeroSuiviMedical as string | null) ?? null,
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
        ...dates,
        visite_medicale_duree_mois: (a?.visiteMedicaleDureeMois as number | null) ?? null,
        updated_at: new Date().toISOString(),
        delai_alerte_dosimetrie_passive: (a?.delaiAlerteDosimetriePassive as number | null) ?? null,
        delai_alerte_dosimetrie_op: (a?.delaiAlerteDosimetrieOp as number | null) ?? null,
        delai_alerte_formation_rp_trav: (a?.delaiAlerteFormationRpTrav as number | null) ?? null,
        delai_alerte_formation_rp_pat: (a?.delaiAlerteFormationRpPat as number | null) ?? null,
        delai_alerte_visite_med: (a?.delaiAlerteVisiteMed as number | null) ?? null,
      });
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
      const idx = habilitationConfig.findIndex(c => c.item_type === itemType);
      if (idx >= 0) habilitationConfig[idx].delai_alerte_mois = delaiMois;
      if (scope === 'all') {
        const colMap: Record<string, keyof Habilitation> = {
          dosimetrie_passive:        'delai_alerte_dosimetrie_passive',
          dosimetrie_operationnelle: 'delai_alerte_dosimetrie_op',
          formation_rp_travailleur:  'delai_alerte_formation_rp_trav',
          formation_rp_patient:      'delai_alerte_formation_rp_pat',
          visite_medicale:           'delai_alerte_visite_med',
        };
        const col = colMap[itemType];
        if (col) {
          for (const [tId, hab] of habilitationsMap) {
            habilitationsMap.set(tId, { ...hab, [col]: null });
          }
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
      for (const key of Array.from(competencesTravailleurGeneral.keys())) {
        if (key.endsWith(`_${delId}`)) competencesTravailleurGeneral.delete(key);
      }
      saveStore();
      return undefined as T;
    }

    // ── Compétences travailleur (par appareil) ──────────────────────────────
    case 'competence_get_for_travailleur': {
      const tId = a?.travailleurId as number;
      return Array.from(competencesTravailleur.values()).filter(ct => ct.travailleur_id === tId) as T;
    }
    case 'competence_set': {
      const key = `${a?.travailleurId}_${a?.appareilId}_${a?.competenceRefId}`;
      const existing = competencesTravailleur.get(key);
      competencesTravailleur.set(key, {
        id: existing?.id ?? newId(),
        travailleur_id: a?.travailleurId as number,
        appareil_id: a?.appareilId as number,
        competence_ref_id: a?.competenceRefId as number,
        date_validation: optDate('Date de validation', a?.dateValidation),
        validated: (a?.validated as number) ?? 0,
        date_peremption: null,
      });
      saveStore();
      return undefined as T;
    }

    // ── Compétences générales ───────────────────────────────────────────────
    case 'competence_general_get_for_travailleur': {
      const tId = a?.travailleurId as number;
      return Array.from(competencesTravailleurGeneral.values()).filter(ct => ct.travailleur_id === tId) as T;
    }
    case 'competence_general_set': {
      const key = `${a?.travailleurId}_${a?.competenceRefId}`;
      const existing = competencesTravailleurGeneral.get(key);
      competencesTravailleurGeneral.set(key, {
        id: existing?.id ?? newId(),
        travailleur_id: a?.travailleurId as number,
        competence_ref_id: a?.competenceRefId as number,
        date_validation: optDate('Date de validation', a?.dateValidation),
        date_peremption: null,
        validated: (a?.validated as number) ?? 0,
      });
      saveStore();
      return undefined as T;
    }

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
    case 'appareil_competence_add': {
      const aId = a?.appareilId as number;
      const cId = a?.competenceRefId as number;
      if (!appareilCompetenceRefs.has(aId)) appareilCompetenceRefs.set(aId, new Set());
      appareilCompetenceRefs.get(aId)!.add(cId);
      saveStore();
      return undefined as T;
    }
    case 'appareil_competence_remove': {
      const aId = a?.appareilId as number;
      appareilCompetenceRefs.get(aId)?.delete(a?.competenceRefId as number);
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
      const c: ControleQualite = {
        id: newId(),
        appareil_id: a?.appareilId as number,
        type_: a?.type as string,
        date_realisation: optDate('Date de réalisation', a?.dateRealisation),
        date_echeance: requiredDate('La date d\'échéance', a?.dateEcheance),
        controle_externe_id: (a?.controleExterneId as number | null) ?? null,
        organisme: (a?.organisme as string | null) ?? null,
        realise_par: (a?.realisePar as string | null) ?? null,
        statut: (a?.statut as string) ?? 'effectue',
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
      const idx = controles.findIndex(c => c.id === a?.id);
      if (idx >= 0) {
        controles[idx] = { ...controles[idx], type_: a?.type as string, date_realisation: dateRealisation, date_echeance: dateEcheance, organisme: (a?.organisme as string | null) ?? null, realise_par: (a?.realisePar as string | null) ?? null, statut: (a?.statut as string) ?? 'effectue', observations: (a?.observations as string | null) ?? null };
        saveStore();
      }
      return undefined as T;
    }
    case 'controle_qualite_delete': {
      // Miroir de supprimer_controle_qualite (Rust) : les internes rattachés non
      // réalisés sont supprimés, les internes réalisés sont détachés.
      const id = a?.id as number;
      const estRealise = (c: ControleQualite) => c.statut === 'realise' || !!c.date_realisation;
      for (let i = controles.length - 1; i >= 0; i--) {
        const c = controles[i];
        if (c.id === id || (c.controle_externe_id === id && !estRealise(c))) {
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
    case 'data_export_encrypted':
      return { code: 'DEV-0000', file_b64: btoa('{}') } as T;
    case 'data_import_analyser': {
      const fichier = lireFichierImportMock(a?.fileB64);
      return { conflits_etablissement: fichier ? analyserImportEtablissements(fichier) : [] } as T;
    }
    case 'data_import_encrypted': {
      const fichier = lireFichierImportMock(a?.fileB64);
      const choix = (a?.choixEtablissement as Array<{ etablissementId: number; champsImportes: string[] }> | undefined) ?? [];
      const bilan = fichier ? importerEtablissementsMock(fichier, choix) : { ajoutes: 0, champsModifies: 0 };
      return {
        travailleurs_added: 0, appareils_added: 0, competences_added: 0, habilitations_added: 0,
        etablissements_added: bilan.ajoutes, etablissement_champs_modifies: bilan.champsModifies,
        verifications_added: 0, controles_added: 0,
      } as T;
    }

    default:
      console.warn(`[dev-mock] commande non gérée : ${cmd}`, args);
      return null as T;
  }
}
