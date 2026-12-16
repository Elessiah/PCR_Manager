use crate::auth_totp;
use crate::db::DbState;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use crate::commands::controle_qualite::{date_trim, non_realise};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use argon2::Argon2;
use base64::{engine::general_purpose, Engine};
use flate2::Compression;
use flate2::write::GzEncoder;
use flate2::read::GzDecoder;
use rand::{RngCore, TryRngCore};
use rand::rngs::OsRng;
use std::fs;
use std::io::{Read, Write};
use tauri::Manager;
use crate::commands::sauvegarde_flux::{self, RecepteurDocuments, Sens};
use zeroize::Zeroizing;

/// Désignation de l'appareil `a` dans les libellés « à vérifier », suivie de son n° de série
/// (sinon de son lieu d'utilisation) pour distinguer deux appareils de même désignation.
macro_rules! libelle_appareil {
    () => {
        "COALESCE(NULLIF(TRIM(a.designation), ''), '(sans désignation)') || COALESCE(' (n° ' || NULLIF(TRIM(a.numero_serie), '') || ')', ' (' || NULLIF(TRIM(a.lieu_utilisation), '') || ')', '')"
    };
}

/// Vrai si le travailleur et l'appareil d'une ligne du fichier (`travailleur_id`, `appareil_id`)
/// sont en base dans le même établissement (lot T).
fn lien_meme_etablissement(tx: &rusqlite::Connection, ligne: &serde_json::Value) -> rusqlite::Result<bool> {
    match (ligne["travailleur_id"].as_i64(), ligne["appareil_id"].as_i64()) {
        (Some(t), Some(a)) => crate::commands::travailleur_appareil::meme_etablissement(tx, t, a),
        _ => Ok(false),
    }
}

/// Libellé SQL d'un appareil (alias `a`), pour les autres modules.
pub(crate) const LIBELLE_APPAREIL_SQL: &str = libelle_appareil!();

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

// ────────────────────────────────────────────────────────────────────────────
// Types partagés export / import
// ────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportPayload {
    pub version: u32,
    pub exported_at: String,
    pub etablissements: Vec<serde_json::Value>,
    pub travailleurs: Vec<serde_json::Value>,
    pub appareils: Vec<serde_json::Value>,
    pub habilitations: Vec<serde_json::Value>,
    pub verifications: Vec<serde_json::Value>,
    pub controles_qualite: Vec<serde_json::Value>,
    pub travailleurs_appareils: Vec<serde_json::Value>,
    /// Dates de formation aux appareils (lot G). Absentes d'une sauvegarde antérieure : aucune
    /// formation importée. Les anciennes compétences par appareil (`competences`,
    /// `competences_travailleur`, `appareils_competences_ref`) d'une sauvegarde antérieure
    /// sont ignorées (champs inconnus).
    #[serde(default)]
    pub formations_appareils: Vec<serde_json::Value>,
    /// Évaluations des compétences (lot F) avec leurs items. Absentes d'une sauvegarde
    /// antérieure : aucune évaluation importée.
    #[serde(default)]
    pub evaluations: Vec<serde_json::Value>,
    /// Délais d'alerte par défaut (`habilitation_config`, H11). Absents d'une sauvegarde
    /// antérieure : les délais de ce poste sont gardés.
    #[serde(default)]
    pub delais_alerte: Vec<serde_json::Value>,
    /// Lot H (format v4) : pannes, maintenances préventives et grilles de vérification
    /// technique interne (avec leurs items). Absentes d'une sauvegarde antérieure : rien importé.
    #[serde(default)]
    pub pannes: Vec<serde_json::Value>,
    #[serde(default)]
    pub maintenances_preventives: Vec<serde_json::Value>,
    #[serde(default)]
    pub grilles_vt_interne: Vec<serde_json::Value>,
    /// Lot H (format v4) : tous les documents joints, contenu compris (base64), dans la
    /// sauvegarde chiffrée (`import_maintenance`).
    #[serde(default)]
    pub documents: Vec<serde_json::Value>,
    /// Sauvegarde par morceaux (`PCREXP03`, lot S) : documents du fichier déjà écrits dans
    /// `documents/` pendant la lecture du flux authentifié, un par élément de `documents`
    /// (`None` : non préparé, donc non importé). Absent pour un ancien format (contenu en base64
    /// dans `documents`). Jamais sérialisé.
    #[serde(skip)]
    pub(crate) documents_prepares: Option<Vec<Option<sauvegarde_flux::DocumentPrepare>>>,
    /// Choix de l'utilisateur pour les établissements du fichier sans correspondant par leur nom
    /// (`import_etablissement::Rattachement`, décision du 08/12/2026), donnés à l'analyse et à
    /// l'import par l'application. `None` (tests) : un tel établissement est créé. Jamais
    /// sérialisé.
    #[serde(skip)]
    pub(crate) rattachements: Option<Vec<crate::commands::import_etablissement::Rattachement>>,
}

#[derive(Debug, Serialize)]
pub struct ImportResultExtended {
    pub travailleurs_added: usize,
    pub appareils_added: usize,
    pub habilitations_added: usize,
    /// Habilitations déjà en base complétées par le fichier (date manquante ou plus récente).
    pub habilitations_mises_a_jour: usize,
    pub etablissements_added: usize,
    /// Champs d'un établissement existant complétés ou remplacés (choix de l'utilisateur).
    pub etablissement_champs_modifies: usize,
    pub verifications_added: usize,
    pub controles_added: usize,
    /// Désignations des appareils du fichier dont l'id est pris en base par un autre appareil
    /// (ou refusés) : leurs lignes liées ne sont pas importées.
    pub appareils_non_rattaches: Vec<String>,
    /// Désignations des appareils nouveaux pour ce poste dont le numéro de série est déjà
    /// attribué à un autre appareil du poste (décision 8 du lot T : numéro de série unique sur
    /// tout le poste, tous établissements confondus) : ni eux ni leurs lignes liées ne sont
    /// importés (comptées dans `lignes_non_importees`).
    pub appareils_numero_serie_en_double: Vec<String>,
    /// Contrôles qualité, vérifications, formations et affectations de ces appareils, non importés.
    pub lignes_non_importees: usize,
    /// Contrôles externes planifiés laissés en base à côté d'un contrôle externe réalisé
    /// importé pour le même appareil et la même échéance (« désignation — JJ/MM/AAAA ») :
    /// doublon probable, à supprimer depuis la fiche de l'appareil.
    pub externes_planifies_en_double: Vec<String>,
    /// Contrôles qualité de la base dont la réalisation contenue dans le fichier n'a pas pu
    /// être reportée (date absente, future ou incohérente avec le cycle) : « désignation —
    /// type — JJ/MM/AAAA (échéance) », à vérifier depuis la fiche de l'appareil.
    pub controles_a_verifier: Vec<String>,
    /// Vérifications de la base reconnues (même horodatage de création, ou VT interne du même
    /// jour) dont la date ou les textes ont été modifiés sur l'autre poste (contradictoires :
    /// textes de la base gardés, ceux du fichier ajoutés à la suite des observations), ou dont
    /// une note n'a pas pu être ajoutée en entier (longueur maximale des observations) :
    /// « désignation — type — JJ/MM/AAAA », à vérifier depuis la fiche de l'appareil.
    pub verifications_a_verifier: Vec<String>,
    /// Travailleurs du fichier dont le numéro est pris en base par une autre personne (nom,
    /// prénom ou date de naissance différents), ou refusés : « Prénom Nom ».
    pub travailleurs_non_rattaches: Vec<String>,
    /// Habilitations, formations, évaluations et affectations de ces travailleurs, non importées.
    pub lignes_travailleurs_non_importees: usize,
    /// Lignes liées à un travailleur ou un appareil absent de la liste du fichier (fichier
    /// partiel ou modifié) : non importées.
    pub lignes_orphelines: usize,
    /// Appareils du fichier dont les contrôles qualité ou les vérifications dépassent les
    /// limites d'un export réel (`verifier_bornes`) : ces contrôles ou vérifications ne sont
    /// pas importés, le reste du fichier l'est.
    pub appareils_hors_limites: Vec<String>,
    /// Travailleurs dont une date d'habilitation du fichier (invalide, dans
    /// le futur pour une mise à jour, ou incohérente) n'a pas été reprise : « Prénom Nom ».
    pub dates_non_reprises: Vec<String>,
    /// Travailleurs dont un numéro de dosimétrie du fichier (invalide : plus de 50 caractères ou
    /// caractère de contrôle ; ou différent de celui déjà saisi ici, jamais remplacé) n'a pas
    /// été repris : « Prénom Nom ».
    pub numeros_dosimetrie_non_repris: Vec<String>,
    /// Appareils dont la date de mise en service du fichier n'a pas été reprise (date
    /// différente déjà saisie ici, année de mise en service d'ici qui la contredit, ou date du
    /// fichier invalide) : libellé de l'appareil (désignation, n° de série ou lieu), un par
    /// appareil, à vérifier depuis la fiche de l'appareil.
    pub mises_en_service_non_reprises: Vec<String>,
    /// Évaluations des compétences ajoutées (clé : travailleur et date ; une évaluation
    /// identique déjà présente est ignorée).
    pub evaluations_added: usize,
    /// Évaluations de ce poste remplacées par la version du fichier (choisie à l'étape des conflits).
    pub evaluations_remplacees: usize,
    /// Évaluations du fichier invalides (date, grille ou cotations) : non importées.
    pub evaluations_non_importees: usize,
    /// Délais d'alerte repris du fichier (absents de ce poste, ou choisis à l'étape des conflits).
    pub delais_modifies: usize,
    /// Formations aux appareils ajoutées (couple travailleur ↔ appareil absent de ce poste).
    pub formations_added: usize,
    /// Formations de ce poste dont la date a été remplacée par celle du fichier (choisie à
    /// l'étape des conflits).
    pub formations_remplacees: usize,
    /// Formations du fichier invalides (identifiants absents, date invalide ou future) : non
    /// importées.
    pub formations_non_importees: usize,
    /// Lot H : pannes, maintenances préventives et grilles de vérification technique interne
    /// ajoutées.
    pub pannes_added: usize,
    pub preventives_added: usize,
    pub grilles_vt_interne_added: usize,
    /// Pannes, maintenances ou grilles de ce poste remplacées par la version du fichier
    /// (choisie à l'étape des conflits).
    pub maintenances_remplacees: usize,
    /// Pannes, maintenances ou grilles du fichier invalides ou rattachées à rien : non importées.
    pub maintenances_non_importees: usize,
    /// Grilles de VT interne non importées alors qu'une vérification de ce poste leur
    /// correspond (type changé ici, ou grille déjà saisie) : « appareil — VT interne du JJ/MM/AAAA ».
    pub grilles_non_rattachees: Vec<String>,
    /// Documents joints ajoutés (l'élément de ce poste n'en avait pas de ce type).
    pub documents_added: usize,
    /// Documents du fichier invalides (type, taille, extension) ou rattachés à rien : non importés.
    pub documents_non_importes: usize,
    /// Fichiers des documents à écrire avant la validation de l'import (jamais renvoyé au front).
    #[serde(skip)]
    pub(crate) documents_a_ecrire: Vec<crate::commands::import_maintenance::DocumentAEcrire>,
}

#[derive(Serialize)]
pub struct ExportEncryptedResult {
    /// Code de la sauvegarde : effacé de la mémoire après l'envoi à la fenêtre (`Drop`), jamais
    /// affiché par `Debug`.
    pub code: String,
    /// Sauvegarde chiffrée prête, dans le dossier de l'application (`sauvegarde_flux`) :
    /// identifiant aléatoire, jamais un chemin ; enregistrée par `save_export_file`.
    pub fichier: String,
    /// Taille du fichier chiffré, en octets.
    pub taille: u64,
    /// Documents dont le fichier est introuvable ou illisible dans l'application : non exportés
    /// (lot H).
    pub documents_manquants: usize,
    /// Documents trop volumineux (plus de 50 Mo, la limite d'un document) : non exportés. Aucune
    /// limite de taille totale (lot S).
    pub documents_trop_volumineux: usize,
    /// Ces documents, un par ligne : « nom du fichier — élément (taille, raison) » (affichés, jamais écrits).
    pub documents_exclus: Vec<String>,
}

impl Drop for ExportEncryptedResult {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.code.zeroize();
    }
}

impl std::fmt::Debug for ExportEncryptedResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportEncryptedResult")
            .field("code", &"<masqué>")
            .field("taille", &self.taille)
            .field("documents_manquants", &self.documents_manquants)
            .field("documents_trop_volumineux", &self.documents_trop_volumineux)
            .field("documents_exclus", &self.documents_exclus)
            .finish()
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Export chiffré (v2 complet)
// ────────────────────────────────────────────────────────────────────────────

/// Longueur du code des nouvelles sauvegardes (décision du 07/12/2026 : 16 caractères au lieu
/// de 10). L'import ne vérifie jamais la longueur : les anciens codes de 10 caractères restent
/// acceptés, le déchiffrement seul décide.
const CODE_LONGUEUR: usize = 16;

/// Code de 16 caractères tirés uniformément dans `CODE_ALPHABET` (31 symboles, ≈ 79 bits).
/// Tirage par rejet : un octet ≥ 248 (plus grand multiple de 31 ≤ 256) est retiré, sinon les
/// 8 premiers symboles de l'alphabet sortiraient plus souvent que les autres.
fn generate_short_code() -> Zeroizing<String> {
    let n = CODE_ALPHABET.len();
    let limite = 256 - (256 % n);
    let mut code = Zeroizing::new(String::with_capacity(CODE_LONGUEUR));
    let mut octet = [0u8; 1];
    while code.len() < CODE_LONGUEUR {
        OsRng.unwrap_err().fill_bytes(&mut octet);
        let b = octet[0] as usize;
        if b < limite {
            code.push(CODE_ALPHABET[b % n] as char);
        }
    }
    code
}

/// Code affiché : groupes de 4 séparés par des tirets (`XXXX-XXXX-XXXX-XXXX`) ; un ancien code de
/// 10 caractères garde son affichage d'origine `XXXXX-XXXXX`.
/// Aucune copie intermédiaire du code n'est laissée en mémoire (code normalisé effacé, résultat
/// écrit directement à sa taille finale).
fn format_short_code(code: &str) -> String {
    let code_clean = code_normalise(code);
    let n = code_clean.chars().count();
    let taille = if n == 10 { 5 } else { 4 };
    let mut affiche = String::with_capacity(code_clean.len() + n / taille);
    for (i, c) in code_clean.chars().enumerate() {
        if i > 0 && i % taille == 0 {
            affiche.push('-');
        }
        affiche.push(c);
    }
    affiche
}

/// Code saisi normalisé (majuscules, tirets et espaces retirés), tel que passé à la dérivation.
pub(crate) fn code_normalise(code: &str) -> Zeroizing<String> {
    let code_upper = Zeroizing::new(code.to_uppercase());
    Zeroizing::new(code_upper.chars().filter(|c| c.is_alphanumeric()).collect())
}

// ── Format chiffré des sauvegardes (`.pcrexp`) ──────────────────────────────
//
// Fichier = base64( en-tête ‖ chiffré AES-256-GCM avec son étiquette de 16 octets ),
// en-tête = version (8 octets) ‖ sel (16 octets) ‖ nonce (12 octets).
// La version désigne à elle seule tous les algorithmes et paramètres : le fichier ne choisit
// jamais ses paramètres de dérivation (un fichier piégé ne peut pas imposer un coût énorme).
// - `PCREXP01` (jusqu'à la 1.6) : Argon2id v1.3, m = 19 Mio, t = 2, p = 1 (paramètres par défaut
//   de la crate `argon2` 0.5, figés ici pour toujours relire ces fichiers) ; pas de données
//   associées.
// - `PCREXP02` (lot Q, 07/12/2026) : Argon2id v1.3, m = 64 Mio, t = 3, p = 4 (second jeu
//   recommandé par la RFC 9106 § 4 quand la mémoire est limitée) ; l'en-tête complet est
//   authentifié (données associées AES-GCM).
// - `PCREXP03` (lot S, 07/12/2026) : sauvegarde par morceaux, sans limite de taille totale,
//   écrite et lue au fil de l'eau (`sauvegarde_flux`) ; mêmes paramètres Argon2id que
//   `PCREXP02`. Seul format écrit par l'export depuis le lot S.
// Une sauvegarde `PCREXP02` n'est pas lisible par une version antérieure au lot Q (refus
// « pas un export valide », aucune donnée modifiée) ; une sauvegarde `PCREXP03` est refusée
// par la 1.7 (« version plus récente ») et par les versions antérieures. Toute nouvelle
// version garde la lecture des précédentes.

/// Longueur de la version en tête de fichier.
const LONGUEUR_VERSION: usize = 8;
const LONGUEUR_SEL: usize = 16;
const LONGUEUR_NONCE: usize = 12;
/// Version + sel + nonce.
const LONGUEUR_EN_TETE: usize = LONGUEUR_VERSION + LONGUEUR_SEL + LONGUEUR_NONCE;
/// Préfixe commun à toutes les versions (reconnaît un fichier d'une version plus récente).
const PREFIXE_VERSION: &[u8] = b"PCREXP";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatChiffrement {
    V1,
    V2,
}

/// Numéro de la dernière version connue (`PCREXP03`, lue par `sauvegarde_flux`).
const VERSION_CHIFFREMENT_MAX: u32 = 3;

impl FormatChiffrement {
    fn version(self) -> &'static [u8; LONGUEUR_VERSION] {
        match self {
            FormatChiffrement::V1 => b"PCREXP01",
            FormatChiffrement::V2 => b"PCREXP02",
        }
    }

    fn depuis_version(octets: &[u8]) -> Option<Self> {
        [FormatChiffrement::V1, FormatChiffrement::V2]
            .into_iter()
            .find(|f| f.version().as_slice() == octets)
    }

    /// (mémoire en Kio, passes, parallélisme) d'Argon2id v1.3.
    fn parametres_argon2(self) -> (u32, u32, u32) {
        match self {
            FormatChiffrement::V1 => (19 * 1024, 2, 1),
            FormatChiffrement::V2 => (64 * 1024, 3, 4),
        }
    }

    /// Données associées AES-GCM : l'en-tête complet à partir de la v2.
    fn donnees_associees(self, en_tete: &[u8]) -> &[u8] {
        match self {
            FormatChiffrement::V1 => &[],
            FormatChiffrement::V2 => en_tete,
        }
    }
}

pub(crate) const ERREUR_DERIVATION: &str = "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.";
pub(crate) const ERREUR_PAS_UN_EXPORT: &str = "Ce fichier n'est pas un export PCR Manager valide. Choisissez le fichier .pcrexp produit par « Exporter les données » (sans l'ouvrir ni le modifier).";
pub(crate) const ERREUR_VERSION_RECENTE: &str = "Ce fichier d'export a été chiffré par une version plus récente de PCR Manager. Mettez à jour PCR Manager sur ce poste puis réessayez.";
pub(crate) const ERREUR_TRONQUE: &str = "Le fichier d'export est incomplet (tronqué). Refaites l'export sur le poste d'origine et transférez-le à nouveau.";
pub(crate) const ERREUR_CODE: &str = "Code incorrect ou fichier modifié. Vérifiez le code affiché lors de l'export (16 caractères, format XXXX-XXXX-XXXX-XXXX ; 10 caractères, format XXXXX-XXXXX, pour une sauvegarde plus ancienne ; les tirets, les espaces et la casse sont ignorés) et que le fichier .pcrexp est bien celui correspondant à ce code.";

/// Clé AES-256 dérivée du code normalisé et du sel, selon le format.
fn deriver_cle(format: FormatChiffrement, code: &str, sel: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    deriver_cle_argon2(format.parametres_argon2(), code, sel)
}

/// Clé AES-256 : Argon2id v1.3 (mémoire en Kio, passes, parallélisme) du code déjà normalisé.
pub(crate) fn deriver_cle_argon2((m, t, p): (u32, u32, u32), code: &str, sel: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = argon2::Params::new(m, t, p, Some(32)).map_err(|e| {
        eprintln!("[export/import] argon2: {}", e);
        ERREUR_DERIVATION.to_string()
    })?;
    let mut cle = Zeroizing::new([0u8; 32]);
    Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(code.as_bytes(), sel, cle.as_mut())
        .map_err(|e| {
            eprintln!("[export/import] argon2: {}", e);
            ERREUR_DERIVATION.to_string()
        })?;
    Ok(cle)
}

/// Chiffre `clair` (JSON compressé) avec `code` dans le format `format` : octets du fichier
/// (anciens formats, écrits seulement par les tests depuis le lot S).
#[cfg(test)]
fn chiffrer_sauvegarde_format(format: FormatChiffrement, clair: &[u8], code: &str) -> Result<Vec<u8>, String> {
    let code = code_normalise(code);
    let mut en_tete = Vec::with_capacity(LONGUEUR_EN_TETE);
    en_tete.extend_from_slice(format.version());
    let mut sel = [0u8; LONGUEUR_SEL];
    OsRng.unwrap_err().fill_bytes(&mut sel);
    en_tete.extend_from_slice(&sel);
    let mut nonce = [0u8; LONGUEUR_NONCE];
    OsRng.unwrap_err().fill_bytes(&mut nonce);
    en_tete.extend_from_slice(&nonce);

    let cle = deriver_cle(format, &code, &sel)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle.as_ref()));
    let chiffre = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload { msg: clair, aad: format.donnees_associees(&en_tete) },
        )
        .map_err(|e| {
            eprintln!("[export] chiffrement: {}", e);
            "Erreur interne lors du chiffrement de l'export. Réessayez.".to_string()
        })?;

    let mut fichier = en_tete;
    fichier.extend_from_slice(&chiffre);
    Ok(fichier)
}

/// Chiffre une sauvegarde au format `PCREXP02` (lot Q), comme une 1.7 (tests).
#[cfg(test)]
fn chiffrer_sauvegarde(clair: &[u8], code: &str) -> Result<Vec<u8>, String> {
    chiffrer_sauvegarde_format(FormatChiffrement::V2, clair, code)
}

/// Vrai si `version` est `PCREXP` suivi de deux chiffres au-delà de la dernière version connue
/// (fichier d'une version plus récente de PCR Manager). Une version abîmée (`PCREXP0\0`…) ou
/// inférieure n'en est pas une : mettre à jour n'y changerait rien.
fn version_plus_recente(version: &[u8]) -> bool {
    let Some(chiffres) = version.strip_prefix(PREFIXE_VERSION) else { return false };
    if chiffres.len() != 2 || !chiffres.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let numero = u32::from(chiffres[0] - b'0') * 10 + u32::from(chiffres[1] - b'0');
    numero > VERSION_CHIFFREMENT_MAX
}

/// Déchiffre les octets d'un fichier `.pcrexp` de n'importe quelle version connue.
fn dechiffrer_sauvegarde(fichier: &[u8], code: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    if fichier.len() < LONGUEUR_VERSION {
        return Err(ERREUR_PAS_UN_EXPORT.to_string());
    }
    let format = match FormatChiffrement::depuis_version(&fichier[..LONGUEUR_VERSION]) {
        Some(f) => f,
        None if version_plus_recente(&fichier[..LONGUEUR_VERSION]) => return Err(ERREUR_VERSION_RECENTE.to_string()),
        None => return Err(ERREUR_PAS_UN_EXPORT.to_string()),
    };
    if fichier.len() < LONGUEUR_EN_TETE {
        return Err(ERREUR_TRONQUE.to_string());
    }
    let (en_tete, chiffre) = fichier.split_at(LONGUEUR_EN_TETE);
    let sel = &en_tete[LONGUEUR_VERSION..LONGUEUR_VERSION + LONGUEUR_SEL];
    let nonce: [u8; LONGUEUR_NONCE] = en_tete[LONGUEUR_VERSION + LONGUEUR_SEL..]
        .try_into()
        .expect("nonce de 12 octets");

    let code = code_normalise(code);
    let cle = deriver_cle(format, &code, sel)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle.as_ref()));
    cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload { msg: chiffre, aad: format.donnees_associees(en_tete) },
        )
        .map(Zeroizing::new)
        .map_err(|_| ERREUR_CODE.to_string())
}

#[cfg(test)]
fn encrypt_payload(payload: &ExportPayload, code: &str) -> Result<(String, String), String> {
    let json_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    encrypt_json(&json_str, code)
}

/// Chiffre un contenu JSON brut comme l'export (fichiers d'anciennes versions dans les tests).
#[cfg(test)]
fn encrypt_json(json_str: &str, code: &str) -> Result<(String, String), String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
    let plaintext = encoder.finish().map_err(|e| e.to_string())?;
    let file_bytes = chiffrer_sauvegarde(&plaintext, code)?;
    let file_b64 = general_purpose::STANDARD.encode(&file_bytes);
    Ok((file_b64, format_short_code(&code_normalise(code))))
}

#[cfg(test)]
fn decrypt_payload(file_b64: &str, code: &str) -> Result<ExportPayload, String> {
    let file_bytes = general_purpose::STANDARD
        .decode(file_b64)
        .map_err(|e| { eprintln!("[import] base64: {}", e); "Ce fichier n'est pas un export PCR Manager valide (encodage incorrect). Choisissez le fichier .pcrexp produit par « Exporter les données ».".to_string() })?;

    let plaintext = dechiffrer_sauvegarde(&file_bytes, code)?;

    let mut decoder = GzDecoder::new(&plaintext[..]);
    let mut json_str = String::new();
    decoder.read_to_string(&mut json_str)
        .map_err(|e| { eprintln!("[import] décompression: {}", e); "Le contenu du fichier d'export est illisible (décompression impossible). Refaites l'export sur le poste d'origine.".to_string() })?;

    let payload: ExportPayload = serde_json::from_str(&json_str)
        .map_err(|e| { eprintln!("[import] JSON: {:?} ligne {} colonne {}", e.classify(), e.line(), e.column()); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    Ok(payload)
}

/// Format écrit par l'export. v3 (lot G) : formations aux appareils (et évaluations du lot F) ;
/// une version antérieure de PCR Manager, qui n'attend que la v2, refuse donc le fichier au lieu
/// d'ignorer en silence les formations qu'elle ne connaît pas.
/// v4 (lot H) : pannes, maintenances préventives, grilles de vérification technique interne,
/// date de mise en service des appareils et documents joints.
/// v5 (lot T) : plusieurs établissements, délais d'alerte par défaut propres à chacun (chaque
/// ligne de `delais_alerte` porte son `etablissement_id`). Une version antérieure, qui ne
/// connaît qu'un jeu de délais, refuse le fichier au lieu d'appliquer à tous les établissements
/// les délais du premier. Les fichiers v2 à v4 restent lus (délais sans établissement : valables
/// pour chaque établissement du fichier).
pub(crate) const FORMAT_EXPORT: u32 = 5;
/// Plus ancien format lu : la v2 (sans formations, anciennes compétences ignorées) reste importée.
const FORMAT_MIN: u32 = 2;

/// Refuse un fichier d'un format inconnu de cette version.
pub(crate) fn verifier_format(version: u32) -> Result<(), String> {
    if !(FORMAT_MIN..=FORMAT_EXPORT).contains(&version) {
        return Err(format!("Ce fichier d'export a été produit par une version de PCR Manager non compatible (format v{version}, attendu v{FORMAT_MIN} à v{FORMAT_EXPORT}). Mettez à jour PCR Manager sur les deux postes puis refaites l'export."));
    }
    Ok(())
}

/// Travailleurs de toutes les entreprises, comme dans la sauvegarde (`data_export_encrypted`).
pub(crate) fn exporter_travailleurs(conn: &rusqlite::Connection) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, etablissement_id, nom, prenom, sexe, date_naissance, \
             lieu_naissance, pays_naissance, fonction, date_debut_activite, \
             categorie_reglementaire, numero_adeli_rpps, email, telephone, \
             numero_securite_sociale, numero_porteur_dosimetrie_passive, \
             numero_suivi_medical, created_at, numero_dosimetrie_operationnelle FROM travailleur",
        )
        .map_err(|e| e.to_string())?;

    stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "etablissement_id": row.get::<_, i64>(1)?,
                "nom": row.get::<_, String>(2)?,
                "prenom": row.get::<_, String>(3)?,
                "sexe": row.get::<_, Option<String>>(4)?,
                "date_naissance": row.get::<_, Option<String>>(5)?,
                "lieu_naissance": row.get::<_, Option<String>>(6)?,
                "pays_naissance": row.get::<_, Option<String>>(7)?,
                "fonction": row.get::<_, Option<String>>(8)?,
                "date_debut_activite": row.get::<_, Option<String>>(9)?,
                "categorie_reglementaire": row.get::<_, Option<String>>(10)?,
                "numero_adeli_rpps": row.get::<_, Option<String>>(11)?,
                "email": row.get::<_, Option<String>>(12)?,
                "telephone": row.get::<_, Option<String>>(13)?,
                "numero_securite_sociale": row.get::<_, Option<String>>(14)?,
                "numero_porteur_dosimetrie_passive": row.get::<_, Option<String>>(15)?,
                "numero_suivi_medical": row.get::<_, Option<String>>(16)?,
                "created_at": row.get::<_, Option<String>>(17)?,
                "numero_dosimetrie_operationnelle": row.get::<_, Option<String>>(18)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// Habilitations, comme dans la sauvegarde (`data_export_encrypted`).
pub(crate) fn exporter_habilitations(conn: &rusqlite::Connection) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, travailleur_id, dosimetrie_passive_date, \
             dosimetrie_operationnelle_date, formation_rp_travailleurs_date, \
             formation_rp_patients_date, visite_medicale_date, \
             visite_medicale_date_peremption, visite_medicale_duree_mois, \
             delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med FROM habilitation",
        )
        .map_err(|e| e.to_string())?;

    stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "travailleur_id": row.get::<_, i64>(1)?,
                "dosimetrie_passive_date": row.get::<_, Option<String>>(2)?,
                "dosimetrie_operationnelle_date": row.get::<_, Option<String>>(3)?,
                "formation_rp_travailleurs_date": row.get::<_, Option<String>>(4)?,
                "formation_rp_patients_date": row.get::<_, Option<String>>(5)?,
                "visite_medicale_date": row.get::<_, Option<String>>(6)?,
                "visite_medicale_date_peremption": row.get::<_, Option<String>>(7)?,
                "visite_medicale_duree_mois": row.get::<_, Option<i64>>(8)?,
                "delai_alerte_formation_rp_trav": row.get::<_, Option<i64>>(9)?,
                "delai_alerte_formation_rp_pat": row.get::<_, Option<i64>>(10)?,
                "delai_alerte_visite_med": row.get::<_, Option<i64>>(11)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn data_export_encrypted(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
) -> Result<ExportEncryptedResult, String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    // Lecture de la base sous son verrou (données et liste des documents), rendu avant la
    // compression, la dérivation Argon2id et l'écriture des documents (fil bloquant). Un document
    // supprimé ou remplacé entre-temps est signalé comme manquant, jamais exporté à moitié.
    let (payload, documents, documents_manquants, documents_trop_volumineux, instantane) = {
        let conn = state.get()?;

        // Établissements
        let mut stmt = conn
            .prepare("SELECT id, denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin, \
                      numero_enregistrement, enregistrement_date_echeance, irsn_date_envoi, irsn_date_echeance, logo, logo_mime FROM etablissement")
            .map_err(|e| e.to_string())?;

        let etablissements: Vec<serde_json::Value> = stmt
            .query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "denomination": row.get::<_, String>(1)?,
                    "statut_juridique": row.get::<_, Option<String>>(2)?,
                    "siret": row.get::<_, Option<String>>(3)?,
                    "adresse": row.get::<_, Option<String>>(4)?,
                    "code_postal": row.get::<_, Option<String>>(5)?,
                    "ville": row.get::<_, Option<String>>(6)?,
                    "telephone": row.get::<_, Option<String>>(7)?,
                    "email": row.get::<_, Option<String>>(8)?,
                    "site_internet": row.get::<_, Option<String>>(9)?,
                    "kbis_chemin": row.get::<_, Option<String>>(10)?,
                    "numero_enregistrement": row.get::<_, Option<String>>(11)?,
                    "enregistrement_date_echeance": row.get::<_, Option<String>>(12)?,
                    "irsn_date_envoi": row.get::<_, Option<String>>(13)?,
                    "irsn_date_echeance": row.get::<_, Option<String>>(14)?,
                    // Logo de l'en-tête des PDF (lot F) : dans la sauvegarde chiffrée seulement.
                    "logo": row.get::<_, Option<Vec<u8>>>(15)?.map(|o| {
                        use base64::{engine::general_purpose, Engine};
                        general_purpose::STANDARD.encode(o)
                    }),
                    "logo_mime": row.get::<_, Option<String>>(16)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        // Travailleurs
        let travailleurs = exporter_travailleurs(&conn)?;

        // Appareils
        let mut stmt = conn
            .prepare(
                "SELECT id, etablissement_id, designation, marque, modele, numero_serie, \
                 type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, \
                 tension_nominale_kv, intensite_maximale_ma, created_at, date_mise_en_service FROM appareil",
            )
            .map_err(|e| e.to_string())?;

        let appareils: Vec<serde_json::Value> = stmt
            .query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "etablissement_id": row.get::<_, i64>(1)?,
                    "designation": row.get::<_, String>(2)?,
                    "marque": row.get::<_, Option<String>>(3)?,
                    "modele": row.get::<_, Option<String>>(4)?,
                    "numero_serie": row.get::<_, Option<String>>(5)?,
                    "type_": row.get::<_, Option<String>>(6)?,
                    "annee_mise_en_service": row.get::<_, Option<i64>>(7)?,
                    "lieu_utilisation": row.get::<_, Option<String>>(8)?,
                    "utilisation_partagee": row.get::<_, i64>(9)?,
                    "tension_nominale_kv": row.get::<_, Option<f64>>(10)?,
                    "intensite_maximale_ma": row.get::<_, Option<f64>>(11)?,
                    "created_at": row.get::<_, Option<String>>(12)?,
                    "date_mise_en_service": row.get::<_, Option<String>>(13)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        // Habilitations
        let habilitations = exporter_habilitations(&conn)?;

        // Vérifications
        let mut stmt = conn
            .prepare(
                "SELECT id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at \
                 FROM verification_technique",
            )
            .map_err(|e| e.to_string())?;

        let verifications: Vec<serde_json::Value> = stmt
            .query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "appareil_id": row.get::<_, i64>(1)?,
                    "type_": row.get::<_, String>(2)?,
                    "date_realisation": row.get::<_, String>(3)?,
                    "realise_par": row.get::<_, Option<String>>(4)?,
                    "organisme": row.get::<_, Option<String>>(5)?,
                    "observations": row.get::<_, Option<String>>(6)?,
                    "created_at": row.get::<_, Option<String>>(7)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        // Contrôles qualité
        let mut stmt = conn
            .prepare(
                "SELECT id, appareil_id, type, date_realisation, date_echeance, \
                 controle_externe_id, organisme, realise_par, statut, observations \
                 FROM controle_qualite",
            )
            .map_err(|e| e.to_string())?;

        let controles_qualite: Vec<serde_json::Value> = stmt
            .query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "appareil_id": row.get::<_, i64>(1)?,
                    "type_": row.get::<_, String>(2)?,
                    "date_realisation": row.get::<_, Option<String>>(3)?,
                    "date_echeance": row.get::<_, String>(4)?,
                    "controle_externe_id": row.get::<_, Option<i64>>(5)?,
                    "organisme": row.get::<_, Option<String>>(6)?,
                    "realise_par": row.get::<_, Option<String>>(7)?,
                    "statut": row.get::<_, String>(8)?,
                    "observations": row.get::<_, Option<String>>(9)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        // Travailleurs appareils
        let mut stmt = conn
            .prepare("SELECT id, travailleur_id, appareil_id FROM travailleur_appareil")
            .map_err(|e| e.to_string())?;

        let travailleurs_appareils: Vec<serde_json::Value> = stmt
            .query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "travailleur_id": row.get::<_, i64>(1)?,
                    "appareil_id": row.get::<_, i64>(2)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        // Formations aux appareils (toutes, y compris celles d'un appareil retiré au travailleur)
        let formations_appareils = crate::commands::formation::exporter(&conn).map_err(|e| e.to_string())?;

        let evaluations = crate::commands::evaluation::exporter(&conn).map_err(|e| e.to_string())?;
        let delais_alerte = crate::commands::import_delais::exporter_config(&conn).map_err(|e| e.to_string())?;
        let pannes = crate::commands::import_maintenance::exporter_pannes(&conn).map_err(|e| e.to_string())?;
        let maintenances_preventives = crate::commands::import_maintenance::exporter_preventives(&conn).map_err(|e| e.to_string())?;
        let grilles_vt_interne = crate::commands::import_maintenance::exporter_grilles(&conn).map_err(|e| e.to_string())?;
        // Documents : liste seule sous le verrou ; chaque fichier est lu pendant l'écriture.
        let documents = crate::commands::import_maintenance::exporter_documents(&conn, &dossier)?;
        if documents.documents.len() > crate::commands::import_maintenance::MAX_DOCUMENTS {
            return Err(EXPORT_HORS_BORNES.to_string());
        }
        if !sauvegarde_flux::descriptions_dans_les_bornes(&documents.documents) {
            return Err(EXPORT_DESCRIPTIONS_HORS_BORNES.to_string());
        }
        // Rappel de sauvegarde (lot W2) : écritures contenues dans cette sauvegarde.
        let instantane = crate::commands::parametres::instantane(&conn).ok();
        // Lecture de tous les documents : tracée sans donnée.
        crate::db::log_acces(&conn, "LECTURE", "document", None, false);

        let payload = ExportPayload {
            version: FORMAT_EXPORT,
            exported_at: Utc::now().to_rfc3339(),
            etablissements,
            travailleurs,
            appareils,
            habilitations,
            verifications,
            controles_qualite,
            travailleurs_appareils,
            formations_appareils,
            evaluations,
            delais_alerte,
            pannes,
            maintenances_preventives,
            grilles_vt_interne,
            documents: Vec::new(),
            documents_prepares: None,
            rattachements: None,
        };

        // Bornes de l'import (nombre de lignes, de documents…) : une sauvegarde que l'import
        // refuserait n'est jamais présentée comme réussie.
        verifier_exportable(&payload)?;

        (payload, documents.documents, documents.manquants, documents.trop_volumineux, instantane)
    };

    // Données sérialisées et compressées (contenu en clair effacé de la mémoire après usage) ;
    // les documents sont lus ensuite au fil de l'eau, directement dans la sauvegarde chiffrée.
    let json_str = Zeroizing::new(serde_json::to_string(&payload).map_err(|e| e.to_string())?);
    drop(payload);
    if json_str.len() as u64 > MAX_JSON_DEC || verifier_valeurs_json(&json_str).is_err() {
        return Err(EXPORT_TROP_VOLUMINEUX.to_string());
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
    drop(json_str);
    let json_gz = Zeroizing::new(encoder.finish().map_err(|e| e.to_string())?);

    // Code, dérivation Argon2id et écriture chiffrée par morceaux sur un fil bloquant, sans le
    // verrou de la base ; session revérifiée après la dérivation et pendant l'écriture.
    let code = generate_short_code();
    let jeton = sauvegarde_flux::nouveau_jeton();
    let (app, base, jeton_tache, code_tache) = (app_handle.clone(), dossier.clone(), jeton.clone(), code.clone());
    let ecrit = tauri::async_runtime::spawn_blocking(move || {
        let controle = || auth_totp::ensure_authenticated(&app.state::<auth_totp::SessionState>());
        sauvegarde_flux::ecrire_export_en_cours(&base, &jeton_tache, &code_tache, &json_gz, &documents, &controle)
    })
    .await
    .map_err(|e| {
        eprintln!("[export] chiffrement: {}", e);
        // Fil interrompu (panique) : le fichier partiel ne reste pas dans le dossier.
        sauvegarde_flux::supprimer_en_cours(&dossier, Sens::Export, &jeton);
        "Erreur interne lors du chiffrement de l'export. Réessayez.".to_string()
    })?;
    let (taille, bilan) = ecrit?;
    let mut documents_trop_volumineux = documents_trop_volumineux;
    documents_trop_volumineux.extend(bilan.trop_volumineux);
    // Déconnexion pendant l'écriture : ni le fichier ni son code ne sont rendus.
    if let Err(e) = auth_totp::ensure_authenticated(&session) {
        sauvegarde_flux::supprimer_en_cours(&dossier, Sens::Export, &jeton);
        return Err(e);
    }
    if let Some(inst) = instantane {
        crate::commands::parametres::noter_preparation(&jeton, inst);
    }

    Ok(ExportEncryptedResult {
        code: format_short_code(&code),
        fichier: jeton,
        taille,
        documents_manquants: documents_manquants + bilan.abandonnes,
        documents_trop_volumineux: documents_trop_volumineux.len(),
        documents_exclus: documents_trop_volumineux,
    })
}

// ────────────────────────────────────────────────────────────────────────────
// Import chiffré v2 uniquement
// ────────────────────────────────────────────────────────────────────────────

/// Taille maximale d'un fichier d'ancien format (`PCREXP01`/`PCREXP02`, lu en entier) : celle
/// qu'acceptait la fenêtre avant le lot S (225 Mo, 300 Mo en base64 ; 150 Mo de documents au
/// plus à l'export). Une sauvegarde `PCREXP03` n'a pas de limite de taille totale.
pub(crate) const TAILLE_ANCIEN_FORMAT_MAX: u64 = 225 * 1024 * 1024;
/// Taille maximale des données d'un fichier importé une fois décompressées, documents non
/// compris (anti-zip-bomb).
pub(crate) const MAX_JSON_DEC: u64 = 260 * 1024 * 1024;
/// Nombre maximal de valeurs JSON (clés comprises) des données d'un fichier importé : borne la
/// mémoire de leur lecture (`serde_json::Value`) ; 260 Mo de `[0,0,…]` occuperaient sinon
/// plus de 4 Gio (revue sécurité 2, lot S), 32 Mi valeurs environ 1 Gio. Des données réelles
/// en comptent environ une pour 10 octets ou plus : 260 Mo de données réelles restent sous la
/// borne (et l'export vérifie la même borne, avec un message clair).
pub(crate) const MAX_VALEURS_JSON: u64 = 32 * 1024 * 1024;
/// Données dont la lecture compterait trop de valeurs JSON.
pub(crate) const ERREUR_TROP_DE_VALEURS: &str = "Le contenu du fichier d'export est trop volumineux (trop d'éléments de données une fois décompressé, documents non compris). Import refusé par sécurité.";

/// Compte, sans les lire, les valeurs JSON (clés comprises) d'un texte JSON : au plus une par
/// `[`, `{`, `,` ou `:` hors chaîne, plus une. Refus au-delà de `MAX_VALEURS_JSON`, avant
/// toute lecture (`serde_json::from_str`).
pub(crate) fn verifier_valeurs_json(json: &str) -> Result<(), String> {
    verifier_valeurs_json_bornees(json, MAX_VALEURS_JSON)
}

fn verifier_valeurs_json_bornees(json: &str, max: u64) -> Result<(), String> {
    let (mut n, mut chaine, mut echappe) = (1u64, false, false);
    for &b in json.as_bytes() {
        if chaine {
            if echappe {
                echappe = false;
            } else if b == b'\\' {
                echappe = true;
            } else if b == b'"' {
                chaine = false;
            }
        } else if b == b'"' {
            chaine = true;
        } else if matches!(b, b'[' | b'{' | b',' | b':') {
            n += 1;
            if n > max {
                return Err(ERREUR_TROP_DE_VALEURS.to_string());
            }
        }
    }
    Ok(())
}

/// Export dont l'import serait refusé (mêmes bornes) : jamais présenté comme réussi.
pub(crate) const EXPORT_TROP_VOLUMINEUX: &str = "Export impossible : les données (documents joints non compris) dépasseraient la taille maximale acceptée à l'import (260 Mo). Retirez des données anciennes puis recommencez.";
/// Export dont les descriptions des documents joints (nom de fichier anormalement long, ou
/// trop de documents) dépasseraient la borne de l'import : jamais présenté comme réussi.
pub(crate) const EXPORT_DESCRIPTIONS_HORS_BORNES: &str = "Export impossible : les informations des documents joints (noms de fichiers) dépasseraient la taille acceptée à l'import. Un nom de fichier est peut-être anormalement long. Retirez des documents joints puis recommencez.";

/// Export dont l'import serait refusé par ses bornes (nombre de lignes, de documents…).
pub(crate) const EXPORT_HORS_BORNES: &str = "Export impossible : la sauvegarde dépasserait le nombre de lignes ou de documents accepté à l'import. Retirez des documents joints ou des données anciennes puis recommencez.";

/// Mêmes bornes qu'à l'import (`verifier_bornes`, `import_maintenance::verifier_bornes`).
pub(crate) fn verifier_exportable(payload: &ExportPayload) -> Result<(), String> {
    verifier_bornes(payload).map_err(|_| EXPORT_HORS_BORNES.to_string())?;
    crate::commands::import_maintenance::verifier_bornes(payload).map_err(|_| EXPORT_HORS_BORNES.to_string())
}

pub(crate) const IMPORT_FAIL: &str = "Import interrompu, aucune donnée n'a été modifiée";
pub(crate) const IMPORT_FAIL_DETAIL: &str = "le fichier contient des données incohérentes avec la base actuelle (doublon ou élément lié manquant). Vérifiez que le fichier provient bien d'un export PCR Manager v2 non modifié.";

/// Fichier d'ancien format plus gros que `TAILLE_ANCIEN_FORMAT_MAX`.
const ERREUR_ANCIEN_TROP_GROS: &str = "Le fichier d'import est trop volumineux (225 Mo maximum pour une sauvegarde produite avant la version 1.8). Vérifiez que vous avez choisi le bon fichier .pcrexp.";

/// Lit une sauvegarde de n'importe quelle version connue (sans rien écrire en base), depuis son
/// premier octet : `PCREXP03` au fil de l'eau (documents passés à `recepteur`), anciens formats
/// en entier (bornés). `controle` revérifie la session après la dérivation et pendant la
/// lecture. Utilisé par l'analyse (`data_import_analyser`) puis par l'import.
pub(crate) fn lire_sauvegarde<R: Read>(
    mut source: R,
    code: &str,
    recepteur: &mut dyn RecepteurDocuments,
    controle: &dyn Fn() -> Result<(), String>,
) -> Result<ExportPayload, String> {
    let mut version = [0u8; LONGUEUR_VERSION];
    let mut lu = 0;
    while lu < LONGUEUR_VERSION {
        match source.read(&mut version[lu..]) {
            Ok(0) => break,
            Ok(n) => lu += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(sauvegarde_flux::ERREUR_LECTURE.to_string()),
        }
    }
    let mut payload = if version[..lu] == sauvegarde_flux::VERSION_V3[..] {
        sauvegarde_flux::lire_sauvegarde_v3(std::io::Cursor::new(version).chain(source), code, recepteur, controle)?
    } else {
        let mut fichier = Zeroizing::new(version[..lu].to_vec());
        source
            .take(TAILLE_ANCIEN_FORMAT_MAX + 1 - lu as u64)
            .read_to_end(&mut fichier)
            .map_err(|_| sauvegarde_flux::ERREUR_LECTURE.to_string())?;
        if fichier.len() as u64 > TAILLE_ANCIEN_FORMAT_MAX {
            return Err(ERREUR_ANCIEN_TROP_GROS.to_string());
        }
        let payload = lire_octets_ancien(&fichier, code)?;
        controle()?;
        payload
    };
    normaliser_dates_fichier(&mut payload);
    Ok(payload)
}

/// Déchiffre et lit les octets d'une sauvegarde d'ancien format (`PCREXP01`, `PCREXP02`).
fn lire_octets_ancien(file_bytes: &[u8], code: &str) -> Result<ExportPayload, String> {
    // Déchiffrer (toute version connue du format chiffré)
    let plaintext = dechiffrer_sauvegarde(file_bytes, code)?;

    // Décompresser (borne anti-zip-bomb: on ne lit jamais plus que la limite + 1 octet)
    let mut decoder = GzDecoder::new(&plaintext[..]).take(MAX_JSON_DEC + 1);
    // Contenu en clair effacé de la mémoire après la lecture.
    let mut json_str = Zeroizing::new(String::new());
    decoder.read_to_string(&mut json_str)
        .map_err(|e| { eprintln!("[import] décompression: {}", e); "Le contenu du fichier d'export est illisible (décompression impossible). Refaites l'export sur le poste d'origine.".to_string() })?;

    if json_str.len() as u64 > MAX_JSON_DEC {
        return Err("Le contenu du fichier d'export est trop volumineux (plus de 260 Mo une fois décompressé). Import refusé par sécurité.".to_string());
    }
    verifier_valeurs_json(&json_str)?;

    // Parser JSON
    let payload: ExportPayload = serde_json::from_str(&json_str)
        .map_err(|e| { eprintln!("[import] JSON: {:?} ligne {} colonne {}", e.classify(), e.line(), e.column()); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    verifier_format(payload.version)?;
    Ok(payload)
}

/// Fichier d'import encodé en base64 (tests) : `lire_sauvegarde`, documents d'une sauvegarde
/// par morceaux vérifiés puis oubliés.
#[cfg(test)]
pub(crate) fn lire_fichier_import(file_b64: &str, code: &str) -> Result<ExportPayload, String> {
    let file_bytes = general_purpose::STANDARD
        .decode(file_b64)
        .map_err(|_| "Ce fichier n'est pas un export PCR Manager valide (encodage incorrect).".to_string())?;
    lire_sauvegarde(std::io::Cursor::new(file_bytes), code, &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(()))
}

/// Lit la sauvegarde transmise par la fenêtre (`fichier`, dossier des sauvegardes en cours).
/// `preparer` : documents écrits dans `documents/` pendant la lecture (import), sinon vérifiés
/// puis oubliés (analyse). Les documents préparés sont supprimés quand le résultat disparaît,
/// sauf ceux gardés par l'import validé.
pub(crate) fn lire_sauvegarde_en_cours(
    base: &std::path::Path,
    fichier: &str,
    code: &str,
    preparer: bool,
    controle: &dyn Fn() -> Result<(), String>,
) -> Result<(ExportPayload, Option<sauvegarde_flux::DocumentsPrepares>), String> {
    let f = sauvegarde_flux::ouvrir_en_cours(base, Sens::Import, fichier, false).map_err(|_| sauvegarde_flux::JETON_INVALIDE.to_string())?;
    let source = std::io::BufReader::with_capacity(sauvegarde_flux::TAILLE_MORCEAU + 16, f);
    if preparer {
        let mut prep = sauvegarde_flux::DocumentsPrepares::nouveau(base);
        let payload = lire_sauvegarde(source, code, &mut prep, controle)?;
        Ok((payload, Some(prep)))
    } else {
        Ok((lire_sauvegarde(source, code, &mut sauvegarde_flux::IgnorerDocuments, controle)?, None))
    }
}

/// Reprend la base après `lire_sauvegarde_hors_verrou` : verrou pris d'abord, puis session
/// revérifiée sous ce verrou. Une déconnexion ou une réinitialisation survenue pendant la
/// dérivation Argon2id (verrou rendu) annule l'opération : rien n'est écrit dans une base fermée,
/// rouverte sans session ou recréée entre-temps.
pub(crate) fn reprendre_base_apres_lecture<'a>(
    state: &'a DbState,
    session: &auth_totp::SessionState,
) -> Result<parking_lot::MappedMutexGuard<'a, rusqlite::Connection>, String> {
    let conn = state.get()?;
    auth_totp::ensure_authenticated(session)?;
    Ok(conn)
}

/// `lire_sauvegarde_en_cours` sur un fil bloquant, sans tenir le verrou de la base : la
/// dérivation Argon2id (64 Mio, 3 passes) prend une fraction de seconde sur un Mac ancien, et la
/// lecture d'une grosse sauvegarde plusieurs secondes ; ni les autres commandes ni
/// l'environnement asynchrone ne sont bloqués. Session revérifiée pendant la lecture.
pub(crate) async fn lire_sauvegarde_hors_verrou(
    app: tauri::AppHandle,
    base: std::path::PathBuf,
    fichier: String,
    code: Zeroizing<String>,
    preparer: bool,
) -> Result<(ExportPayload, Option<sauvegarde_flux::DocumentsPrepares>), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let controle = || auth_totp::ensure_authenticated(&app.state::<auth_totp::SessionState>());
        lire_sauvegarde_en_cours(&base, &fichier, &code, preparer, &controle)
    })
    .await
    .map_err(|e| {
        eprintln!("[import] lecture du fichier: {}", e);
        "Erreur interne pendant la lecture du fichier d'export. Réessayez.".to_string()
    })?
}

/// Dates d'un fichier d'import écrites dans un ancien format (sauvegarde d'une ancienne
/// version : « 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 ») converties en ISO avant
/// toute analyse ou écriture, comme par la migration 6 (`date_heritee_en_iso`), pour toutes
/// les colonnes de date : appariements, doublons et validations voient la même date que la
/// base. Une valeur illisible ou impossible est laissée telle quelle (traitée comme avant).
pub(crate) fn normaliser_dates_fichier(payload: &mut ExportPayload) {
    let listes: [(&mut Vec<serde_json::Value>, &[&str]); 11] = [
        (&mut payload.etablissements, &["enregistrement_date_echeance", "irsn_date_envoi", "irsn_date_echeance"]),
        (&mut payload.travailleurs, &["date_naissance", "date_debut_activite"]),
        (
            &mut payload.habilitations,
            &[
                "dosimetrie_passive_date",
                "dosimetrie_operationnelle_date",
                "formation_rp_travailleurs_date",
                "formation_rp_patients_date",
                "visite_medicale_date",
                "visite_medicale_date_peremption",
            ],
        ),
        (&mut payload.formations_appareils, &["date_formation"]),
        (&mut payload.verifications, &["date_realisation"]),
        (&mut payload.controles_qualite, &["date_realisation", "date_echeance"]),
        (&mut payload.evaluations, &["date_evaluation"]),
        (&mut payload.appareils, &["date_mise_en_service"]),
        (&mut payload.pannes, &["date_panne"]),
        (&mut payload.maintenances_preventives, &["date_maintenance"]),
        (&mut payload.grilles_vt_interne, &["date_realisation", "detecteur_date_etalonnage"]),
    ];
    for (lignes, champs) in listes {
        for ligne in lignes.iter_mut().filter_map(|l| l.as_object_mut()) {
            for champ in champs {
                if let Some(v) = ligne.get_mut(*champ)
                    && let Some(iso) = v.as_str().and_then(date_heritee_en_iso)
                {
                    *v = serde_json::Value::String(iso);
                }
            }
        }
    }
}

#[tauri::command]
pub async fn data_import_encrypted(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
    // Sauvegarde transmise par la fenêtre (`data_import_fichier_debut`), jamais un chemin.
    fichier: String,
    code: String,
    choix_etablissement: Option<Vec<crate::commands::import_etablissement::ChoixEtablissement>>,
    // Obligatoire : l'import passe toujours par `data_import_analyser`.
    appariement_vu: Vec<String>,
    // Délais d'alerte retenus à l'étape des conflits (H11) ; absent : délais de ce poste gardés.
    choix_delais: Option<crate::commands::import_delais::ChoixDelais>,
    // Évaluations du fichier retenues à l'étape des conflits ; absent : celles de ce poste gardées.
    choix_evaluations: Option<crate::commands::evaluation::ChoixEvaluations>,
    // Formations du fichier retenues à l'étape des conflits (lot G) ; absent : dates de ce poste gardées.
    choix_formations: Option<crate::commands::formation::ChoixFormations>,
    // Pannes, maintenances et grilles du fichier retenues à l'étape des conflits (lot H) ;
    // absent : celles de ce poste gardées.
    choix_maintenances: Option<crate::commands::import_maintenance::ChoixMaintenances>,
    // `AnalyseImport.jour_analyse` : jour de référence des dates futures, le même qu'à l'analyse.
    jour_analyse: Option<String>,
    // Choix de l'utilisateur pour les établissements sans correspondant par leur nom (les mêmes
    // qu'à la dernière analyse) ; absent : aucun choix, un tel établissement fait refuser l'import.
    rattachements: Option<Vec<crate::commands::import_etablissement::Rattachement>>,
) -> Result<ImportResultExtended, String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    // Base ouverte avant de lire le fichier (déchiffrement, décompression) ; verrou de la base
    // rendu pendant la lecture (Argon2id, flux entier authentifié, documents préparés), repris
    // pour l'import. Documents préparés (`prepares`) supprimés à la sortie de cette fonction,
    // erreur ou panique comprises, sauf ceux gardés après la validation.
    drop(state.get()?);
    let (mut payload, mut prepares) =
        lire_sauvegarde_hors_verrou(app_handle.clone(), dossier.clone(), fichier.clone(), Zeroizing::new(code), true).await?;
    // Jamais de création ni de fusion d'un établissement sans le choix de l'utilisateur.
    payload.rattachements = Some(rattachements.unwrap_or_default());
    let mut conn = reprendre_base_apres_lecture(&state, &session)?;

    let resultat = importer_sauvegarde_lue(
        &mut conn,
        &dossier,
        &payload,
        &mut prepares,
        choix_etablissement.as_deref().unwrap_or(&[]),
        &appariement_vu,
        &choix_delais.unwrap_or_default(),
        &choix_evaluations.unwrap_or_default(),
        &choix_formations.unwrap_or_default(),
        &choix_maintenances.unwrap_or_default(),
        &jour_reference(jour_analyse.as_deref(), &crate::commands::controle_qualite::aujourd_hui()),
    )?;
    drop(prepares);
    // Import validé : la sauvegarde transmise par la fenêtre n'a plus d'usage.
    sauvegarde_flux::supprimer_en_cours(&dossier, Sens::Import, &fichier);
    Ok(resultat)
}

/// Suite de `data_import_encrypted` une fois la sauvegarde lue (base reprise) : import dans une
/// transaction, écriture des documents (marqueur d'écritures en cours), validation ; documents
/// préparés gardés seulement si la validation réussit. Partagée avec les tests du lot W6.
///
/// Préconditions (sécurité) : l'appelant a exécuté `ensure_authenticated`, vérifié le code de
/// la sauvegarde (`lire_sauvegarde_hors_verrou`) et repris la base par
/// `reprendre_base_apres_lecture`. Fonction privée au module pour qu'aucune autre commande ne
/// puisse écrire des données importées sans ces vérifications.
#[allow(clippy::too_many_arguments)]
fn importer_sauvegarde_lue(
    conn: &mut rusqlite::Connection,
    dossier: &std::path::Path,
    payload: &ExportPayload,
    prepares: &mut Option<sauvegarde_flux::DocumentsPrepares>,
    choix_etablissement: &[crate::commands::import_etablissement::ChoixEtablissement],
    appariement_vu: &[String],
    choix_delais: &crate::commands::import_delais::ChoixDelais,
    choix_evaluations: &crate::commands::evaluation::ChoixEvaluations,
    choix_formations: &crate::commands::formation::ChoixFormations,
    choix_maintenances: &crate::commands::import_maintenance::ChoixMaintenances,
    jour: &str,
) -> Result<ImportResultExtended, String> {
    let tx = conn.transaction().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;

    let resultat = importer_payload_complet(
        &tx,
        payload,
        choix_etablissement,
        Some(appariement_vu),
        choix_delais,
        choix_evaluations,
        choix_formations,
        choix_maintenances,
        jour,
    )?;
    // Lignes importées non comptées comme écritures à sauvegarder (décision du 15/12/2026).
    crate::commands::parametres::noter_import(&tx, &payload.exported_at)
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    // Fichiers des documents écrits avant la validation : en cas d'échec, rien n'est validé et
    // les fichiers déjà écrits sont supprimés (aucun fichier orphelin).
    // Arrêt brutal avant la validation : fichiers notés supprimés à l'ouverture suivante
    // (`nettoyer_ecritures_interrompues`), jamais laissés en clair hors de la base.
    let chemins: Vec<String> = resultat.documents_a_ecrire.iter().map(|d| d.chemin_relatif.clone()).collect();
    let ecritures = if chemins.is_empty() {
        None
    } else {
        Some(crate::commands::document::EcrituresEnCours::commencer(dossier, &chemins).map_err(|e| {
            eprintln!("[import] marqueur des documents: {}", e);
            crate::commands::import_maintenance::ECHEC_ECRITURE_DOCUMENTS.to_string()
        })?)
    };
    let ecrits = match crate::commands::import_maintenance::ecrire_documents(dossier, payload, &resultat.documents_a_ecrire) {
        Ok(ecrits) => ecrits,
        Err(e) => {
            ecritures.into_iter().for_each(|m| m.terminer());
            return Err(e);
        }
    };
    let validation = tx.commit();
    if validation.is_err() {
        crate::commands::document::supprimer_fichiers_dans(dossier, &ecrits);
    } else if let Some(p) = prepares.as_mut() {
        p.garder(&ecrits);
    }
    ecritures.into_iter().for_each(|m| m.terminer());
    validation.map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    Ok(resultat)
}

/// Jour de référence de l'import pour écarter les dates futures du fichier (évaluations,
/// formations) : celui de l'analyse (`AnalyseImport.jour_analyse`) s'il est aujourd'hui ou
/// la veille — une confirmation après minuit voit alors les mêmes différences qu'à l'analyse —,
/// sinon aujourd'hui. Jamais après aujourd'hui : aucune date future n'est importée.
pub(crate) fn jour_reference(jour_analyse: Option<&str>, aujourd_hui: &str) -> String {
    let parse = |j: &str| chrono::NaiveDate::parse_from_str(j, "%Y-%m-%d").ok();
    match (jour_analyse.and_then(parse), parse(aujourd_hui)) {
        (Some(j), Some(a)) if j <= a && a.signed_duration_since(j).num_days() <= 1 => j.format("%Y-%m-%d").to_string(),
        _ => aujourd_hui.to_string(),
    }
}

/// Importe le contenu d'un fichier d'export (à appeler dans la transaction d'import).
/// `choix` : champs de l'établissement retenus à l'étape des conflits (`data_import_analyser`).
/// `jour` : jour de référence des dates futures (`jour_reference`).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn importer_payload(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    choix: &[crate::commands::import_etablissement::ChoixEtablissement],
    appariement_vu: Option<&[String]>,
    choix_delais: &crate::commands::import_delais::ChoixDelais,
    choix_evaluations: &crate::commands::evaluation::ChoixEvaluations,
    choix_formations: &crate::commands::formation::ChoixFormations,
    jour: &str,
) -> Result<ImportResultExtended, String> {
    importer_payload_complet(tx, payload, choix, appariement_vu, choix_delais, choix_evaluations, choix_formations, &Default::default(), jour)
}

/// Importe le contenu d'un fichier d'export (à appeler dans la transaction d'import), avec
/// les choix des pannes, maintenances et grilles (lot H). Les fichiers des documents importés
/// sont à écrire par l'appelant (`documents_a_ecrire`) avant de valider la transaction.
#[allow(clippy::too_many_arguments)]
fn importer_payload_complet(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    choix: &[crate::commands::import_etablissement::ChoixEtablissement],
    appariement_vu: Option<&[String]>,
    choix_delais: &crate::commands::import_delais::ChoixDelais,
    choix_evaluations: &crate::commands::evaluation::ChoixEvaluations,
    choix_formations: &crate::commands::formation::ChoixFormations,
    choix_maintenances: &crate::commands::import_maintenance::ChoixMaintenances,
    jour: &str,
) -> Result<ImportResultExtended, String> {
    // Bornes vérifiées avant toute écriture (établissements compris).
    let bornes = verifier_bornes(payload)?;
    crate::commands::import_maintenance::verifier_bornes(payload)?;
    // Délais d'alerte (H11) et évaluations différents, analysés avant toute écriture comme à
    // l'étape des conflits : une valeur choisie doit avoir été vue telle qu'elle est encore.
    let conflits_delais = crate::commands::import_delais::analyser(tx, payload)?;
    crate::commands::import_delais::verifier_choix(&conflits_delais, choix_delais)?;
    let conflits_evaluations = crate::commands::evaluation::analyser(tx, payload, jour)?;
    crate::commands::evaluation::verifier_choix(&conflits_evaluations, choix_evaluations)?;
    let conflits_formations = crate::commands::formation::analyser(tx, payload, jour)?;
    crate::commands::formation::verifier_choix(&conflits_formations, choix_formations)?;
    let conflits_maintenances = crate::commands::import_maintenance::analyser(tx, payload, jour)?;
    crate::commands::import_maintenance::verifier_choix(&conflits_maintenances, choix_maintenances)?;
    let mut travailleurs_added = 0;
    let mut appareils_added = 0;
    let mut habilitations_added = 0;
    let mut habilitations_mises_a_jour = 0;
    let mut verifications_added = 0;
    let mut controles_added = 0;

    // Établissements : appariement du fichier à la base (SIRET, puis dénomination ; voir
    // `import_etablissement::apparier_etablissements`), puis, pour un établissement déjà en
    // base, reprise des champs vides et des seuls conflits choisis ; sinon création. Les
    // travailleurs et appareils du fichier sont rattachés à l'établissement correspondant de
    // la base, jamais à un autre établissement qui porterait le même id.
    // Lu avant l'import des établissements (`etablissement_absent_du_fichier`).
    let etablissement_absent = etablissement_absent_du_fichier(tx, payload)
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    // Revue sécurité du lot T, cycle 3 (défense en profondeur) : jusqu'à la fin de l'import,
    // la base refuse toute écriture dans un établissement que l'utilisateur n'a pas choisi
    // (`garde_import`), quelles que soient les règles d'appariement des fiches ci-dessous.
    let garde = crate::commands::garde_import::GardeImport::installer(
        tx,
        etablissements_choisis(tx, payload)?.into_iter().chain(etablissement_absent),
    )
    .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    let bilan_etablissements =
        crate::commands::import_etablissement::importer_etablissements(
            tx,
            &payload.etablissements,
            choix,
            appariement_vu,
            payload.rattachements.as_deref(),
        )?;
    let etablissements_base = &bilan_etablissements.correspondances;
    // Logo (lot F) : repris du fichier seulement si l'établissement de la base n'en a pas ;
    // un logo invalide (type, taille) est ignoré.
    for e in &payload.etablissements {
        if let Some(base) = e["id"].as_i64().and_then(|id| etablissements_base.get(&id)) {
            crate::commands::etablissement_logo::importer_logo(tx, *base, e)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        }
    }
    // Établissement de la base d'une ligne du fichier. Un établissement absent de la liste du
    // fichier n'est jamais deviné (`etablissement_absent_du_fichier`) ; un établissement refusé
    // (donnée invalide) n'en a aucun : la ligne est refusée.
    let ids_etablissements_fichier: std::collections::HashSet<i64> =
        payload.etablissements.iter().filter_map(|e| e["id"].as_i64()).collect();
    let etablissement_base = |ligne: &serde_json::Value| {
        let id = ligne["etablissement_id"].as_i64()?;
        if ids_etablissements_fichier.contains(&id) {
            etablissements_base.get(&id).copied()
        } else {
            etablissement_absent.filter(|&a| a == id)
        }
    };

    // Travailleurs. Travailleur du fichier dont l'id est pris en base par une autre personne
    // (`meme_travailleur`) : ses habilitations, formations et affectations ne sont pas
    // importées (elles seraient rattachées à la mauvaise personne).
    // Travailleurs du fichier rattachés à la base (ajoutés sous leur id, ou reconnus par
    // `meme_travailleur`) : seules leurs lignes liées sont importées. Une ligne liée à un
    // travailleur absent de la liste du fichier (fichier partiel ou modifié) ne complète
    // jamais la fiche de la personne qui porte cet id en base.
    let mut travailleurs_rattaches = std::collections::HashSet::new();
    let mut travailleurs_non_rattaches = Vec::new();
    // Ensemble : un même nom n'est affiché qu'une fois dans la fenêtre d'import.
    let mut numeros_dosimetrie_non_repris = std::collections::BTreeSet::new();
    for t in &payload.travailleurs {
        // Numéros de dosimétrie du fichier, filtrés comme pour un travailleur déjà en base
        // (invalide : non repris, laissé vide, travailleur signalé).
        let numeros_dosimetrie = COLONNES_NUMERO_DOSIMETRIE.map(|col| numero_dosimetrie_fichier(&t[col]));
        let rows = tx.execute(
            "INSERT OR IGNORE INTO travailleur \
             (id, etablissement_id, nom, prenom, sexe, date_naissance, \
              lieu_naissance, pays_naissance, fonction, date_debut_activite, \
              categorie_reglementaire, numero_adeli_rpps, email, telephone, \
              numero_securite_sociale, numero_porteur_dosimetrie_passive, \
              numero_suivi_medical, created_at, numero_dosimetrie_operationnelle) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,COALESCE(?18, datetime('now')),?19)",
            rusqlite::params![
                t["id"].as_i64(),
                etablissement_base(t),
                t["nom"].as_str(),
                t["prenom"].as_str(),
                t["sexe"].as_str(),
                t["date_naissance"].as_str(),
                t["lieu_naissance"].as_str(),
                t["pays_naissance"].as_str(),
                t["fonction"].as_str(),
                t["date_debut_activite"].as_str(),
                t["categorie_reglementaire"].as_str(),
                t["numero_adeli_rpps"].as_str(),
                t["email"].as_str(),
                t["telephone"].as_str(),
                t["numero_securite_sociale"].as_str(),
                numeros_dosimetrie[0].clone().ok().flatten(),
                t["numero_suivi_medical"].as_str(),
                horodatage(&t["created_at"]),
                // Absent d'une sauvegarde antérieure au lot E : NULL.
                numeros_dosimetrie[1].clone().ok().flatten(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        travailleurs_added += rows;
        if rows > 0 {
            // Fiche créée par l'import : tracée comme une création à la saisie.
            crate::db::journaliser(
                tx,
                "CREATION",
                "travailleur",
                Some(tx.last_insert_rowid()),
                t["numero_securite_sociale"].as_str().is_some_and(|n| !n.trim().is_empty()),
            )
            .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        }
        if let (true, Some(id)) = (rows > 0, t["id"].as_i64()) {
            travailleurs_rattaches.insert(id);
        }
        if rows > 0 && numeros_dosimetrie.iter().any(Result::is_err) {
            numeros_dosimetrie_non_repris.insert(nom_travailleur_fichier(t));
        }
        if let (0, Some(id)) = (rows, t["id"].as_i64()) {
            let en_base = travailleur_en_base(tx, id)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            // Lot T : établissement du fichier rapporté à la base ; une fiche d'un autre
            // établissement n'est jamais complétée (aucune écriture entre établissements).
            let mut fichier = t.clone();
            let etablissement = etablissement_pour_reconnaitre(t, etablissement_base(t), etablissement_absent);
            fichier["etablissement"] = json!(etablissement);
            if etablissement.is_none() || en_base.is_none_or(|base| !meme_travailleur(&fichier, &base)) {
                eprintln!("[import] travailleur {} : une autre personne porte cet id (ou travailleur invalide), ses lignes liées ne sont pas importées", id);
                let nom = [t["prenom"].as_str(), t["nom"].as_str()]
                    .iter()
                    .filter_map(|v| v.map(str::trim).filter(|v| !v.is_empty()))
                    .collect::<Vec<_>>()
                    .join(" ");
                travailleurs_non_rattaches.push(if nom.is_empty() { "(sans nom)".to_string() } else { nom });
            } else {
                travailleurs_rattaches.insert(id);
                // Même personne : ses numéros de dosimétrie absents de la base sont repris du
                // fichier (une inscription importée garde son numéro) ; jamais remplacés. Un
                // numéro invalide, ou différent de celui de la base, est signalé.
                let mut non_repris = false;
                for (col, numero) in COLONNES_NUMERO_DOSIMETRIE.into_iter().zip(&numeros_dosimetrie) {
                    let numero = match numero {
                        Ok(Some(numero)) => numero,
                        Ok(None) => continue,
                        Err(()) => {
                            non_repris = true;
                            continue;
                        }
                    };
                    // Requêtes SQL constantes par colonne (jamais construites à partir du fichier).
                    let (lecture, sql) = if col == "numero_porteur_dosimetrie_passive" {
                        (
                            "SELECT numero_porteur_dosimetrie_passive FROM travailleur WHERE id = ?1",
                            "UPDATE travailleur SET numero_porteur_dosimetrie_passive = ?2 WHERE id = ?1 \
                             AND NULLIF(TRIM(numero_porteur_dosimetrie_passive), '') IS NULL",
                        )
                    } else {
                        (
                            "SELECT numero_dosimetrie_operationnelle FROM travailleur WHERE id = ?1",
                            "UPDATE travailleur SET numero_dosimetrie_operationnelle = ?2 WHERE id = ?1 \
                             AND NULLIF(TRIM(numero_dosimetrie_operationnelle), '') IS NULL",
                        )
                    };
                    let actuel: Option<String> = tx
                        .query_row(lecture, [id], |r| r.get(0))
                        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
                    // Même numéro aux séparateurs et à la casse près : rien à signaler.
                    if numeros_dosimetrie_differents(col, numero, actuel.as_deref()) {
                        non_repris = true;
                    }
                    let complete = tx
                        .execute(sql, rusqlite::params![id, numero])
                        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
                    if complete > 0 {
                        // Donnée personnelle ajoutée à une fiche existante : tracée comme une saisie.
                        crate::db::log_acces(tx, "MODIFICATION", "travailleur", Some(id), false);
                    }
                }
                if non_repris {
                    numeros_dosimetrie_non_repris.insert(nom_travailleur_fichier(t));
                }
            }
        }
    }
    // Ligne liée à un travailleur non rattaché, ou à aucun travailleur du fichier : non
    // importée, comptée.
    let travailleur_ignore = |ligne: &serde_json::Value| {
        ligne["travailleur_id"].as_i64().is_none_or(|t| !travailleurs_rattaches.contains(&t))
    };
    let mut lignes_travailleurs_non_importees = 0;
    // Ligne liée à aucun travailleur de la liste du fichier (fichier partiel ou modifié) :
    // non importée, comptée à part (aucun nom à afficher).
    let travailleurs_du_fichier: std::collections::HashSet<i64> = payload.travailleurs.iter().filter_map(|t| t["id"].as_i64()).collect();
    let travailleur_absent =
        |ligne: &serde_json::Value| ligne["travailleur_id"].as_i64().is_none_or(|t| !travailleurs_du_fichier.contains(&t));
    // « Prénom Nom » d'un travailleur du fichier (signalements de la fenêtre d'import).
    let noms_travailleurs: std::collections::HashMap<i64, String> = payload
        .travailleurs
        .iter()
        .filter_map(|t| {
            let nom = [t["prenom"].as_str(), t["nom"].as_str()]
                .iter()
                .filter_map(|v| v.map(str::trim).filter(|v| !v.is_empty()))
                .collect::<Vec<_>>()
                .join(" ");
            Some((t["id"].as_i64()?, if nom.is_empty() { "(sans nom)".to_string() } else { nom }))
        })
        .collect();
    let nom_travailleur = |ligne: &serde_json::Value| {
        ligne["travailleur_id"].as_i64().and_then(|id| noms_travailleurs.get(&id).cloned()).unwrap_or_else(|| "(sans nom)".to_string())
    };
    let mut dates_non_reprises = std::collections::BTreeSet::new();

    // Appareils
    // Appareil du fichier dont l'id est pris en base par un autre appareil : ses contrôles
    // qualité ne sont pas importés (ils seraient rattachés au mauvais appareil).
    let mut appareils_differents = std::collections::HashSet::new();
    let mut appareils_non_rattaches = Vec::new();
    // Une entrée par appareil (libellé avec n° de série ou lieu : deux appareils de même
    // désignation restent distincts).
    // Un par appareil (un appareil présent deux fois dans le fichier n'est listé qu'une fois).
    let mut mises_en_service_non_reprises = std::collections::BTreeMap::new();
    let libelle_appareil_en_base = |id: i64| -> Result<String, String> {
        tx.query_row(concat!("SELECT ", libelle_appareil!(), " FROM appareil a WHERE a.id = ?1"), [id], |r| r.get(0))
            .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))
    };
    let mut appareils_numero_serie_en_double = Vec::new();
    for a in &payload.appareils {
        // Décision 8 du lot T (numéro de série unique sur tout le poste) : un appareil nouveau
        // pour ce poste (id libre ou absent) dont le numéro de série est déjà porté par un autre
        // appareil, de n'importe quel établissement ou ajouté plus haut par ce fichier, n'est
        // pas importé ; ses lignes liées non plus (jamais de doublon écrit). Même comparaison
        // que la saisie (`appareil::check_numero_serie_unique`). La désignation d'un appareil
        // de ce poste n'est jamais citée.
        if let Some(ns) = a["numero_serie"].as_str().map(str::trim).filter(|s| !s.is_empty())
            && etablissement_base(a).is_some()
        {
            let nouveau = match a["id"].as_i64() {
                Some(id) => !tx
                    .query_row("SELECT EXISTS(SELECT 1 FROM appareil WHERE id = ?1)", [id], |r| r.get::<_, bool>(0))
                    .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?,
                None => true,
            };
            let doublon = nouveau
                && tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM appareil WHERE lower(trim(numero_serie)) = lower(?1))",
                        [ns],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            if doublon {
                eprintln!("[import] appareil {:?} : numéro de série déjà attribué sur ce poste, non importé", a["id"].as_i64());
                if let Some(id) = a["id"].as_i64() {
                    appareils_differents.insert(id);
                }
                appareils_numero_serie_en_double.push(
                    a["designation"].as_str().map(str::trim).filter(|d| !d.is_empty()).unwrap_or("(sans désignation)").to_string(),
                );
                continue;
            }
        }
        // Date de mise en service présente dans le fichier mais refusée (invalide, future) :
        // non reprise, signalée.
        let date_refusee = a["date_mise_en_service"].as_str().is_some_and(|d| !d.trim().is_empty())
            && mise_en_service_fichier(a, jour).is_none();
        let rows = tx.execute(
            "INSERT OR IGNORE INTO appareil \
             (id, etablissement_id, designation, marque, modele, numero_serie, \
              type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, \
              tension_nominale_kv, intensite_maximale_ma, created_at, date_mise_en_service) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,COALESCE(CAST(substr(?14, 1, 4) AS INTEGER), ?8),?9,?10,?11,?12,COALESCE(?13, datetime('now')),?14)",
            rusqlite::params![
                a["id"].as_i64(),
                etablissement_base(a),
                a["designation"].as_str(),
                a["marque"].as_str(),
                a["modele"].as_str(),
                a["numero_serie"].as_str(),
                a["type_"].as_str(),
                a["annee_mise_en_service"].as_i64(),
                a["lieu_utilisation"].as_str(),
                a["utilisation_partagee"].as_i64(),
                a["tension_nominale_kv"].as_f64(),
                a["intensite_maximale_ma"].as_f64(),
                horodatage(&a["created_at"]),
                mise_en_service_fichier(a, jour),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        appareils_added += rows;
        if rows > 0 {
            let id = tx.last_insert_rowid();
            crate::db::journaliser(tx, "CREATION", "appareil", Some(id), false)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            if date_refusee {
                mises_en_service_non_reprises.insert(id, libelle_appareil_en_base(id)?);
            }
        }
        if let (0, Some(id)) = (rows, a["id"].as_i64()) {
            let en_base = appareil_en_base(tx, id)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            // Autre appareil sous cet id, ou appareil du fichier refusé (donnée invalide, aucune
            // ligne sous cet id) : ses lignes liées ne sont rattachées à rien.
            // Établissement du fichier : celui de la base qui lui correspond (SIRET, sinon
            // dénomination), comparé par id.
            let mut fichier = a.clone();
            let etablissement = etablissement_pour_reconnaitre(a, etablissement_base(a), etablissement_absent);
            fichier["etablissement"] = json!(etablissement);
            if etablissement.is_some()
                && en_base.is_some_and(|base| meme_appareil(&fichier, &base))
                && let Some(date) = mise_en_service_fichier(a, jour)
            {
                // Même appareil : date de mise en service reprise seulement si elle manque ici,
                // et si elle ne contredit pas l'année de ce poste (année déduite de la date).
                let n = tx
                    .execute(
                        "UPDATE appareil SET date_mise_en_service = ?2, annee_mise_en_service = CAST(substr(?2, 1, 4) AS INTEGER) WHERE id = ?1 AND NULLIF(TRIM(date_mise_en_service), '') IS NULL AND (annee_mise_en_service IS NULL OR annee_mise_en_service = CAST(substr(?2, 1, 4) AS INTEGER))",
                        rusqlite::params![id, date],
                    )
                    .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
                if n > 0 {
                    crate::db::log_acces(tx, "MODIFICATION", "appareil", Some(id), false);
                } else {
                    // Date de ce poste différente, ou année d'ici qui contredit la date du
                    // fichier : celle de ce poste est gardée, signalée.
                    let ici: Option<String> = tx
                        .query_row("SELECT date_mise_en_service FROM appareil WHERE id = ?1", [id], |r| r.get(0))
                        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
                    if crate::commands::controle_qualite::jour_saisi(ici.as_deref()).as_deref() != Some(date.as_str()) {
                        mises_en_service_non_reprises.insert(id, libelle_appareil_en_base(id)?);
                    }
                }
            }
            let en_base = appareil_en_base(tx, id)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            let meme = etablissement.is_some() && en_base.as_ref().is_some_and(|base| meme_appareil(&fichier, base));
            if meme && date_refusee {
                mises_en_service_non_reprises.insert(id, libelle_appareil_en_base(id)?);
            }
            if !meme {
                eprintln!("[import] appareil {} : un autre appareil porte cet id (ou appareil invalide), ses lignes liées ne sont pas importées", id);
                appareils_differents.insert(id);
                appareils_non_rattaches.push(
                    a["designation"].as_str().map(str::trim).filter(|d| !d.is_empty()).unwrap_or("(sans désignation)").to_string(),
                );
            }
        }
    }
    // Ligne liée à un appareil non rattaché : non importée, comptée.
    // Ligne liée à un appareil absent de la liste du fichier (fichier partiel ou modifié :
    // cet id peut désigner un autre appareil en base) : non importée, comptée à part.
    let appareils_du_fichier: std::collections::HashSet<i64> = payload.appareils.iter().filter_map(|a| a["id"].as_i64()).collect();
    let appareil_absent =
        |ligne: &serde_json::Value| ligne["appareil_id"].as_i64().is_some_and(|a| !appareils_du_fichier.contains(&a));
    let appareil_ignore = |ligne: &serde_json::Value| {
        appareil_absent(ligne) || ligne["appareil_id"].as_i64().is_some_and(|a| appareils_differents.contains(&a))
    };
    let mut lignes_non_importees = 0;
    let mut lignes_orphelines = 0;
    // Appareils du fichier dont les vérifications ou les contrôles dépassent les bornes : ces
    // lignes ne sont pas importées, l'appareil est signalé.
    let appareils_hors_limites: Vec<String> = payload
        .appareils
        .iter()
        .filter(|a| {
            let id = a["id"].as_i64();
            id.is_some() && (bornes.verifications.contains(&id) || bornes.controles.contains(&id))
        })
        .map(|a| a["designation"].as_str().map(str::trim).filter(|d| !d.is_empty()).unwrap_or("(sans désignation)").to_string())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    let fail = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    // Id d'une ligne du fichier : le sien s'il est libre dans la table, sinon un nouvel id
    // (`None`) : les ids sont propres à chaque poste, une ligne créée sur l'autre poste sous un
    // id déjà pris ici par une autre ligne n'est pas perdue.
    // Requête SQL constante par table (jamais construite à l'exécution).
    macro_rules! id_pris {
        ($table:literal) => {
            concat!("SELECT EXISTS(SELECT 1 FROM ", $table, " WHERE id = ?1)")
        };
    }
    let id_libre = |sql: &'static str, id: Option<i64>| -> Result<Option<i64>, String> {
        let Some(id) = id else { return Ok(None) };
        let pris: bool = tx.query_row(sql, [id], |r| r.get(0)).map_err(fail())?;
        Ok(if pris { None } else { Some(id) })
    };

    // Date AAAA-MM-JJ renseignée (blancs retirés), pour garder la plus récente.
    let date_fichier = |v: &serde_json::Value| crate::commands::controle_qualite::jour_saisi(v.as_str());
    // Date du fichier qui peut remplacer une date de la base : jour existant, jamais dans le
    // futur (une date invalide ou future ne prend jamais la place d'une date valide).
    let aujourd_hui_import = crate::commands::controle_qualite::aujourd_hui();
    let date_valide = |v: &serde_json::Value| {
        date_fichier(v).filter(|d| crate::validators::validate_date(d).is_ok() && d.as_str() <= aujourd_hui_import.as_str())
    };
    // Valeur facultative du fichier : `Some(None)` absente, `Some(Some(_))` valide, `None`
    // invalide (la ligne de la base n'est alors pas modifiée).
    let date_facultative = |v: &serde_json::Value| match date_fichier(v) {
        None => Some(None),
        Some(d) if crate::validators::validate_date(&d).is_ok() => Some(Some(d)),
        Some(_) => None,
    };
    let entier_facultatif = |v: &serde_json::Value, bornes: std::ops::RangeInclusive<i64>| {
        if v.is_null() { Some(None) } else { v.as_i64().filter(|n| bornes.contains(n)).map(Some) }
    };

    // Habilitations : une par travailleur. Celle du travailleur en base est complétée : pour
    // chaque date, la plus récente des deux postes (nouvelle formation, nouvelle visite
    // saisie sur l'autre poste) ; la visite médicale garde sa date de péremption et sa durée.
    for h in &payload.habilitations {
        if travailleur_ignore(h) {
            if travailleur_absent(h) {
                lignes_orphelines += 1;
            } else {
                lignes_travailleurs_non_importees += 1;
            }
            continue;
        }
        // Nouvelle habilitation : chaque date au format AAAA-MM-JJ (jour existant, année
        // plausible ; future permise comme la saisie, sauf l'inscription à une dosimétrie,
        // jamais dans le futur), péremption de la visite pas avant la
        // visite, durée de 1 à 120 mois ; une valeur invalide n'est pas reprise (laissée vide),
        // le travailleur est signalé.
        let mut invalide = false;
        let mut valeur_date = |v: &serde_json::Value| {
            date_facultative(v).unwrap_or_else(|| {
                invalide = true;
                None
            })
        };
        let mut dates_nouvelles = [
            valeur_date(&h["dosimetrie_passive_date"]),
            valeur_date(&h["dosimetrie_operationnelle_date"]),
            valeur_date(&h["formation_rp_travailleurs_date"]),
            valeur_date(&h["formation_rp_patients_date"]),
            valeur_date(&h["visite_medicale_date"]),
        ];
        let mut peremption_nouvelle = valeur_date(&h["visite_medicale_date_peremption"]);
        if let (Some(p), Some(v)) = (&peremption_nouvelle, &dates_nouvelles[4])
            && p < v
        {
            peremption_nouvelle = None;
            invalide = true;
        }
        let duree_nouvelle = entier_facultatif(&h["visite_medicale_duree_mois"], 1..=120).unwrap_or_else(|| {
            invalide = true;
            None
        });
        // Inscription aux dosimétries datée du futur : non reprise (laissée vide), signalée.
        for date in &mut dates_nouvelles[..2] {
            if date.as_deref().is_some_and(|d| d > aujourd_hui_import.as_str()) {
                *date = None;
                invalide = true;
            }
        }
        // Délais d'alerte personnalisés (H11) : repris avec une nouvelle habilitation ; absents
        // (sauvegarde antérieure) ou invalides : délai par défaut.
        let delais = crate::commands::import_delais::COLONNES_TRAVAILLEUR
            .map(|(col, _)| crate::commands::import_delais::delai_fichier(h, col).flatten());
        let rows = tx.execute(
            "INSERT OR IGNORE INTO habilitation \
             (id, travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date, \
              formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, \
              visite_medicale_date_peremption, visite_medicale_duree_mois, \
              delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            rusqlite::params![
                id_libre(id_pris!("habilitation"), h["id"].as_i64())?,
                h["travailleur_id"].as_i64(),
                dates_nouvelles[0],
                dates_nouvelles[1],
                dates_nouvelles[2],
                dates_nouvelles[3],
                dates_nouvelles[4],
                peremption_nouvelle,
                duree_nouvelle,
                delais[0],
                delais[1],
                delais[2],
            ],
        ).map_err(fail())?;
        if rows > 0 {
            crate::db::journaliser(tx, "CREATION", "habilitation", Some(tx.last_insert_rowid()), false).map_err(fail())?;
            habilitations_added += rows;
            if invalide {
                dates_non_reprises.insert(nom_travailleur(h));
            }
            continue;
        }
        // Dates de la base (jour), pour signaler une date du fichier différente non reprise.
        let dates_base: [Option<String>; 5] = tx
            .query_row(
                "SELECT visite_medicale_date, dosimetrie_passive_date, dosimetrie_operationnelle_date, \
                 formation_rp_travailleurs_date, formation_rp_patients_date FROM habilitation WHERE travailleur_id = ?1",
                [h["travailleur_id"].as_i64()],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
            )
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(Default::default()) } else { Err(e) })
            .map_err(fail())?;
        let jour_base = |d: &Option<String>| crate::commands::controle_qualite::jour_saisi(d.as_deref());
        // Date du fichier renseignée, différente de celle de la base, et refusée : signalée.
        let mut refusee = |v: &serde_json::Value, base: &Option<String>, acceptee: bool| {
            if !acceptee && date_fichier(v).is_some_and(|d| Some(d) != jour_base(base)) {
                dates_non_reprises.insert(nom_travailleur(h));
            }
        };
        // Requête SQL constante par colonne (jamais construite à l'exécution).
        macro_rules! plus_recente {
            ($col:literal) => {
                (
                    $col,
                    concat!(
                        "UPDATE habilitation SET ", $col, " = ?2, updated_at = datetime('now') WHERE travailleur_id = ?1 \
                         AND (NULLIF(TRIM(", $col, "), '') IS NULL OR substr(TRIM(", $col, "), 1, 10) < ?2)"
                    ),
                )
            };
        }
        // Dates d'inscription aux dosimétries (lot E) : définitives, reprises du fichier
        // seulement si la base n'en a pas (une date déjà enregistrée n'est jamais remplacée).
        macro_rules! si_absente {
            ($col:literal) => {
                (
                    $col,
                    concat!(
                        "UPDATE habilitation SET ", $col, " = ?2, updated_at = datetime('now') WHERE travailleur_id = ?1 \
                         AND NULLIF(TRIM(", $col, "), '') IS NULL"
                    ),
                )
            };
        }
        let mut modifiee = 0;
        // Nouvelle visite : date valide et passée, péremption (date valide, pas avant la
        // visite) et durée (1 à 120 mois, comme la saisie) valides ou absentes ; sinon la
        // visite de la base est gardée telle quelle.
        let visite_acceptee = if let (Some(visite), Some(peremption), Some(duree)) = (
            date_valide(&h["visite_medicale_date"]),
            date_facultative(&h["visite_medicale_date_peremption"]),
            entier_facultatif(&h["visite_medicale_duree_mois"], 1..=120),
        ) && peremption.as_deref().is_none_or(|p| p >= visite.as_str())
        {
            Some((visite, peremption, duree))
        } else {
            None
        };
        refusee(&h["visite_medicale_date"], &dates_base[0], visite_acceptee.is_some());
        if let Some((visite, peremption, duree)) = visite_acceptee {
            modifiee += tx.execute(
                "UPDATE habilitation SET visite_medicale_date = ?2, visite_medicale_date_peremption = ?3, \
                 visite_medicale_duree_mois = ?4, updated_at = datetime('now') WHERE travailleur_id = ?1 \
                 AND (NULLIF(TRIM(visite_medicale_date), '') IS NULL OR substr(TRIM(visite_medicale_date), 1, 10) < ?2)",
                rusqlite::params![h["travailleur_id"].as_i64(), visite, peremption, duree],
            ).map_err(fail())?;
        }
        for ((col, sql), base) in [
            si_absente!("dosimetrie_passive_date"),
            si_absente!("dosimetrie_operationnelle_date"),
            plus_recente!("formation_rp_travailleurs_date"),
            plus_recente!("formation_rp_patients_date"),
        ]
        .into_iter()
        .zip(&dates_base[1..])
        {
            // Inscription aux dosimétries : reprise seulement si la base n'en a pas ; une date
            // du fichier différente de celle de la base n'est jamais reprise (signalée).
            let definitive = col.starts_with("dosimetrie_");
            refusee(&h[col], base, date_valide(&h[col]).is_some() && (!definitive || jour_base(base).is_none()));
            if let Some(date) = date_valide(&h[col]) {
                modifiee += tx.execute(sql, rusqlite::params![h["travailleur_id"].as_i64(), date]).map_err(fail())?;
            }
        }
        // Habilitation déjà en base, seulement complétée : pas une habilitation ajoutée, une
        // habilitation mise à jour (signalée dans la fenêtre d'import).
        if modifiee > 0 {
            habilitations_mises_a_jour += 1;
            eprintln!("[import] habilitation du travailleur {:?} : dates manquantes ou plus récentes reprises du fichier", h["travailleur_id"].as_i64());
        }
    }

    // Vérifications : une vérification de la base (présente avant l'import) de même appareil,
    // type et jour de réalisation est la même (pas de copie au réimport) : son réalisé par,
    // son organisme et ses observations sont complétés s'ils manquent (ou remplacés par le
    // texte du fichier qui le prolonge). Chaque ligne de la base n'est reconnue qu'une fois,
    // quel que soit l'ordre du fichier :
    // 1. par la ligne de même horodatage de création (même appareil, quels que soient le
    //    type et le jour : la même fiche, exportée puis reprise par l'import), seulement si
    //    cet horodatage désigne une seule ligne de l'appareil de chaque côté (un ancien import
    //    a donné le même horodatage à toutes ses lignes : il ne prouve alors rien). Date
    //    corrigée sur un poste : aucun horodatage de modification ne dit laquelle est la
    //    bonne ; la plus ancienne des deux dates valides est retenue (l'échéance suivante
    //    n'est jamais repoussée par une faute de frappe, sur aucun des deux postes) ; type ou
    //    textes contradictoires : ceux de la base sont gardés (l'import ne change jamais le
    //    type, donc jamais l'échéance d'un autre type). Dans ces cas la vérification est
    //    signalée dans la fenêtre d'import (« Vérification(s) à vérifier ») ;
    // 2. sinon, seulement par une ligne du même jour dont les textes (réalisé par, organisme,
    //    observations) ne la contredisent pas (égaux, absents d'un côté, ou l'un prolonge
    //    l'autre), par un appariement de poids maximal : le plus de lignes reconnues, puis le
    //    plus de mêmes textes, puis le plus de mêmes ids (les ids sont propres à chaque poste :
    //    un indice, jamais une preuve) ; l'ordre du fichier ne change pas le résultat.
    // Deux vérifications le même jour (contrôle puis contre-contrôle) restent deux lignes, et
    // les notes de l'une ne complètent jamais l'autre. Sinon importée, sous son id s'il est
    // libre, sinon sous un nouvel id, avec son horodatage de création.
    // Vérifications d'un appareil absent, non rattaché, ou hors limites (signalé) : non importées.
    let hors_limites = |v: &serde_json::Value| bornes.verifications.contains(&v["appareil_id"].as_i64());
    let verification_ignoree = |v: &serde_json::Value| appareil_ignore(v) || hors_limites(v);
    type TextesVerification = [Option<String>; 3];
    type LigneVerification = (i64, Option<String>, TextesVerification);
    // Observations comparées sans les notes d'import (propres à chaque poste).
    let textes_verification = |realise_par: Option<&str>, organisme: Option<&str>, observations: Option<&str>| -> TextesVerification {
        let corps = separer_notes(observations).0;
        [realise_par, organisme, corps.as_deref()]
            .map(|t| t.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()).filter(|t| !t.is_empty()))
    };
    let compatibles = |a: &TextesVerification, b: &TextesVerification| {
        a.iter().zip(b).all(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => x == y || suite_de(x, y) || suite_de(y, x),
            _ => true,
        })
    };
    let textes_fichier = |v: &serde_json::Value| textes_verification(v["realise_par"].as_str(), v["organisme"].as_str(), v["observations"].as_str());
    // Lignes de la base (présentes avant l'import), lues une seule fois (mémoire et temps
    // linéaires, quelle que soit la taille des groupes) : par appareil, type et jour de
    // réalisation (candidates de l'appariement par les textes ; jour comme en SQL,
    // `substr(TRIM(date_realisation), 1, 10)`), et par appareil et horodatage de création,
    // tout type et tout jour confondus (un type corrigé sur un poste reste la même
    // vérification : type de la base gardé, signalée).
    type CleJour = (Option<i64>, Option<String>, Option<String>);
    let mut verifications_par_jour: std::collections::HashMap<CleJour, Vec<LigneVerification>> = std::collections::HashMap::new();
    let mut verifications_par_horodatage: std::collections::HashMap<(Option<i64>, String), Vec<LigneVerification>> =
        std::collections::HashMap::new();
    {
        #[allow(clippy::type_complexity)]
        let lignes: Vec<(i64, Option<i64>, Option<String>, Option<String>, [Option<String>; 3], Option<String>)> = tx
            .prepare(
                "SELECT id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at \
                 FROM verification_technique ORDER BY id",
            )
            .and_then(|mut st| {
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, [r.get(4)?, r.get(5)?, r.get(6)?], r.get(7)?)))?
                    .collect()
            })
            .map_err(fail())?;
        for (id, appareil, type_, date, [realise_par, organisme, observations], creee) in lignes {
            let ligne: LigneVerification = (
                id,
                crate::commands::controle_qualite::jour_saisi(date.as_deref()),
                textes_verification(realise_par.as_deref(), organisme.as_deref(), observations.as_deref()),
            );
            let jour_sql = date.as_deref().map(|d| d.trim_matches(' ').chars().take(10).collect::<String>());
            if let Some(creee) = creee {
                verifications_par_horodatage.entry((appareil, creee)).or_default().push(ligne.clone());
            }
            verifications_par_jour.entry((appareil, type_, jour_sql)).or_default().push(ligne);
        }
    }
    let cles_jour: Vec<Option<CleJour>> = payload
        .verifications
        .iter()
        .map(|v| {
            (!verification_ignoree(v))
                .then(|| (v["appareil_id"].as_i64(), v["type_"].as_str().map(str::to_string), date_fichier(&v["date_realisation"])))
        })
        .collect();
    let candidats_de =
        |i: usize| cles_jour[i].as_ref().and_then(|c| verifications_par_jour.get(c)).map_or(&[][..], Vec::as_slice);
    let memes_horodatages_de = |i: usize| {
        let v = &payload.verifications[i];
        if verification_ignoree(v) {
            return &[][..];
        }
        horodatage(&v["created_at"])
            .and_then(|creee| verifications_par_horodatage.get(&(v["appareil_id"].as_i64(), creee)))
            .map_or(&[][..], Vec::as_slice)
    };
    let mut verification_reconnue: Vec<Option<i64>> = vec![None; payload.verifications.len()];
    // Jour de référence des dates futures : celui de l'analyse (comme les autres lignes importées).
    let aujourd_hui_verifications = jour.to_string();
    // Lignes reconnues par leur horodatage dont la date ou les textes diffèrent : signalées.
    let mut verifications_divergentes = std::collections::BTreeSet::new();
    let cle_horodatage = |v: &serde_json::Value| (v["appareil_id"].as_i64(), horodatage(&v["created_at"]));
    let mut horodatages_fichier: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    for v in payload.verifications.iter().filter(|v| !verification_ignoree(v)) {
        *horodatages_fichier.entry(cle_horodatage(v)).or_default() += 1;
    }
    for (i, v) in payload.verifications.iter().enumerate() {
        let [(id, date, _)] = memes_horodatages_de(i) else { continue };
        if horodatages_fichier.get(&cle_horodatage(v)) == Some(&1) {
            verification_reconnue[i] = Some(*id);
            let type_base: Option<String> =
                tx.query_row("SELECT type FROM verification_technique WHERE id = ?1", [id], |r| r.get(0)).map_err(fail())?;
            // Textes contradictoires : signalés plus bas, seulement si l'import change la ligne
            // (ou n'a pas pu y noter les textes du fichier).
            if *date != date_fichier(&v["date_realisation"]) || type_base.as_deref() != v["type_"].as_str() {
                verifications_divergentes.insert(*id);
            }
        }
    }
    let reconnues_par_horodatage: std::collections::HashSet<i64> = verification_reconnue.iter().flatten().copied().collect();
    // Autres lignes : par appareil, type et jour, appariement de poids maximal parmi les
    // lignes compatibles (le plus de lignes reconnues, puis de mêmes textes, puis de mêmes
    // ids). Lignes du fichier triées par id, lignes de la base par id : déterministe, quel
    // que soit l'ordre du fichier.
    let mut groupes: std::collections::BTreeMap<_, Vec<usize>> = std::collections::BTreeMap::new();
    for (i, v) in payload.verifications.iter().enumerate() {
        if verification_reconnue[i].is_none() && !candidats_de(i).is_empty() {
            let cle = (v["appareil_id"].as_i64(), v["type_"].as_str().map(str::to_string), date_fichier(&v["date_realisation"]));
            groupes.entry(cle).or_default().push(i);
        }
    }
    for mut lignes in groupes.into_values() {
        // Lignes sans id (ou de même id) : triées par leur contenu, jamais par leur rang.
        lignes.sort_by_key(|&i| {
            let v = &payload.verifications[i];
            let texte = |c: &str| v[c].as_str().map(str::to_string);
            (v["id"].as_i64(), textes_fichier(v), texte("realise_par"), texte("organisme"), texte("observations"), texte("created_at"), i)
        });
        let base: Vec<&LigneVerification> =
            candidats_de(lignes[0]).iter().filter(|(id, _, _)| !reconnues_par_horodatage.contains(id)).collect();
        let scores: Vec<Vec<Option<(bool, bool)>>> = lignes
            .iter()
            .map(|&i| {
                let v = &payload.verifications[i];
                let fichier = textes_fichier(v);
                base.iter()
                    .map(|(id, _, b)| compatibles(b, &fichier).then(|| (*b == fichier, Some(*id) == v["id"].as_i64())))
                    .collect()
            })
            .collect();
        for (k, j) in apparier_au_mieux(&scores) {
            verification_reconnue[lignes[k]] = Some(base[j].0);
        }
    }
    // Textes de la base complétés par ceux du fichier (textes compatibles) : champ vide en base :
    // texte du fichier ; texte du fichier qui prolonge celui de la base (note complétée sur
    // l'autre poste) : texte du fichier ; sinon celui de la base. Observations : comparées et
    // complétées sans les notes d'import (celles de ce poste gardées, celles du fichier jamais
    // recopiées).
    let completer = |b: Option<&str>, f: Option<&str>| -> Option<String> {
        let f = f.map(str::trim).filter(|t| !t.is_empty())?;
        // Blancs réduits comme pour l'appariement : un retour à la ligne en base ne
        // fait pas perdre la suite saisie sur l'autre poste.
        let blancs = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        match b.map(str::trim).filter(|t| !t.is_empty()) {
            None => Some(f.to_string()),
            Some(b) if blancs(f).chars().count() > blancs(b).chars().count() && suite_de(&blancs(f), &blancs(b)) => Some(f.to_string()),
            Some(_) => None,
        }
    };
    // Renvoie aussi `false` quand les observations complétées (texte du fichier suivi des notes
    // de ce poste) dépasseraient la longueur permise à la saisie : observations de ce poste
    // gardées telles quelles, vérification à signaler (jamais rien de tronqué ni de perdu).
    let fusionner = |base: &[Option<String>; 3], v: &serde_json::Value| -> ([Option<String>; 3], bool) {
        let [realise_par, organisme, observations] = base.clone();
        let realise_par = completer(realise_par.as_deref(), v["realise_par"].as_str()).or(realise_par);
        let organisme = completer(organisme.as_deref(), v["organisme"].as_str()).or(organisme);
        let (corps, notes) = separer_notes(observations.as_deref());
        let (observations, entiere) = match completer(corps.as_deref(), separer_notes(v["observations"].as_str()).0.as_deref()) {
            Some(c) => match joindre_notes(Some(c), &notes) {
                Some(o) if o.chars().count() > OBSERVATIONS_MAX => (observations, false),
                o => (o, true),
            },
            None => (observations, true),
        };
        ([realise_par, organisme, observations], entiere)
    };
    // Vérification du fichier → vérification de ce poste (grilles et documents du lot H).
    let mut correspondances_verifications: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for (i, v) in payload.verifications.iter().enumerate() {
        if verification_ignoree(v) {
            if appareil_absent(v) {
                lignes_orphelines += 1;
            } else if !hors_limites(v) {
                lignes_non_importees += 1;
            }
            continue;
        }
        if let Some(id) = verification_reconnue[i] {
            if let Some(f) = v["id"].as_i64() {
                correspondances_verifications.entry(f).or_insert(id);
            }
            // Champ vide en base : texte du fichier ; texte du fichier qui prolonge celui de la
            // base (note complétée sur l'autre poste) : texte du fichier ; sinon celui de la base.
            // Textes contradictoires (même horodatage) : ceux de la base gardés, ceux du fichier
            // ajoutés à la suite des observations (une seule fois ; vérification signalée).
            let (base, date_base, appareil_base, type_base): ([Option<String>; 3], Option<String>, i64, String) = tx
                .query_row(
                    "SELECT realise_par, organisme, observations, date_realisation, appareil_id, type FROM verification_technique WHERE id = ?1",
                    [id],
                    |r| Ok(([r.get(0)?, r.get(1)?, r.get(2)?], r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .map_err(fail())?;
            // Date corrigée sur un poste (même horodatage) : la plus ancienne des dates valides
            // (jour existant, jamais dans le futur) ; une date invalide du fichier ne remplace
            // jamais celle de la base.
            let valide = |d: &Option<String>| {
                d.as_deref().is_some_and(|d| crate::validators::validate_date(d).is_ok() && d <= aujourd_hui_verifications.as_str())
            };
            let (jour_fichier, jour_base) =
                (date_fichier(&v["date_realisation"]), crate::commands::controle_qualite::jour_saisi(date_base.as_deref()));
            let mut date = if valide(&jour_fichier) && (!valide(&jour_base) || jour_fichier < jour_base) { jour_fichier } else { date_base.clone() };
            // Une seule VT interne par appareil et par jour : jamais déplacée sur un jour déjà pris.
            if let Some(jour) = date.as_deref().filter(|_| type_base == "annuelle_interne")
                && vt_interne_du_jour(tx, appareil_base, jour, Some(id)).map_err(fail())?.is_some()
            {
                date = date_base.clone();
            }
            let contradictoires = !compatibles(
                &textes_verification(base[0].as_deref(), base[1].as_deref(), base[2].as_deref()),
                &textes_fichier(v),
            );
            let textes = if !textes_fichier_saisissables(v) {
                // Textes du fichier refusés à la saisie (trop longs, caractères de contrôle) :
                // jamais recopiés, ceux de la base gardés, vérification signalée.
                verifications_divergentes.insert(id);
                base.clone()
            } else if contradictoires {
                let [realise_par, organisme, observations] = base.clone();
                let (observations, entiere) = match note_autre_saisie(v) {
                    Some(n) => ajouter_note(observations.as_deref(), &n),
                    None => (observations, true),
                };
                // Signalée si la note vient d'être ajoutée ou n'a pas pu l'être ; déjà notée lors
                // d'un échange précédent : rien de nouveau à vérifier.
                if !entiere || observations != base[2] {
                    verifications_divergentes.insert(id);
                }
                [realise_par, organisme, observations]
            } else {
                let (textes, entiere) = fusionner(&base, v);
                if !entiere {
                    verifications_divergentes.insert(id);
                }
                textes
            };
            if textes != base || date != date_base {
                let [realise_par, organisme, observations] = textes;
                tx.execute(
                    "UPDATE verification_technique SET realise_par = ?2, organisme = ?3, observations = ?4, date_realisation = ?5 WHERE id = ?1",
                    rusqlite::params![id, realise_par, organisme, observations, date],
                )
                .map_err(fail())?;
                crate::db::journaliser(tx, "MODIFICATION", "verification_technique", Some(id), false).map_err(fail())?;
            }
            continue;
        }
        // Une seule VT interne par appareil et par jour (comme à la saisie) : une VT interne du
        // fichier tombant sur un jour déjà pris est rattachée à celle de ce poste (textes
        // compatibles : complétés ; contradictoires : ceux de ce poste gardés, ceux du fichier
        // ajoutés aux observations, signalée ; sa grille passe par l'étape des conflits).
        if v["type_"].as_str() == Some("annuelle_interne")
            && let (Some(appareil), Some(jour)) = (v["appareil_id"].as_i64(), date_fichier(&v["date_realisation"]))
            && let Some(existante) = vt_interne_du_jour(tx, appareil, &jour, None).map_err(fail())?
        {
            if let Some(f) = v["id"].as_i64() {
                correspondances_verifications.entry(f).or_insert(existante);
            }
            let base: [Option<String>; 3] = tx
                .query_row(
                    "SELECT realise_par, organisme, observations FROM verification_technique WHERE id = ?1",
                    [existante],
                    |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]),
                )
                .map_err(fail())?;
            // Textes compatibles : complétés comme pour une vérification reconnue. Textes
            // contradictoires : ceux de ce poste gardés, ceux du fichier ajoutés à la suite des
            // observations (rien n'est perdu ; une seule fois, même si le fichier est réimporté).
            let textes = if !textes_fichier_saisissables(v) {
                verifications_divergentes.insert(existante);
                base.clone()
            } else if compatibles(&textes_verification(base[0].as_deref(), base[1].as_deref(), base[2].as_deref()), &textes_fichier(v)) {
                let (textes, entiere) = fusionner(&base, v);
                if !entiere {
                    verifications_divergentes.insert(existante);
                }
                textes
            } else {
                let [realise_par, organisme, observations] = base.clone();
                let (observations, entiere) = match note_autre_saisie(v) {
                    Some(n) => ajouter_note(observations.as_deref(), &n),
                    None => (observations, true),
                };
                if !entiere || observations != base[2] {
                    verifications_divergentes.insert(existante);
                }
                [realise_par, organisme, observations]
            };
            if textes != base {
                tx.execute(
                    "UPDATE verification_technique SET realise_par = ?2, organisme = ?3, observations = ?4 WHERE id = ?1",
                    rusqlite::params![existante, textes[0], textes[1], textes[2]],
                )
                .map_err(fail())?;
                crate::db::journaliser(tx, "MODIFICATION", "verification_technique", Some(existante), false).map_err(fail())?;
            }
            continue;
        }
        // Nouvelle vérification : mêmes règles qu'à la saisie (type connu, date existante et
        // jamais dans le futur, textes bornés). Sinon non importée, comptée : une date fabriquée
        // dans le futur fausserait l'échéance et clôturerait les éléments « À réaliser ».
        // Notes d'import de l'autre poste jamais recopiées (propres à chaque poste).
        let observations_saisies = separer_notes(v["observations"].as_str()).0;
        let Ok(saisie) = crate::commands::verification::verifier_saisie(
            v["type_"].as_str().unwrap_or(""),
            v["date_realisation"].as_str().unwrap_or(""),
            v["realise_par"].as_str(),
            v["organisme"].as_str(),
            observations_saisies.as_deref(),
            &aujourd_hui_verifications,
        ) else {
            lignes_non_importees += 1;
            continue;
        };
        let rows = tx.execute(
            "INSERT OR IGNORE INTO verification_technique \
             (id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,COALESCE(?8, datetime('now')))",
            rusqlite::params![
                id_libre(id_pris!("verification_technique"), v["id"].as_i64())?,
                v["appareil_id"].as_i64(),
                v["type_"].as_str(),
                saisie.date_realisation,
                saisie.realise_par,
                saisie.organisme,
                saisie.observations,
                horodatage(&v["created_at"]),
            ],
        ).map_err(fail())?;
        verifications_added += rows;
        if rows == 1 {
            // Id lu avant d'écrire le journal (qui change le dernier id inséré).
            let nouvel = tx.last_insert_rowid();
            crate::db::journaliser(tx, "CREATION", "verification_technique", Some(nouvel), false).map_err(fail())?;
            if let Some(f) = v["id"].as_i64() {
                correspondances_verifications.entry(f).or_insert(nouvel);
            }
        }
    }

    // Contrôles qualité
    // Contrôles d'un appareil absent de la liste du fichier, non rattaché ou hors limites
    // (signalé) : non importés.
    let appareils_cq_ignores: std::collections::HashSet<i64> = appareils_differents
        .iter()
        .copied()
        .chain(payload.controles_qualite.iter().filter(|c| appareil_absent(c)).filter_map(|c| c["appareil_id"].as_i64()))
        .chain(bornes.controles.iter().flatten().copied())
        .collect();
    let bilan_cq = importer_controles_qualite(tx, &payload.controles_qualite, &appareils_cq_ignores)?;
    controles_added += bilan_cq.ajoutes;
    for c in &payload.controles_qualite {
        if appareil_absent(c) {
            lignes_orphelines += 1;
        } else if !bornes.controles.contains(&c["appareil_id"].as_i64()) && appareil_ignore(c) {
            lignes_non_importees += 1;
        }
    }

    // Travailleurs appareils (une affectation par travailleur et appareil).
    for ta in &payload.travailleurs_appareils {
        if appareil_ignore(ta) {
            if appareil_absent(ta) {
                lignes_orphelines += 1;
            } else {
                lignes_non_importees += 1;
            }
            continue;
        }
        if travailleur_ignore(ta) {
            if travailleur_absent(ta) {
                lignes_orphelines += 1;
            } else {
                lignes_travailleurs_non_importees += 1;
            }
            continue;
        }
        // Lot T : jamais d'affectation entre deux établissements (fichier modifié).
        if !lien_meme_etablissement(tx, ta).map_err(fail())? {
            lignes_non_importees += 1;
            continue;
        }
        let rows = tx.execute(
            "INSERT OR IGNORE INTO travailleur_appareil \
             (id, travailleur_id, appareil_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                id_libre(id_pris!("travailleur_appareil"), ta["id"].as_i64())?,
                ta["travailleur_id"].as_i64(),
                ta["appareil_id"].as_i64(),
            ],
        ).map_err(fail())?;
        if rows == 1 {
            // Comme une affectation saisie (formation.rs).
            let nouvel = tx.last_insert_rowid();
            crate::db::journaliser(tx, "CREATION", "travailleur_appareil", Some(nouvel), false).map_err(fail())?;
        }
    }

    // Formations aux appareils (lot G) : une date par travailleur et appareil ; couple absent de
    // ce poste : ajoutée ; même date : ignorée ; date différente : celle du fichier seulement si
    // choisie à l'étape des conflits. Jamais d'affectation créée (importées ci-dessus). Une seule
    // formation du fichier par couple (la première valide), comme l'analyse des conflits.
    let mut formations_added = 0;
    let mut formations_remplacees = 0;
    let mut formations_non_importees = 0;
    let mut couples_traites = std::collections::HashSet::new();
    for l in &payload.formations_appareils {
        if appareil_ignore(l) {
            if appareil_absent(l) {
                lignes_orphelines += 1;
            } else {
                lignes_non_importees += 1;
            }
            continue;
        }
        if travailleur_ignore(l) {
            if travailleur_absent(l) {
                lignes_orphelines += 1;
            } else {
                lignes_travailleurs_non_importees += 1;
            }
            continue;
        }
        let Some(f) = crate::commands::formation::formation_fichier(l, jour) else {
            formations_non_importees += 1;
            continue;
        };
        // Lot T : jamais de formation entre deux établissements (fichier modifié).
        if !crate::commands::travailleur_appareil::meme_etablissement(tx, f.travailleur_id, f.appareil_id).map_err(fail())? {
            formations_non_importees += 1;
            continue;
        }
        if !couples_traites.insert((f.travailleur_id, f.appareil_id)) {
            formations_non_importees += 1;
            continue;
        }
        let cle = crate::commands::formation::cle(f.travailleur_id, f.appareil_id);
        let remplacer = choix_formations.formations_importees.contains(&cle) && conflits_formations.iter().any(|c| c.cle == cle);
        match crate::commands::formation::importer_formation(tx, &f, remplacer).map_err(fail())? {
            crate::commands::formation::ImportFormation::Ajoutee => formations_added += 1,
            crate::commands::formation::ImportFormation::Remplacee => formations_remplacees += 1,
            _ => {}
        }
    }

    // Délais d'alerte (H11) : délais par défaut absents de ce poste ou choisis à l'étape des
    // conflits, délais personnalisés absents de ce poste (après les habilitations).
    let delais_modifies =
        crate::commands::import_delais::appliquer(tx, payload, etablissements_base, etablissement_absent, &conflits_delais, choix_delais)?;
    // Lot T : un établissement créé par l'import reçoit le modèle pour les délais absents du fichier.
    // Seulement les établissements choisis (`garde_import`) : les autres ont été complétés à
    // l'ouverture de la base.
    garde.completer_delais().map_err(fail())?;
    // Lot T : même borne que la création d'un établissement, base comprise (rien n'est écrit :
    // la transaction est annulée).
    let total: i64 = tx.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).map_err(fail())?;
    if total as usize > MAX_ETABLISSEMENTS {
        return Err(TROP_D_ETABLISSEMENTS_APRES_IMPORT.to_string());
    }

    // Évaluations des compétences (lot F) : clé (travailleur, date) ; absente : ajoutée ;
    // identique : ignorée ; différente : version du fichier seulement si choisie à l'étape des
    // conflits. Une évaluation invalide n'est pas importée.
    let mut evaluations_added = 0;
    let mut evaluations_remplacees = 0;
    let mut evaluations_non_importees = 0;
    // Une seule évaluation du fichier par (travailleur, date), la première, comme l'analyse
    // des conflits : une suivante ne remplace pas la version choisie à l'étape des conflits.
    let mut cles_traitees: std::collections::HashSet<String> = std::collections::HashSet::new();
    for e in &payload.evaluations {
        if travailleur_ignore(e) {
            if travailleur_absent(e) {
                lignes_orphelines += 1;
            } else {
                lignes_travailleurs_non_importees += 1;
            }
            continue;
        }
        let (Some(travailleur_id), Some(f)) =
            (e["travailleur_id"].as_i64(), crate::commands::evaluation::evaluation_fichier(e, jour))
        else {
            evaluations_non_importees += 1;
            continue;
        };
        let cle = crate::commands::evaluation::cle_fichier(travailleur_id, &f);
        if !cles_traitees.insert(cle.clone()) {
            evaluations_non_importees += 1;
            continue;
        }
        let remplacer = choix_evaluations.evaluations_importees.contains(&cle) && conflits_evaluations.iter().any(|c| c.cle == cle);
        match crate::commands::evaluation::importer_evaluation(tx, travailleur_id, &f, horodatage(&e["created_at"]).as_deref(), remplacer)
            .map_err(fail())?
        {
            crate::commands::evaluation::ImportEvaluation::Ajoutee => evaluations_added += 1,
            crate::commands::evaluation::ImportEvaluation::Remplacee => evaluations_remplacees += 1,
            _ => {}
        }
    }

    // Lot H : pannes, maintenances préventives, grilles, puis documents joints.
    let appareil_rattache = |id: i64| appareils_du_fichier.contains(&id) && !appareils_differents.contains(&id);
    let bilan_maintenances = crate::commands::import_maintenance::importer(
        tx,
        payload,
        jour,
        &appareil_rattache,
        &correspondances_verifications,
        choix_maintenances,
    )?;
    let (documents_a_ecrire, documents_non_importes, _documents_deja_presents) = crate::commands::import_maintenance::importer_documents(
        tx,
        payload,
        &crate::commands::import_maintenance::Correspondances {
            etablissements: etablissements_base,
            etablissements_fichier: &ids_etablissements_fichier,
            travailleurs: &travailleurs_rattaches,
            appareil_ok: &appareil_rattache,
            controles: &bilan_cq.correspondances,
            verifications: &correspondances_verifications,
            pannes: &bilan_maintenances.pannes,
            preventives: &bilan_maintenances.preventives,
        },
    )?;

    // Vérifications à signaler : textes divergents, ou note du « Réalisé par » remplacé par une
    // grille importée qui n'a pas pu être gardée en entier.
    verifications_divergentes.extend(bilan_maintenances.verifications_a_verifier.iter().copied());
    let mut verifications_a_verifier = Vec::new();
    for id in &verifications_divergentes {
        verifications_a_verifier.push(
            tx.query_row(
                concat!(
                    "SELECT ",
                    libelle_appareil!(),
                    ", v.type, v.date_realisation \
                     FROM verification_technique v LEFT JOIN appareil a ON a.id = v.appareil_id WHERE v.id = ?1"
                ),
                [id],
                |r| {
                    let (designation, type_, date): (String, String, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?);
                    let type_ = match type_.as_str() {
                        "annuelle_interne" => "vérification annuelle interne",
                        "triennale_externe" => "vérification triennale externe",
                        _ => "vérification",
                    };
                    let jour = crate::commands::controle_qualite::jour_saisi(date.as_deref()).unwrap_or_default();
                    Ok(format!("{} — {} — {}", designation, type_, jj_mm_aaaa(&jour)))
                },
            )
            .map_err(fail())?,
        );
    }
    // Une entrée par vérification, même si deux libellés sont identiques.
    verifications_a_verifier.sort();

    Ok(ImportResultExtended {
        travailleurs_added,
        appareils_added,
        habilitations_added,
        habilitations_mises_a_jour,
        etablissements_added: bilan_etablissements.ajoutes,
        etablissement_champs_modifies: bilan_etablissements.champs_modifies,
        verifications_added,
        controles_added,
        appareils_non_rattaches,
        appareils_numero_serie_en_double,
        lignes_non_importees,
        externes_planifies_en_double: bilan_cq.externes_planifies_en_double,
        controles_a_verifier: bilan_cq.controles_a_verifier,
        verifications_a_verifier,
        travailleurs_non_rattaches,
        lignes_travailleurs_non_importees,
        lignes_orphelines,
        appareils_hors_limites,
        dates_non_reprises: dates_non_reprises.into_iter().collect(),
        numeros_dosimetrie_non_repris: numeros_dosimetrie_non_repris.into_iter().collect(),
        mises_en_service_non_reprises: {
            let mut libelles: Vec<String> = mises_en_service_non_reprises.into_values().collect();
            libelles.sort();
            libelles
        },
        evaluations_added,
        evaluations_remplacees,
        evaluations_non_importees,
        delais_modifies,
        formations_added,
        formations_remplacees,
        formations_non_importees,
        pannes_added: bilan_maintenances.pannes_ajoutees,
        preventives_added: bilan_maintenances.preventives_ajoutees,
        grilles_vt_interne_added: bilan_maintenances.grilles_ajoutees,
        maintenances_remplacees: bilan_maintenances.remplacees,
        maintenances_non_importees: bilan_maintenances.non_importees,
        grilles_non_rattachees: bilan_maintenances.grilles_non_rattachees,
        documents_added: documents_a_ecrire.len(),
        documents_non_importes,
        documents_a_ecrire,
    })
}

/// VT interne de ce poste pour cet appareil à ce jour (`exclure` : la vérification elle-même).
fn vt_interne_du_jour(conn: &rusqlite::Connection, appareil_id: i64, jour: &str, exclure: Option<i64>) -> rusqlite::Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT id FROM verification_technique WHERE appareil_id = ?1 AND type = 'annuelle_interne' AND substr(trim(date_realisation), 1, 10) = ?2 AND id <> ?3 ORDER BY id LIMIT 1",
        rusqlite::params![appareil_id, jour, exclure.unwrap_or(-1)],
        |r| r.get(0),
    )
    .optional()
}

/// Début des notes ajoutées aux observations par l'import (textes contradictoires d'une
/// vérification de l'autre poste).
const NOTE_AUTRE_SAISIE: &str = "Autre saisie de cette vérification (import d'une sauvegarde)";
/// Début de la note gardant l'ancien « Réalisé par » d'une vérification à laquelle un import
/// a rattaché une grille (import_maintenance).
pub(crate) const NOTE_ANCIEN_REALISE_PAR: &str = "Réalisé par (saisi sur ce poste avant l'import de la grille)";
/// Longueur maximale des observations d'une vérification (comme à la saisie).
pub(crate) const OBSERVATIONS_MAX: usize = 2000;

/// Textes d'une vérification du fichier acceptés à la saisie (mêmes bornes que
/// `verification::verifier_saisie` : 200 / 200 / 2000 caractères, sans caractère de contrôle ;
/// observations sans les notes d'import). Sinon jamais recopiés dans une vérification de ce poste.
fn textes_fichier_saisissables(v: &serde_json::Value) -> bool {
    use crate::validators::texte_saisi;
    let observations = separer_notes(v["observations"].as_str()).0;
    texte_saisi("", v["realise_par"].as_str(), 200, false).is_ok()
        && texte_saisi("", v["organisme"].as_str(), 200, false).is_ok()
        && texte_saisi("", observations.as_deref(), OBSERVATIONS_MAX, false).is_ok()
}

/// Texte sur une seule ligne, blancs réduits.
fn sur_une_ligne(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ligne d'observations écrite par un import sur ce poste.
fn est_note_import(ligne: &str) -> bool {
    let l = ligne.trim_start();
    l.starts_with(NOTE_AUTRE_SAISIE) || l.starts_with(NOTE_ANCIEN_REALISE_PAR)
}

/// Observations séparées en (texte saisi, notes d'import). Les notes d'import sont propres à
/// chaque poste : jamais comparées ni recopiées d'un poste à l'autre (une note retirée ne
/// revient pas, une contradiction réglée sur les deux postes n'est plus signalée).
pub(crate) fn separer_notes(observations: Option<&str>) -> (Option<String>, Vec<String>) {
    let (notes, corps): (Vec<&str>, Vec<&str>) = observations.unwrap_or("").lines().partition(|l| est_note_import(l));
    let corps = corps.join("\n").trim().to_string();
    ((!corps.is_empty()).then_some(corps), notes.into_iter().map(|l| l.trim().to_string()).collect())
}

/// Texte saisi suivi des notes d'import (inverse de [`separer_notes`]).
fn joindre_notes(corps: Option<String>, notes: &[String]) -> Option<String> {
    let parties: Vec<String> = corps.into_iter().chain(notes.iter().cloned()).collect();
    (!parties.is_empty()).then(|| parties.join("\n\n"))
}

/// Textes d'une VT interne du fichier qui contredisent ceux de ce poste : ajoutés aux
/// observations de ce poste, pour que rien ne soit perdu. Les notes d'import du fichier (propres
/// à l'autre poste) n'en font pas partie : échanger les sauvegardes dans les deux sens ne fait
/// jamais grossir les observations. Une seule ligne.
fn note_autre_saisie(v: &serde_json::Value) -> Option<String> {
    let champs: Vec<String> = [
        ("Réalisé par", v["realise_par"].as_str().map(str::to_string)),
        ("Organisme", v["organisme"].as_str().map(str::to_string)),
        ("Observations", separer_notes(v["observations"].as_str()).0),
    ]
    .into_iter()
    .filter_map(|(libelle, t)| Some(sur_une_ligne(&t?)).filter(|t| !t.is_empty()).map(|t| format!("{libelle} : {t}")))
    .collect();
    (!champs.is_empty()).then(|| format!("{NOTE_AUTRE_SAISIE} — {}", champs.join(" — ")))
}

/// Ajoute `note` (une ligne) à la suite des observations, une seule fois (réimport du même
/// fichier : inchangées), sans jamais dépasser la longueur permise à la saisie : une note qui
/// ne tient pas n'est pas ajoutée (jamais tronquée). Renvoie les observations et `false` si la
/// note n'a pas pu être ajoutée (vérification à signaler).
pub(crate) fn ajouter_note(observations: Option<&str>, note: &str) -> (Option<String>, bool) {
    let note = sur_une_ligne(note);
    let base = observations.filter(|o| !o.trim().is_empty());
    if let Some(o) = base
        && o.lines().any(|l| sur_une_ligne(l) == note)
    {
        return (Some(o.to_string()), true);
    }
    let (prefixe, sep) = match base {
        Some(o) => (o.trim_end().to_string(), "\n\n"),
        None => (String::new(), ""),
    };
    if prefixe.chars().count() + sep.chars().count() + note.chars().count() <= OBSERVATIONS_MAX {
        (Some(format!("{prefixe}{sep}{note}")), true)
    } else {
        (base.map(str::to_string), false)
    }
}

/// Date de mise en service d'un appareil du fichier (lot H) : jour valide, jamais dans le
/// futur ni avant 1950 ; sinon ignorée.
fn mise_en_service_fichier(a: &serde_json::Value, jour: &str) -> Option<String> {
    let d = crate::commands::controle_qualite::jour_saisi(a["date_mise_en_service"].as_str())?;
    crate::validators::required_past_date("", &d, jour).ok()
}

/// Appareil de la base portant cet id, avec les champs comparés par `meme_appareil`
/// (établissement sous la clé `etablissement`).
fn appareil_en_base(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<Option<serde_json::Value>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT a.designation, a.marque, a.modele, a.numero_serie, a.etablissement_id, a.lieu_utilisation, a.annee_mise_en_service, a.created_at \
         FROM appareil a WHERE a.id = ?1",
        [id],
        |r| {
            Ok(json!({
                "designation": r.get::<_, Option<String>>(0)?,
                "marque": r.get::<_, Option<String>>(1)?,
                "modele": r.get::<_, Option<String>>(2)?,
                "numero_serie": r.get::<_, Option<String>>(3)?,
                "etablissement": r.get::<_, Option<i64>>(4)?,
                "lieu_utilisation": r.get::<_, Option<String>>(5)?,
                "annee_mise_en_service": r.get::<_, Option<i64>>(6)?,
                "created_at": r.get::<_, Option<String>>(7)?,
            }))
        },
    )
    .optional()
}

/// Appareils du fichier déjà en base sous le même id et reconnus (`meme_appareil`), sans rien
/// écrire : établissement du fichier apparié comme à l'import
/// (`import_etablissement::apparier_etablissements`). Sert à l'analyse des conflits des
/// formations (`formation::analyser`), avant l'import puis au début de l'import.
pub(crate) fn appareils_reconnus_en_base(
    conn: &rusqlite::Connection,
    payload: &ExportPayload,
) -> Result<std::collections::HashSet<i64>, String> {
    let fail = crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let etablissements = EtablissementsImport::apparier(conn, payload)?;
    let mut reconnus = std::collections::HashSet::new();
    for a in &payload.appareils {
        let Some(id) = a["id"].as_i64() else { continue };
        let Some(base) = appareil_en_base(conn, id).map_err(&fail)? else { continue };
        let mut fichier = a.clone();
        let etablissement = etablissements.pour_reconnaitre(a);
        fichier["etablissement"] = json!(etablissement);
        if etablissement.is_some() && meme_appareil(&fichier, &base) {
            reconnus.insert(id);
        }
    }
    Ok(reconnus)
}

/// Fiche de la base portant cet id, avec les champs comparés par `meme_travailleur`.
fn travailleur_en_base(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<Option<serde_json::Value>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT nom, prenom, date_naissance, created_at, numero_securite_sociale, numero_adeli_rpps, numero_suivi_medical, numero_porteur_dosimetrie_passive, etablissement_id FROM travailleur WHERE id = ?1",
        [id],
        |r| {
            Ok(json!({
                "nom": r.get::<_, Option<String>>(0)?,
                "prenom": r.get::<_, Option<String>>(1)?,
                "date_naissance": r.get::<_, Option<String>>(2)?,
                "created_at": r.get::<_, Option<String>>(3)?,
                "numero_securite_sociale": r.get::<_, Option<String>>(4)?,
                "numero_adeli_rpps": r.get::<_, Option<String>>(5)?,
                "numero_suivi_medical": r.get::<_, Option<String>>(6)?,
                "numero_porteur_dosimetrie_passive": r.get::<_, Option<String>>(7)?,
                "etablissement": r.get::<_, Option<i64>>(8)?,
            }))
        },
    )
    .optional()
}

/// Travailleur du fichier déjà en base sous le même id (même personne, `meme_travailleur`) :
/// ses lignes liées complètent la fiche de la base.
/// Index des lignes d'un fichier par id (`"id"` numérique) : la première ligne d'un id gagne,
/// comme une recherche linéaire. Construit une fois par analyse ou import pour que le temps de
/// traitement d'un fichier modifié reste linéaire.
pub(crate) fn par_id(lignes: &[serde_json::Value]) -> std::collections::HashMap<i64, &serde_json::Value> {
    let mut index = std::collections::HashMap::with_capacity(lignes.len());
    for l in lignes {
        if let Some(id) = l["id"].as_i64() {
            index.entry(id).or_insert(l);
        }
    }
    index
}

pub(crate) fn travailleur_reconnu_en_base(
    conn: &rusqlite::Connection,
    t: &serde_json::Value,
    etablissements: &EtablissementsImport,
) -> Result<bool, String> {
    let Some(id) = t["id"].as_i64() else { return Ok(false) };
    let en_base = travailleur_en_base(conn, id).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    let mut fichier = t.clone();
    let etablissement = etablissements.pour_reconnaitre(t);
    fichier["etablissement"] = json!(etablissement);
    Ok(etablissement.is_some() && en_base.is_some_and(|base| meme_travailleur(&fichier, &base)))
}

/// Établissement de la base de chaque ligne du fichier (lot T), comme à l'import : établissement
/// du fichier apparié (`import_etablissement::apparier_etablissements`) ; un établissement refusé
/// ou absent de la liste du fichier n'en a aucun (`etablissement_absent_du_fichier`).
pub(crate) struct EtablissementsImport {
    fichier: std::collections::HashSet<i64>,
    base: std::collections::HashMap<i64, Option<i64>>,
    /// `etablissement_absent_du_fichier`.
    absent: Option<i64>,
}

impl EtablissementsImport {
    /// Appariement lu sans rien écrire (analyse, ou début de l'import).
    pub(crate) fn apparier(conn: &rusqlite::Connection, payload: &ExportPayload) -> Result<Self, String> {
        use crate::commands::import_etablissement::Cible;
        let appariement = crate::commands::import_etablissement::apparier_etablissements(
            conn,
            &payload.etablissements,
            payload.rattachements.as_deref(),
        )?;
        let mut base = std::collections::HashMap::new();
        for (e, cible) in &appariement {
            if let Some(id) = e["id"].as_i64() {
                let b = match cible {
                    Cible::Existant(b) | Cible::Rattache(b) | Cible::Nouveau(b) => Some(*b),
                    Cible::Refuse | Cible::ADecider => None,
                };
                base.entry(id).or_insert(b);
            }
        }
        let absent = etablissement_absent_du_fichier(conn, payload)
            .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        Ok(Self::depuis(payload, base, absent))
    }

    /// Correspondances déjà établies par l'import (établissements écrits) ; `absent` :
    /// `etablissement_absent_du_fichier`, lu avant l'import des établissements.
    pub(crate) fn depuis_correspondances(
        payload: &ExportPayload,
        correspondances: &std::collections::HashMap<i64, i64>,
        absent: Option<i64>,
    ) -> Self {
        Self::depuis(payload, correspondances.iter().map(|(f, b)| (*f, Some(*b))).collect(), absent)
    }

    fn depuis(payload: &ExportPayload, base: std::collections::HashMap<i64, Option<i64>>, absent: Option<i64>) -> Self {
        let fichier = payload.etablissements.iter().filter_map(|e| e["id"].as_i64()).collect();
        Self { fichier, base, absent }
    }

    /// Établissement de la base d'une ligne du fichier (`etablissement_id`).
    pub(crate) fn en_base(&self, ligne: &serde_json::Value) -> Option<i64> {
        let id = ligne["etablissement_id"].as_i64()?;
        if self.fichier.contains(&id) {
            self.base.get(&id).copied().flatten()
        } else {
            self.absent.filter(|&a| a == id)
        }
    }

    /// Établissement de la base d'une fiche du fichier pour la reconnaître dans une fiche
    /// existante (`etablissement_pour_reconnaitre`).
    pub(crate) fn pour_reconnaitre(&self, ligne: &serde_json::Value) -> Option<i64> {
        etablissement_pour_reconnaitre(ligne, self.en_base(ligne), self.absent)
    }
}

/// Établissements de la base que l'utilisateur a choisis pour les établissements du fichier
/// (même nom, « Fusionner dans », « Créer une nouvelle entreprise » : ids qu'ils auront après
/// l'import), lus sans rien écrire. Un établissement refusé ou à décider n'en donne aucun.
fn etablissements_choisis(conn: &rusqlite::Connection, payload: &ExportPayload) -> Result<Vec<i64>, String> {
    use crate::commands::import_etablissement::Cible;
    Ok(crate::commands::import_etablissement::apparier_etablissements(conn, &payload.etablissements, payload.rattachements.as_deref())?
        .into_iter()
        .filter_map(|(_, cible)| match cible {
            Cible::Existant(b) | Cible::Rattache(b) | Cible::Nouveau(b) => Some(b),
            Cible::Refuse | Cible::ADecider => None,
        })
        .collect())
}

/// Établissement de la base d'une ligne dont l'`etablissement_id` n'est pas dans la liste des
/// établissements du fichier (revue sécurité du lot T : jamais un établissement que
/// l'utilisateur n'a pas choisi). Seul cas gardé : fichier sans aucun établissement (ancien
/// format, tests) sur un poste qui n'en a qu'un ; la ligne doit alors être rattachée à celui-ci.
/// Sinon aucun : la ligne est refusée, comme pour un établissement refusé. À lire AVANT
/// l'import des établissements.
pub(crate) fn etablissement_absent_du_fichier(conn: &rusqlite::Connection, payload: &ExportPayload) -> rusqlite::Result<Option<i64>> {
    if !payload.etablissements.is_empty() {
        return Ok(None);
    }
    conn.query_row("SELECT CASE WHEN COUNT(*) = 1 THEN MAX(id) END FROM etablissement", [], |r| r.get(0))
}

/// Lot T : fiche du fichier rattachée (`etablissement`, id de la base) à un autre établissement
/// que la fiche de la base : jamais la même (aucune écriture d'un établissement dans un autre).
fn autre_etablissement(fichier: &serde_json::Value, base: &serde_json::Value) -> bool {
    matches!((fichier["etablissement"].as_i64(), base["etablissement"].as_i64()), (Some(a), Some(b)) if a != b)
}

/// Établissement de la base d'une fiche du fichier (travailleur, appareil) pour la reconnaître
/// dans une fiche existante : `resolu` (établissement de son `etablissement_id`) ; sans
/// `etablissement_id` entier (fichier modifié), seulement l'établissement unique d'un poste qui
/// reçoit un fichier sans liste d'établissements (`etablissement_absent_du_fichier`). `None` :
/// la fiche n'est jamais reconnue, quel que soit l'établissement de la fiche de la base
/// (`autre_etablissement` ne compare que deux établissements connus). Revue sécurité du lot T,
/// cycles 1 et 2.
fn etablissement_pour_reconnaitre(ligne: &serde_json::Value, resolu: Option<i64>, absent: Option<i64>) -> Option<i64> {
    if ligne["etablissement_id"].as_i64().is_some() { resolu } else { absent }
}

/// Même travailleur du fichier et de la base (id identique) : même fiche (même horodatage de
/// création, repris par l'import : la fiche a été copiée d'un poste à l'autre, nom corrigé
/// depuis ou non) ; sinon même nom et même prénom (casse et blancs ignorés), même date de
/// naissance si elle est renseignée des deux côtés, et aucun identifiant personnel (voir
/// ci-dessous) renseigné des deux côtés et différent (deux homonymes) ; ou (nom ou prénom corrigé sur un poste,
/// fiche d'un ancien fichier) même date de naissance et même nom ou même prénom, ET un
/// identifiant personnel (n° de sécurité sociale, ADELI/RPPS, n° de suivi médical, n° de
/// porteur de dosimètre) renseigné et égal des deux côtés, aucun de ces identifiants
/// renseigné des deux côtés et différent : une date de naissance et un prénom communs ne
/// suffisent pas (jumeaux, homonymes, date de naissance par défaut). Les ids sont attribués
/// sur chaque poste : le même numéro peut désigner une autre personne, dont les
/// habilitations, formations et affectations ne doivent pas être rattachées à celle de la
/// base (elle est signalée dans la fenêtre d'import).
fn meme_travailleur(fichier: &serde_json::Value, base: &serde_json::Value) -> bool {
    let norme_texte = |v: &serde_json::Value| {
        v.as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()).filter(|s| !s.is_empty())
    };
    // Date de naissance comparée sur sa valeur : la fiche réenregistre en ISO une date héritée
    // (« 1976-04-12 00:00:00 », « 12/04/1976 »…) qu'une sauvegarde garde dans l'ancien format.
    let norme = |c: &str, v: &serde_json::Value| {
        if c == "date_naissance"
            && let Some(d) = v.as_str().and_then(date_enregistree_iso)
        {
            return Some(d);
        }
        norme_texte(v)
    };
    let egal_renseigne = |c: &str| matches!((norme(c, &fichier[c]), norme(c, &base[c])), (Some(a), Some(b)) if a == b);
    let compatible = |c: &str| match (norme(c, &fichier[c]), norme(c, &base[c])) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    // Identifiants personnels comparés par `meme_identifiant` (séparateurs et casse ignorés,
    // clé du NIR ignorée, ADELI et RPPS non comparables entre eux).
    const IDENTIFIANTS: [&str; 4] =
        ["numero_securite_sociale", "numero_adeli_rpps", "numero_suivi_medical", "numero_porteur_dosimetrie_passive"];
    let identifiants = |egaux: bool| IDENTIFIANTS.iter().any(|c| meme_identifiant(c, &fichier[c], &base[c]) == Some(egaux));
    if autre_etablissement(fichier, base) {
        return false;
    }
    meme_creation(fichier, base)
        || (egal_renseigne("nom") && egal_renseigne("prenom") && compatible("date_naissance") && !identifiants(false))
        || (egal_renseigne("date_naissance")
            && (egal_renseigne("nom") || egal_renseigne("prenom"))
            && identifiants(true)
            && !identifiants(false))
}

/// Date enregistrée → ISO `AAAA-MM-JJ`, miroir de `normalizeDateValue` (src/lib/dates.ts) :
/// année en tête (séparateurs `-`, `/`, `.`, heure éventuelle ignorée), ou `JJ/MM/AAAA`.
/// `None` si la valeur est illisible ou n'existe pas. Aucun calcul de fuseau : avec une heure
/// et un fuseau (« 1976-04-11T23:00:00Z »), la date écrite est gardée, celle que l'application
/// affichait avant la migration 6 ; le résultat ne dépend pas du fuseau du poste. Blancs
/// autour retirés comme `String.prototype.trim` (U+FEFF compris).
pub(crate) fn date_enregistree_iso(v: &str) -> Option<String> {
    // Blancs retirés d'abord (tranche, sans allocation) : une date bordée de blancs reste lue.
    let s = v.trim_matches(crate::commands::controle_qualite::blanc);
    // Une date enregistrée, même avec heure et fuseau, tient en 64 caractères ASCII : une valeur
    // plus longue (texte libre, fichier fabriqué) est illisible, sans autre calcul. Mesurée
    // après le retrait des blancs comme `normalizeDateValue` ; tout caractère non ASCII rend la
    // valeur illisible des deux côtés, octets et unités UTF-16 donnent donc le même résultat.
    if s.is_empty() || s.len() > LONGUEUR_MAX_DATE {
        return None;
    }
    let jour = |a: &str, m: &str, j: &str| -> Option<String> {
        if a.len() != 4 || !(1..=2).contains(&m.len()) || !(1..=2).contains(&j.len()) {
            return None;
        }
        let (a, m, j) = (a.parse::<i32>().ok()?, m.parse::<u32>().ok()?, j.parse::<u32>().ok()?);
        // Année sur 4 chiffres sans zéro en tête (« 0999 » illisible), comme `isRealDate`.
        if a < 1000 {
            return None;
        }
        chrono::NaiveDate::from_ymd_opt(a, m, j).map(|d| d.format("%Y-%m-%d").to_string())
    };
    let est_sep = |c: char| c == '-' || c == '/' || c == '.';
    // Partie date : jusqu'à l'heure éventuelle (« 1976-04-12 00:00:00 », « 1976-04-12T00:00 »).
    let (date, heure) = match s.find([' ', 'T', 't']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    // Seule une vraie heure suit la date : « 2016-11-02 2e passage, voir rapport » est
    // illisible (laissée telle quelle, jamais tronquée).
    if heure.is_some_and(|h| !heure_lisible(h)) {
        return None;
    }
    let parties: Vec<&str> = date.splitn(4, est_sep).collect();
    if parties.len() != 3 || !parties.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    if parties[0].len() == 4 {
        jour(parties[0], parties[1], parties[2])
    } else if heure.is_none() {
        jour(parties[2], parties[1], parties[0])
    } else {
        None
    }
}

/// Longueur maximale (octets, blancs autour retirés) d'une date enregistrée lisible, heure et
/// fuseau compris.
const LONGUEUR_MAX_DATE: usize = 64;

/// Heure après une date enregistrée, miroir de `normalizeDateValue` (src/lib/dates.ts) :
/// `H[H]:MM[:SS[(.|,)f…]]`, puis `AM`/`PM` facultatif, puis fuseau facultatif `Z`, `UTC`, `GMT`,
/// `±HH`, `±HHMM` ou `±HH:MM` (AM/PM et fuseau précédés au plus d'une espace, casse ignorée).
/// Forme seule (24:00 ou :60 acceptés, la date écrite est gardée).
fn heure_lisible(h: &str) -> bool {
    fn chiffres(b: &[u8], i: &mut usize, min: usize, max: usize) -> bool {
        let n = b[*i..].iter().take(max).take_while(|c| c.is_ascii_digit()).count();
        *i += n;
        n >= min
    }
    let b = h.as_bytes();
    let mut i = 0;
    let suivant = |i: usize, c: u8| b.get(i) == Some(&c);
    if !chiffres(b, &mut i, 1, 2) || !suivant(i, b':') {
        return false;
    }
    i += 1;
    if !chiffres(b, &mut i, 2, 2) {
        return false;
    }
    if suivant(i, b':') {
        i += 1;
        if !chiffres(b, &mut i, 2, 2) {
            return false;
        }
        if suivant(i, b'.') || suivant(i, b',') {
            i += 1;
            if !chiffres(b, &mut i, 1, 9) {
                return false;
            }
        }
    }
    let apres_espace = |i: usize| if suivant(i, b' ') { i + 1 } else { i };
    let mot = |i: usize, m: &[u8]| b.get(i..i + m.len()).is_some_and(|s| s.eq_ignore_ascii_case(m));
    let j = apres_espace(i);
    if mot(j, b"AM") || mot(j, b"PM") {
        i = j + 2;
    }
    let j = apres_espace(i);
    if mot(j, b"UTC") || mot(j, b"GMT") {
        i = j + 3;
    } else if suivant(j, b'Z') || suivant(j, b'z') {
        i = j + 1;
    } else if suivant(j, b'+') || suivant(j, b'-') {
        i = j + 1;
        if !chiffres(b, &mut i, 2, 2) {
            return false;
        }
        if suivant(i, b':') {
            i += 1;
            if !chiffres(b, &mut i, 2, 2) {
                return false;
            }
        } else {
            let debut = i;
            chiffres(b, &mut i, 0, 2);
            if i - debut == 1 {
                return false;
            }
        }
    }
    i == b.len()
}

/// Date enregistrée dans un ancien format → ISO `AAAA-MM-JJ`, si elle est lisible
/// (`date_enregistree_iso`) et acceptée par la saisie (`validate_date` : jour existant, année
/// 1900–2200). `None` : valeur à laisser telle quelle (absente, illisible, impossible). Règle
/// unique de la migration 6 (`db::convertir_dates_heritees`) et de l'import
/// (`normaliser_dates_fichier`).
pub(crate) fn date_heritee_en_iso(v: &str) -> Option<String> {
    date_enregistree_iso(v).filter(|d| crate::validators::validate_date(d).is_ok())
}

/// Plus grand identifiant accepté dans un fichier d'import (bien en deçà de `i64::MAX` : les
/// nouveaux ids, max + 1, ne débordent jamais).
const ID_MAX: i64 = 1 << 53;
/// Vérifications d'un même appareil, type et jour acceptées dans un fichier (en pratique une
/// ou deux : contrôle, contre-contrôle). Borne le coût de l'appariement (`apparier_au_mieux`).
const MAX_VERIFICATIONS_MEME_JOUR: usize = 500;
/// Contrôles qualité d'un même appareil, type et échéance acceptés dans un fichier (en
/// pratique un, quelques doublons hérités de l'ancien formulaire).
const MAX_CQ_MEME_ECHEANCE: usize = 50;
/// Contrôles qualité d'un même appareil acceptés dans un fichier (4 par an).
const MAX_CQ_PAR_APPAREIL: usize = 2000;
/// Lignes d'une même liste du fichier sous un même id (un export réel : une seule, l'id est
/// la clé de la table ; quelques-unes dans un fichier fusionné à la main). Borne le parcours
/// des lignes d'un id (`lignes_par_id`).
const MAX_LIGNES_MEME_ID: usize = 50;
/// Nombre maximal d'établissements dans un fichier importé.
pub(crate) const MAX_ETABLISSEMENTS: usize = 1000;
pub(crate) const TROP_D_ETABLISSEMENTS_APRES_IMPORT: &str = "Import refusé : ce poste aurait plus de 1000 établissements après l'import. Supprimez les établissements inutiles avant d'importer ce fichier.";
pub(crate) const TROP_D_ETABLISSEMENTS: &str = "Import refusé : le fichier contient plus de 1000 établissements. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
/// Nombre maximal de délais d'alerte dans un fichier importé.
pub(crate) const MAX_DELAIS: usize = 10_000;
/// Nombre maximal de formations aux appareils dans un fichier importé (une par travailleur et
/// appareil : quelques milliers en pratique).
pub(crate) const MAX_FORMATIONS: usize = 100_000;
pub(crate) const TROP_DE_FORMATIONS: &str = "Import refusé : le fichier contient plus de 100 000 formations aux appareils. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
pub(crate) const MAX_EVALUATIONS: usize = 100_000;
pub(crate) const TROP_D_EVALUATIONS: &str = "Import refusé : le fichier contient plus de 100 000 évaluations des compétences. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
pub(crate) const TROP_DE_DELAIS: &str = "Import refusé : le fichier contient plus de 10 000 délais d'alerte. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
/// Message d'un fichier hors bornes : ne cite aucune donnée du fichier.
const HORS_BORNES: &str = "Import refusé : le fichier contient des identifiants hors limites (trop grands, ou répétés de nombreuses fois). Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";

/// Appareils (id du fichier) dont les lignes dépassent les bornes d'un export réel : leurs
/// vérifications (`verifications`) ou leurs contrôles qualité (`controles`) ne sont pas
/// importés, signalés ; le reste du fichier est importé.
#[derive(Debug, Default)]
pub(crate) struct Bornes {
    verifications: std::collections::HashSet<Option<i64>>,
    controles: std::collections::HashSet<Option<i64>>,
}

/// Bornes d'un fichier d'import (le fichier peut avoir été modifié, ou fabriqué) : ids dans
/// les limites et peu répétés, sinon import refusé avant toute écriture (aucun débordement
/// d'id, parcours par id borné). Groupe de vérifications ou de contrôles d'un appareil trop
/// grand (base encombrée de doublons, ou fichier fabriqué) : ces lignes de l'appareil sont
/// écartées (`Bornes`), signalées, sans refuser le reste du fichier (temps de calcul et
/// mémoire bornés).
pub(crate) fn verifier_bornes(payload: &ExportPayload) -> Result<Bornes, String> {
    let listes = [
        &payload.etablissements,
        &payload.travailleurs,
        &payload.appareils,
        &payload.habilitations,
        &payload.verifications,
        &payload.controles_qualite,
        &payload.travailleurs_appareils,
        &payload.formations_appareils,
        &payload.evaluations,
    ];
    // Id (ou id d'une ligne liée) numérique au-delà de ID_MAX (ou hors des entiers signés) : refusé.
    let id_hors_bornes = |ligne: &serde_json::Value| {
        ligne.as_object().is_some_and(|champs| {
            champs.iter().any(|(cle, v)| {
                (cle == "id" || cle.ends_with("_id")) && v.is_number() && v.as_i64().is_none_or(|id| id > ID_MAX)
            })
        })
    };
    if listes.iter().any(|l| l.iter().any(id_hors_bornes)) {
        return Err(HORS_BORNES.to_string());
    }
    // Au-delà de 1000 établissements, fichier modifié (l'appariement des établissements compare
    // chaque ligne à toutes les autres).
    if payload.etablissements.len() > MAX_ETABLISSEMENTS {
        return Err(TROP_D_ETABLISSEMENTS.to_string());
    }
    // Formations aux appareils : une par travailleur et appareil ; au-delà, fichier modifié
    // (temps d'import borné).
    if payload.formations_appareils.len() > MAX_FORMATIONS {
        return Err(TROP_DE_FORMATIONS.to_string());
    }
    // Évaluations : quelques-unes par travailleur ; au-delà, fichier modifié (temps borné).
    if payload.evaluations.len() > MAX_EVALUATIONS {
        return Err(TROP_D_EVALUATIONS.to_string());
    }
    // Délais d'alerte : quelques-uns par travailleur ; au-delà, fichier modifié.
    if payload.delais_alerte.len() > MAX_DELAIS {
        return Err(TROP_DE_DELAIS.to_string());
    }
    for liste in listes {
        let mut par_id: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
        for id in liste.iter().filter_map(|l| l["id"].as_i64()) {
            let n = par_id.entry(id).or_default();
            *n += 1;
            if *n > MAX_LIGNES_MEME_ID {
                return Err(HORS_BORNES.to_string());
            }
        }
    }
    let mut bornes = Bornes::default();
    let jour = |v: &serde_json::Value| crate::commands::controle_qualite::jour_saisi(v.as_str());
    let mut verifications: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    for v in &payload.verifications {
        let n = verifications.entry((v["appareil_id"].as_i64(), v["type_"].as_str(), jour(&v["date_realisation"]))).or_default();
        *n += 1;
        if *n > MAX_VERIFICATIONS_MEME_JOUR {
            bornes.verifications.insert(v["appareil_id"].as_i64());
        }
    }
    let mut cq_echeance: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    let mut cq_appareil: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    for c in &payload.controles_qualite {
        let n = cq_echeance.entry((c["appareil_id"].as_i64(), c["type_"].as_str(), jour(&c["date_echeance"]))).or_default();
        *n += 1;
        let n = *n;
        let m = cq_appareil.entry(c["appareil_id"].as_i64()).or_default();
        *m += 1;
        if n > MAX_CQ_MEME_ECHEANCE || *m > MAX_CQ_PAR_APPAREIL {
            bornes.controles.insert(c["appareil_id"].as_i64());
        }
    }
    Ok(bornes)
}

/// Taille au-delà de laquelle `apparier_au_mieux` passe de la méthode hongroise (préférences
/// optimales) à l'appariement glouton suivi de chemins augmentants (nombre de paires maximal,
/// préférences au mieux, arrêt anticipé dès que tout est apparié).
const APPARIEMENT_MAX: usize = 200;

/// Préférences d'une paire (mêmes textes, même id), de la meilleure à la moindre.
const PREFERENCES: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];

/// Appariement de poids maximal (méthode hongroise) : `scores[k][j]` = `Some((mêmes textes,
/// même id))` si la ligne `k` du fichier peut être la ligne `j` de la base. Maximise d'abord le
/// nombre de paires, puis celles de mêmes textes, puis celles de même id (une paire préférée
/// n'est jamais défaite au profit d'une préférence moindre). Rend les paires (k, j).
/// Coût en O(n³) : au-delà de `APPARIEMENT_MAX` lignes d'un même jour (base encombrée de
/// doublons d'anciens imports), appariement glouton par préférence décroissante, puis chemins
/// augmentants itératifs : toujours le plus grand nombre de paires (aucune ligne privée de sa
/// seule vérification compatible), les préférences au mieux ; O(n³) au pire aussi, mais le plus
/// souvent O(n²) (glouton déjà maximal : arrêt immédiat) et sans récursion.
fn apparier_au_mieux(scores: &[Vec<Option<(bool, bool)>>]) -> Vec<(usize, usize)> {
    let n = scores.len().max(scores.first().map_or(0, Vec::len));
    if n == 0 {
        return Vec::new();
    }
    if n > APPARIEMENT_MAX {
        // ligne_de[j] : ligne du fichier appariée à la ligne j de la base.
        let mut ligne_de: Vec<Option<usize>> = vec![None; n];
        let mut appariee = vec![false; scores.len()];
        for niveau in PREFERENCES {
            for (k, ligne) in scores.iter().enumerate() {
                if appariee[k] {
                    continue;
                }
                if let Some(j) = (0..ligne.len()).find(|&j| ligne_de[j].is_none() && ligne[j] == Some(niveau)) {
                    ligne_de[j] = Some(k);
                    appariee[k] = true;
                }
            }
        }
        // Chemins augmentants (Kuhn), parcours en largeur itératif (aucune récursion, quelle que
        // soit la taille du groupe) : une ligne appariée le reste, seule sa paire peut changer ; la
        // vérification libre d'arrivée est prise par préférence décroissante (une ligne déplacée
        // retrouve de préférence une vérification de mêmes textes). Arrêt dès que toutes les
        // lignes, ou toutes les vérifications, sont appariées ; une recherche vaine garde ses
        // vérifications vues (l'appariement n'a pas changé : elles ne mènent à aucune libre).
        let plafond = scores.len().min(scores.first().map_or(0, Vec::len));
        let mut appariees = appariee.iter().filter(|&&a| a).count();
        let mut vue = vec![false; n];
        for k0 in (0..scores.len()).filter(|&k| !appariee[k]) {
            if appariees == plafond {
                break;
            }
            // origine[k] : (ligne qui réclame la vérification de la ligne k, cette vérification).
            let mut origine: Vec<Option<(usize, usize)>> = vec![None; scores.len()];
            let mut file = std::collections::VecDeque::from([k0]);
            let mut arrivee = None;
            while let Some(k) = file.pop_front() {
                let libre = PREFERENCES.iter().find_map(|&niveau| {
                    scores[k].iter().enumerate().find_map(|(j, s)| (ligne_de[j].is_none() && *s == Some(niveau)).then_some(j))
                });
                if let Some(j) = libre {
                    arrivee = Some((k, j));
                    break;
                }
                for (j, score) in scores[k].iter().enumerate() {
                    if score.is_some() && !vue[j] {
                        vue[j] = true;
                        if let Some(autre) = ligne_de[j] {
                            origine[autre] = Some((k, j));
                            file.push_back(autre);
                        }
                    }
                }
            }
            if let Some((mut k, mut j)) = arrivee {
                loop {
                    ligne_de[j] = Some(k);
                    match origine[k] {
                        Some((avant, colonne)) => (k, j) = (avant, colonne),
                        None => break,
                    }
                }
                appariees += 1;
                vue.fill(false);
            }
        }
        let mut paires: Vec<(usize, usize)> = ligne_de.iter().enumerate().filter_map(|(j, k)| k.map(|k| (k, j))).collect();
        paires.sort_unstable();
        return paires;
    }
    let n_i = n as i64;
    // Poids lexicographique : une paire de plus l'emporte sur toutes les préférences.
    let poids_paire = n_i * (n_i + 1) + n_i + 1;
    let poids = |k: usize, j: usize| -> i64 {
        match scores.get(k).and_then(|l| l.get(j)).copied().flatten() {
            Some((textes, id)) => poids_paire + i64::from(textes) * (n_i + 1) + i64::from(id),
            None => 0,
        }
    };
    let maximum = poids_paire + n_i + 2;
    // Coûts à minimiser, indices 1..=n ; p[j] = ligne affectée à la colonne j.
    let infini = i64::MAX / 4;
    let (mut u, mut v) = (vec![0i64; n + 1], vec![0i64; n + 1]);
    let (mut p, mut chemin) = (vec![0usize; n + 1], vec![0usize; n + 1]);
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0;
        let mut min_v = vec![infini; n + 1];
        let mut utilise = vec![false; n + 1];
        loop {
            utilise[j0] = true;
            let i0 = p[j0];
            let (mut delta, mut j1) = (infini, 0);
            for j in 1..=n {
                if !utilise[j] {
                    let cout = maximum - poids(i0 - 1, j - 1) - u[i0] - v[j];
                    if cout < min_v[j] {
                        min_v[j] = cout;
                        chemin[j] = j0;
                    }
                    if min_v[j] < delta {
                        delta = min_v[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if utilise[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    min_v[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        while j0 != 0 {
            let j1 = chemin[j0];
            p[j0] = p[j1];
            j0 = j1;
        }
    }
    (1..=n)
        .filter(|&j| p[j] != 0 && poids(p[j] - 1, j - 1) > 0)
        .map(|j| (p[j] - 1, j - 1))
        .collect()
}

/// Un identifiant personnel du travailleur `champ` renseigné des deux côtés désigne-t-il la
/// même personne ? `None` : absent d'un côté, ou non comparable. Seuls les chiffres et les
/// lettres comptent (« 1 80 01-75… », casse ignorée), et ils doivent être égaux, avec deux
/// seules exceptions de forme exacte : un NIR de 13 caractères (chiffres, département 2A/2B) et le même
/// suivi de sa clé de 2 chiffres sont égaux ; un n° ADELI (9 caractères, 2A/2B en tête) et un n° RPPS (11
/// chiffres), saisis dans le même champ, ne sont ni égaux ni contradictoires. Toute autre
/// différence (longueurs 10 et 11, préfixe « NIR » d'une ancienne saisie) contredit : deux
/// personnes différentes ne sont jamais rendues égales par la normalisation.
/// Colonnes des numéros de dosimétrie d'un travailleur (passive, opérationnelle).
const COLONNES_NUMERO_DOSIMETRIE: [&str; 2] = ["numero_porteur_dosimetrie_passive", "numero_dosimetrie_operationnelle"];

/// Numéro de dosimétrie du fichier : `Ok(None)` absent ou vide, `Ok(Some(_))` valide (blancs
/// retirés, au plus `NUMERO_DOSIMETRIE_MAX` caractères, sans caractère de contrôle), `Err(())`
/// invalide (jamais importé).
fn numero_dosimetrie_fichier(v: &serde_json::Value) -> Result<Option<String>, ()> {
    match v.as_str().map(str::trim).filter(|n| !n.is_empty()) {
        None => Ok(None),
        Some(n) if n.chars().count() <= crate::validators::NUMERO_DOSIMETRIE_MAX && crate::validators::texte_importe_valide(n) => {
            Ok(Some(n.to_string()))
        }
        Some(_) => Err(()),
    }
}

/// Numéro de dosimétrie du fichier différent de celui de la base (non vide) : comparé aux
/// séparateurs et à la casse près ; si l'un des deux n'a ni lettre ni chiffre (ex. « - »),
/// comparé tel quel (blancs de bord retirés). Base vide : rien à signaler.
fn numeros_dosimetrie_differents(col: &str, fichier: &str, base: Option<&str>) -> bool {
    let Some(base) = base.map(str::trim).filter(|b| !b.is_empty()) else { return false };
    match meme_identifiant(col, &json!(fichier), &json!(base)) {
        Some(egal) => !egal,
        None => fichier.trim() != base,
    }
}

/// « Prénom Nom » d'un travailleur du fichier (signalements de la fenêtre d'import).
fn nom_travailleur_fichier(t: &serde_json::Value) -> String {
    let nom = [t["prenom"].as_str(), t["nom"].as_str()]
        .iter()
        .filter_map(|v| v.map(str::trim).filter(|v| !v.is_empty()))
        .collect::<Vec<_>>()
        .join(" ");
    if nom.is_empty() { "(sans nom)".to_string() } else { nom }
}

fn meme_identifiant(champ: &str, fichier: &serde_json::Value, base: &serde_json::Value) -> Option<bool> {
    let norme = |v: &serde_json::Value| {
        let s: String = v.as_str()?.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect();
        (!s.is_empty()).then_some(s)
    };
    let (a, b) = (norme(fichier)?, norme(base)?);
    let (court, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    // `longueur` caractères, tous chiffres sauf le département (2 caractères à la position
    // `departement`) qui peut être 2A ou 2B (Corse).
    let forme = |s: &str, longueur: usize, departement: Option<usize>| {
        s.len() == longueur
            && s.char_indices().all(|(i, c)| {
                c.is_ascii_digit() || departement.is_some_and(|d| i == d + 1 && s.get(d..d + 2).is_some_and(|x| x == "2A" || x == "2B"))
            })
    };
    match champ {
        "numero_adeli_rpps" if forme(court, 9, Some(0)) && forme(long, 11, None) => None,
        "numero_securite_sociale" if forme(court, 13, Some(5)) && forme(long, 15, Some(5)) => Some(long[..13] == **court),
        _ => Some(a == b),
    }
}

/// Horodatage de création d'une fiche du fichier (AAAA-MM-JJ HH:MM:SS), repris à l'import ;
/// `None` (ancien fichier, valeur invalide) : horodatage de l'import.
pub(crate) fn horodatage(v: &serde_json::Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|h| chrono::NaiveDateTime::parse_from_str(h, "%Y-%m-%d %H:%M:%S").is_ok())
        .map(str::to_string)
}

/// Même fiche du fichier et de la base : même horodatage de création, renseigné des deux
/// côtés. L'import le reprend : une fiche copiée d'un poste à l'autre le garde, deux fiches
/// créées sur deux postes (même id) ne l'ont pas à la seconde près.
fn meme_creation(fichier: &serde_json::Value, base: &serde_json::Value) -> bool {
    matches!((horodatage(&fichier["created_at"]), horodatage(&base["created_at"])), (Some(a), Some(b)) if a == b)
}

/// Même appareil du fichier et de la base (id identique), casse et blancs autour ignorés.
/// Même fiche (même horodatage de création, repris par l'import : fiche copiée d'un poste à
/// l'autre, renommée ou complétée depuis) : le même appareil. Sinon (fiches d'anciens
/// fichiers, sans horodatage repris) :
/// Un parc compte souvent plusieurs appareils de même marque et modèle (voire de même
/// désignation générique) : sans numéro de série des deux côtés, la preuve doit être forte.
/// - numéros de série renseignés des deux côtés : ils décident ;
/// - numéro renseigné d'un seul côté : même désignation ET même marque et même modèle
///   renseignés ;
/// - aucun numéro : même désignation, et même marque et même modèle (renseignés des deux
///   côtés et égaux, ou absents des deux côtés). Une même marque et un même modèle ne
///   suffisent pas (deux arceaux GE OEC 9900 de deux blocs), ni une désignation seule si
///   la marque ou le modèle n'est renseigné que d'un côté ;
/// - sans numéro des deux côtés (ou d'un seul), aussi même établissement (champ
///   `etablissement` : l'id de l'établissement de la base qui correspond à celui du fichier),
///   même lieu d'utilisation et même année de mise en service : deux valeurs renseignées
///   différentes refusent l'appareil (un champ renseigné d'un seul côté, complété depuis sur
///   un poste, ne compte pas), et il faut toujours un lieu ou une année renseignés et égaux
///   des deux côtés (sinon deux arceaux de même modèle sans lieu ni année, ou l'un décrit et
///   l'autre non, seraient confondus).
///
/// Un appareil non reconnu (y compris renommé sur un poste) est signalé dans la fenêtre
/// d'import (`appareils_non_rattaches`) : ses lignes liées ne sont pas importées.
fn meme_appareil(fichier: &serde_json::Value, base: &serde_json::Value) -> bool {
    let norme = |v: &serde_json::Value| match v {
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => v.as_str().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()),
    };
    let champ = |c: &str| (norme(&fichier[c]), norme(&base[c]));
    let meme_renseigne = |c: &str| matches!(champ(c), (Some(a), Some(b)) if a == b);
    // Égaux, ou absents des deux côtés.
    let egal = |c: &str| { let (a, b) = champ(c); a == b };
    let meme_marque_modele = meme_renseigne("marque") && meme_renseigne("modele");
    let meme_designation = meme_renseigne("designation");
    // Sans numéro de série des deux côtés, le reste de la fiche doit aussi concorder : deux
    // appareils de même désignation, marque et modèle créés sur deux postes diffèrent par leur
    // établissement, leur lieu d'utilisation ou leur année de mise en service.
    // Pas de valeurs renseignées différentes (un champ complété d'un seul côté ne compte pas).
    let compatible = |c: &str| match champ(c) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    const FICHE: [&str; 3] = ["etablissement", "lieu_utilisation", "annee_mise_en_service"];
    let corrobore = || meme_renseigne("lieu_utilisation") || meme_renseigne("annee_mise_en_service");
    let meme_fiche = || FICHE.iter().all(|c| compatible(c)) && corrobore();
    // Lot T : un appareil d'un autre établissement n'est jamais le même (même numéro de série
    // ou même fiche copiée) : ses contrôles n'y sont jamais ajoutés.
    if autre_etablissement(fichier, base) {
        return false;
    }
    if meme_creation(fichier, base) {
        return true;
    }
    match champ("numero_serie") {
        (Some(a), Some(b)) => a == b,
        (Some(_), None) | (None, Some(_)) => meme_designation && meme_marque_modele && meme_fiche(),
        (None, None) => meme_designation && egal("marque") && egal("modele") && meme_fiche(),
    }
}

/// `texte` reprend `debut` en entier, puis le complète (ou lui est égal), blancs autour et
/// casse ignorés, à une limite de mot : ce qui suit est un blanc, ou une ponctuation qui
/// n'est pas suivie d'une lettre ou d'un chiffre (« fuite » est le début de « fuite au
/// joint » et de « Fuite, au joint », pas de « fuites absentes » ; « Écart 2 » n'est pas le
/// début de « Écart 2,5 % », une autre valeur mesurée).
fn suite_de(texte: &str, debut: &str) -> bool {
    let (mut texte, debut) = (texte.trim().chars(), debut.trim());
    let prefixe = debut.chars().all(|d| texte.next().is_some_and(|t| t.to_lowercase().eq(d.to_lowercase())));
    prefixe
        && match texte.next() {
            None => true,
            Some(c) if c.is_whitespace() => true,
            Some(c) if c.is_alphanumeric() => false,
            Some(_) => !texte.next().is_some_and(char::is_alphanumeric),
        }
}

/// Bilan de l'import des contrôles qualité.
struct BilanImportCq {
    ajoutes: usize,
    /// Contrôle du fichier → contrôle de ce poste (documents du lot H).
    correspondances: std::collections::HashMap<i64, i64>,
    externes_planifies_en_double: Vec<String>,
    controles_a_verifier: Vec<String>,
}

/// Réalisation d'une ligne : (réalisée, jour AAAA-MM-JJ de la date de réalisation).
fn realisation(statut: Option<&str>, date: Option<&str>) -> (bool, Option<String>) {
    let jour = crate::commands::controle_qualite::jour_saisi(date);
    (statut == Some("realise") || jour.is_some(), jour)
}

/// Une ligne du fichier et une ligne de la base (même appareil, type et échéance) peuvent-elles
/// être le même contrôle ?
/// - une ligne réalisée du fichier n'est jamais confondue avec une ligne planifiée de la base
///   (sa date, son organisme, ses internes réalisés seraient perdus) ;
/// - une ligne planifiée du fichier est une version plus ancienne de la ligne de la base ;
/// - un externe est identifié par son appareil et son échéance : sa date a pu être complétée
///   ou corrigée (« Compléter la date », « Corriger la date ») d'un côté ;
/// - deux internes réalisés le sont le même jour, ou l'un d'eux n'a pas de date (complétée
///   d'un côté) ; deux internes réalisés à des jours différents sont deux contrôles (doublons
///   hérités), sauf si l'une des dates est dans le futur (« Date à vérifier », corrigée d'un
///   côté).
fn realisations_compatibles(
    externe: bool,
    fichier: &(bool, Option<String>),
    base: &(bool, Option<String>),
    aujourd_hui: &str,
) -> bool {
    let future = |r: &(bool, Option<String>)| r.1.as_deref().is_some_and(|d| d > aujourd_hui);
    match (fichier.0, base.0) {
        (true, false) => false,
        (false, _) => true,
        (true, true) => {
            externe || fichier.1.is_none() || base.1.is_none() || fichier.1 == base.1 || future(fichier) || future(base)
        }
    }
}

/// Type d'un contrôle qualité, pour la fenêtre d'import.
fn libelle_type(type_: &str) -> &str {
    match type_ {
        "externe" => "contrôle externe",
        "partiel_interne" => "contrôle partiel interne",
        "complet_interne" => "contrôle complet interne",
        autre => autre,
    }
}

/// Reporte sur la ligne `id` de la base (le même contrôle) la réalisation de la ligne `cq` du
/// fichier, saisie sur l'autre poste :
/// - interne planifié en base, réalisé dans le fichier : statut, date, réalisé par,
///   observations et organisme du fichier ;
/// - ligne « Réalisé » de la base sans date ou datée dans le futur (décision H3 : « Date à
///   compléter » / « Date à vérifier »), date valide dans le fichier (complétée ou corrigée
///   sur l'autre poste) : la date seule, réalisé par / observations / organisme complétés
///   s'ils manquent.
///
/// Mêmes règles que la saisie sur la fiche (`verifier_controle`, `verifier_modification` :
/// date jamais future, interne jamais avant son externe, ordre des externes inchangé).
/// Retourne `None` s'il n'y a rien à reporter, `Some(true)` si la réalisation est reportée,
/// `Some(false)` si elle ne peut pas l'être (contrôle à vérifier, signalé à l'import).
fn reporter_realisation(
    conn: &rusqlite::Connection,
    id: i64,
    cq: &serde_json::Value,
    aujourd_hui: &str,
) -> Result<Option<bool>, String> {
    report(conn, id, cq, aujourd_hui, true)
}

/// La réalisation de la ligne `cq` du fichier se reporterait-elle sur la ligne `id` de la
/// base (`reporter_realisation` renverrait `Some(true)`) ? Rien n'est écrit.
fn report_possible(conn: &rusqlite::Connection, id: i64, cq: &serde_json::Value, aujourd_hui: &str) -> Result<bool, String> {
    Ok(report(conn, id, cq, aujourd_hui, false)? == Some(true))
}

/// [`reporter_realisation`] ; n'écrit rien si `ecrire` est faux.
fn report(
    conn: &rusqlite::Connection,
    id: i64,
    cq: &serde_json::Value,
    aujourd_hui: &str,
    ecrire: bool,
) -> Result<Option<bool>, String> {
    let fail = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    #[allow(clippy::type_complexity)]
    let ligne: Option<(i64, String, Option<i64>, String, Option<String>, String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT appareil_id, type, controle_externe_id, date_echeance, date_realisation, statut, realise_par, observations FROM controle_qualite WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .map(Some)
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
        .map_err(fail())?;
    let Some((appareil, type_, externe, echeance, date, statut, realise_par, observations)) = ligne else {
        return Ok(None);
    };
    let fichier = realisation(cq["statut"].as_str(), cq["date_realisation"].as_str());
    let base = realisation(Some(statut.as_str()), date.as_deref());
    if !fichier.0 {
        return Ok(None);
    }
    let a_realiser = !base.0;
    // Un externe planifié n'est jamais complété par un externe réalisé du fichier (importé à
    // côté, signalé dans `externes_planifies_en_double`).
    if a_realiser && type_ == "externe" {
        return Ok(None);
    }
    let a_completer = base.0 && base.1.as_deref().is_none_or(|d| d > aujourd_hui);
    if !a_realiser && !a_completer {
        return Ok(None);
    }
    let jour = fichier
        .1
        .filter(|d| crate::validators::validate_date(d).is_ok() && d.as_str() <= aujourd_hui);
    let Some(jour) = jour else {
        // Rien de valide à reporter : un interne planifié reste à vérifier ; une ligne déjà
        // signalée « Date à compléter / à vérifier » sur la fiche reste telle quelle.
        return Ok(if a_realiser { Some(false) } else { None });
    };
    if base.1.as_deref() == Some(jour.as_str()) {
        return Ok(None);
    }
    let echeance = crate::commands::controle_qualite::jour_saisi(Some(&echeance)).unwrap_or_default();
    let valide = crate::commands::controle_qualite::verifier_controle(&type_, "realise", Some(&jour), &echeance, aujourd_hui)
        .and_then(|_| {
            crate::commands::controle_qualite::verifier_modification(conn, id, appareil, &type_, externe, &echeance, Some(&jour), "realise")
        });
    if let Err(raison) = valide {
        if ecrire {
            eprintln!("[import] contrôle qualité {} : réalisation du fichier non reportée ({})", id, raison);
        }
        return Ok(Some(false));
    }
    if !ecrire {
        return Ok(Some(true));
    }
    let texte = |v: &serde_json::Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let observations_fichier = crate::commands::controle_qualite::observations_enregistrees("realise", texte(&cq["observations"]));
    if a_realiser {
        // Observations de la base (sans la consigne de la migration 4 : elle ne reste pas une
        // fois la date saisie, comme sur la fiche) suivies de celles du fichier : une note
        // saisie sur ce poste n'est jamais perdue.
        let observations_base = crate::commands::controle_qualite::observations_enregistrees("realise", observations)
            .filter(|o| !o.trim().is_empty());
        let observations = match (observations_base, observations_fichier) {
            // Le texte du fichier commence par la note de la base (complétée sur l'autre
            // poste), ou l'inverse : le plus complet, sans doublon. Un texte qui en contient
            // seulement un autre (« pas de fuite » / « fuite ») n'en est pas la suite, ni un
            // texte qui ne fait que commencer par les mêmes lettres (« fuites absentes » /
            // « fuite ») : la suite reprend la note entière, mot compris (`suite_de`).
            (Some(base), Some(fichier)) if suite_de(&fichier, &base) => Some(fichier),
            (Some(base), Some(fichier)) if suite_de(&base, &fichier) => Some(base),
            (Some(base), Some(fichier)) => Some(format!("{}\n{}", base.trim_end(), fichier)),
            (base, fichier) => base.or(fichier),
        };
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = ?2, \
             realise_par = COALESCE(?3, realise_par), observations = ?4, \
             organisme = COALESCE(?5, organisme) WHERE id = ?1",
            rusqlite::params![id, jour, texte(&cq["realise_par"]), observations, texte(&cq["organisme"])],
        )
        .map_err(fail())?;
    } else {
        let observations = crate::commands::controle_qualite::observations_enregistrees("realise", observations)
            .filter(|o| !o.trim().is_empty())
            .or(observations_fichier);
        let realise_par = realise_par.filter(|r| !r.trim().is_empty()).or_else(|| texte(&cq["realise_par"]));
        // Organisme (celui d'un externe) complété s'il manque.
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = ?2, realise_par = ?3, observations = ?4, \
             organisme = COALESCE(NULLIF(TRIM(organisme), ''), ?5) WHERE id = ?1",
            rusqlite::params![id, jour, realise_par, observations, texte(&cq["organisme"])],
        )
        .map_err(fail())?;
    }
    Ok(Some(true))
}

/// Importe les contrôles qualité (à appeler dans la transaction d'import).
/// Les contrôles des appareils de `appareils_differents` (id pris en base par un autre
/// appareil) sont ignorés.
///
/// Le fichier contient déjà les CQ internes : la génération automatique du trigger
/// `trg_generer_cq_internes` est suspendue le temps de la boucle, sinon chaque CQ
/// externe importé recréerait 3 internes (doublons, et ids pris aux internes importés).
/// Les doublons hérités de l'ancien formulaire sont ensuite nettoyés.
///
/// L'import fusionne par id : une ligne du fichier dont l'id est déjà pris par le même
/// contrôle (même appareil, même type, même échéance) n'est pas réimportée. Si l'id d'un
/// CQ externe du fichier est celui du même externe déjà en base, ses internes ne sont pas
/// rattachés à l'externe déjà présent (qui aurait alors plus de 3 internes) : les internes
/// planifiés sont ignorés, les internes réalisés (traces réglementaires) sont importés sans
/// rattachement (historique), y compris un « Réalisé » sans date (laissé tel quel par
/// `normaliser_statuts_cq` : pas de perte de « réalisé par » / observations).
/// Une ligne dont l'id est pris par un autre contrôle (autre appareil, type ou échéance,
/// ou un interne d'un autre cycle) est importée sous un nouvel id, supérieur à tous les ids
/// de la base et du fichier (il ne prend jamais celui d'une ligne du fichier pas encore
/// importée) ; les internes d'un externe réimporté sous un nouvel id lui restent rattachés.
/// Une ligne déjà importée ainsi (même contrôle sous un autre id) n'est pas recopiée au
/// réimport du même fichier. Un interne n'est jamais rattaché à l'id de fichier d'un externe
/// qui n'a pas été importé (ligne refusée, absente) : il est traité comme celui d'un externe
/// déjà en base (planifié ignoré, réalisé détaché).
/// Un interne d'un externe importé dont l'id est celui du même interne resté détaché en
/// base (son externe a été supprimé depuis l'export) y est rattaché à nouveau, sans copie
/// (compté dans les contrôles importés).
fn importer_controles_qualite(
    conn: &rusqlite::Connection,
    controles: &[serde_json::Value],
    appareils_differents: &std::collections::HashSet<i64>,
) -> Result<BilanImportCq, String> {
    let fail = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    /// Ligne déjà en base sous un id.
    struct LigneBase {
        appareil: Option<i64>,
        type_: String,
        /// AAAA-MM-JJ
        echeance: String,
        externe: Option<i64>,
        realisation: (bool, Option<String>),
    }
    let aujourd_hui = crate::commands::controle_qualite::aujourd_hui();
    let en_base = |id: i64| -> Result<Option<LigneBase>, String> {
        conn.query_row(
            concat!(
                "SELECT appareil_id, type, substr(", date_trim!("date_echeance"), ", 1, 10), controle_externe_id, statut, date_realisation FROM controle_qualite WHERE id = ?1"
            ),
            [id],
            |r| Ok(LigneBase {
                appareil: r.get(0)?,
                type_: r.get(1)?,
                echeance: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                externe: r.get(3)?,
                realisation: realisation(r.get::<_, Option<String>>(4)?.as_deref(), r.get::<_, Option<String>>(5)?.as_deref()),
            }),
        )
        .map(Some)
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
        .map_err(fail())
    };
    let realisation_fichier = |cq: &serde_json::Value| realisation(cq["statut"].as_str(), cq["date_realisation"].as_str());
    // Échéance du fichier (AAAA-MM-JJ), blancs autour retirés comme à la fin de l'import.
    let echeance_fichier = |cq: &serde_json::Value| crate::commands::controle_qualite::jour_saisi(cq["date_echeance"].as_str());
    // Lignes du fichier indexées une fois (par id ; lignes détachées par type, appareil et
    // échéance) : chaque recherche parcourt son groupe, jamais tout le fichier (temps borné).
    let mut lignes_par_id: std::collections::HashMap<i64, Vec<&serde_json::Value>> = std::collections::HashMap::new();
    #[allow(clippy::type_complexity)]
    let mut detachees_par_groupe: std::collections::HashMap<(Option<&str>, Option<i64>, Option<String>), Vec<&serde_json::Value>> =
        std::collections::HashMap::new();
    for c in controles {
        if let Some(id) = c["id"].as_i64() {
            lignes_par_id.entry(id).or_default().push(c);
        }
        if c["controle_externe_id"].is_null() {
            detachees_par_groupe.entry((c["type_"].as_str(), c["appareil_id"].as_i64(), echeance_fichier(c))).or_default().push(c);
        }
    }
    // Même contrôle (même appareil, type et échéance, réalisations compatibles).
    let meme_controle = |cq: &serde_json::Value, ligne: &LigneBase| {
        ligne.appareil == cq["appareil_id"].as_i64()
            && Some(ligne.type_.as_str()) == cq["type_"].as_str()
            && Some(&ligne.echeance) == echeance_fichier(cq).as_ref()
            && realisations_compatibles(ligne.type_ == "externe", &realisation_fichier(cq), &ligne.realisation, &aujourd_hui)
    };
    // Externe du fichier déjà en base (même contrôle) → son id en base.
    let mut externes_deja_presents = std::collections::HashMap::new();
    for cq in controles.iter().filter(|c| c["type_"].as_str() == Some("externe")) {
        let Some(id) = cq["id"].as_i64() else { continue };
        if en_base(id)?.is_some_and(|ligne| meme_controle(cq, &ligne)) {
            externes_deja_presents.insert(id, id);
        }
    }
    // Le même contrôle déjà en base sous un autre id (import précédent sous un nouvel id) :
    // même appareil, type et échéance, réalisations compatibles (`realisations_compatibles`,
    // la même réalisation de préférence) ; pour un interne, aussi rattaché à `rattachement`
    // (l'externe déjà en base) ou détaché. Une ligne de la base déjà reconnue ou créée par
    // cet import (`utilises`) ne l'est pas une seconde fois : deux lignes du fichier (doublons
    // hérités) ne se fondent pas en une.
    // Réalisé par, observations, organisme (blancs autour ignorés : `str::trim`).
    type Textes = (Option<String>, Option<String>, Option<String>);
    let textes = |realise_par: Option<&str>, observations: Option<&str>, organisme: Option<&str>| -> Textes {
        let t = |v: Option<&str>| v.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        (t(realise_par), t(observations), t(organisme))
    };
    let textes_ligne =
        |cq: &serde_json::Value| textes(cq["realise_par"].as_str(), cq["observations"].as_str(), cq["organisme"].as_str());
    let deja_en_base = |cq: &serde_json::Value,
                        rattachement: Option<i64>,
                        utilises: &std::collections::HashSet<i64>,
                        detaches: &std::collections::HashSet<i64>|
     -> Result<Option<i64>, String> {
        let echeance = echeance_fichier(cq);
        #[allow(clippy::type_complexity)]
        let candidats: Vec<(i64, Option<i64>, Option<String>, String, Textes)> = conn
            .prepare(concat!(
                "SELECT id, controle_externe_id, date_realisation, statut, realise_par, observations, organisme FROM controle_qualite WHERE appareil_id IS ?1 AND type IS ?2 AND substr(",
                date_trim!("date_echeance"),
                ", 1, 10) IS ?3 ORDER BY id"
            ))
            .and_then(|mut st| {
                st.query_map(
                    rusqlite::params![cq["appareil_id"].as_i64(), cq["type_"].as_str(), echeance],
                    |r| Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        textes(r.get::<_, Option<String>>(4)?.as_deref(), r.get::<_, Option<String>>(5)?.as_deref(), r.get::<_, Option<String>>(6)?.as_deref()),
                    )),
                )?
                .collect()
            })
            .map_err(fail())?;
        let externe_du_fichier = cq["type_"].as_str() == Some("externe");
        let fichier = realisation_fichier(cq);
        // Interne détaché du fichier (copie d'un import précédent sur l'autre poste) daté le
        // même jour qu'un interne d'un cycle en base : c'est ce contrôle (même appareil, type,
        // échéance et jour de réalisation), même déjà reconnu pour une autre ligne du fichier
        // (sa ligne rattachée), mais pour une seule ligne détachée (`detaches`) : deux lignes
        // détachées du fichier ne se fondent pas en une.
        let detache_date = !externe_du_fichier && cq["controle_externe_id"].is_null() && fichier.1.is_some();
        // Plusieurs lignes détachées du fichier le même jour (deux contrôles, réalisés par
        // deux personnes) : l'interne de la base (rattaché, ou détaché par un import
        // précédent) revient à celle qui porte la même réalisation (réalisé par, observations,
        // organisme), quel que soit l'ordre du fichier ; l'autre est importée détachée (sa
        // trace n'est pas perdue).
        let detachees_du_groupe = detachees_par_groupe.get(&(cq["type_"].as_str(), cq["appareil_id"].as_i64(), echeance.clone()));
        let revient_a_une_autre = |base: &Textes| {
            textes_ligne(cq) != *base
                && detachees_du_groupe.is_some_and(|groupe| {
                    groupe.iter().any(|autre| {
                        !std::ptr::eq(*autre, cq) && realisation_fichier(autre) == fichier && textes_ligne(autre) == *base
                    })
                })
        };
        let possibles: Vec<(i64, (bool, Option<String>), Textes)> = candidats
            .into_iter()
            .map(|(id, externe, date, statut, t)| (id, externe, realisation(Some(statut.as_str()), date.as_deref()), t))
            .filter(|(id, externe, base, t)| {
                (!utilises.contains(id)
                    && (externe_du_fichier || externe.is_none() || *externe == rattachement)
                    && !(detache_date && revient_a_une_autre(t)))
                    || (detache_date && externe.is_some() && *base == fichier && !detaches.contains(id) && !revient_a_une_autre(t))
            })
            .map(|(id, _, base, t)| (id, base, t))
            .filter(|(_, base, _)| realisations_compatibles(externe_du_fichier, &fichier, base, &aujourd_hui))
            .collect();
        // Même réalisation et mêmes textes d'abord, puis même réalisation, puis la première.
        let textes_fichier = textes_ligne(cq);
        Ok(possibles
            .iter()
            .find(|(_, base, t)| *base == fichier && *t == textes_fichier)
            .or_else(|| possibles.iter().find(|(_, base, _)| *base == fichier))
            .or_else(|| possibles.first())
            .map(|c| c.0))
    };
    // Écart en jours entre deux dates AAAA-MM-JJ (`None` si l'une n'est pas une date).
    let ecart_jours = |a: &str, b: &str| -> Option<i64> {
        let jour = |d: &str| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
        Some((jour(a)? - jour(b)?).num_days().abs())
    };
    // Interne planifié du cycle `rattachement` (l'externe déjà en base) : le même contrôle
    // qu'un interne réalisé du fichier (réalisé sur l'autre poste), l'id du fichier d'abord,
    // puis l'échéance la plus proche. Même jalon : échéances à 31 jours au plus (le trigger a
    // pu produire deux dates pour un jalon, formule bornée au dernier jour du mois ou non ;
    // deux internes de même type d'un cycle sont à 6 mois d'écart). Jamais un jalon qui a
    // déjà un interne réalisé de ce type dans le cycle (deux réalisations pour un jalon), sauf
    // l'interne qui porte l'id de la ligne du fichier (c'est lui que l'autre poste a réalisé :
    // sinon ce doublon hérité resterait en retard). Un autre interne planifié d'un jalon déjà
    // réalisé reste tel quel (doublon hérité, à saisir ou corriger sur la fiche).
    let interne_planifie = |cq: &serde_json::Value, rattachement: i64, utilises: &std::collections::HashSet<i64>| -> Result<Option<i64>, String> {
        let candidats: Vec<(i64, String)> = conn
            .prepare(concat!(
                "SELECT c.id, substr(",
                date_trim!("c.date_echeance"),
                ", 1, 10) FROM controle_qualite c WHERE c.appareil_id IS ?1 AND c.type IS ?2 AND ABS(julianday(substr(",
                date_trim!("c.date_echeance"),
                ", 1, 10)) - julianday(?3)) <= 31 AND c.controle_externe_id = ?4 AND ",
                non_realise!("c"),
                " AND (c.id IS ?5 OR NOT EXISTS (SELECT 1 FROM controle_qualite r WHERE r.controle_externe_id = c.controle_externe_id \
                   AND r.type = c.type AND r.id <> c.id AND NOT ",
                non_realise!("r"),
                " AND ABS(julianday(substr(",
                date_trim!("r.date_echeance"),
                ", 1, 10)) - julianday(substr(",
                date_trim!("c.date_echeance"),
                ", 1, 10))) <= 31)) ORDER BY c.id IS ?5 DESC, ABS(julianday(substr(",
                date_trim!("c.date_echeance"),
                ", 1, 10)) - julianday(?3)), c.id"
            ))
            .and_then(|mut st| {
                st.query_map(
                    rusqlite::params![cq["appareil_id"].as_i64(), cq["type_"].as_str(), echeance_fichier(cq), rattachement, cq["id"].as_i64()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?
                .collect()
            })
            .map_err(fail())?;
        // L'interne planifié qui porte l'id d'une autre ligne du fichier revient à cette
        // ligne-là (quel que soit l'ordre du fichier) si elle le réclamerait : même appareil,
        // type et externe du fichier, même jalon, et une réalisation qui s'y reporterait
        // (`report_possible` : une ligne sans date valide ne bloque pas une autre ligne). Les
        // ids sont attribués sur chaque poste : le même numéro peut désigner un contrôle sans
        // rapport (autre cycle).
        for (id, echeance) in candidats {
            if utilises.contains(&id) {
                continue;
            }
            let mut reclame = false;
            if Some(id) != cq["id"].as_i64() {
                for autre in lignes_par_id.get(&id).into_iter().flatten() {
                    if autre["appareil_id"].as_i64() == cq["appareil_id"].as_i64()
                        && autre["type_"].as_str() == cq["type_"].as_str()
                        && autre["controle_externe_id"].as_i64() == cq["controle_externe_id"].as_i64()
                        && echeance_fichier(autre).and_then(|e| ecart_jours(&e, &echeance)).is_some_and(|j| j <= 31)
                        && report_possible(conn, id, autre, &aujourd_hui)?
                    {
                        reclame = true;
                        break;
                    }
                }
            }
            if !reclame {
                return Ok(Some(id));
            }
        }
        Ok(None)
    };
    // Copie détachée, laissée par un import précédent, de la ligne `cq` du fichier dont la
    // réalisation vient d'être reportée sur l'interne du cycle : même appareil, type,
    // échéance, et même réalisation (date, réalisé par, observations, organisme, blancs autour
    // ignorés : `str::trim`, comme partout). Elle ne porte rien de plus que l'interne du cycle :
    // elle y est fondue (supprimée), sinon l'historique montrerait deux fois le même contrôle.
    // Jamais une ligne de la base qui est elle-même une ligne rattachée du fichier (même id,
    // appareil, type et échéance) : elle sera reconnue quand cette ligne sera traitée. Une
    // ligne détachée du fichier sous cet id (la même copie, revenue de l'autre poste) est
    // fondue aussi : elle sera reconnue comme l'interne du cycle (`deja_en_base`). Les internes
    // rattachés du fichier sont traités avant les détachés : l'ordre du fichier ne change rien.
    let copie_detachee = |cq: &serde_json::Value, utilises: &std::collections::HashSet<i64>| -> Result<Option<i64>, String> {
        let texte = |v: Option<&str>| v.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        #[allow(clippy::type_complexity)]
        let lignes: Vec<(i64, Option<String>, Option<String>, Option<String>)> = conn
            .prepare(concat!(
                "SELECT id, realise_par, observations, organisme FROM controle_qualite WHERE controle_externe_id IS NULL \
                 AND appareil_id IS ?1 AND type IS ?2 AND statut = 'realise' AND substr(",
                date_trim!("date_echeance"),
                ", 1, 10) IS ?3 AND substr(",
                date_trim!("date_realisation"),
                ", 1, 10) IS ?4 ORDER BY id IS ?5 DESC, id"
            ))
            .and_then(|mut st| {
                st.query_map(
                    rusqlite::params![
                        cq["appareil_id"].as_i64(),
                        cq["type_"].as_str(),
                        echeance_fichier(cq),
                        realisation_fichier(cq).1,
                        cq["id"].as_i64(),
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?
                .collect()
            })
            .map_err(fail())?;
        let ligne_du_fichier = |id: i64| {
            lignes_par_id.get(&id).is_some_and(|lignes| {
                lignes.iter().any(|autre| {
                    !autre["controle_externe_id"].is_null()
                        && autre["appareil_id"].as_i64() == cq["appareil_id"].as_i64()
                        && autre["type_"].as_str() == cq["type_"].as_str()
                        && echeance_fichier(autre) == echeance_fichier(cq)
                })
            })
        };
        Ok(lignes
            .into_iter()
            .find(|(id, realise_par, observations, organisme)| {
                !utilises.contains(id)
                    && (Some(*id) == cq["id"].as_i64() || !ligne_du_fichier(*id))
                    && texte(realise_par.as_deref()) == texte(cq["realise_par"].as_str())
                    && texte(observations.as_deref()) == texte(cq["observations"].as_str())
                    && texte(organisme.as_deref()) == texte(cq["organisme"].as_str())
            })
            .map(|l| l.0))
    };
    // Contrôles de la base à vérifier : id → (appareil, type, externe, échéance) au moment du
    // signalement. Libellés à la fin de l'import (`libelles_a_verifier`) : une ligne réalisée
    // depuis par une autre ligne du fichier n'est plus à vérifier, une ligne supprimée par le
    // nettoyage des doublons est remplacée par l'interne non réalisé qui reste à son jalon.
    let mut a_verifier = std::collections::BTreeMap::new();
    let signale = |id: i64| -> Result<(Option<i64>, String, Option<i64>, String), String> {
        conn.query_row(
            concat!(
                "SELECT appareil_id, type, controle_externe_id, substr(",
                date_trim!("date_echeance"),
                ", 1, 10) FROM controle_qualite WHERE id = ?1"
            ),
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, Option<String>>(3)?.unwrap_or_default())),
        )
        .map_err(fail())
    };
    // Nouveaux ids : au-delà de tous les ids de la base et du fichier.
    let max_base: i64 = conn
        .query_row("SELECT COALESCE(MAX(id), 0) FROM controle_qualite", [], |r| r.get(0))
        .map_err(fail())?;
    let mut prochain_id = controles.iter().filter_map(|c| c["id"].as_i64()).fold(max_base, i64::max) + 1;
    conn.execute("INSERT OR IGNORE INTO cq_generation_suspendue (id) VALUES (1)", [])
        .map_err(fail())?;
    let mut added = 0;
    let mut importes = std::collections::HashSet::new();
    // Lignes de la base reconnues comme une ligne du fichier (`deja_en_base`).
    let mut utilises = std::collections::HashSet::new();
    // Internes rattachés de la base reconnus comme une ligne détachée du fichier.
    let mut detaches = std::collections::HashSet::new();
    // Externe du fichier → id sous lequel il a été importé.
    let mut externes_importes = std::collections::HashMap::new();
    // Contrôle créé par l'import : tracé comme une création à la saisie.
    let inserer = |cq: &serde_json::Value, id: Option<i64>, controle_externe_id: Option<i64>| conn.execute(
        "INSERT OR IGNORE INTO controle_qualite \
         (id, appareil_id, type, date_realisation, date_echeance, \
          controle_externe_id, organisme, realise_par, statut, observations) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        rusqlite::params![
            id,
            cq["appareil_id"].as_i64(),
            cq["type_"].as_str(),
            cq["date_realisation"].as_str(),
            cq["date_echeance"].as_str(),
            controle_externe_id,
            cq["organisme"].as_str(),
            cq["realise_par"].as_str(),
            cq["statut"].as_str(),
            cq["observations"].as_str(),
        ],
    ).and_then(|rows| {
        // Id lu avant d'écrire le journal (qui change le dernier id inséré).
        let nouvel = conn.last_insert_rowid();
        if rows == 1 {
            crate::db::journaliser(conn, "CREATION", "controle_qualite", Some(nouvel), false)?;
        }
        Ok((rows, nouvel))
    }).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL));
    let libre = |id: Option<i64>, utilises: &std::collections::HashSet<i64>| id.is_some_and(|i| !utilises.contains(&i));
    // Externes d'abord, puis internes rattachés, puis internes détachés (copies d'un import
    // précédent : l'interne du cycle qu'elles copient est réalisé avant, `copie_detachee`).
    let est_externe = |c: &&serde_json::Value| c["type_"].as_str() == Some("externe");
    let rattache = |c: &&serde_json::Value| !est_externe(c) && !c["controle_externe_id"].is_null();
    let externes_d_abord = controles.iter().filter(est_externe)
        .chain(controles.iter().filter(rattache))
        .chain(controles.iter().filter(|c| !est_externe(c) && !rattache(c)));
    let mut correspondances: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for cq in externes_d_abord {
        let id_fichier = cq["id"].as_i64();
        let mut correspond = |base: i64| {
            if let Some(f) = id_fichier {
                correspondances.entry(f).or_insert(base);
            }
        };
        // Appareil du fichier différent de l'appareil de même id en base : ses contrôles n'y
        // sont pas rattachés (ils changeraient les cycles d'un autre appareil).
        if cq["appareil_id"].as_i64().is_some_and(|a| appareils_differents.contains(&a)) {
            continue;
        }
        let externe = est_externe(&cq);
        let externe_fichier = if externe { None } else { cq["controle_externe_id"].as_i64() };
        // Interne d'un externe importé (éventuellement sous un nouvel id) : il lui reste rattaché.
        let cycle_importe = externe_fichier.and_then(|e| externes_importes.get(&e).copied());
        let mut controle_externe_id = cycle_importe;
        // Externe de rattachement en base, pour reconnaître le même interne déjà importé.
        let mut rattachement = None;
        if let (Some(e), None) = (externe_fichier, cycle_importe) {
            // Externe déjà en base (qui a déjà ses 3 internes), non importé (ligne refusée) ou
            // absent du fichier : jamais rattaché à l'id du fichier (pris, peut-être, par un
            // autre contrôle). Les internes planifiés sont ignorés, les internes réalisés
            // (traces réglementaires) importés sans rattachement (historique), y compris un
            // « Réalisé » sans date.
            let realise = cq["statut"].as_str() == Some("realise")
                || !crate::commands::controle_qualite::date_vide(cq["date_realisation"].as_str());
            if !realise {
                continue;
            }
            rattachement = externes_deja_presents.get(&e).copied();
            controle_externe_id = None;
        }
        let pris = id_fichier.map(&en_base).transpose()?.flatten();
        // Interne réalisé sur l'autre poste, encore planifié dans le cycle en base : sa
        // réalisation y est reportée (sinon il resterait dû / en retard). Avant toute ligne
        // déjà en base, sous l'id du fichier ou un autre : une copie détachée laissée par un
        // import précédent ne dispense pas de réaliser l'interne du cycle (elle est fondue
        // dans l'interne du cycle s'il porte désormais la même réalisation). Si la
        // réalisation ne peut pas être reportée (date absente, future, avant l'externe),
        // l'interne planifié est signalé à chaque import, et la ligne du fichier importée
        // détachée (trace) une seule fois.
        let planifie = rattachement.map(|r| interne_planifie(cq, r, &utilises)).transpose()?.flatten();
        if let Some(planifie) = planifie {
            match reporter_realisation(conn, planifie, cq, &aujourd_hui)? {
                Some(true) => {
                    utilises.insert(planifie);
                    correspond(planifie);
                    if let Some(copie) = copie_detachee(cq, &utilises)? {
                        conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [copie]).map_err(fail())?;
                        eprintln!("[import] contrôle qualité {} : copie détachée fondue dans l'interne {} du cycle", copie, planifie);
                    }
                    added += 1;
                    continue;
                }
                Some(false) => {
                    a_verifier.insert(planifie, signale(planifie)?);
                }
                None => {}
            }
        }
        match (&pris, cycle_importe) {
            // Le même interne, détaché depuis l'export : rattaché à nouveau, sans copie. Ligne
            // déjà en base : hors normalisation (son statut ne change pas, décision H3).
            // Une ligne de la base n'est reconnue qu'une fois par import (`utilises`).
            (Some(ligne), Some(externe_importe))
                if ligne.externe.is_none() && libre(id_fichier, &utilises) && meme_controle(cq, ligne) =>
            {
                let Some(id) = id_fichier else { continue };
                conn.execute(
                    "UPDATE controle_qualite SET controle_externe_id = ?1 WHERE id = ?2",
                    rusqlite::params![externe_importe, id],
                )
                .map_err(fail())?;
                utilises.insert(id);
                correspond(id);
                if reporter_realisation(conn, id, cq, &aujourd_hui)? == Some(false) {
                    a_verifier.insert(id, signale(id)?);
                }
                added += 1;
                continue;
            }
            // Même contrôle déjà en base sous cet id (réimport) : seule une réalisation saisie
            // depuis sur l'autre poste (date complétée ou corrigée) y est reportée.
            (Some(ligne), None) if libre(id_fichier, &utilises) && meme_controle(cq, ligne) => {
                let Some(id) = id_fichier else { continue };
                utilises.insert(id);
                correspond(id);
                match reporter_realisation(conn, id, cq, &aujourd_hui)? {
                    Some(true) => added += 1,
                    Some(false) => {
                        a_verifier.insert(id, signale(id)?);
                    }
                    None => {}
                }
                continue;
            }
            _ => {}
        }
        // Même contrôle déjà importé sous un autre id : pas de copie à chaque import.
        let deja = if cycle_importe.is_none() { deja_en_base(cq, rattachement, &utilises, &detaches)? } else { None };
        if let Some(present) = deja {
            utilises.insert(present);
            correspond(present);
            if !externe && cq["controle_externe_id"].is_null() {
                detaches.insert(present);
            }
            if let (true, Some(f)) = (externe, id_fichier) {
                externes_deja_presents.insert(f, present);
            }
            match reporter_realisation(conn, present, cq, &aujourd_hui)? {
                Some(true) => added += 1,
                Some(false) => {
                    a_verifier.insert(present, signale(present)?);
                }
                None => {}
            }
            continue;
        }
        // Id pris par un autre contrôle : nouvel id (le cycle importé garde ses 3 internes).
        let id = if pris.is_some() {
            prochain_id += 1;
            Some(prochain_id - 1)
        } else {
            id_fichier
        };
        let (rows, nouvel) = inserer(cq, id, controle_externe_id)?;
        if rows > 0 {
            correspond(nouvel);
            importes.insert(nouvel);
            utilises.insert(nouvel);
            if let (true, Some(f)) = (externe, id_fichier) {
                externes_importes.insert(f, nouvel);
            }
        }
        added += rows;
    }
    conn.execute("DELETE FROM cq_generation_suspendue", [])
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    crate::commands::controle_qualite::nettoyer_cq_internes_doublons(conn)
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    // Même normalisation statut ⇔ date que la migration 4 (fichier d'une ancienne version),
    // limitée aux lignes importées : une ligne déjà en base (normalisée par la migration 4,
    // ou laissée telle quelle) ne change pas à cause d'un import sans rapport.
    let bilan = crate::commands::controle_qualite::normaliser_statuts_cq_portee(
        conn,
        &crate::commands::controle_qualite::aujourd_hui(),
        Some(&importes),
    )
    .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    if !bilan.laisses.is_empty() {
        eprintln!("[import] contrôles qualité incohérents laissés tels quels : {:?}", bilan.laisses);
    }
    // Externe réalisé importé à côté d'un externe planifié de même appareil et même échéance
    // (jamais fondus) : le planifié est conservé, signalé comme doublon probable (une fois par
    // externe planifié, même si deux appareils portent la même désignation). Après la
    // normalisation, avec les mêmes blancs que partout ailleurs (`non_realise!`).
    let mut doublons = std::collections::BTreeMap::new();
    for nouvel in externes_importes.values() {
        let lignes: Vec<(i64, String)> = conn
            .prepare(concat!(
                "SELECT p.id, COALESCE(NULLIF(TRIM(a.designation), ''), '(sans désignation)'), substr(",
                date_trim!("p.date_echeance"),
                ", 1, 10) FROM controle_qualite n \
                 JOIN controle_qualite p ON p.appareil_id = n.appareil_id AND p.type = 'externe' AND p.id <> n.id \
                   AND substr(",
                date_trim!("p.date_echeance"),
                ", 1, 10) = substr(",
                date_trim!("n.date_echeance"),
                ", 1, 10) \
                 JOIN appareil a ON a.id = n.appareil_id \
                 WHERE n.id = ?1 AND NOT ",
                non_realise!("n"),
                " AND ",
                non_realise!("p")
            ))
            .and_then(|mut st| {
                st.query_map([nouvel], |r| {
                    let (id, designation, echeance): (i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
                    Ok((id, format!("{} — {}", designation, jj_mm_aaaa(&echeance))))
                })?
                .collect()
            })
            .map_err(fail())?;
        doublons.extend(lignes);
    }
    let mut externes_planifies_en_double: Vec<String> = doublons.into_values().collect();
    externes_planifies_en_double.sort();
    let mut libelles = libelles_a_verifier(conn, &a_verifier, &aujourd_hui)?;
    // Ligne importée dont la date de réalisation n'est pas une date (« 15/03/2025 ») : laissée
    // telle quelle par la normalisation, signalée à vérifier (date à corriger sur la fiche).
    for id in &bilan.laisses {
        let ligne: Option<(String, String, String, Option<String>)> = conn
            .query_row(
                concat!(
                    "SELECT ",
                    libelle_appareil!(),
                    ", c.type, substr(",
                    date_trim!("c.date_echeance"),
                    ", 1, 10), c.date_realisation FROM controle_qualite c LEFT JOIN appareil a ON a.id = c.appareil_id WHERE c.id = ?1"
                ),
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default(), r.get(3)?)),
            )
            .map(Some)
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
            .map_err(fail())?;
        if let Some((designation, type_, echeance, Some(date))) = ligne
            && !crate::commands::controle_qualite::date_vide(Some(&date))
            && crate::commands::controle_qualite::jour_saisi(Some(&date)).is_none_or(|j| crate::validators::validate_date(&j).is_err())
        {
            libelles.insert(*id, format!("{} — {} — {}", designation, libelle_type(&type_), jj_mm_aaaa(&echeance)));
        }
    }
    let mut controles_a_verifier: Vec<String> = libelles.into_values().collect();
    // Une entrée par contrôle, même si deux libellés sont identiques.
    controles_a_verifier.sort();
    Ok(BilanImportCq { ajoutes: added, correspondances, externes_planifies_en_double, controles_a_verifier })
}

/// Libellés « désignation — type — JJ/MM/AAAA » des contrôles à vérifier, à la fin de l'import
/// (après le nettoyage des doublons), un par contrôle de la base encore à vérifier :
/// - ligne toujours là sans date de réalisation valide (interne planifié, ou ligne
///   « Réalisé » sans date ou datée dans le futur, « Date à compléter / à vérifier ») :
///   elle-même ;
/// - ligne datée depuis (par une autre ligne du fichier) : plus à vérifier ;
/// - ligne supprimée par le nettoyage : l'interne non réalisé qui reste à son jalon (même
///   appareil, type et externe, échéances à 31 jours au plus), s'il y en a un.
#[allow(clippy::type_complexity)]
fn libelles_a_verifier(
    conn: &rusqlite::Connection,
    a_verifier: &std::collections::BTreeMap<i64, (Option<i64>, String, Option<i64>, String)>,
    aujourd_hui: &str,
) -> Result<std::collections::BTreeMap<i64, String>, String> {
    let fail = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let mut libelles = std::collections::BTreeMap::new();
    for (id, (appareil, type_, externe, echeance)) in a_verifier {
        let restant: Option<i64> = conn
            .query_row(
                concat!(
                    "SELECT c.id FROM controle_qualite c WHERE (c.id = ?1 AND NOT (substr(",
                    date_trim!("COALESCE(c.date_realisation, '')"),
                    ", 1, 10) BETWEEN '0000-01-01' AND ?6)) OR (",
                    non_realise!("c"),
                    " AND NOT EXISTS (SELECT 1 FROM controle_qualite x WHERE x.id = ?1) \
                       AND c.appareil_id IS ?2 AND c.type = ?3 AND c.controle_externe_id IS ?4 \
                       AND ABS(julianday(substr(",
                    date_trim!("c.date_echeance"),
                    ", 1, 10)) - julianday(?5)) <= 31) ORDER BY c.id = ?1 DESC, ABS(julianday(substr(",
                    date_trim!("c.date_echeance"),
                    ", 1, 10)) - julianday(?5)), c.id LIMIT 1"
                ),
                rusqlite::params![id, appareil, type_, externe, echeance, aujourd_hui],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
            .map_err(fail())?;
        let Some(restant) = restant else { continue };
        let libelle = conn
            .query_row(
                concat!(
                    "SELECT ",
                    libelle_appareil!(),
                    ", c.type, substr(",
                    date_trim!("c.date_echeance"),
                    ", 1, 10) FROM controle_qualite c LEFT JOIN appareil a ON a.id = c.appareil_id WHERE c.id = ?1"
                ),
                [restant],
                |r| {
                    let (designation, type_, echeance): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
                    Ok(format!("{} — {} — {}", designation, libelle_type(&type_), jj_mm_aaaa(&echeance)))
                },
            )
            .map_err(fail())?;
        libelles.insert(restant, libelle);
    }
    Ok(libelles)
}

/// AAAA-MM-JJ → JJ/MM/AAAA (affichage) ; inchangé si ce n'est pas une date ISO.
fn jj_mm_aaaa(iso: &str) -> String {
    match (iso.get(0..4), iso.get(5..7), iso.get(8..10)) {
        (Some(a), Some(m), Some(j)) if iso.len() == 10 => format!("{}/{}/{}", j, m, a),
        _ => iso.to_string(),
    }
}

#[tauri::command]
pub async fn choose_save_path(
    session: tauri::State<'_, auth_totp::SessionState>,
    default_name: String,
) -> Result<Option<String>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(&default_name)
        .add_filter("PCR Export", &["pcrexp"])
        .save_file()
        .await;
    Ok(handle.map(|h| h.path().to_string_lossy().to_string()))
}

/// Écrit `contenu` dans `dest` sans jamais laisser de fichier partiel : fichier temporaire
/// voisin (même dossier, donc même volume), synchronisé sur disque puis renommé. En cas
/// d'échec (disque plein, clé USB retirée…), le temporaire est supprimé et un fichier déjà
/// présent à `dest` (sauvegarde précédente) reste intact.
///
/// Comme l'ancienne écriture directe (`fs::write`) : un fichier existant en lecture seule est
/// refusé (jamais remplacé), un lien symbolique est suivi (son fichier cible est remplacé, pas
/// le lien), et un dossier où l'on peut modifier le fichier sans pouvoir y créer d'entrée
/// (dossier partagé) est encore accepté par une écriture directe.
#[cfg(test)]
fn ecrire_fichier_atomique(dest: &std::path::Path, contenu: &[u8]) -> std::io::Result<()> {
    ecrire_fichier_atomique_depuis(dest, &mut std::io::Cursor::new(contenu))
}

/// Écriture directe (sans temporaire), comme `fs::write`, depuis `source`.
fn ecrire_direct(dest: &std::path::Path, source: &mut dyn Read) -> std::io::Result<()> {
    let mut f = fs::File::create(dest)?;
    std::io::copy(source, &mut f)?;
    f.flush()
}

/// `ecrire_fichier_atomique` dont le contenu est lu au fil de l'eau dans `source` (sauvegarde
/// par morceaux, sans limite de taille : jamais en mémoire en entier).
fn ecrire_fichier_atomique_depuis(dest: &std::path::Path, source: &mut dyn Read) -> std::io::Result<()> {
    // Lien symbolique : écrire à côté du fichier qu'il désigne. Lien cassé : écriture directe,
    // comme `fs::write` (qui crée la cible).
    let dest_reel = match fs::symlink_metadata(dest) {
        Ok(m) if m.file_type().is_symlink() => match fs::canonicalize(dest) {
            Ok(cible) => cible,
            Err(_) => return ecrire_direct(dest, source),
        },
        _ => dest.to_path_buf(),
    };
    let dest = dest_reel.as_path();
    let existant = fs::metadata(dest).ok().filter(|m| m.is_file());
    if let Some(m) = &existant
        && fichier_non_modifiable(dest, m)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "fichier existant en lecture seule",
        ));
    }

    let nom = dest
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "nom de fichier absent"))?;
    let mut alea = [0u8; 8];
    OsRng.unwrap_err().fill_bytes(&mut alea);
    let suffixe: String = alea.iter().map(|b| format!("{:02x}", b)).collect();
    let mut nom_tmp = std::ffi::OsString::from(".");
    nom_tmp.push(nom);
    nom_tmp.push(format!(".{}.tmp", suffixe));
    let tmp = dest.with_file_name(nom_tmp);

    // Temporaire créé sans suivre de lien (`create_new`). Unix : lisible par le seul utilisateur
    // (0600). Windows : droits hérités du dossier choisi, sans DACL privée : la sauvegarde est
    // chiffrée et doit rester lisible sur le poste qui l'importe (clé USB, partage réseau).
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = match options.open(&tmp) {
        Ok(f) => f,
        // Aucune entrée ne peut être créée dans ce dossier : écriture directe, comme avant
        // (refusée à son tour si le fichier lui-même n'est pas modifiable).
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return ecrire_direct(dest, source),
        Err(e) => return Err(e),
    };
    // Fichier remplacé : ses droits Unix (et, sous Windows, son attribut lecture seule) sont
    // gardés, comme avec `fs::write` ; nouveau fichier : 0600 sous Unix. `synchroniser` :
    // `FlushFileBuffers` sous Windows, `F_FULLFSYNC` sous macOS.
    let resultat = std::io::copy(source, &mut f)
        .and_then(|_| match &existant {
            Some(m) => f.set_permissions(m.permissions()),
            None => Ok(()),
        })
        .and_then(|_| synchroniser(&f));
    drop(f);
    let resultat = resultat.and_then(|_| crate::fichiers_prives::renommer_durable(&tmp, dest));
    if resultat.is_err() {
        let _ = fs::remove_file(&tmp);
        return resultat;
    }
    // Le renommage lui-même rendu durable (Windows : `MOVEFILE_WRITE_THROUGH` dans
    // `renommer_durable` ; Unix : synchronisation du dossier parent).
    #[cfg(unix)]
    if let Some(dossier) = dest.parent()
        && let Ok(d) = fs::File::open(if dossier.as_os_str().is_empty() { std::path::Path::new(".") } else { dossier })
    {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Fichier existant que `fs::write` n'aurait pas pu modifier : attribut lecture seule, ou
/// ouverture en écriture refusée (fichier d'un autre utilisateur, droits retirés au
/// propriétaire, ACL). Le renommage le remplacerait sinon dès que le dossier est modifiable.
/// L'ouverture sans `truncate` ne modifie pas le fichier.
fn fichier_non_modifiable(dest: &std::path::Path, m: &fs::Metadata) -> bool {
    m.permissions().readonly()
        || matches!(
            fs::OpenOptions::new().write(true).open(dest),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied
        )
}

/// Synchronisation du fichier temporaire. Sur macOS, `sync_all` passe par `F_FULLFSYNC`, que
/// certains systèmes de fichiers refusent (partage réseau…) : repli sur `fsync`, comme SQLite,
/// sinon l'enregistrement y échouerait alors que l'ancienne écriture directe y réussissait.
/// Une vraie erreur d'écriture fait échouer les deux : l'erreur d'origine est rendue.
fn synchroniser(f: &fs::File) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let repli = || {
        use std::os::unix::io::AsRawFd;
        // SAFETY: descripteur valide, détenu par `f` pendant tout l'appel.
        if unsafe { libc::fsync(f.as_raw_fd()) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    };
    #[cfg(not(target_os = "macos"))]
    let repli = || Err(std::io::Error::other("pas de repli"));
    synchroniser_avec(f.sync_all(), repli)
}

fn synchroniser_avec(
    complet: std::io::Result<()>,
    repli: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    complet.or_else(|e| repli().map_err(|_| e))
}

/// Enregistre la sauvegarde chiffrée préparée par `data_export_encrypted` (`fichier`) à
/// l'emplacement choisi dans la fenêtre d'enregistrement : copie au fil de l'eau, écriture
/// atomique. La sauvegarde préparée est gardée (nouvel enregistrement possible) jusqu'à
/// `data_export_abandonner`, au prochain export ou au prochain démarrage.
#[tauri::command]
pub async fn save_export_file(
    app_handle: tauri::AppHandle,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
    fichier: String,
    dest_path: String,
) -> Result<String, String> {
    auth_totp::ensure_authenticated(&session)?;

    if dest_path.is_empty() || dest_path.contains('\0') {
        return Err("Emplacement d'enregistrement invalide. Choisissez un dossier et un nom de fichier dans la fenêtre d'enregistrement.".to_string());
    }
    // No confinement applied to dest_path because it is chosen by the user via the native save dialog.
    if !std::path::Path::new(&dest_path).is_absolute() {
        return Err("Emplacement d'enregistrement invalide. Choisissez un dossier et un nom de fichier dans la fenêtre d'enregistrement.".to_string());
    }

    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    sauvegarde_flux::chemin_en_cours(&dossier, Sens::Export, &fichier)?;
    let mut f = sauvegarde_flux::ouvrir_en_cours(&dossier, Sens::Export, &fichier, false).map_err(|_| "La sauvegarde à enregistrer est introuvable (fenêtre fermée ou application redémarrée). Relancez l'export.".to_string())?;
    let dest = dest_path.clone();
    tauri::async_runtime::spawn_blocking(move || ecrire_fichier_atomique_depuis(std::path::Path::new(&dest), &mut f))
        .await
        .map_err(|e| {
            eprintln!("[export] enregistrement: {}", e);
            "Erreur interne pendant l'enregistrement de la sauvegarde. Réessayez.".to_string()
        })?
        .map_err(|e| {
            eprintln!("[export] écriture {}: {}", dest_path, e);
            "Impossible d'enregistrer le fichier à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier (ex. Documents ou Bureau) et qu'il reste de l'espace disque.".to_string()
        })?;
    // Rappel de sauvegarde (lot W2) : sauvegarde enregistrée, compteur remis à zéro. Un échec
    // ici ne remet pas en cause la sauvegarde écrite (le rappel restera affiché).
    // Base fermée (verrouillage entre la préparation et l'enregistrement) : notée à la connexion.
    match state.get() {
        Ok(conn) => {
            let _ = crate::commands::parametres::noter_sauvegarde(&conn, &fichier);
        }
        Err(_) => crate::commands::parametres::noter_plus_tard(&fichier),
    }
    Ok(dest_path)
}

/// Fenêtre d'export fermée : la sauvegarde chiffrée préparée est supprimée.
#[tauri::command]
pub async fn data_export_abandonner(
    app_handle: tauri::AppHandle,
    session: tauri::State<'_, auth_totp::SessionState>,
    fichier: String,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    sauvegarde_flux::supprimer_en_cours(&dossier, Sens::Export, &fichier);
    Ok(())
}

/// Morceau transmis par la fenêtre : 16 Mio au plus une fois décodé (la fenêtre envoie 4 Mio).
const MORCEAU_IMPORT_MAX_B64: usize = 16 * 1024 * 1024 / 3 * 4 + 4;

/// Début de la transmission d'une sauvegarde à importer (fichier choisi dans la fenêtre, lu par
/// morceaux) : fichier vide créé dans le dossier de l'application, identifiant rendu. Une
/// transmission précédente non terminée est supprimée.
#[tauri::command]
pub async fn data_import_fichier_debut(
    app_handle: tauri::AppHandle,
    session: tauri::State<'_, auth_totp::SessionState>,
) -> Result<String, String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    sauvegarde_flux::purger(&dossier, Sens::Import);
    let jeton = sauvegarde_flux::nouveau_jeton();
    sauvegarde_flux::creer_en_cours(&dossier, Sens::Import, &jeton).map_err(|e| {
        eprintln!("[import] fichier en cours: {:?}", e.kind());
        ERREUR_TRANSMISSION.to_string()
    })?;
    Ok(jeton)
}

const ERREUR_TRANSMISSION: &str = "Impossible de lire le fichier choisi dans l'application. Vérifiez l'espace disque disponible puis réessayez.";

/// Morceau suivant de la sauvegarde à importer (base64), ajouté à la fin du fichier en cours.
/// Le fichier reçu est celui choisi par l'utilisateur, tel quel (sauvegarde chiffrée).
#[tauri::command]
pub async fn data_import_fichier_ajouter(
    app_handle: tauri::AppHandle,
    session: tauri::State<'_, auth_totp::SessionState>,
    fichier: String,
    morceau: String,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    if morceau.len() > MORCEAU_IMPORT_MAX_B64 {
        return Err(ERREUR_TRANSMISSION.to_string());
    }
    let octets = general_purpose::STANDARD
        .decode(morceau.as_bytes())
        .map_err(|_| ERREUR_TRANSMISSION.to_string())?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    // Jamais créé ici : seul un fichier commencé par `data_import_fichier_debut` est complété.
    let mut f = sauvegarde_flux::ouvrir_en_cours(&dossier, Sens::Import, &fichier, true)
        .map_err(|_| sauvegarde_flux::JETON_INVALIDE.to_string())?;
    f.write_all(&octets).map_err(|e| {
        eprintln!("[import] fichier en cours: {:?}", e.kind());
        ERREUR_TRANSMISSION.to_string()
    })
}

/// Fenêtre d'import fermée ou nouveau fichier choisi : la sauvegarde transmise est supprimée.
#[tauri::command]
pub async fn data_import_fichier_abandonner(
    app_handle: tauri::AppHandle,
    session: tauri::State<'_, auth_totp::SessionState>,
    fichier: String,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    sauvegarde_flux::supprimer_en_cours(&dossier, Sens::Import, &fichier);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fichier complet, comme un export réel : appareils de la base cités par
    /// une ligne du fichier mais absents de ses listes y sont ajoutés (mêmes données, même
    /// horodatage de création, donc reconnus). Les tests des lignes orphelines appellent
    /// `super::importer_payload` sur le fichier tel quel.
    fn fichier_complet(conn: &rusqlite::Connection, payload: &ExportPayload) -> ExportPayload {
        let mut complet: ExportPayload = serde_json::from_value(serde_json::to_value(payload).unwrap()).unwrap();
        // Choix des établissements (jamais sérialisés) : gardés.
        complet.rattachements = payload.rattachements.clone();
        let cites = |listes: &[&Vec<serde_json::Value>], cle: &str| -> std::collections::BTreeSet<i64> {
            listes.iter().flat_map(|l| l.iter().filter_map(|x| x[cle].as_i64())).collect()
        };
        let appareils_cites = cites(
            &[
                &payload.verifications,
                &payload.controles_qualite,
                &payload.travailleurs_appareils,
                &payload.formations_appareils,
            ],
            "appareil_id",
        );
        for id in appareils_cites {
            if payload.appareils.iter().any(|a| a["id"].as_i64() == Some(id)) {
                continue;
            }
            let ligne = conn.query_row(
                "SELECT etablissement_id, designation, marque, modele, numero_serie, lieu_utilisation, \
                 annee_mise_en_service, utilisation_partagee, created_at FROM appareil WHERE id = ?1",
                [id],
                |r| Ok(json!({
                    "id": id,
                    "etablissement_id": r.get::<_, i64>(0)?,
                    "designation": r.get::<_, String>(1)?,
                    "marque": r.get::<_, Option<String>>(2)?,
                    "modele": r.get::<_, Option<String>>(3)?,
                    "numero_serie": r.get::<_, Option<String>>(4)?,
                    "lieu_utilisation": r.get::<_, Option<String>>(5)?,
                    "annee_mise_en_service": r.get::<_, Option<i64>>(6)?,
                    "utilisation_partagee": r.get::<_, i64>(7)?,
                    "created_at": r.get::<_, Option<String>>(8)?,
                })),
            );
            if let Ok(ligne) = ligne {
                complet.appareils.push(ligne);
            }
        }
        complet
    }

    /// Import d'un fichier complet (`fichier_complet`).
    fn importer_payload(tx: &rusqlite::Connection, payload: &ExportPayload) -> Result<ImportResultExtended, String> {
        super::importer_payload(tx, &fichier_complet(tx, payload), &[], None, &Default::default(), &Default::default(), &Default::default(), &crate::commands::controle_qualite::aujourd_hui())
    }

    #[test]
    fn test_export_import_chiffre_roundtrip() {
        let payload = ExportPayload {
            version: 2,
            exported_at: "2026-05-18T00:00:00Z".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "Test Etab"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})],
            appareils: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            travailleurs_appareils: vec![],
            formations_appareils: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            ..Default::default()
        };

        let code = "TESTCODE12";
        let (file_b64, code_formatted) = encrypt_payload(&payload, code).unwrap();

        let decrypted = decrypt_payload(&file_b64, &code_formatted).unwrap();

        assert_eq!(decrypted.version, 2);
        assert_eq!(decrypted.etablissements.len(), 1);
        assert_eq!(decrypted.etablissements[0]["denomination"], "Test Etab");
        assert_eq!(decrypted.travailleurs.len(), 1);
        assert_eq!(decrypted.travailleurs[0]["nom"], "Dupont");
        assert_eq!(decrypted.travailleurs[0]["prenom"], "Jean");
    }

    fn db_vide() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn
    }

    #[test]
    fn test_decrypt_avec_code_incorrect_echoue() {
        let payload = ExportPayload {
            version: 2,
            exported_at: "2026-05-18T00:00:00Z".to_string(),
            etablissements: vec![],
            travailleurs: vec![],
            appareils: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            travailleurs_appareils: vec![],
            formations_appareils: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            ..Default::default()
        };

        let (file_b64, _) = encrypt_payload(&payload, "CORRECT12").unwrap();

        let result = decrypt_payload(&file_b64, "WRONGCODE5");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Code incorrect"));
    }

    // ── Format chiffré des sauvegardes (lot Q) ──────────────────────────────

    /// Sauvegarde `PCREXP01` produite par le code de la 1.6 (avant le lot Q), code `FIXTR-V1AB2`.
    const FIXTURE_PCREXP01: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp01.pcrexp"));
    /// Sauvegarde `PCREXP02` produite par le lot Q, même contenu, code `FIXTR-V2CD3`.
    const FIXTURE_PCREXP02: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp02.pcrexp"));
    /// Sauvegarde `PCREXP03` produite par le lot S (base64 du fichier), même contenu et un
    /// document joint, code `FXTR-V3EF-GH4J-K5MN`.
    const FIXTURE_PCREXP03: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp03.pcrexp"));
    const CODE_FIXTURE_V3: &str = "FXTR-V3EF-GH4J-K5MN";
    /// Contenu du document joint de la fixture `PCREXP03`.
    const DOCUMENT_FIXTURE_V3: &[u8] = b"%PDF-1.7 document fictif de la fixture PCREXP03";

    fn octets(b64: &str) -> Vec<u8> {
        general_purpose::STANDARD.decode(b64.trim()).unwrap()
    }

    fn verifier_contenu_fixture(p: &ExportPayload) {
        assert_eq!(p.version, 4);
        assert_eq!(p.etablissements.len(), 1);
        assert_eq!(p.etablissements[0]["denomination"], "Établissement fictif (fixture)");
        assert_eq!(p.travailleurs[0]["nom"], "Fictif");
        assert_eq!(p.travailleurs[0]["prenom"], "Alice");
    }

    #[test]
    fn sauvegarde_pcrexp01_d_avant_le_lot_q_toujours_lue() {
        assert!(octets(FIXTURE_PCREXP01).starts_with(b"PCREXP01"));
        let p = lire_fichier_import(FIXTURE_PCREXP01.trim(), "fixtr-v1ab2").unwrap();
        verifier_contenu_fixture(&p);
        let err = lire_fichier_import(FIXTURE_PCREXP01.trim(), "FIXTR-V1AB3").unwrap_err();
        assert_eq!(err, ERREUR_CODE);
    }

    #[test]
    fn sauvegarde_pcrexp02_fixture_lue() {
        assert!(octets(FIXTURE_PCREXP02).starts_with(b"PCREXP02"));
        let p = lire_fichier_import(FIXTURE_PCREXP02.trim(), "FIXTR V2CD3").unwrap();
        verifier_contenu_fixture(&p);
        assert_eq!(lire_fichier_import(FIXTURE_PCREXP02.trim(), "FIXTR-V1AB2").unwrap_err(), ERREUR_CODE);
    }

    /// Récepteur de test : contenus des documents reçus.
    struct Recu<'a>(&'a mut Vec<Vec<u8>>);
    impl RecepteurDocuments for Recu<'_> {
        fn commencer(&mut self, meta: &serde_json::Value) -> Result<(), String> {
            assert_eq!(meta["nom_fichier"], "rapport.pdf");
            self.0.push(Vec::new());
            Ok(())
        }
        fn ecrire(&mut self, o: &[u8]) -> Result<(), String> {
            self.0.last_mut().unwrap().extend_from_slice(o);
            Ok(())
        }
        fn terminer(&mut self, _t: u64, _d: &[u8]) -> Result<Option<sauvegarde_flux::DocumentPrepare>, String> {
            Ok(None)
        }
        fn abandonner(&mut self) {}
    }

    #[test]
    fn sauvegarde_pcrexp03_fixture_lue_document_compris() {
        let f = octets(FIXTURE_PCREXP03);
        assert!(f.starts_with(b"PCREXP03"));
        let mut recus = Vec::new();
        let p = lire_sauvegarde(std::io::Cursor::new(&f), "fxtr v3ef gh4j k5mn", &mut Recu(&mut recus), &|| Ok(())).unwrap();
        verifier_contenu_fixture(&p);
        assert_eq!(recus, vec![DOCUMENT_FIXTURE_V3.to_vec()]);
        assert_eq!(lire_fichier_import(FIXTURE_PCREXP03.trim(), "FXTR-V3EF-GH4J-K5MP").unwrap_err(), ERREUR_CODE);
    }

    /// Dépose `octets` comme fichier d'import transmis par la fenêtre : rend son identifiant.
    fn deposer_import(base: &std::path::Path, octets: &[u8]) -> String {
        let jeton = sauvegarde_flux::nouveau_jeton();
        let mut f = sauvegarde_flux::creer_en_cours(base, Sens::Import, &jeton).unwrap();
        f.write_all(octets).unwrap();
        jeton
    }

    #[test]
    fn lecture_du_fichier_transmis_lit_les_trois_formats() {
        let dir = tempfile::tempdir().unwrap();
        for (fixture, code) in [(FIXTURE_PCREXP01, "FIXTR-V1AB2"), (FIXTURE_PCREXP02, "FIXTR-V2CD3"), (FIXTURE_PCREXP03, CODE_FIXTURE_V3)] {
            let jeton = deposer_import(dir.path(), &octets(fixture));
            let (p, prep) = lire_sauvegarde_en_cours(dir.path(), &jeton, code, false, &|| Ok(())).unwrap();
            verifier_contenu_fixture(&p);
            assert!(prep.is_none());
            assert_eq!(lire_sauvegarde_en_cours(dir.path(), &jeton, "FIXTR-V2CD4", false, &|| Ok(())).err().unwrap(), ERREUR_CODE);
        }
        // Identifiant inconnu ou forgé : jamais un chemin suivi.
        for jeton in ["0".repeat(32), "../../etc/passwd".to_string(), "ABCDEF0123456789ABCDEF0123456789".to_string()] {
            assert_eq!(lire_sauvegarde_en_cours(dir.path(), &jeton, "x", false, &|| Ok(())).err().unwrap(), sauvegarde_flux::JETON_INVALIDE);
        }
    }

    /// Décision utilisateur du 08/12/2026 : les trois formats de sauvegarde (fixtures) sur un poste
    /// à un seul établissement d'un autre nom. Sans choix : refus, rien n'est écrit ; « Fusionner
    /// dans » : tout dans l'établissement choisi ; « Créer une nouvelle entreprise » : tout dans
    /// le nouvel établissement, sous le nom choisi. Aucune perte dans les deux cas.
    #[test]
    fn fixtures_anciens_formats_etablissement_d_un_autre_nom_choix_de_l_utilisateur() {
        use crate::commands::import_etablissement::{Rattachement, RATTACHEMENT_REQUIS};
        let dir = tempfile::tempdir().unwrap();
        for (fixture, code) in [(FIXTURE_PCREXP01, "FIXTR-V1AB2"), (FIXTURE_PCREXP02, "FIXTR-V2CD3"), (FIXTURE_PCREXP03, CODE_FIXTURE_V3)] {
            let jeton = deposer_import(dir.path(), &octets(fixture));
            let (mut p, _) = lire_sauvegarde_en_cours(dir.path(), &jeton, code, false, &|| Ok(())).unwrap();
            let poste = || {
                let c = db_vide();
                c.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique Locale')", []).unwrap();
                crate::db::completer_delais_etablissements(&c).unwrap();
                c
            };
            let ids_travailleurs = |c: &rusqlite::Connection| -> Vec<(i64, i64)> {
                c.prepare("SELECT id, etablissement_id FROM travailleur ORDER BY id")
                    .unwrap()
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap()
            };
            assert!(!p.travailleurs.is_empty());

            // Sans choix : refus, rien n'est écrit.
            let mut dst = poste();
            p.rattachements = Some(vec![]);
            let tx = dst.transaction().unwrap();
            assert_eq!(importer_payload(&tx, &p).unwrap_err(), RATTACHEMENT_REQUIS);
            drop(tx);
            assert_eq!((compter(&dst, "etablissement"), compter(&dst, "travailleur")), (1, 0));

            // Fusionner dans l'établissement n°1.
            p.rattachements = Some(vec![Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: None }]);
            importer_tout(&mut dst, &p);
            let t = ids_travailleurs(&dst);
            assert_eq!(t.len(), p.travailleurs.len());
            assert!(t.iter().all(|(_, e)| *e == 1));
            assert_eq!(compter(&dst, "etablissement"), 1);
            assert_eq!(compter(&dst, "appareil"), p.appareils.len() as i64);

            // Créer une nouvelle entreprise.
            let mut dst = poste();
            p.rattachements = Some(vec![Rattachement { ligne: 0, fusionner_dans: None, denomination: Some("Fixture Lyon".into()) }]);
            importer_tout(&mut dst, &p);
            let nouveau: i64 = dst.query_row("SELECT id FROM etablissement WHERE denomination = 'Fixture Lyon'", [], |r| r.get(0)).unwrap();
            assert_ne!(nouveau, 1);
            let t = ids_travailleurs(&dst);
            assert_eq!(t.len(), p.travailleurs.len());
            assert!(t.iter().all(|(_, e)| *e == nouveau));
            assert_eq!(compter(&dst, "appareil"), p.appareils.len() as i64);
            let delais: i64 = dst
                .query_row("SELECT COUNT(*) FROM etablissement_delai_alerte WHERE etablissement_id = ?1", [nouveau], |r| r.get(0))
                .unwrap();
            assert!(delais > 0, "délais d'alerte du nouvel établissement");
        }
    }

    /// Import du fichier transmis : documents écrits dans `documents/` pendant la lecture,
    /// supprimés si le résultat est abandonné (import refusé ensuite), gardés seulement par
    /// `garder`.
    #[test]
    fn lecture_pour_import_prepare_les_documents_puis_les_supprime_si_abandonne() {
        let dir = tempfile::tempdir().unwrap();
        let jeton = deposer_import(dir.path(), &octets(FIXTURE_PCREXP03));
        let (p, prep) = lire_sauvegarde_en_cours(dir.path(), &jeton, CODE_FIXTURE_V3, true, &|| Ok(())).unwrap();
        let chemin = p.documents_prepares.as_ref().unwrap()[0].as_ref().unwrap().chemin_relatif.clone();
        let abs = dir.path().join(&chemin);
        assert_eq!(fs::read(&abs).unwrap(), DOCUMENT_FIXTURE_V3);
        drop(prep);
        assert!(!abs.exists());
        // Gardé : reste après la fin de la lecture.
        let (p, mut prep) = lire_sauvegarde_en_cours(dir.path(), &jeton, CODE_FIXTURE_V3, true, &|| Ok(())).unwrap();
        let chemin = p.documents_prepares.as_ref().unwrap()[0].as_ref().unwrap().chemin_relatif.clone();
        prep.as_mut().unwrap().garder(std::slice::from_ref(&chemin));
        drop(prep);
        assert_eq!(fs::read(dir.path().join(&chemin)).unwrap(), DOCUMENT_FIXTURE_V3);
        // Session fermée pendant la lecture : rien rendu, rien laissé.
        let err = lire_sauvegarde_en_cours(dir.path(), &jeton, CODE_FIXTURE_V3, true, &|| Err("Non authentifié".to_string())).err().unwrap();
        assert_eq!(err, "Non authentifié");
        assert_eq!(fs::read_dir(dir.path().join("documents")).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "pdf")).count(), 1);
    }

    #[test]
    fn ancien_format_trop_gros_refuse_sans_tout_lire() {
        // Fichier `PCREXP02` plus gros que 225 Mo : refusé avant toute dérivation.
        struct Infini(u64);
        impl Read for Infini {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = buf.len().min(1 << 20);
                for (i, b) in buf[..n].iter_mut().enumerate() {
                    let pos = self.0 + i as u64;
                    *b = if pos < 8 { b"PCREXP02"[pos as usize] } else { 0 };
                }
                self.0 += n as u64;
                Ok(n)
            }
        }
        let err = lire_sauvegarde(Infini(0), "x", &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(())).unwrap_err();
        assert_eq!(err, ERREUR_ANCIEN_TROP_GROS);
        // Fichier vide ou trop court : pas un export.
        for f in [&b""[..], &b"PCR"[..]] {
            assert_eq!(lire_sauvegarde(f, "x", &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(())).unwrap_err(), ERREUR_PAS_UN_EXPORT);
        }
    }

    #[test]
    fn ancien_format_pcrexp02_toujours_ecrit_par_les_tests() {
        let (b64, code) = encrypt_payload(&payload_vide(), "ABCDE-FGHJK").unwrap();
        let f = octets(&b64);
        assert!(f.starts_with(b"PCREXP02"));
        // en-tête (36) + gzip non vide + étiquette GCM (16)
        assert!(f.len() > LONGUEUR_EN_TETE + 16);
        assert_eq!(decrypt_payload(&b64, &code).unwrap().version, 2);
    }

    #[test]
    fn parametres_argon2_des_formats_figes() {
        // v1 = paramètres par défaut de la crate argon2 0.5 au moment de l'écriture des fichiers.
        assert_eq!(FormatChiffrement::V1.parametres_argon2(), (19456, 2, 1));
        assert_eq!(
            FormatChiffrement::V1.parametres_argon2(),
            (argon2::Params::DEFAULT_M_COST, argon2::Params::DEFAULT_T_COST, argon2::Params::DEFAULT_P_COST)
        );
        // v2 = RFC 9106 § 4, second jeu recommandé (64 Mio, 3 passes, 4 voies).
        assert_eq!(FormatChiffrement::V2.parametres_argon2(), (65536, 3, 4));
        // v3 (lot S) : mêmes paramètres que la v2.
        assert_eq!(sauvegarde_flux::ARGON2_V3, FormatChiffrement::V2.parametres_argon2());
    }

    #[test]
    fn derivation_v1_identique_a_l_ancien_argon2_default() {
        let sel = [7u8; 16];
        let mut ancienne = [0u8; 32];
        Argon2::default().hash_password_into(b"ABCDEFGHJK", &sel, &mut ancienne).unwrap();
        assert_eq!(*deriver_cle(FormatChiffrement::V1, "ABCDEFGHJK", &sel).unwrap(), ancienne);
        assert_ne!(*deriver_cle(FormatChiffrement::V2, "ABCDEFGHJK", &sel).unwrap(), ancienne);
    }

    #[test]
    fn ancien_format_v1_ecrit_puis_relu() {
        let clair = b"contenu compresse fictif";
        let f = chiffrer_sauvegarde_format(FormatChiffrement::V1, clair, "abcde-fghjk").unwrap();
        assert!(f.starts_with(b"PCREXP01"));
        assert_eq!(dechiffrer_sauvegarde(&f, "ABCDEFGHJK").unwrap().as_slice(), clair);
    }

    #[test]
    fn en_tete_v2_authentifie() {
        let clair = b"contenu";
        let f = chiffrer_sauvegarde(clair, "ABCDEFGHJK").unwrap();
        assert_eq!(dechiffrer_sauvegarde(&f, "ABCDEFGHJK").unwrap().as_slice(), clair);
        // Sel, nonce ou chiffré modifiés : refus.
        for i in [LONGUEUR_VERSION, LONGUEUR_VERSION + LONGUEUR_SEL, LONGUEUR_EN_TETE, f.len() - 1] {
            let mut g = f.clone();
            g[i] ^= 1;
            assert_eq!(dechiffrer_sauvegarde(&g, "ABCDEFGHJK").unwrap_err(), ERREUR_CODE, "octet {i}");
        }
        // Version rabaissée en v1 : jamais déchiffrée (paramètres et données associées différents).
        let mut g = f.clone();
        g[..LONGUEUR_VERSION].copy_from_slice(b"PCREXP01");
        assert_eq!(dechiffrer_sauvegarde(&g, "ABCDEFGHJK").unwrap_err(), ERREUR_CODE);
    }

    #[test]
    fn version_inconnue_tronque_ou_autre_fichier_refuses() {
        let f = chiffrer_sauvegarde(b"x", "ABCDEFGHJK").unwrap();
        let mut recente = f.clone();
        recente[..LONGUEUR_VERSION].copy_from_slice(b"PCREXP04");
        assert_eq!(dechiffrer_sauvegarde(&recente, "ABCDEFGHJK").unwrap_err(), ERREUR_VERSION_RECENTE);
        assert_eq!(lire_fichier_import(&general_purpose::STANDARD.encode(&recente), "ABCDEFGHJK").unwrap_err(), ERREUR_VERSION_RECENTE);
        recente[..LONGUEUR_VERSION].copy_from_slice(b"PCREXP99");
        assert_eq!(dechiffrer_sauvegarde(&recente, "ABCDEFGHJK").unwrap_err(), ERREUR_VERSION_RECENTE);
        // Version abîmée ou inférieure : pas « plus récente » (mettre à jour n'y changerait rien).
        for abimee in [b"PCREXP0\0", b"PCREXP00", b"PCREXPxx", b"PCREXP1a", b"PCREXP+3"] {
            let mut g = f.clone();
            g[..LONGUEUR_VERSION].copy_from_slice(abimee);
            assert_eq!(dechiffrer_sauvegarde(&g, "ABCDEFGHJK").unwrap_err(), ERREUR_PAS_UN_EXPORT, "{abimee:?}");
        }
        assert_eq!(dechiffrer_sauvegarde(b"PCREXP0", "ABCDEFGHJK").unwrap_err(), ERREUR_PAS_UN_EXPORT);
        assert_eq!(dechiffrer_sauvegarde(b"%PDF-1.7 fichier", "ABCDEFGHJK").unwrap_err(), ERREUR_PAS_UN_EXPORT);
        assert_eq!(dechiffrer_sauvegarde(b"PCREX", "ABCDEFGHJK").unwrap_err(), ERREUR_PAS_UN_EXPORT);
        assert_eq!(dechiffrer_sauvegarde(&f[..LONGUEUR_EN_TETE - 1], "ABCDEFGHJK").unwrap_err(), ERREUR_TRONQUE);
        // En-tête seul : chiffré vide sans étiquette, refusé comme fichier modifié.
        assert_eq!(dechiffrer_sauvegarde(&f[..LONGUEUR_EN_TETE], "ABCDEFGHJK").unwrap_err(), ERREUR_CODE);
        // Message d'import inchangé pour un fichier qui n'est pas une sauvegarde.
        let b64 = general_purpose::STANDARD.encode(b"pas une sauvegarde");
        assert_eq!(lire_fichier_import(&b64, "ABCDEFGHJK").unwrap_err(), ERREUR_PAS_UN_EXPORT);
    }

    #[test]
    fn deux_exports_meme_code_sel_et_nonce_differents() {
        let a = chiffrer_sauvegarde(b"x", "ABCDEFGHJK").unwrap();
        let b = chiffrer_sauvegarde(b"x", "ABCDEFGHJK").unwrap();
        assert_ne!(a[LONGUEUR_VERSION..LONGUEUR_EN_TETE], b[LONGUEUR_VERSION..LONGUEUR_EN_TETE]);
    }

    // ── Revue data-integrity lot Q, cycle 1 ─────────────────────────────────

    /// Déchiffrement copié mot pour mot de la 1.6.0 (`git show v1.6.0:…/export_import.rs`,
    /// identique en 1.5.0) : `Argon2::default()`, sans données associées.
    fn dechiffrer_comme_v1_6_0(fichier: &[u8], code: &str) -> Vec<u8> {
        assert!(fichier.len() >= 36 && &fichier[..8] == b"PCREXP01");
        let code_clean: String = code.to_uppercase().chars().filter(|c| c.is_alphanumeric()).collect();
        let mut key = [0u8; 32];
        Argon2::default().hash_password_into(code_clean.as_bytes(), &fichier[8..24], &mut key).unwrap();
        let nonce: [u8; 12] = fichier[24..36].try_into().unwrap();
        Aes256Gcm::new(&Key::<Aes256Gcm>::from(key))
            .decrypt(&Nonce::from(nonce), &fichier[36..])
            .unwrap()
    }

    /// Chiffrement copié mot pour mot de la 1.6.0 (même format pour la 1.5.x).
    fn chiffrer_comme_v1_6_0(json_str: &str, code: &str) -> String {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(json_str.as_bytes()).unwrap();
        let plaintext = encoder.finish().unwrap();
        let code_clean: String = code.to_uppercase().chars().filter(|c| c.is_alphanumeric()).collect();
        let mut salt = [0u8; 16];
        OsRng.unwrap_err().fill_bytes(&mut salt);
        let mut key = [0u8; 32];
        Argon2::default().hash_password_into(code_clean.as_bytes(), &salt, &mut key).unwrap();
        let mut nonce_bytes = [0u8; 12];
        OsRng.unwrap_err().fill_bytes(&mut nonce_bytes);
        let ciphertext = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key))
            .encrypt(&Nonce::from(nonce_bytes), plaintext.as_ref())
            .unwrap();
        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(b"PCREXP01");
        file_bytes.extend_from_slice(&salt);
        file_bytes.extend_from_slice(&nonce_bytes);
        file_bytes.extend_from_slice(&ciphertext);
        general_purpose::STANDARD.encode(&file_bytes)
    }

    /// Sauvegarde complète (format 4) : toutes les listes, documents joints compris.
    fn payload_complet_avec_documents() -> ExportPayload {
        ExportPayload {
            version: FORMAT_EXPORT,
            exported_at: "2026-12-07T10:00:00+00:00".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "Étab é ü ✓", "siret": null, "logo": "iVBORw0KGgo=", "logo_mime": "image/png"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Fictif", "prenom": "Zoé", "numero_securite_sociale": "1 99 99 99 999 999 99", "date_naissance": "1980-01-31"})],
            appareils: vec![json!({"id": 3, "etablissement_id": 1, "designation": "Arceau", "tension_nominale_kv": 120.5, "utilisation_partagee": 0})],
            habilitations: vec![json!({"id": 1, "travailleur_id": 1, "visite_medicale_date": "2026-01-15", "visite_medicale_duree_mois": 24})],
            verifications: vec![json!({"id": 1, "appareil_id": 3, "type_": "VTE", "date_realisation": "2026-03-01"})],
            controles_qualite: vec![json!({"id": 1, "appareil_id": 3, "type_": "CQI", "date_echeance": "2026-09-01", "statut": "a_faire"})],
            travailleurs_appareils: vec![json!({"id": 1, "travailleur_id": 1, "appareil_id": 3})],
            formations_appareils: vec![json!({"travailleur_id": 1, "appareil_id": 3, "date_formation": "2026-02-02"})],
            evaluations: vec![json!({"id": 1, "travailleur_id": 1, "date": "2026-04-04"})],
            delais_alerte: vec![json!({"cle": "visite_medicale", "jours": 60})],
            pannes: vec![json!({"id": 1, "appareil_id": 3, "date_panne": "2026-05-05"})],
            maintenances_preventives: vec![json!({"id": 1, "appareil_id": 3, "date_realisation": "2026-06-06"})],
            grilles_vt_interne: vec![json!({"id": 1, "libelle": "Grille"})],
            documents: vec![json!({"id": 1, "nom": "rapport.pdf", "contenu": general_purpose::STANDARD.encode([0u8, 1, 2, 255, 254, 37, 80, 68, 70])})],
            documents_prepares: None,
            rattachements: None,
        }
    }

    #[test]
    fn fixture_pcrexp01_dechiffree_par_le_code_de_la_1_6_0() {
        // La fixture est bien au format des versions publiées : le code de la 1.6.0 l'ouvre.
        let clair = dechiffrer_comme_v1_6_0(&octets(FIXTURE_PCREXP01), "FIXTR-V1AB2");
        let mut json = String::new();
        GzDecoder::new(&clair[..]).read_to_string(&mut json).unwrap();
        let brut: serde_json::Value = serde_json::from_str(&json).unwrap();
        let lu = lire_fichier_import(FIXTURE_PCREXP01.trim(), "FIXTR-V1AB2").unwrap();
        assert_eq!(brut["travailleurs"], serde_json::to_value(&lu.travailleurs).unwrap());
        assert_eq!(brut["etablissements"], serde_json::to_value(&lu.etablissements).unwrap());
    }

    #[test]
    fn sauvegarde_ecrite_par_la_1_6_0_relue_a_l_identique_documents_compris() {
        let p = payload_complet_avec_documents();
        let b64 = chiffrer_comme_v1_6_0(&serde_json::to_string(&p).unwrap(), "abcde-fghjk");
        let lu = lire_fichier_import(&b64, "ABCDE FGHJK").unwrap();
        assert_eq!(serde_json::to_value(&lu).unwrap(), serde_json::to_value(&p).unwrap());
    }

    #[test]
    fn aller_retour_pcrexp02_identique_documents_compris() {
        let p = payload_complet_avec_documents();
        let (b64, code) = encrypt_payload(&p, "ABCDE-FGHJK").unwrap();
        assert!(octets(&b64).starts_with(b"PCREXP02"));
        let lu = lire_fichier_import(&b64, &code).unwrap();
        assert_eq!(serde_json::to_value(&lu).unwrap(), serde_json::to_value(&p).unwrap());
        // Un poste en 1.6 (lecture `PCREXP01` seule) refuse ce fichier sans rien lire.
        assert_ne!(&octets(&b64)[..8], b"PCREXP01");
    }

    /// Lot S (revue data-integrity 1) : les mêmes documents importés depuis une sauvegarde
    /// `PCREXP02` (contenus en base64 dans le JSON, comme avant le lot S) et depuis une sauvegarde
    /// `PCREXP03` (par morceaux) donnent les mêmes lignes et les mêmes fichiers : document
    /// d'exactement 50 Mo, document vide, nom en unicode, noms en double ; le document de plus de
    /// 50 Mo est signalé à l'export, jamais exclu en silence. Aucun fichier sans ligne ni ligne
    /// sans fichier, aucun marqueur laissé.
    #[test]
    fn documents_importes_identiques_depuis_pcrexp02_et_pcrexp03() {
        let src_dir = tempfile::tempdir().unwrap();
        let src = db_vide();
        src.execute_batch("INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');").unwrap();
        let mut gros = b"%PDF-1.7 ".to_vec();
        gros.resize(crate::commands::import_maintenance::DOCUMENT_MAX, b'a');
        let mut trop_gros = gros.clone();
        trop_gros.push(b'b');
        let fichiers: Vec<(i64, &str, Vec<u8>)> = vec![
            (10, "exact.pdf", gros),
            (11, "vide.pdf", Vec::new()),
            (12, "Rapport été ✓ №1 — Œuvre.pdf", b"%PDF-1.4 unicode".to_vec()),
            (13, "doublon.pdf", b"%PDF-1.4 premier".to_vec()),
            (14, "doublon.pdf", b"%PDF-1.4 second".to_vec()),
            (15, "photo.png", b"\x89PNG\r\n\x1a\n image".to_vec()),
            (16, "gros.pdf", trop_gros),
        ];
        fs::create_dir_all(src_dir.path().join("documents")).unwrap();
        let mut appareils = Vec::new();
        for (id, nom, contenu) in &fichiers {
            src.execute("INSERT INTO appareil (id, etablissement_id, designation) VALUES (?1, 1, ?2)", rusqlite::params![id, format!("Appareil {id}")]).unwrap();
            let chemin = format!("documents/src-{id}.bin");
            fs::write(src_dir.path().join(&chemin), contenu).unwrap();
            src.execute(
                "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('appareil', ?1, 'notice', ?2, ?3)",
                rusqlite::params![id, nom, chemin],
            )
            .unwrap();
            appareils.push(json!({"id": id, "etablissement_id": 1, "designation": format!("Appareil {id}"), "utilisation_partagee": 0}));
        }
        let bilan = crate::commands::import_maintenance::exporter_documents(&src, src_dir.path()).unwrap();
        assert_eq!(bilan.documents.len(), 6);
        assert_eq!(bilan.manquants, 0);
        assert_eq!(bilan.trop_volumineux.len(), 1);
        assert!(bilan.trop_volumineux[0].starts_with("gros.pdf — "), "{:?}", bilan.trop_volumineux);
        let donnees = ExportPayload {
            version: FORMAT_EXPORT,
            etablissements: vec![json!({"id": 1, "denomination": "Etab"})],
            appareils,
            ..payload_vide()
        };

        // PCREXP02 : contenus en base64 dans le JSON (même liste de documents).
        let mut v2 = ExportPayload { ..donnees.clone() };
        v2.documents = bilan
            .documents
            .iter()
            .map(|d| {
                let mut m = d.meta.clone();
                m["contenu"] = json!(general_purpose::STANDARD.encode(fs::read(src_dir.path().join(&d.chemin_relatif)).unwrap()));
                m
            })
            .collect();
        let (b64, code_v2) = encrypt_payload(&v2, "ABCDE-FGHJK").unwrap();
        drop(v2);
        let fichier_v2 = octets(&b64);
        drop(b64);
        assert!(fichier_v2.starts_with(b"PCREXP02"));

        // PCREXP03 : documents lus au fil de l'eau depuis leurs fichiers.
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(serde_json::to_string(&donnees).unwrap().as_bytes()).unwrap();
        let gz = gz.finish().unwrap();
        let jeton = sauvegarde_flux::nouveau_jeton();
        let (_, bilan_ecriture) =
            sauvegarde_flux::ecrire_export_en_cours(src_dir.path(), &jeton, "AB3KD7XQ2MPR9TW4", &gz, &bilan.documents, &|| Ok(())).unwrap();
        assert_eq!((bilan_ecriture.documents, bilan_ecriture.abandonnes), (6, 0));
        assert!(bilan_ecriture.trop_volumineux.is_empty());
        let fichier_v3 = fs::read(sauvegarde_flux::chemin_en_cours(src_dir.path(), Sens::Export, &jeton).unwrap()).unwrap();
        assert!(fichier_v3.starts_with(b"PCREXP03"));

        type Ligne = (i64, String, String, Vec<u8>);
        let importer_fichier = |fichier: &[u8], code: &str| -> (Vec<Ligne>, usize) {
            let dir = tempfile::tempdir().unwrap();
            let jeton = deposer_import(dir.path(), fichier);
            let (payload, mut prep) = lire_sauvegarde_en_cours(dir.path(), &jeton, code, true, &|| Ok(())).unwrap();
            let mut dst = db_vide();
            let tx = dst.transaction().unwrap();
            let r = super::importer_payload(&tx, &payload, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-12-08").unwrap();
            let ecrits = crate::commands::import_maintenance::ecrire_documents(dir.path(), &payload, &r.documents_a_ecrire).unwrap();
            tx.commit().unwrap();
            if let Some(p) = prep.as_mut() {
                p.garder(&ecrits);
            }
            drop(prep);
            drop(payload);
            let lignes: Vec<(i64, String, String, String)> = dst
                .prepare("SELECT entity_id, type_document, nom_fichier, chemin_relatif FROM document ORDER BY entity_id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            // Exactement un fichier par ligne : ni fichier sans ligne, ni marqueur laissé.
            let mut sur_disque: Vec<String> = fs::read_dir(dir.path().join("documents"))
                .unwrap()
                .map(|e| format!("documents/{}", e.unwrap().file_name().to_string_lossy()))
                .collect();
            sur_disque.sort();
            let mut references: Vec<String> = lignes.iter().map(|l| l.3.clone()).collect();
            references.sort();
            assert_eq!(sur_disque, references);
            let lignes = lignes.into_iter().map(|(id, t, nom, chemin)| (id, t, nom, fs::read(dir.path().join(chemin)).unwrap())).collect();
            (lignes, r.documents_non_importes)
        };
        let (lignes_v2, non_importes_v2) = importer_fichier(&fichier_v2, &code_v2);
        drop(fichier_v2);
        let (lignes_v3, non_importes_v3) = importer_fichier(&fichier_v3, "ab3k-d7xq-2mpr-9tw4");
        assert_eq!(lignes_v2, lignes_v3);
        // Document vide : non importé, dans les deux formats.
        assert_eq!((non_importes_v2, non_importes_v3), (1, 1));
        let attendus: Vec<(i64, &[u8])> =
            fichiers.iter().filter(|(id, _, c)| !c.is_empty() && *id != 16).map(|(id, _, c)| (*id, c.as_slice())).collect();
        assert_eq!(lignes_v3.iter().map(|l| (l.0, l.3.as_slice())).collect::<Vec<_>>(), attendus);
        assert_eq!(lignes_v3[0].3.len(), crate::commands::import_maintenance::DOCUMENT_MAX);
        assert_eq!(lignes_v3[1].2, crate::commands::document::nom_fichier_sur("Rapport été ✓ №1 — Œuvre.pdf", "document.pdf"));
        assert_eq!((lignes_v3[2].2.as_str(), lignes_v3[3].2.as_str()), ("doublon.pdf", "doublon.pdf"));
    }

    #[test]
    fn pcrexp02_tronque_jamais_lu_partiellement() {
        let (b64, code) = encrypt_payload(&payload_complet_avec_documents(), "ABCDE-FGHJK").unwrap();
        let f = octets(&b64);
        for n in [9, LONGUEUR_EN_TETE - 1, LONGUEUR_EN_TETE, LONGUEUR_EN_TETE + 1, f.len() / 2, f.len() - 16, f.len() - 1] {
            let tronque = general_purpose::STANDARD.encode(&f[..n]);
            let err = lire_fichier_import(&tronque, &code).unwrap_err();
            assert!(err == ERREUR_TRONQUE || err == ERREUR_CODE, "{n} octets : {err}");
        }
    }

    #[test]
    fn base_reprise_apres_lecture_exige_base_ouverte_et_session() {
        let session = auth_totp::SessionState::new();
        let state = DbState { conn: parking_lot::Mutex::new(Some(db_vide())) };
        // Déconnexion pendant la dérivation (session fermée, base encore ouverte : mode legacy).
        assert_eq!(reprendre_base_apres_lecture(&state, &session).err().unwrap(), "Non authentifié");
        *session.authenticated.lock() = true;
        assert!(reprendre_base_apres_lecture(&state, &session).is_ok());
        // Base fermée entre-temps (déconnexion protégée, réinitialisation) : jamais d'écriture.
        *state.conn.lock() = None;
        assert!(reprendre_base_apres_lecture(&state, &session).err().unwrap().contains("Base de données non disponible"));
    }

    #[test]
    fn export_en_cours_rien_laisse_apres_deconnexion_puis_relu_au_format_pcrexp03() {
        let dir = tempfile::tempdir().unwrap();
        let session = auth_totp::SessionState::new();
        let gz_de = |p: &ExportPayload| {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(serde_json::to_string(p).unwrap().as_bytes()).unwrap();
            e.finish().unwrap()
        };
        // Comme l'export : documents hors du JSON (cadres du flux, aucun ici).
        let donnees = ExportPayload { documents: vec![], ..payload_complet_avec_documents() };
        let gz = gz_de(&donnees);
        let jeton = sauvegarde_flux::nouveau_jeton();
        let ecrire = |s: &auth_totp::SessionState| {
            sauvegarde_flux::ecrire_export_en_cours(dir.path(), &jeton, "AB3KD7XQ2MPR9TW4", &gz, &[], &|| auth_totp::ensure_authenticated(s))
        };
        // Session fermée pendant la dérivation : ni fichier ni code rendus.
        assert_eq!(ecrire(&session).unwrap_err(), "Non authentifié");
        assert!(!sauvegarde_flux::chemin_en_cours(dir.path(), Sens::Export, &jeton).unwrap().exists());
        *session.authenticated.lock() = true;
        let (taille, _) = ecrire(&session).unwrap();
        let chemin = sauvegarde_flux::chemin_en_cours(dir.path(), Sens::Export, &jeton).unwrap();
        let f = fs::read(&chemin).unwrap();
        assert_eq!(f.len() as u64, taille);
        assert!(f.starts_with(b"PCREXP03"));
        let lu = lire_sauvegarde(std::io::Cursor::new(f), "ab3k-d7xq-2mpr-9tw4", &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(())).unwrap();
        assert_eq!(serde_json::to_value(&lu).unwrap(), serde_json::to_value(&donnees).unwrap());
        // Un JSON portant des documents n'est jamais accepté dans ce format.
        let jeton2 = sauvegarde_flux::nouveau_jeton();
        sauvegarde_flux::ecrire_export_en_cours(dir.path(), &jeton2, "AB3KD7XQ2MPR9TW4", &gz_de(&payload_complet_avec_documents()), &[], &|| Ok(())).unwrap();
        let f = fs::read(sauvegarde_flux::chemin_en_cours(dir.path(), Sens::Export, &jeton2).unwrap()).unwrap();
        let err = lire_sauvegarde(std::io::Cursor::new(f), "AB3KD7XQ2MPR9TW4", &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(())).unwrap_err();
        assert_eq!(err, sauvegarde_flux::ERREUR_ABIME);
    }

    /// Enregistrement à l'emplacement choisi : recopie au fil de l'eau, temporaire puis
    /// renommage, ancien fichier remplacé.
    #[test]
    fn ecriture_atomique_depuis_un_flux_recopie_tout() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sauvegarde.pcrexp");
        fs::write(&dest, b"ancien").unwrap();
        let contenu: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        ecrire_fichier_atomique_depuis(&dest, &mut std::io::Cursor::new(&contenu)).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), contenu);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// Nouveau fichier : 0600 sous Unix ; sous Windows, droits hérités du dossier choisi (pas de
    /// DACL privée : la sauvegarde chiffrée doit pouvoir être importée depuis un autre compte).
    #[test]
    fn ecriture_atomique_nouveau_fichier_droits_selon_la_plateforme() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("nouvelle.pcrexp");
        ecrire_fichier_atomique(&dest, b"chiffre").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"chiffre");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o600);
        }
        #[cfg(target_os = "windows")]
        assert!(!crate::fichiers_prives::fichier_prive_pour_test(&dest));
    }

    #[test]
    fn ecriture_atomique_refuse_un_fichier_en_lecture_seule() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sauvegarde.pcrexp");
        fs::write(&dest, b"ancien").unwrap();
        let mut perms = fs::metadata(&dest).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&dest, perms.clone()).unwrap();
        let err = ecrire_fichier_atomique(&dest, b"nouveau").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&dest).unwrap(), b"ancien");
        let noms: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(noms, vec![std::ffi::OsString::from("sauvegarde.pcrexp")]);
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&dest, perms).unwrap();
    }

    /// Fichier que son propriétaire ne peut plus modifier, sans être « lecture seule » au sens
    /// des bits (groupe autorisé en écriture) : refusé comme avant, jamais remplacé par le
    /// renommage (sans effet si les tests tournent en root).
    #[cfg(unix)]
    #[test]
    fn ecriture_atomique_refuse_un_fichier_non_modifiable_par_son_proprietaire() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sauvegarde.pcrexp");
        fs::write(&dest, b"ancien").unwrap();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o460)).unwrap();
        if fs::OpenOptions::new().write(true).open(&dest).is_ok() {
            fs::set_permissions(&dest, fs::Permissions::from_mode(0o644)).unwrap();
            return; // root : tout fichier est modifiable
        }
        assert!(!fs::metadata(&dest).unwrap().permissions().readonly());
        let err = ecrire_fichier_atomique(&dest, b"nouveau").unwrap_err();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&dest).unwrap(), b"ancien");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// Revue sécurité lot Q, cycle 1 : un nouveau fichier (et son temporaire) n'est lisible que
    /// par l'utilisateur ; un fichier remplacé garde ses droits, comme avec `fs::write`.
    #[cfg(unix)]
    #[test]
    fn ecriture_atomique_droits_0600_pour_un_nouveau_fichier_gardes_sinon() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let neuf = dir.path().join("neuf.pcrexp");
        ecrire_fichier_atomique(&neuf, b"chiffre").unwrap();
        assert_eq!(fs::metadata(&neuf).unwrap().permissions().mode() & 0o777, 0o600);
        let ancien = dir.path().join("ancien.pcrexp");
        fs::write(&ancien, b"ancien").unwrap();
        fs::set_permissions(&ancien, fs::Permissions::from_mode(0o640)).unwrap();
        ecrire_fichier_atomique(&ancien, b"nouveau").unwrap();
        assert_eq!(fs::read(&ancien).unwrap(), b"nouveau");
        assert_eq!(fs::metadata(&ancien).unwrap().permissions().mode() & 0o777, 0o640);
    }

    /// Le code n'apparaît jamais dans `Debug` du résultat d'export, et le code affiché est bien
    /// celui de la dérivation (groupes de 4, ou 5 pour un ancien code de 10 caractères).
    #[test]
    fn resultat_export_masque_le_code_et_format_inchange() {
        let r = ExportEncryptedResult {
            code: "AB3K-D7XQ-2MPR-9TW4".to_string(),
            fichier: "0123456789abcdef0123456789abcdef".to_string(),
            taille: 1,
            documents_manquants: 0,
            documents_trop_volumineux: 0,
            documents_exclus: vec![],
        };
        let debug = format!("{r:?}");
        assert!(!debug.contains("AB3K") && debug.contains("<masqué>"), "{debug}");
        assert_eq!(format_short_code("aaaa-bbbb-cc"), "AAAAB-BBBCC");
        assert_eq!(format_short_code("ab3kd7xq2mp"), "AB3K-D7XQ-2MP");
        assert_eq!(format_short_code(""), "");
        assert_eq!(format_short_code("AB3K"), "AB3K");
    }

    #[test]
    fn synchronisation_repli_si_la_synchronisation_complete_est_refusee() {
        let refus = || Err(std::io::Error::other("F_FULLFSYNC refusé"));
        // Synchronisation complète réussie : pas de repli.
        assert!(synchroniser_avec(Ok(()), || panic!("repli inutile")).is_ok());
        // Refusée, repli réussi : enregistrement accepté.
        assert!(synchroniser_avec(refus(), || Ok(())).is_ok());
        // Les deux échouent : l'erreur d'origine est rendue.
        let e = synchroniser_avec(refus(), || Err(std::io::Error::other("fsync"))).unwrap_err();
        assert_eq!(e.to_string(), "F_FULLFSYNC refusé");
        // Fichier réel : la synchronisation de la plateforme réussit.
        let f = tempfile::tempfile().unwrap();
        synchroniser(&f).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ecriture_atomique_suit_un_lien_symbolique() {
        let dir = tempfile::tempdir().unwrap();
        let cible = dir.path().join("reel.pcrexp");
        let lien = dir.path().join("lien.pcrexp");
        fs::write(&cible, b"ancien").unwrap();
        std::os::unix::fs::symlink(&cible, &lien).unwrap();
        ecrire_fichier_atomique(&lien, b"nouveau").unwrap();
        assert!(fs::symlink_metadata(&lien).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&cible).unwrap(), b"nouveau");
    }

    /// Dossier où le fichier est modifiable mais où aucune entrée ne peut être créée : écriture
    /// directe, comme avant l'écriture atomique (sans effet si les tests tournent en root).
    #[cfg(unix)]
    #[test]
    fn ecriture_atomique_dossier_sans_creation_ecrit_directement() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let sous = dir.path().join("partage");
        fs::create_dir(&sous).unwrap();
        let dest = sous.join("sauvegarde.pcrexp");
        fs::write(&dest, b"ancien").unwrap();
        fs::set_permissions(&sous, fs::Permissions::from_mode(0o555)).unwrap();
        let r = ecrire_fichier_atomique(&dest, b"nouveau");
        fs::set_permissions(&sous, fs::Permissions::from_mode(0o755)).unwrap();
        r.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"nouveau");
        assert_eq!(fs::read_dir(&sous).unwrap().count(), 1);
    }

    #[test]
    fn ecriture_atomique_remplace_sans_fichier_temporaire() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("pcr-export.pcrexp");
        ecrire_fichier_atomique(&dest, b"premier").unwrap();
        ecrire_fichier_atomique(&dest, b"second export").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"second export");
        let noms: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(noms, vec![std::ffi::OsString::from("pcr-export.pcrexp")]);
    }

    #[test]
    fn ecriture_atomique_en_echec_ne_laisse_rien_et_garde_l_ancien() {
        let dir = tempfile::tempdir().unwrap();
        // Destination impossible à remplacer (un dossier non vide) : le renommage échoue.
        let dest = dir.path().join("sauvegarde.pcrexp");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("ancien"), b"ancien").unwrap();
        assert!(ecrire_fichier_atomique(&dest, b"nouveau").is_err());
        assert_eq!(fs::read(dest.join("ancien")).unwrap(), b"ancien");
        let noms: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(noms, vec![std::ffi::OsString::from("sauvegarde.pcrexp")]);
        // Dossier absent : erreur, aucun fichier créé.
        assert!(ecrire_fichier_atomique(&dir.path().join("absent").join("x.pcrexp"), b"x").is_err());
        assert!(!dir.path().join("absent").exists());
    }

    #[test]
    fn code_genere_dans_l_alphabet_et_sans_biais_flagrant() {
        let mut compte = [0usize; 256];
        for _ in 0..2000 {
            let c = generate_short_code();
            assert_eq!(c.len(), CODE_LONGUEUR);
            for b in c.bytes() {
                assert!(CODE_ALPHABET.contains(&b), "{}", c.as_str());
                compte[b as usize] += 1;
            }
        }
        // 32 000 tirages sur 31 symboles : ≈ 1 032 chacun ; tous présents, aucun écart grossier.
        for &s in CODE_ALPHABET {
            let n = compte[s as usize];
            assert!((780..=1300).contains(&n), "{} tiré {n} fois", s as char);
        }
    }

    /// Génère `tests/fixtures/sauvegarde_pcrexp02.pcrexp` avec `PCR_REGENERER_FIXTURE=1` (à ne
    /// relancer que pour une nouvelle version : la fixture d'une version publiée ne se régénère
    /// jamais).
    #[test]
    #[ignore]
    fn generer_fixture_pcrexp02() {
        // Jamais écrasée par un simple `cargo test -- --ignored` : variable explicite exigée.
        if std::env::var("PCR_REGENERER_FIXTURE").as_deref() != Ok("1") {
            return;
        }
        let json = r#"{"version":4,"exported_at":"2026-12-07T10:00:00+00:00","etablissements":[{"id":1,"denomination":"Établissement fictif (fixture)"}],"travailleurs":[{"id":1,"etablissement_id":1,"nom":"Fictif","prenom":"Alice"}],"appareils":[],"habilitations":[],"verifications":[],"controles_qualite":[],"travailleurs_appareils":[]}"#;
        let (b64, code) = encrypt_json(json, "FIXTR-V2CD3").unwrap();
        assert_eq!(code, "FIXTR-V2CD3");
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp02.pcrexp"), b64).unwrap();
    }

    /// Génère `tests/fixtures/sauvegarde_pcrexp03.pcrexp` (base64 du fichier) avec
    /// `PCR_REGENERER_FIXTURE=3` : même contenu que les précédentes, un document joint.
    #[test]
    #[ignore]
    fn generer_fixture_pcrexp03() {
        if std::env::var("PCR_REGENERER_FIXTURE").as_deref() != Ok("3") {
            return;
        }
        let json = r#"{"version":4,"exported_at":"2026-12-07T10:00:00+00:00","etablissements":[{"id":1,"denomination":"Établissement fictif (fixture)"}],"travailleurs":[{"id":1,"etablissement_id":1,"nom":"Fictif","prenom":"Alice"}],"appareils":[],"habilitations":[],"verifications":[],"controles_qualite":[],"travailleurs_appareils":[]}"#;
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(json.as_bytes()).unwrap();
        let gz = e.finish().unwrap();
        let en_tete = sauvegarde_flux::EnTeteV3::nouveau();
        let cle = sauvegarde_flux::deriver_cle_v3(CODE_FIXTURE_V3, en_tete.sel()).unwrap();
        let doc = sauvegarde_flux::DocumentAExporter {
            meta: json!({"id": 1, "entity_type": "appareil", "entity_id": 1, "type_document": "notice", "nom_fichier": "rapport.pdf", "uploaded_at": null}),
            chemin_relatif: "documents/1.pdf".to_string(),
        };
        let ouvrir = |_: &sauvegarde_flux::DocumentAExporter| -> std::io::Result<(Box<dyn Read>, u64)> {
            Ok((Box::new(DOCUMENT_FIXTURE_V3), DOCUMENT_FIXTURE_V3.len() as u64))
        };
        let (f, _) = sauvegarde_flux::ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &gz, &[doc], &ouvrir, &|| Ok(())).unwrap();
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp03.pcrexp"),
            general_purpose::STANDARD.encode(f),
        )
        .unwrap();
    }

    #[test]
    fn test_code_court_normalisation() {
        let code1 = "aaaa-bbbb-cc";
        let code2 = "AAAABBBBCC";

        let formatted1 = format_short_code(code1);
        let formatted2 = format_short_code(code2);

        assert_eq!(formatted1, formatted2);
        assert_eq!(formatted1, "AAAAB-BBBCC");
    }

    #[test]
    fn code_de_16_caracteres_affiche_par_groupes_de_4() {
        assert_eq!(format_short_code("ab3kd7xq2mpr9tw4"), "AB3K-D7XQ-2MPR-9TW4");
        assert_eq!(format_short_code("AB3K D7XQ-2MPR 9TW4"), "AB3K-D7XQ-2MPR-9TW4");
        let c = generate_short_code();
        let f = format_short_code(&c);
        assert_eq!(f.len(), 19);
        assert_eq!(f.split('-').map(str::len).collect::<Vec<_>>(), vec![4, 4, 4, 4]);
        assert_eq!(f.replace('-', ""), c.as_str());
    }

    /// Nouvelle sauvegarde avec un code généré de 16 caractères : relue avec le code affiché,
    /// collé sans tirets, en minuscules ou avec des espaces ; refusée avec 15 caractères.
    #[test]
    fn sauvegarde_code_16_caracteres_relue_sous_toutes_ses_formes() {
        let code = generate_short_code();
        let json = r#"{"version":4,"exported_at":"2026-12-07T10:00:00+00:00","etablissements":[{"id":1,"denomination":"Établissement fictif (fixture)"}],"travailleurs":[{"id":1,"etablissement_id":1,"nom":"Fictif","prenom":"Alice"}],"appareils":[],"habilitations":[],"verifications":[],"controles_qualite":[],"travailleurs_appareils":[]}"#;
        let (b64, affiche) = encrypt_json(json, &code).unwrap();
        assert_eq!(affiche.len(), 19);
        assert!(octets(&b64).starts_with(b"PCREXP02"));
        let espaces: String = affiche.replace('-', " ");
        for saisi in [affiche.clone(), code.to_string(), affiche.to_lowercase(), espaces] {
            verifier_contenu_fixture(&lire_fichier_import(&b64, &saisi).unwrap());
        }
        assert_eq!(lire_fichier_import(&b64, &code[..15]).unwrap_err(), ERREUR_CODE);
    }

    #[test]
    fn test_import_json_size_limit_rejected() {
        const MAX_JSON: usize = 50 * 1024 * 1024;
        let s = "x".repeat(MAX_JSON + 1);
        assert!(s.len() > MAX_JSON);
    }

    #[test]
    fn test_import_b64_size_limit_rejected() {
        const MAX_B64: usize = 70 * 1024 * 1024;
        let s = "y".repeat(MAX_B64 + 1);
        assert!(s.len() > MAX_B64);
    }

    // ── Import des contrôles qualité ─────────────────────────────────────────

    fn db_avec_appareil() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (1, 1, 'App', 0);",
        ).unwrap();
        conn
    }

    /// Mêmes colonnes / clés JSON que `data_export_encrypted`.
    fn exporter_cq(conn: &rusqlite::Connection) -> Vec<serde_json::Value> {
        conn.prepare(
            "SELECT id, appareil_id, type, date_realisation, date_echeance, \
             controle_externe_id, organisme, realise_par, statut, observations \
             FROM controle_qualite",
        ).unwrap()
        .query_map([], |row| Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "appareil_id": row.get::<_, i64>(1)?,
            "type_": row.get::<_, String>(2)?,
            "date_realisation": row.get::<_, Option<String>>(3)?,
            "date_echeance": row.get::<_, String>(4)?,
            "controle_externe_id": row.get::<_, Option<i64>>(5)?,
            "organisme": row.get::<_, Option<String>>(6)?,
            "realise_par": row.get::<_, Option<String>>(7)?,
            "statut": row.get::<_, String>(8)?,
            "observations": row.get::<_, Option<String>>(9)?,
        }))).unwrap()
        .collect::<Result<_, _>>().unwrap()
    }

    fn lignes_cq(conn: &rusqlite::Connection) -> Vec<(i64, String, String, Option<i64>, String)> {
        conn.prepare(
            "SELECT id, type, date_echeance, controle_externe_id, statut FROM controle_qualite ORDER BY id",
        ).unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap()
        .collect::<Result<_, _>>().unwrap()
    }

    fn importer(conn: &mut rusqlite::Connection, cqs: &[serde_json::Value]) -> usize {
        let tx = conn.transaction().unwrap();
        let n = importer_controles_qualite(&tx, cqs, &Default::default()).unwrap().ajoutes;
        tx.commit().unwrap();
        n
    }

    fn source_avec_un_externe() -> rusqlite::Connection {
        let src = db_avec_appareil();
        src.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, organisme, statut)
             VALUES (1, 'externe', '2026-01-15', '2026-01-15', 'APAVE', 'realise')",
            [],
        ).unwrap();
        // Premier partiel réalisé : son statut doit survivre à l'import.
        src.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10'
             WHERE type = 'partiel_interne' AND date_echeance = '2026-04-15'",
            [],
        ).unwrap();
        src
    }

    #[test]
    fn test_import_cq_externe_sans_doublons() {
        let src = source_avec_un_externe();
        let payload = exporter_cq(&src);
        assert_eq!(payload.len(), 4);

        let mut dst = db_avec_appareil();
        assert_eq!(importer(&mut dst, &payload), 4);

        assert_eq!(lignes_cq(&dst), lignes_cq(&src), "import à l'identique : ids, liens et statuts");
        let suspendu: i64 = dst
            .query_row("SELECT COUNT(*) FROM cq_generation_suspendue", [], |r| r.get(0)).unwrap();
        assert_eq!(suspendu, 0, "le trigger est réactivé après l'import");

        // Le trigger fonctionne toujours pour une création normale.
        dst.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', '2027-01-15', 'planifie')",
            [],
        ).unwrap();
        assert_eq!(lignes_cq(&dst).len(), 8);
    }

    #[test]
    fn test_reimport_cq_idempotent() {
        let src = source_avec_un_externe();
        let payload = exporter_cq(&src);
        let mut dst = db_avec_appareil();
        importer(&mut dst, &payload);
        assert_eq!(importer(&mut dst, &payload), 0);
        assert_eq!(lignes_cq(&dst).len(), 4);
    }

    #[test]
    fn test_import_cq_dans_base_non_vide() {
        let src = source_avec_un_externe();
        let payload = exporter_cq(&src); // ids 1..4
        let mut dst = db_avec_appareil();
        // Base de destination déjà peuplée avec des ids différents.
        dst.execute_batch(
            "INSERT INTO cq_generation_suspendue (id) VALUES (1);
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut)
                 VALUES (10, 1, 'externe', '2025-06-01', 'realise');
             DELETE FROM cq_generation_suspendue;",
        ).unwrap();
        assert_eq!(importer(&mut dst, &payload), 4);
        let lignes = lignes_cq(&dst);
        assert_eq!(lignes.len(), 5, "aucun interne généré en plus");
        assert_eq!(&lignes[..4], &lignes_cq(&src)[..]);
    }

    #[test]
    fn test_import_internes_d_un_externe_deja_present_ignores() {
        let src = source_avec_un_externe(); // externe id 1, internes 2..4
        let mut payload = exporter_cq(&src);
        // Les internes du fichier ont des ids libres dans la destination.
        for cq in payload.iter_mut().filter(|c| c["type_"] != "externe") {
            cq["id"] = json!(cq["id"].as_i64().unwrap() + 100);
        }
        let mut dst = db_avec_appareil();
        // La destination a déjà le même externe (id 1, même appareil et échéance) et ses 3 internes.
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let avant = lignes_cq(&dst);
        assert_eq!(avant.len(), 4);
        // Seul le partiel réalisé du fichier est importé (sans rattachement) ; les planifiés sont ignorés.
        assert_eq!(importer(&mut dst, &payload), 1);
        let rattaches: i64 = dst
            .query_row("SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rattaches, 3, "l'externe existant garde exactement ses 3 internes");
    }

    #[test]
    fn test_import_interne_realise_d_un_externe_deja_present_garde_sans_rattachement() {
        let src = source_avec_un_externe(); // externe id 1, internes 2..4
        let mut payload = exporter_cq(&src);
        for cq in payload.iter_mut().filter(|c| c["type_"] != "externe") {
            cq["id"] = json!(cq["id"].as_i64().unwrap() + 100);
        }
        // Un interne du fichier est réalisé : c'est une trace à conserver.
        let realise = payload.iter_mut().find(|c| c["type_"] == "complet_interne").unwrap();
        realise["statut"] = json!("realise");
        realise["date_realisation"] = json!("2026-01-10");
        let id_realise = realise["id"].as_i64().unwrap();
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        // Le partiel déjà réalisé de la source + le complet réalisé ci-dessus.
        assert_eq!(importer(&mut dst, &payload), 2);
        let (externe, date): (Option<i64>, String) = dst
            .query_row(
                "SELECT controle_externe_id, date_realisation FROM controle_qualite WHERE id = ?1",
                [id_realise],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(externe, None, "importé sans rattachement à l'externe déjà présent");
        assert_eq!(date, "2026-01-10");
        let n: i64 = dst
            .query_row("SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3, "l'externe existant garde exactement ses 3 internes");
    }

    #[test]
    fn test_import_ancien_fichier_realise_sans_date_repasse_planifie() {
        let src = source_avec_un_externe();
        let mut payload = exporter_cq(&src);
        let complet = payload.iter_mut().find(|c| c["type_"] == "complet_interne").unwrap();
        complet["statut"] = json!("realise");
        let id_complet = complet["id"].as_i64().unwrap();
        let mut dst = db_avec_appareil();

        importer(&mut dst, &payload);

        let (statut, date): (String, Option<String>) = dst
            .query_row("SELECT statut, date_realisation FROM controle_qualite WHERE id = ?1", [id_complet], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((statut.as_str(), date), ("planifie", None));
    }

    #[test]
    fn test_import_realise_sans_date_d_un_externe_deja_present_garde_detache() {
        let src = source_avec_un_externe(); // externe id 1, internes 2..4
        let mut payload = exporter_cq(&src);
        for cq in payload.iter_mut().filter(|c| c["type_"] != "externe") {
            cq["id"] = json!(cq["id"].as_i64().unwrap() + 100);
        }
        let complet = payload.iter_mut().find(|c| c["type_"] == "complet_interne").unwrap();
        complet["statut"] = json!("realise");
        complet["realise_par"] = json!("Dr X");
        let id_complet = complet["id"].as_i64().unwrap();
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();

        importer(&mut dst, &payload);

        // Pas de perte : laissé « Réalisé » sans date, détaché (décision requise).
        let (externe, statut, par): (Option<i64>, String, Option<String>) = dst
            .query_row(
                "SELECT controle_externe_id, statut, realise_par FROM controle_qualite WHERE id = ?1",
                [id_complet],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((externe, statut.as_str(), par.as_deref()), (None, "realise", Some("Dr X")));
    }

    #[test]
    fn test_import_echoue_ne_laisse_pas_le_trigger_suspendu() {
        let mut dst = db_avec_appareil();
        let payload = vec![json!({
            "id": 1, "appareil_id": 999, "type_": "externe",
            "date_echeance": "2026-01-15", "statut": "realise",
        })];
        {
            let tx = dst.transaction().unwrap();
            assert!(importer_controles_qualite(&tx, &payload, &Default::default()).is_err(), "appareil inexistant (FK)");
            // tx abandonnée → rollback
        }
        let suspendu: i64 = dst
            .query_row("SELECT COUNT(*) FROM cq_generation_suspendue", [], |r| r.get(0)).unwrap();
        assert_eq!(suspendu, 0);
    }

    #[test]
    fn test_import_ancien_export_avec_doublons_du_formulaire() {
        let src = source_avec_un_externe(); // ids 1..4
        // CQ externe saisi en mai 2026 : trigger (ids 6..8) + partiels +90/+180/+270 j
        // créés par l'ancien formulaire (ids 9..11).
        src.execute_batch(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
                 VALUES (5, 1, 'externe', '2026-05-10', '2026-05-10', 'realise');
             INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut) VALUES
                 (1, 'partiel_interne', date('2026-05-10', '+90 days'),  5, 'planifie'),
                 (1, 'partiel_interne', date('2026-05-10', '+180 days'), 5, 'planifie'),
                 (1, 'partiel_interne', date('2026-05-10', '+270 days'), 5, 'planifie');",
        ).unwrap();
        let payload = exporter_cq(&src);
        assert_eq!(payload.len(), 11);

        let mut dst = db_avec_appareil();
        importer(&mut dst, &payload);
        let lignes = lignes_cq(&dst);
        assert_eq!(lignes.len(), 8, "2 externes + 3 internes du trigger chacun");
        assert_eq!(&lignes[..], &lignes_cq(&src)[..8]);
    }

    fn cq_json(id: i64, type_: &str, echeance: &str, externe: Option<i64>, statut: &str) -> serde_json::Value {
        json!({
            "id": id, "appareil_id": 1, "type_": type_,
            "date_realisation": if statut == "realise" { Some(echeance) } else { None },
            "date_echeance": echeance, "controle_externe_id": externe, "organisme": null,
            "realise_par": null, "statut": statut, "observations": null,
        })
    }

    fn nb_internes(conn: &rusqlite::Connection, externe: i64) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = ?1", [externe], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn test_import_interne_id_deja_pris_reimporte_sous_nouvel_id() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (702, 1, 'externe', '2025-01-01', 'planifie')",
            [],
        ).unwrap();
        let payload = [
            cq_json(700, "externe", "2026-01-15", None, "realise"),
            cq_json(701, "partiel_interne", "2026-04-15", Some(700), "planifie"),
            cq_json(702, "complet_interne", "2026-07-15", Some(700), "planifie"),
            cq_json(703, "partiel_interne", "2026-10-15", Some(700), "planifie"),
        ];

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 4);
        assert_eq!(nb_internes(&dst, 700), 3, "le cycle importé garde ses 3 internes");
        let type_702: String = dst.query_row("SELECT type FROM controle_qualite WHERE id = 702", [], |r| r.get(0)).unwrap();
        assert_eq!(type_702, "externe", "ligne déjà en base intacte");
    }

    #[test]
    fn test_import_internes_avant_leur_externe_dans_le_fichier_rattaches() {
        let mut dst = db_avec_appareil();
        let payload = [
            cq_json(701, "partiel_interne", "2026-04-15", Some(700), "planifie"),
            cq_json(702, "complet_interne", "2026-07-15", Some(700), "planifie"),
            cq_json(703, "partiel_interne", "2026-10-15", Some(700), "planifie"),
            cq_json(700, "externe", "2026-01-15", None, "realise"),
        ];

        importer(&mut dst, &payload);

        assert_eq!(nb_internes(&dst, 700), 3);
    }

    #[test]
    fn test_import_ligne_deja_en_base_realise_sans_date_inchangee() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let existant: i64 = dst
            .query_row("SELECT MIN(id) FROM controle_qualite WHERE type = 'partiel_interne'", [], |r| r.get(0))
            .unwrap();
        dst.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [existant]).unwrap();
        dst.execute("INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (2, 1, 'App 2', 0)", []).unwrap();
        let payload = [json!({
            "id": 500, "appareil_id": 2, "type_": "externe", "date_realisation": "2026-02-01",
            "date_echeance": "2026-02-01", "controle_externe_id": null, "organisme": null,
            "realise_par": null, "statut": "realise", "observations": null,
        })];

        importer(&mut dst, &payload);

        let statut: String = dst
            .query_row("SELECT statut FROM controle_qualite WHERE id = ?1", [existant], |r| r.get(0))
            .unwrap();
        assert_eq!(statut, "realise", "ligne déjà en base : hors portée de la normalisation d'import");
    }

    #[test]
    fn import_id_reattribue_ne_prend_pas_l_id_d_une_ligne_du_fichier() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (702, 1, 'partiel_interne', '2025-01-01', 'planifie')",
            [],
        ).unwrap();
        let payload = [
            cq_json(700, "externe", "2026-01-15", None, "realise"),
            cq_json(701, "partiel_interne", "2026-04-15", Some(700), "planifie"),
            cq_json(702, "complet_interne", "2026-07-15", Some(700), "planifie"),
            cq_json(703, "partiel_interne", "2026-10-15", Some(700), "planifie"),
            cq_json(704, "externe", "2026-11-01", None, "realise"),
            cq_json(705, "partiel_interne", "2027-02-01", Some(704), "planifie"),
            cq_json(706, "partiel_interne", "2025-04-01", None, "realise"),
        ];

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 7, "toutes les lignes du fichier importées");
        let detache: (String, Option<i64>) = dst
            .query_row("SELECT date_echeance, controle_externe_id FROM controle_qualite WHERE id = 706", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(detache, ("2025-04-01".to_string(), None), "le réalisé détaché garde son id");
        assert_eq!(nb_internes(&dst, 700), 3);
    }

    #[test]
    fn import_externe_id_pris_par_un_autre_externe_reimporte_sous_nouvel_id() {
        let src = source_avec_un_externe(); // externe id 1 (échéance 2026-01-15), internes 2..4
        let payload = exporter_cq(&src);
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2025-06-01', '2025-06-01', 'realise')",
            [],
        ).unwrap();

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 4, "l'externe du fichier et ses 3 internes importés");
        let nouvel: i64 = dst
            .query_row("SELECT id FROM controle_qualite WHERE type = 'externe' AND date_echeance = '2026-01-15'", [], |r| r.get(0))
            .unwrap();
        assert_ne!(nouvel, 1);
        assert_eq!(nb_internes(&dst, nouvel), 3, "le cycle importé garde ses 3 internes");
        assert_eq!(nb_internes(&dst, 1), 3, "l'externe déjà en base garde ses 3 internes");
    }

    #[test]
    fn import_apres_suppression_de_l_externe_interne_detache_rattache_sans_copie() {
        let src = source_avec_un_externe(); // externe id 1, partiel réalisé id 2
        let payload = exporter_cq(&src);
        let mut dst = db_avec_appareil();
        importer(&mut dst, &payload);
        crate::commands::controle_qualite::supprimer_controle_qualite(&dst, 1).unwrap();

        importer(&mut dst, &payload);

        let total: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite", [], |r| r.get(0)).unwrap();
        assert_eq!(total, 4, "aucune copie du partiel réalisé");
        assert_eq!(nb_internes(&dst, 1), 3);
        let partiel: Option<i64> = dst
            .query_row("SELECT controle_externe_id FROM controle_qualite WHERE id = 2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(partiel, Some(1), "le partiel réalisé détaché est rattaché à nouveau");
    }

    #[test]
    fn import_interne_planifie_date_blanche_d_un_externe_deja_present_ignore() {
        let src = source_avec_un_externe(); // externe id 1, internes 2..4 (2 réalisé)
        let mut payload = exporter_cq(&src);
        for cq in payload.iter_mut().filter(|c| c["type_"] != "externe") {
            cq["id"] = json!(cq["id"].as_i64().unwrap() + 100);
        }
        let complet = payload.iter_mut().find(|c| c["type_"] == "complet_interne").unwrap();
        complet["date_realisation"] = json!(" ");
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 1, "seul le partiel réalisé est importé (détaché)");
    }

    fn total_cq(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM controle_qualite", [], |r| r.get(0)).unwrap()
    }

    fn dst_avec_externe_id_1_autre_cycle() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2025-06-01', '2025-06-01', 'realise')",
            [],
        ).unwrap();
        dst
    }

    #[test]
    fn import_meme_fichier_deux_fois_cycle_reidentifie_pas_de_copie() {
        let payload = exporter_cq(&source_avec_un_externe()); // externe 1 (2026-01-15), internes 2..4
        let mut dst = dst_avec_externe_id_1_autre_cycle();
        assert_eq!(importer(&mut dst, &payload), 4);
        let apres_premier = total_cq(&dst);

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 0);
        assert_eq!(total_cq(&dst), apres_premier, "aucun cycle copié au réimport");
    }

    #[test]
    fn import_meme_fichier_deux_fois_interne_realise_reidentifie_une_seule_ligne() {
        let payload = exporter_cq(&source_avec_un_externe()); // partiel id 2 réalisé le 2026-04-10
        let mut dst = dst_avec_externe_id_1_autre_cycle();
        importer(&mut dst, &payload);

        importer(&mut dst, &payload);

        let n: i64 = dst
            .query_row("SELECT COUNT(*) FROM controle_qualite WHERE date_realisation = '2026-04-10'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn import_interne_detache_id_pris_deux_fois_une_seule_ligne() {
        let payload = vec![json!({
            "id": 2, "appareil_id": 1, "type_": "partiel_interne", "date_realisation": "2025-09-01",
            "date_echeance": "2025-09-15", "controle_externe_id": null, "statut": "realise",
        })];
        let mut dst = dst_avec_externe_id_1_autre_cycle(); // internes 2..4 générés par le trigger
        assert_eq!(importer(&mut dst, &payload), 1);

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 0, "le même interne détaché n'est pas recopié");
    }

    #[test]
    fn import_appareil_different_controles_ignores() {
        let payload = exporter_cq(&source_avec_un_externe());
        let mut dst = db_avec_appareil();
        let tx = dst.transaction().unwrap();

        let n = importer_controles_qualite(&tx, &payload, &std::collections::HashSet::from([1])).unwrap().ajoutes;

        assert_eq!(n, 0);
        tx.commit().unwrap();
        assert_eq!(total_cq(&dst), 0);
    }

    #[test]
    fn meme_appareil_numeros_de_serie_egaux_casse_et_blancs_ignores() {
        let fichier = json!({"designation": "Autre nom", "numero_serie": " sn-1 "});

        assert!(meme_appareil(&fichier, &json!({"designation": "App", "numero_serie": "SN-1"})));
    }

    #[test]
    fn meme_appareil_numeros_de_serie_differents_faux() {
        let fichier = json!({"designation": "App", "numero_serie": "SN-2"});

        assert!(!meme_appareil(&fichier, &json!({"designation": "App", "numero_serie": "SN-1"})));
    }

    #[test]
    fn meme_appareil_sans_numero_de_serie_designation_comparee() {
        let fichier = json!({"designation": " app ", "numero_serie": null, "lieu_utilisation": "Bloc A"});

        assert!(meme_appareil(&fichier, &json!({"designation": "App", "numero_serie": null, "lieu_utilisation": "Bloc A"})));
        assert!(!meme_appareil(&fichier, &json!({"designation": "Autre", "numero_serie": null, "lieu_utilisation": "Bloc A"})));
    }

    #[test]
    fn import_externe_refuse_internes_jamais_rattaches_a_l_id_du_fichier() {
        let mut payload = exporter_cq(&source_avec_un_externe()); // partiel id 2 réalisé
        let externe = payload.iter_mut().find(|c| c["type_"] == "externe").unwrap();
        externe["statut"] = json!("termine"); // refusé par le CHECK
        let mut dst = dst_avec_externe_id_1_autre_cycle();

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 1, "seul le partiel réalisé est importé");
        assert_eq!(nb_internes(&dst, 1), 3, "rien n'est rattaché à l'externe sans rapport");
        let rattachement: Option<i64> = dst
            .query_row("SELECT controle_externe_id FROM controle_qualite WHERE date_realisation = '2026-04-10'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rattachement, None);
    }

    #[test]
    fn import_reattachement_compte_dans_les_controles_importes() {
        let payload = exporter_cq(&source_avec_un_externe());
        let mut dst = db_avec_appareil();
        importer(&mut dst, &payload);
        crate::commands::controle_qualite::supprimer_controle_qualite(&dst, 1).unwrap();

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 4, "externe + 2 internes planifiés + partiel réalisé rattaché");
    }

    // ── Cycle 8 data-integrity ───────────────────────────────────────────────

    fn payload_vide() -> ExportPayload {
        ExportPayload {
            version: 2,
            exported_at: "2026-12-01T00:00:00Z".to_string(),
            etablissements: vec![],
            travailleurs: vec![],
            appareils: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            travailleurs_appareils: vec![],
            formations_appareils: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            ..Default::default()
        }
    }

    fn importer_tout(conn: &mut rusqlite::Connection, payload: &ExportPayload) -> ImportResultExtended {
        let tx = conn.transaction().unwrap();
        let resultat = importer_payload(&tx, payload).unwrap();
        tx.commit().unwrap();
        resultat
    }

    // ── Lot E : numéro de dosimétrie opérationnelle ──────────────────────────

    fn numero_dosimetrie_operationnelle_importe(travailleur: serde_json::Value) -> Option<String> {
        let mut cible = db_vide();
        let payload = ExportPayload {
            etablissements: vec![json!({"id": 1, "denomination": "Etab E"})],
            travailleurs: vec![travailleur],
            ..payload_vide()
        };
        importer_tout(&mut cible, &payload);
        cible
            .query_row("SELECT numero_dosimetrie_operationnelle FROM travailleur WHERE nom = 'Durand'", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn importer_payload_numero_dosimetrie_operationnelle_importe() {
        let numero = numero_dosimetrie_operationnelle_importe(
            json!({"id": 1, "etablissement_id": 1, "nom": "Durand", "prenom": "Léa", "numero_dosimetrie_operationnelle": "OP-1"}),
        );

        assert_eq!(numero.as_deref(), Some("OP-1"));
    }

    #[test]
    fn importer_payload_ancienne_sauvegarde_sans_numero_operationnel_importe_null() {
        let numero = numero_dosimetrie_operationnelle_importe(
            json!({"id": 1, "etablissement_id": 1, "nom": "Durand", "prenom": "Léa", "numero_porteur_dosimetrie_passive": "P-1"}),
        );

        assert_eq!(numero, None);
    }

    fn externe_fichier(appareil_id: i64) -> serde_json::Value {
        json!({
            "id": 1, "appareil_id": appareil_id, "type_": "externe", "date_realisation": "2026-01-15",
            "date_echeance": "2026-01-15", "controle_externe_id": null, "statut": "realise",
        })
    }

    fn compter(conn: &rusqlite::Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn meme_appareil_numero_ajoute_d_un_cote_designation_et_marque_modele_egales_vrai() {
        let fichier = json!({"designation": "App", "marque": "GE", "modele": "X1", "numero_serie": "SN-1", "annee_mise_en_service": 2020});

        assert!(meme_appareil(&fichier, &json!({"designation": " app ", "marque": "ge", "modele": "x1", "numero_serie": null, "annee_mise_en_service": 2020})));
    }

    #[test]
    fn meme_appareil_numero_d_un_seul_cote_designation_seule_faux() {
        let fichier = json!({"designation": "Mobile de radiologie", "numero_serie": null});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Mobile de radiologie", "numero_serie": "SN-9"})));
    }

    #[test]
    fn meme_appareil_numero_d_un_seul_cote_marque_modele_seuls_faux() {
        let fichier = json!({"designation": "Arceau bloc 2", "marque": "GE", "modele": "OEC 9900", "numero_serie": null});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Arceau bloc 1", "marque": "GE", "modele": "OEC 9900", "numero_serie": "SN-1"})));
    }

    #[test]
    fn meme_appareil_renomme_meme_marque_modele_faux() {
        let fichier = json!({"designation": "Scanner salle 2", "marque": " ge ", "modele": "X1"});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Scanner", "marque": "GE", "modele": "x1"})));
    }

    #[test]
    fn meme_appareil_renomme_marque_modele_vides_faux() {
        let fichier = json!({"designation": "Scanner salle 2", "marque": "", "modele": null});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Scanner", "marque": "", "modele": null})));
    }

    #[test]
    fn meme_appareil_renomme_modele_different_faux() {
        let fichier = json!({"designation": "Scanner salle 2", "marque": "GE", "modele": "X2"});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Scanner", "marque": "GE", "modele": "X1"})));
    }

    #[test]
    fn importer_payload_appareil_renomme_signale_controles_non_importes() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE appareil SET marque = 'GE', modele = 'X1' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App salle 2", "marque": "ge", "modele": "X1 ", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_added, 0);
        assert_eq!(resultat.appareils_non_rattaches, vec!["App salle 2".to_string()]);
        assert_eq!(resultat.lignes_non_importees, 1);
    }

    #[test]
    fn importer_payload_autre_appareil_lignes_liees_ignorees_et_signalees() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE appareil SET numero_serie = 'SN-A' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App B", "numero_serie": "SN-B", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];
        payload.verifications = vec![json!({"id": 1, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-01-01"})];
        payload.travailleurs_appareils = vec![json!({"id": 1, "travailleur_id": 1, "appareil_id": 1})];
        payload.formations_appareils = vec![json!({"travailleur_id": 1, "appareil_id": 1, "date_formation": "2026-01-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_non_rattaches, vec!["App B".to_string()]);
        assert_eq!(resultat.lignes_non_importees, 4);
        assert_eq!(compter(&dst, "controle_qualite"), 0);
        assert_eq!(compter(&dst, "verification_technique"), 0);
        assert_eq!(compter(&dst, "travailleur_appareil"), 0);
        assert_eq!(compter(&dst, "formation_appareil"), 0);
    }

    #[test]
    fn importer_payload_appareil_invalide_controles_ignores_sans_echec() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 5, "etablissement_id": 1, "designation": null, "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(5)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_added, 0);
        assert_eq!(resultat.appareils_non_rattaches, vec!["(sans désignation)".to_string()]);
        assert_eq!(compter(&dst, "controle_qualite"), 0);
    }

    /// Fichier : externe réalisé (APAVE) du 15/01/2026 sous l'id 12, internes 13..15 (partiel 13 réalisé).
    fn fichier_externe_realise_id_12() -> Vec<serde_json::Value> {
        let mut payload = exporter_cq(&source_avec_un_externe());
        for cq in payload.iter_mut() {
            cq["id"] = json!(cq["id"].as_i64().unwrap() + 11);
            if let Some(e) = cq["controle_externe_id"].as_i64() {
                cq["controle_externe_id"] = json!(e + 11);
            }
        }
        payload
    }

    fn base_externe_planifie_id_7() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (7, 1, 'externe', '2026-01-15', 'planifie')",
            [],
        ).unwrap();
        dst
    }

    #[test]
    fn import_externe_realise_pas_fondu_dans_externe_planifie_meme_echeance() {
        let mut dst = base_externe_planifie_id_7();

        importer(&mut dst, &fichier_externe_realise_id_12());

        let (organisme, statut): (Option<String>, String) = dst
            .query_row("SELECT organisme, statut FROM controle_qualite WHERE id = 12", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((organisme.as_deref(), statut.as_str()), (Some("APAVE"), "realise"));
        assert_eq!(nb_internes(&dst, 12), 3);
        let partiel: Option<i64> = dst
            .query_row("SELECT controle_externe_id FROM controle_qualite WHERE date_realisation = '2026-04-10'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(partiel, Some(12));
    }

    #[test]
    fn import_externe_realise_reimport_idempotent() {
        let mut dst = base_externe_planifie_id_7();
        let payload = fichier_externe_realise_id_12();
        importer(&mut dst, &payload);

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 0);
    }

    #[test]
    fn import_deux_doublons_fichier_une_ligne_base_un_seul_reconnu() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (50, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'realise')",
            [],
        ).unwrap();
        let ligne = |id: i64| json!({
            "id": id, "appareil_id": 1, "type_": "partiel_interne", "date_realisation": "2026-04-10",
            "date_echeance": "2026-04-15", "controle_externe_id": null, "statut": "realise",
        });

        let n = importer(&mut dst, &[ligne(60), ligne(61)]);

        assert_eq!(n, 1);
        assert_eq!(total_cq(&dst), 2);
    }

    #[test]
    fn import_reattachement_reste_realise_sans_date() {
        let payload = exporter_cq(&source_avec_un_externe()); // partiel id 2 réalisé
        let mut dst = db_avec_appareil();
        importer(&mut dst, &payload);
        crate::commands::controle_qualite::supprimer_controle_qualite(&dst, 1).unwrap();
        dst.execute("UPDATE controle_qualite SET date_realisation = NULL WHERE id = 2", []).unwrap();

        importer(&mut dst, &payload);

        let (externe, statut, observations): (Option<i64>, String, Option<String>) = dst
            .query_row("SELECT controle_externe_id, statut, observations FROM controle_qualite WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((externe, statut.as_str(), observations), (Some(1), "realise", None));
    }

    #[test]
    fn meme_appareil_sans_numero_designation_egale_modele_contradictoire_faux() {
        let fichier = json!({"designation": "Arceau", "marque": "GE", "modele": "OEC 9900"});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Arceau", "marque": "GE", "modele": "OEC 7900"})));
    }

    fn compter_externes(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM controle_qualite WHERE type = 'externe'", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn import_externe_date_completee_en_base_pas_de_second_cycle() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 1, 'externe', '2026-01-10', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let fichier = json!({
            "id": 20, "appareil_id": 1, "type_": "externe", "date_realisation": null,
            "date_echeance": "2026-01-15", "controle_externe_id": null, "statut": "realise",
        });

        let n = importer(&mut dst, &[fichier]);

        assert_eq!(n, 0);
        assert_eq!(compter_externes(&dst), 1);
    }

    #[test]
    fn import_meme_id_externe_realise_vs_planifie_importe_sous_nouvel_id() {
        let mut dst = base_externe_planifie_id_7(); // internes 8..10 générés
        let mut externe = cq_json(7, "externe", "2026-01-15", None, "realise");
        externe["organisme"] = json!("APAVE");

        importer(&mut dst, &[externe]);

        let organisme: Option<String> = dst
            .query_row("SELECT organisme FROM controle_qualite WHERE type = 'externe' AND statut = 'realise'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(organisme.as_deref(), Some("APAVE"));
        assert_eq!(compter_externes(&dst), 2);
    }

    #[test]
    fn import_doublons_fichier_ids_pris_idempotent() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (60, 1, 'externe', '2025-01-15', 'planifie')",
            [],
        ).unwrap(); // internes 61..63 générés : ids 60 et 61 pris par d'autres contrôles
        let ligne = |id: i64| json!({
            "id": id, "appareil_id": 1, "type_": "partiel_interne", "date_realisation": "2026-04-10",
            "date_echeance": "2026-04-15", "controle_externe_id": null, "statut": "realise",
        });
        let payload = [ligne(60), ligne(61)];
        assert_eq!(importer(&mut dst, &payload), 2);

        let n = importer(&mut dst, &payload);

        assert_eq!(n, 0);
    }

    #[test]
    fn importer_payload_externe_realise_a_cote_d_un_planifie_signale() {
        let mut dst = base_externe_planifie_id_7();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_externe_realise_id_12();

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.externes_planifies_en_double, vec!["App — 15/01/2026".to_string()]);
    }

    #[test]
    fn importer_payload_externe_sans_planifie_meme_echeance_rien_signale() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_externe_realise_id_12();

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.externes_planifies_en_double.is_empty());
    }

    #[test]
    fn jj_mm_aaaa_date_iso_convertie() {
        assert_eq!(jj_mm_aaaa("2026-01-15"), "15/01/2026");
    }

    #[test]
    fn jj_mm_aaaa_texte_non_iso_inchange() {
        assert_eq!(jj_mm_aaaa("2026-01-15T10:00"), "2026-01-15T10:00");
    }

    #[test]
    fn meme_appareil_sans_numero_designation_egale_marque_d_un_seul_cote_faux() {
        let fichier = json!({"designation": "Arceau", "marque": "GE", "modele": null});

        assert!(!meme_appareil(&fichier, &json!({"designation": "Arceau", "marque": null, "modele": null})));
    }

    #[test]
    fn meme_appareil_sans_numero_designation_egale_marque_modele_absents_vrai() {
        let fichier = json!({"designation": " arceau ", "marque": "", "modele": null, "lieu_utilisation": "Bloc A"});

        assert!(meme_appareil(&fichier, &json!({"designation": "Arceau", "marque": null, "modele": " ", "lieu_utilisation": "bloc a"})));
    }

    fn date_realisation(conn: &rusqlite::Connection, id: i64) -> (Option<String>, String) {
        conn.query_row("SELECT date_realisation, statut FROM controle_qualite WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    #[test]
    fn import_externe_date_completee_dans_le_fichier_reportee_en_base() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (1, 1, 'externe', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let mut fichier = cq_json(1, "externe", "2026-01-15", None, "realise");
        fichier["date_realisation"] = json!("2026-01-10");

        let n = importer(&mut dst, &[fichier]);

        assert_eq!(n, 1);
        assert_eq!(date_realisation(&dst, 1), (Some("2026-01-10".to_string()), "realise".to_string()));
        assert_eq!(compter_externes(&dst), 1);
    }

    #[test]
    fn import_interne_date_future_corrigee_dans_le_fichier_reportee_sans_copie() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES (1, 1, 'partiel_interne', '2099-04-10', '2026-04-15', 'realise')",
            [],
        ).unwrap();
        let mut fichier = cq_json(1, "partiel_interne", "2026-04-15", None, "realise");
        fichier["date_realisation"] = json!("2026-04-10");

        importer(&mut dst, &[fichier]);

        assert_eq!(date_realisation(&dst, 1).0.as_deref(), Some("2026-04-10"));
        assert_eq!(total_cq(&dst), 1);
    }

    /// Externe 7 réalisé le 15/01/2026, internes 8..10 planifiés (trigger).
    fn base_externe_realise_id_7() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES (7, 1, 'externe', '2026-01-15', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        dst
    }

    /// Export de la base avec l'interne 8 réalisé à `date` sur l'autre poste.
    fn fichier_interne_8_realise(dst: &rusqlite::Connection, date: &str) -> Vec<serde_json::Value> {
        let mut fichier = exporter_cq(dst);
        let interne = fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap();
        interne["statut"] = json!("realise");
        interne["date_realisation"] = json!(date);
        interne["realise_par"] = json!("Dupont");
        fichier
    }

    #[test]
    fn import_interne_realise_ailleurs_reporte_sur_l_interne_planifie_du_cycle() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");

        let n = importer(&mut dst, &fichier);

        let realise_par: Option<String> = dst.query_row("SELECT realise_par FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(realise_par.as_deref(), Some("Dupont"));
        assert_eq!(nb_internes(&dst, 7), 3);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn import_interne_realise_ailleurs_reimport_idempotent() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        importer(&mut dst, &fichier);

        let n = importer(&mut dst, &fichier);

        assert_eq!(n, 0);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn importer_payload_interne_realise_avant_l_externe_signale_a_verifier() {
        let mut dst = base_externe_realise_id_7();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_interne_8_realise(&dst, "2026-01-01");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(date_realisation(&dst, 8), (None, "planifie".to_string()));
        assert_eq!(total_cq(&dst), 5); // copie détachée (trace)
        assert_eq!(resultat.controles_a_verifier.len(), 1);
        assert!(resultat.controles_a_verifier[0].starts_with("App — "));
    }

    #[test]
    fn import_echeance_avec_blancs_reimport_sans_copie() {
        let mut dst = db_avec_appareil();
        let mut fichier = cq_json(1, "externe", "2026-01-15", None, "realise");
        fichier["date_echeance"] = json!(" 2026-01-15");
        assert_eq!(importer(&mut dst, std::slice::from_ref(&fichier)), 1);

        let n = importer(&mut dst, &[fichier]);

        assert_eq!(n, 0);
        assert_eq!(compter_externes(&dst), 1);
    }

    #[test]
    fn import_meme_id_deja_reconnu_par_un_autre_doublon_importe_quand_meme() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES
               (5, 1, 'partiel_interne', '2025-04-10', '2025-04-15', 'realise'),
               (9, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'realise');",
        ).unwrap();
        let doublon = |id: i64| json!({
            "id": id, "appareil_id": 1, "type_": "partiel_interne", "date_realisation": "2026-04-10",
            "date_echeance": "2026-04-15", "controle_externe_id": null, "statut": "realise",
        });

        importer(&mut dst, &[doublon(5), doublon(9)]);

        let copies: i64 = dst
            .query_row("SELECT COUNT(*) FROM controle_qualite WHERE date_echeance = '2026-04-15'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(copies, 2);
    }

    #[test]
    fn importer_payload_externe_planifie_date_blanche_unicode_signale() {
        let mut dst = base_externe_planifie_id_7();
        dst.execute("UPDATE controle_qualite SET date_realisation = ?1 WHERE id = 7", ["\u{a0}"]).unwrap();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_externe_realise_id_12();

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.externes_planifies_en_double, vec!["App — 15/01/2026".to_string()]);
    }

    #[test]
    fn importer_payload_deux_appareils_meme_designation_deux_doublons_signales() {
        let mut dst = base_externe_planifie_id_7();
        dst.execute_batch(
            "INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (2, 1, 'App', 0);
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (20, 2, 'externe', '2026-01-15', 'planifie');",
        ).unwrap();
        let mut autre = cq_json(31, "externe", "2026-01-15", None, "realise");
        autre["appareil_id"] = json!(2);
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(30, "externe", "2026-01-15", None, "realise"), autre];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.externes_planifies_en_double.len(), 2);
    }

    // ── Cycle 11 : matrice des règles d'import ─────────────────────────────────

    /// Fiche d'appareil sans numéro de série, complète.
    fn fiche_arceau() -> serde_json::Value {
        json!({
            "designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null,
            "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020,
        })
    }

    #[test]
    fn meme_appareil_matrice_identification() {
        let base = fiche_arceau();
        let cas = [
            ("fiche identique", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), true),
            ("lieu casse et blancs", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": " bloc a ", "annee_mise_en_service": 2020}), true),
            ("lieu différent", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc B", "annee_mise_en_service": 2020}), false),
            ("lieu d'un seul côté", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": null, "annee_mise_en_service": 2020}), true),
            ("année d'un seul côté", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": null}), true),
            ("établissement d'un seul côté", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": null, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), true),
            ("établissement différent", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 2, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), false),
            ("année différente", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2021}), false),
            ("lieu et année d'un seul côté", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": null, "annee_mise_en_service": null}), false),
            ("établissement et lieu d'un seul côté, année égale", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": null, "lieu_utilisation": null, "annee_mise_en_service": 2020}), true),
            ("ni lieu ni année des deux côtés", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": null, "annee_mise_en_service": null}), false),
            ("numéro d'un seul côté, fiche identique", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": "SN-1", "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), true),
            ("numéro d'un seul côté, année différente", json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": "SN-1", "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2021}), false),
            ("désignation différente", json!({"designation": "Mobile", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), false),
            ("marque différente", json!({"designation": "Arceau", "marque": "Siemens", "modele": "OEC", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), false),
            ("modèle différent", json!({"designation": "Arceau", "marque": "GE", "modele": "9900", "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), false),
            ("marque et modèle d'un seul côté", json!({"designation": "Arceau", "marque": null, "modele": null, "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020}), false),
        ];
        for (nom, fichier, attendu) in cas {
            assert_eq!(meme_appareil(&fichier, &base), attendu, "{}", nom);
        }
        // Marque et modèle absents des deux côtés, sans numéro : reconnu sur la désignation,
        // le lieu et l'année ; numéro d'un seul côté : marque et modèle renseignés exigés.
        let sans_modele = json!({"designation": "Arceau", "marque": null, "modele": null, "numero_serie": null, "etablissement": 1, "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020});
        assert!(meme_appareil(&sans_modele, &sans_modele), "marque et modèle absents des deux côtés");
        let mut sans_modele_numero = sans_modele.clone();
        sans_modele_numero["numero_serie"] = json!("SN-1");
        assert!(!meme_appareil(&sans_modele_numero, &sans_modele), "numéro d'un seul côté, marque et modèle absents");
        // Numéros renseignés des deux côtés et différents : deux appareils, fiche identique.
        let mut numero_1 = fiche_arceau();
        numero_1["numero_serie"] = json!("SN-1");
        let mut numero_2 = fiche_arceau();
        numero_2["numero_serie"] = json!("SN-2");
        assert!(!meme_appareil(&numero_1, &numero_2), "numéros différents, fiche identique");
        // Ni lieu ni année d'aucun côté : jamais reconnu sans numéro de série (deux arceaux).
        let nue = json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "numero_serie": null, "etablissement": 1});
        assert!(!meme_appareil(&nue, &nue), "fiches nues identiques");
        let mut avec_numero = nue.clone();
        avec_numero["numero_serie"] = json!("SN-1");
        assert!(!meme_appareil(&avec_numero, &nue), "numéro d'un seul côté, fiches nues");
        // Même horodatage de création (fiche copiée d'un poste à l'autre) : le même appareil,
        // renommé ou non ; horodatages différents : les règles ci-dessus.
        let mut copiee = nue.clone();
        copiee["created_at"] = json!("2026-02-01 10:00:00");
        let mut renommee = copiee.clone();
        renommee["designation"] = json!("Arceau bloc 2");
        assert!(meme_appareil(&renommee, &copiee), "même horodatage, renommé");
        let mut autre = nue.clone();
        autre["created_at"] = json!("2026-02-01 10:00:01");
        assert!(!meme_appareil(&autre, &copiee), "horodatages différents, fiches nues");
    }

    #[test]
    fn meme_appareil_numeros_egaux_lieu_different_vrai() {
        let base = json!({"designation": "Arceau", "numero_serie": "SN-1", "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020});
        let fichier = json!({"designation": "Arceau", "numero_serie": "sn-1", "lieu_utilisation": "Bloc B", "annee_mise_en_service": 2021});

        assert!(meme_appareil(&fichier, &base));
    }

    #[test]
    fn importer_payload_deux_appareils_sans_numero_lieux_differents_non_fusionnes() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE appareil SET lieu_utilisation = 'Bloc A' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App", "lieu_utilisation": "Bloc B", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_added, 0);
        assert_eq!(resultat.appareils_non_rattaches, vec!["App".to_string()]);
        assert_eq!(total_cq(&dst), 0);
    }

    #[test]
    fn import_copie_detachee_d_un_ancien_import_interne_du_cycle_realise_quand_meme() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES (42, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'realise')",
            [],
        ).unwrap();

        let n = importer(&mut dst, &fichier);

        assert_eq!(n, 1);
        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(total_cq(&dst), 5);
    }

    #[test]
    fn importer_payload_realisation_refusee_signalee_a_chaque_import_une_seule_trace() {
        let mut dst = base_externe_realise_id_7();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_interne_8_realise(&dst, "2026-01-01");
        let premier = importer_tout(&mut dst, &payload);

        let second = importer_tout(&mut dst, &payload);

        assert_eq!(premier.controles_a_verifier.len(), 1);
        assert_eq!(second.controles_a_verifier, premier.controles_a_verifier);
        assert_eq!(date_realisation(&dst, 8), (None, "planifie".to_string()));
        assert_eq!(total_cq(&dst), 5);
    }

    #[test]
    fn import_interne_planifie_echeance_d_une_autre_formule_du_trigger_reporte() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute("UPDATE controle_qualite SET date_echeance = '2026-04-13' WHERE id = 8", []).unwrap();

        importer(&mut dst, &fichier);

        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn import_partiel_3_mois_ne_realise_jamais_le_partiel_9_mois() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-01' WHERE id = 8", []).unwrap();

        importer(&mut dst, &fichier);

        let neuf_mois: (Option<String>, String) = dst
            .query_row(
                "SELECT date_realisation, statut FROM controle_qualite WHERE controle_externe_id = 7 AND type = 'partiel_interne' AND id <> 8",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(neuf_mois, (None, "planifie".to_string()));
    }

    #[test]
    fn import_interne_realise_consigne_migration_4_retiree() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute(
            "UPDATE controle_qualite SET observations = ?1 WHERE id = 8",
            [crate::commands::controle_qualite::NOTE_ANCIEN_REALISE],
        ).unwrap();

        importer(&mut dst, &fichier);

        let observations: Option<String> = dst.query_row("SELECT observations FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(observations, None);
    }

    fn organisme(conn: &rusqlite::Connection, id: i64) -> Option<String> {
        conn.query_row("SELECT organisme FROM controle_qualite WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn import_externe_date_completee_organisme_manquant_complete() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (1, 1, 'externe', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let mut fichier = cq_json(1, "externe", "2026-01-15", None, "realise");
        fichier["date_realisation"] = json!("2026-01-10");
        fichier["organisme"] = json!("Apave");

        importer(&mut dst, &[fichier]);

        assert_eq!(organisme(&dst, 1).as_deref(), Some("Apave"));
    }

    #[test]
    fn import_externe_date_completee_organisme_existant_garde() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, organisme, statut) VALUES (1, 1, 'externe', '2026-01-15', 'Bureau X', 'realise')",
            [],
        ).unwrap();
        let mut fichier = cq_json(1, "externe", "2026-01-15", None, "realise");
        fichier["date_realisation"] = json!("2026-01-10");
        fichier["organisme"] = json!("Apave");

        importer(&mut dst, &[fichier]);

        assert_eq!(organisme(&dst, 1).as_deref(), Some("Bureau X"));
    }

    #[test]
    fn importer_payload_deux_doublons_refuses_une_seule_entree_a_verifier() {
        let mut dst = base_externe_realise_id_7();
        let doublon = |id: i64| {
            let mut c = cq_json(id, "partiel_interne", "2026-04-15", Some(7), "realise");
            c["date_realisation"] = json!("2026-01-01");
            c
        };
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), doublon(50), doublon(51)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_a_verifier.len(), 1);
    }

    // ── Cycle 12 ──────────────────────────────────────────────────────────────

    #[test]
    fn importer_payload_meme_id_etablissement_autre_denomination_non_rattache() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Hôpital Sud"})];
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_non_rattaches, vec!["App".to_string()]);
        assert_eq!(total_cq(&dst), 0);
    }

    #[test]
    fn importer_payload_etablissement_ids_differents_meme_denomination_rattache() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE appareil SET lieu_utilisation = 'Bloc A' WHERE id = 1;
             INSERT INTO etablissement (id, denomination) VALUES (3, 'Autre');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 2, "denomination": "Etab"})];
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 2, "designation": "App", "lieu_utilisation": "Bloc A", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.appareils_non_rattaches.is_empty());
        assert_eq!(resultat.controles_added, 1);
    }

    /// Fichier de la base où l'interne 8 (réalisé à `date` sur l'autre poste) porte l'id 30,
    /// et copie détachée identique sous l'id 30 en base (import précédent).
    fn base_copie_detachee_id_30(date: &str) -> (rusqlite::Connection, Vec<serde_json::Value>) {
        let dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, date);
        let interne = fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap();
        interne["id"] = json!(30);
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, realise_par, statut) VALUES (30, 1, 'partiel_interne', ?1, '2026-04-15', 'Dupont', 'realise')",
            [date],
        ).unwrap();
        (dst, fichier)
    }

    #[test]
    fn import_copie_detachee_sous_l_id_du_fichier_interne_du_cycle_realise() {
        let (mut dst, fichier) = base_copie_detachee_id_30("2026-04-10");

        importer(&mut dst, &fichier);

        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn importer_payload_copie_sous_l_id_du_fichier_refus_signale_a_chaque_import() {
        let (mut dst, fichier) = base_copie_detachee_id_30("2026-01-01");
        let mut payload = payload_vide();
        payload.controles_qualite = fichier;
        let premier = importer_tout(&mut dst, &payload);

        let second = importer_tout(&mut dst, &payload);

        assert_eq!(premier.controles_a_verifier.len(), 1);
        assert_eq!(second.controles_a_verifier, premier.controles_a_verifier);
        assert_eq!(date_realisation(&dst, 8), (None, "planifie".to_string()));
        assert_eq!(total_cq(&dst), 5);
    }

    #[test]
    fn import_copie_detachee_identique_fondue_dans_l_interne_du_cycle() {
        let mut dst = base_externe_realise_id_7();
        let fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, realise_par, statut) VALUES (42, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'Dupont', 'realise')",
            [],
        ).unwrap();

        importer(&mut dst, &fichier);

        let copie: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 42", [], |r| r.get(0)).unwrap();
        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(copie, 0);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn import_id_d_une_autre_ligne_d_un_autre_cycle_n_empeche_pas_le_report() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap()["id"] = json!(30);
        let mut autre_cycle = cq_json(8, "partiel_interne", "2025-10-15", Some(50), "realise");
        autre_cycle["date_realisation"] = json!("2025-10-10");
        fichier.push(autre_cycle);

        importer(&mut dst, &fichier);

        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
    }

    #[test]
    fn import_jalon_deja_realise_doublon_planifie_pas_realise() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10' WHERE id = 8", []).unwrap();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut) VALUES (31, 1, 'partiel_interne', '2026-04-16', 7, 'planifie')",
            [],
        ).unwrap();
        let mut ligne = cq_json(40, "partiel_interne", "2026-04-15", Some(7), "realise");
        ligne["date_realisation"] = json!("2026-04-12");
        let fichier = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), ligne];

        importer(&mut dst, &fichier);

        let realises: i64 = dst
            .query_row(
                "SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = 7 AND type = 'partiel_interne' AND statut = 'realise'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(realises, 1);
    }

    #[test]
    fn importer_payload_interne_signale_supprime_par_le_nettoyage_import_reussi() {
        let mut dst = base_externe_realise_id_7();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut) VALUES (40, 1, 'partiel_interne', '2026-04-15', 7, 'planifie')",
            [],
        ).unwrap();
        let mut ligne = cq_json(40, "partiel_interne", "2026-04-15", Some(7), "realise");
        ligne["date_realisation"] = json!("2026-01-01");
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), ligne];

        let tx = dst.transaction().unwrap();
        let resultat = importer_payload(&tx, &payload);

        let signale_restant: i64 = tx.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 40", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.map(|r| r.controles_a_verifier.len()), Ok(1));
        assert_eq!(signale_restant, 0);
    }

    #[test]
    fn import_ordre_du_fichier_l_interne_du_cycle_revient_a_la_ligne_de_meme_id() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        let mut autre = cq_json(15, "partiel_interne", "2026-04-15", Some(7), "realise");
        autre["date_realisation"] = json!("2026-04-12");
        autre["realise_par"] = json!("Martin");
        fichier.insert(0, autre);

        importer(&mut dst, &fichier);

        let realise_par: Option<String> = dst.query_row("SELECT realise_par FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(date_realisation(&dst, 8).0.as_deref(), Some("2026-04-10"));
        assert_eq!(realise_par.as_deref(), Some("Dupont"));
    }

    // ── Cycle 13 ──────────────────────────────────────────────────────────────

    #[test]
    fn meme_appareil_etablissement_d_un_seul_cote_sans_lieu_ni_annee_faux() {
        let base = json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "etablissement": 1});
        let fichier = json!({"designation": "Arceau", "marque": "GE", "modele": "OEC", "etablissement": null});

        assert!(!meme_appareil(&fichier, &base));
    }

    #[test]
    fn importer_payload_etablissement_renomme_meme_siret_fusion_choisie_rattache() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE etablissement SET siret = '12345678901234' WHERE id = 1;
             UPDATE appareil SET lieu_utilisation = 'Bloc A' WHERE id = 1;
             INSERT INTO etablissement (id, denomination) VALUES (3, 'Autre');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Clinique Nord", "siret": "12345678901234"})];
        // Décision du 08/12/2026 : autre nom, même SIRET : fusion seulement sur choix de l'utilisateur.
        payload.rattachements = Some(vec![crate::commands::import_etablissement::Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: None }]);
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App", "lieu_utilisation": "Bloc A", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.appareils_non_rattaches.is_empty());
        assert_eq!(resultat.etablissements_added, 0);
        assert_eq!(resultat.controles_added, 1);
    }

    #[test]
    fn importer_payload_etablissement_id_pris_par_un_autre_nouvel_appareil_rattache_au_bon() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Clinique Est')", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Hôpital Sud"})];
        payload.appareils = vec![json!({"id": 2, "etablissement_id": 1, "designation": "Scanner", "utilisation_partagee": 0})];

        let resultat = importer_tout(&mut dst, &payload);

        let denomination: String = dst
            .query_row("SELECT e.denomination FROM appareil a JOIN etablissement e ON e.id = a.etablissement_id WHERE a.id = 2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(resultat.etablissements_added, 1);
        assert_eq!(denomination, "Hôpital Sud");
    }

    #[test]
    fn importer_payload_lieu_et_annee_d_un_seul_cote_non_rattache() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE appareil SET marque = 'GE', modele = 'OEC', lieu_utilisation = 'Bloc A', annee_mise_en_service = 2020 WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Etab"})];
        payload.appareils = vec![json!({"id": 1, "etablissement_id": 1, "designation": "App", "marque": "GE", "modele": "OEC", "utilisation_partagee": 0})];
        payload.controles_qualite = vec![externe_fichier(1)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_non_rattaches, vec!["App".to_string()]);
        assert_eq!(total_cq(&dst), 0);
    }

    #[test]
    fn import_doublon_planifie_sous_l_id_du_fichier_jalon_deja_realise_realise() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-12' WHERE id = 8", []).unwrap();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut) VALUES (31, 1, 'partiel_interne', '2026-04-15', 7, 'planifie')",
            [],
        ).unwrap();
        let mut ligne = cq_json(31, "partiel_interne", "2026-04-15", Some(7), "realise");
        ligne["date_realisation"] = json!("2026-04-10");

        importer(&mut dst, &[cq_json(7, "externe", "2026-01-15", None, "realise"), ligne]);

        assert_eq!(date_realisation(&dst, 31), (Some("2026-04-10".to_string()), "realise".to_string()));
    }

    #[test]
    fn importer_payload_ligne_sans_date_ne_reserve_pas_l_interne_a_une_ligne_datee() {
        let mut dst = base_externe_realise_id_7();
        let mut sans_date = cq_json(8, "partiel_interne", "2026-04-15", Some(7), "realise");
        sans_date["date_realisation"] = serde_json::Value::Null;
        let mut datee = cq_json(30, "partiel_interne", "2026-04-15", Some(7), "realise");
        datee["date_realisation"] = json!("2026-04-10");
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), datee, sans_date];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert!(resultat.controles_a_verifier.is_empty());
    }

    #[test]
    fn import_copie_detachee_qui_est_une_ligne_detachee_du_fichier_fondue() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, realise_par, statut) VALUES (30, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'Dupont', 'realise')",
            [],
        ).unwrap();
        let mut detachee = cq_json(30, "partiel_interne", "2026-04-15", None, "realise");
        detachee["date_realisation"] = json!("2026-04-10");
        detachee["realise_par"] = json!("Dupont");
        fichier.push(detachee);

        let n = importer(&mut dst, &fichier);

        let copie: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 30", [], |r| r.get(0)).unwrap();
        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(copie, 0);
        assert_eq!(n, 1);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn import_copie_detachee_identique_aux_blancs_pres_fondue() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap()["observations"] = json!("RAS\n");
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, realise_par, observations, statut) VALUES (42, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'Dupont', 'RAS\n', 'realise')",
            [],
        ).unwrap();

        importer(&mut dst, &fichier);

        let copie: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 42", [], |r| r.get(0)).unwrap();
        assert_eq!(copie, 0);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn importer_payload_signale_puis_realise_par_une_autre_ligne_non_liste() {
        let mut dst = base_externe_realise_id_7();
        let mut avant_l_externe = cq_json(8, "partiel_interne", "2026-04-15", Some(7), "realise");
        avant_l_externe["date_realisation"] = json!("2026-01-01");
        let mut valide = cq_json(30, "partiel_interne", "2026-04-15", Some(7), "realise");
        valide["date_realisation"] = json!("2026-04-10");
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), avant_l_externe, valide];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert!(resultat.controles_a_verifier.is_empty());
    }

    #[test]
    fn importer_payload_signale_supprime_par_le_nettoyage_libelle_de_l_interne_restant() {
        let mut dst = base_externe_realise_id_7();
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut) VALUES (40, 1, 'partiel_interne', '2026-04-15', 7, 'planifie')",
            [],
        ).unwrap();
        let mut ligne = cq_json(40, "partiel_interne", "2026-04-15", Some(7), "realise");
        ligne["date_realisation"] = json!("2026-01-01");
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise"), ligne];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_a_verifier, vec!["App — contrôle partiel interne — 15/04/2026".to_string()]);
    }

    #[test]
    fn import_interne_realise_ailleurs_note_de_la_base_conservee() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap()["observations"] = json!("RAS");
        dst.execute("UPDATE controle_qualite SET observations = 'prévoir fantôme neuf' WHERE id = 8", []).unwrap();

        importer(&mut dst, &fichier);

        let observations: Option<String> = dst.query_row("SELECT observations FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(observations.as_deref(), Some("prévoir fantôme neuf\nRAS"));
    }

    // ── Cycle 14 ───────────────────────────────────────────────────────────────

    #[test]
    fn importer_payload_realise_sans_date_date_fichier_refusee_reste_a_verifier() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = NULL WHERE id = 8", []).unwrap();
        let mut payload = payload_vide();
        payload.controles_qualite = fichier_interne_8_realise(&dst, "2026-01-01");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.controles_a_verifier.len(), 1);
        assert_eq!(date_realisation(&dst, 8), (None, "realise".to_string()));
    }

    #[test]
    fn importer_payload_etablissement_meme_nom_autre_que_le_choix_fusion_choisie_gagne() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE etablissement SET denomination = 'Clinique' WHERE id = 1;
             INSERT INTO etablissement (id, denomination, siret) VALUES (2, 'Clinique Centrale', '12345678901234');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Clinique", "siret": "12345678901234"})];
        payload.appareils = vec![json!({"id": 5, "etablissement_id": 1, "designation": "Scanner", "utilisation_partagee": 0})];
        // « Clinique » (sans SIRET) correspond par son nom : apparié à l'établissement n°1 sans question.
        let detail = crate::commands::import_etablissement::apparier_detail(&dst, &payload.etablissements, Some(&[])).unwrap();
        assert!(detail.1.is_empty());
        assert_eq!(detail.0[0].1, crate::commands::import_etablissement::Cible::Existant(1));
        // SIRET de la base n°1 renseigné et différent : plus de correspondant par le nom, l'utilisateur
        // choisit (ici la n°2, même SIRET).
        dst.execute("UPDATE etablissement SET siret = '73282932000074' WHERE id = 1", []).unwrap();
        let detail = crate::commands::import_etablissement::apparier_detail(&dst, &payload.etablissements, Some(&[])).unwrap();
        assert_eq!(detail.1.len(), 1);
        assert_eq!((detail.1[0].meme_siret, detail.1[0].meme_nom), (Some(2), Some(1)));
        payload.rattachements = Some(vec![crate::commands::import_etablissement::Rattachement { ligne: 0, fusionner_dans: Some(2), denomination: None }]);

        let resultat = importer_tout(&mut dst, &payload);

        let etablissement: i64 = dst.query_row("SELECT etablissement_id FROM appareil WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.etablissements_added, 0);
        assert_eq!(etablissement, 2);
    }

    #[test]
    fn importer_payload_un_etablissement_de_chaque_cote_noms_differents_fusion_choisie() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE etablissement SET denomination = 'CHU de Lyon' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "CHU Lyon"})];
        payload.rattachements = Some(vec![crate::commands::import_etablissement::Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: None }]);
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Martin", "prenom": "Paul"})];
        payload.appareils = vec![json!({"id": 5, "etablissement_id": 1, "designation": "Scanner", "utilisation_partagee": 0})];

        let resultat = importer_tout(&mut dst, &payload);

        let travailleur: i64 = dst.query_row("SELECT etablissement_id FROM travailleur WHERE id = 5", [], |r| r.get(0)).unwrap();
        let appareil: i64 = dst.query_row("SELECT etablissement_id FROM appareil WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.etablissements_added, 0);
        assert_eq!((travailleur, appareil), (1, 1));
    }

    #[test]
    fn importer_payload_denomination_egale_siret_contradictoire_ajoute() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE etablissement SET siret = '11111111111111' WHERE id = 1;
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Autre');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Etab", "siret": "22222222222222"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.etablissements_added, 1);
    }

    #[test]
    fn import_report_observations_fichier_reprenant_la_note_de_base_sans_doublon() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET observations = 'prévoir fantôme neuf' WHERE id = 8", []).unwrap();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        let interne = fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap();
        interne["observations"] = json!("prévoir fantôme neuf\nRAS");

        importer(&mut dst, &fichier);

        let observations: String = dst.query_row("SELECT observations FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(observations, "prévoir fantôme neuf\nRAS");
    }

    #[test]
    fn import_interne_detache_du_fichier_meme_jour_que_l_interne_du_cycle_pas_de_copie() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10', realise_par = 'Dupont' WHERE id = 8", []).unwrap();
        let mut fichier = exporter_cq(&dst);
        let mut detachee = cq_json(30, "partiel_interne", "2026-04-15", None, "realise");
        detachee["date_realisation"] = json!("2026-04-10");
        detachee["realise_par"] = json!("Dupont");
        fichier.push(detachee);

        importer(&mut dst, &fichier);

        let copie: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 30", [], |r| r.get(0)).unwrap();
        assert_eq!(copie, 0);
        assert_eq!(total_cq(&dst), 4);
    }

    #[test]
    fn import_copie_detachee_ligne_detachee_du_fichier_en_tete_fondue() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, realise_par, statut) VALUES (30, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'Dupont', 'realise')",
            [],
        ).unwrap();
        let mut detachee = cq_json(30, "partiel_interne", "2026-04-15", None, "realise");
        detachee["date_realisation"] = json!("2026-04-10");
        detachee["realise_par"] = json!("Dupont");
        fichier.insert(0, detachee);

        importer(&mut dst, &fichier);

        let copie: i64 = dst.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = 30", [], |r| r.get(0)).unwrap();
        assert_eq!(date_realisation(&dst, 8), (Some("2026-04-10".to_string()), "realise".to_string()));
        assert_eq!(copie, 0);
        assert_eq!(total_cq(&dst), 4);
    }

    /// Base avec le travailleur 5 Jean Dupont (compétence 1 du schéma).
    fn base_travailleur_5() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance) VALUES (5, 1, 'Dupont', 'Jean', '1980-01-01');",
        ).unwrap();
        dst
    }

    #[test]
    fn importer_payload_travailleur_autre_personne_meme_id_lignes_liees_non_importees() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Martin", "prenom": "Paul"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];
        payload.formations_appareils = vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-01-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        let habilitations: i64 = dst.query_row("SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.travailleurs_non_rattaches, vec!["Paul Martin".to_string()]);
        assert_eq!(resultat.lignes_travailleurs_non_importees, 2);
        assert_eq!(habilitations, 0);
        assert_eq!(compter(&dst, "formation_appareil"), 0, "formation de l'autre personne non importée");
    }

    // ── Revue sécurité du lot T : établissement absent de la liste du fichier ──

    fn compte(conn: &rusqlite::Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// Base à deux établissements : « Etab » (n°1, travailleur Dupont n°5) et « Cabinet » (n°2,
    /// travailleur Durand n°7).
    fn base_deux_etablissements() -> rusqlite::Connection {
        let dst = base_travailleur_5();
        dst.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (2, 'Cabinet');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (7, 2, 'Durand', 'Léa');",
        )
        .unwrap();
        dst
    }

    #[test]
    fn importer_payload_ligne_d_un_etablissement_absent_du_fichier_jamais_ecrite_dans_un_autre() {
        let mut dst = base_deux_etablissements();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Etab"})];
        // Fichier modifié : lignes rattachées à l'établissement n°2, absent de sa liste.
        payload.travailleurs = vec![
            json!({"id": 30, "etablissement_id": 2, "nom": "Intrus", "prenom": "Paul"}),
            json!({"id": 7, "etablissement_id": 2, "nom": "Durand", "prenom": "Léa"}),
        ];
        payload.appareils = vec![json!({"id": 31, "etablissement_id": 2, "designation": "Intrus", "utilisation_partagee": 0})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 7, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM travailleur WHERE id = 30"), 0);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM appareil WHERE id = 31"), 0);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 7"), 0, "fiche du Cabinet jamais complétée");
        assert_eq!(resultat.habilitations_added, 0);
    }

    #[test]
    fn importer_payload_etablissement_refuse_fiche_jamais_reconnue_dans_un_autre_etablissement() {
        let mut dst = base_deux_etablissements();
        let mut payload = payload_vide();
        // Dénomination absente : établissement refusé, ses lignes n'ont aucun établissement.
        payload.etablissements = vec![json!({"id": 4})];
        payload.travailleurs = vec![json!({"id": 7, "etablissement_id": 4, "nom": "Durand", "prenom": "Léa"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 7, "visite_medicale_date": "2026-01-10"})];

        importer_tout(&mut dst, &payload);

        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 7"), 0);
    }

    #[test]
    fn etablissements_import_absent_du_fichier_garde_seulement_le_seul_etablissement_sans_liste() {
        let ligne = |e: i64| json!({"etablissement_id": e});
        // Fichier sans établissement, poste à un établissement : rattaché à celui-ci seulement.
        let un = base_travailleur_5();
        let vide = payload_vide();
        let e = EtablissementsImport::apparier(&un, &vide).unwrap();
        assert_eq!((e.en_base(&ligne(1)), e.en_base(&ligne(2))), (Some(1), None));
        // Poste à deux établissements : aucun établissement deviné.
        let deux = base_deux_etablissements();
        let e = EtablissementsImport::apparier(&deux, &vide).unwrap();
        assert_eq!((e.en_base(&ligne(1)), e.en_base(&ligne(2))), (None, None));
        // Fichier avec sa liste : une ligne d'un établissement absent de la liste n'a rien.
        let mut avec_liste = payload_vide();
        avec_liste.etablissements = vec![json!({"id": 1, "denomination": "Etab"})];
        let e = EtablissementsImport::apparier(&un, &avec_liste).unwrap();
        assert_eq!((e.en_base(&ligne(1)), e.en_base(&ligne(2))), (Some(1), None));
    }

    #[test]
    fn etablissement_pour_reconnaitre_seulement_un_etablissement_resolu() {
        assert_eq!(etablissement_pour_reconnaitre(&json!({"etablissement_id": 4}), None, Some(1)), None);
        assert_eq!(etablissement_pour_reconnaitre(&json!({"etablissement_id": 4}), Some(1), None), Some(1));
        // Sans établissement (ou non entier) : l'établissement unique d'un fichier sans liste, sinon aucun.
        assert_eq!(etablissement_pour_reconnaitre(&json!({}), None, Some(1)), Some(1));
        assert_eq!(etablissement_pour_reconnaitre(&json!({}), None, None), None);
        assert_eq!(etablissement_pour_reconnaitre(&json!({"etablissement_id": "2"}), None, None), None);
    }

    #[test]
    fn importer_payload_appareil_d_un_etablissement_refuse_jamais_reconnu_dans_un_autre() {
        let mut dst = base_deux_etablissements();
        let mut payload = payload_vide();
        dst.execute("UPDATE appareil SET lieu_utilisation = 'Bloc A', annee_mise_en_service = 2020 WHERE id = 1", []).unwrap();
        // Dénomination absente : établissement refusé. Appareil identique au n°1 de la base.
        payload.etablissements = vec![json!({"id": 4})];
        payload.appareils = vec![json!({
            "id": 1, "etablissement_id": 4, "designation": "App", "utilisation_partagee": 0,
            "lieu_utilisation": "Bloc A", "annee_mise_en_service": 2020, "date_mise_en_service": "2020-03-01"
        })];

        assert!(appareils_reconnus_en_base(&dst, &payload).unwrap().is_empty());
        importer_tout(&mut dst, &payload);

        let date: Option<String> = dst.query_row("SELECT date_mise_en_service FROM appareil WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(date, None, "appareil de la base jamais complété");
    }

    // ── Revue sécurité du lot T, cycle 2 : fiche du fichier sans `etablissement_id` ──

    /// Fichier modifié : fiches du Cabinet (travailleur n°7, appareil n°8) recopiées sans
    /// `etablissement_id`, avec toutes leurs lignes liées.
    fn payload_fiches_sans_etablissement(etablissements: Vec<serde_json::Value>) -> ExportPayload {
        let mut payload = payload_vide();
        payload.etablissements = etablissements;
        payload.travailleurs = vec![json!({"id": 7, "nom": "Durand", "prenom": "Léa"})];
        payload.appareils = vec![json!({"id": 8, "designation": "Scope", "numero_serie": "SN-8", "utilisation_partagee": 0, "date_mise_en_service": "2020-03-01"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 7, "visite_medicale_date": "2026-01-10", "delai_alerte_visite_med": 9})];
        payload.evaluations = vec![json!({"id": 9, "travailleur_id": 7, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "brouillon": false, "items": grille("E")})];
        payload.travailleurs_appareils = vec![json!({"id": 1, "travailleur_id": 7, "appareil_id": 8})];
        payload.formations_appareils = vec![json!({"travailleur_id": 7, "appareil_id": 8, "date_formation": "2026-01-01"})];
        payload.controles_qualite = vec![externe_fichier(8)];
        payload.pannes = vec![json!({"id": 3, "appareil_id": 8, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "Plus d'émission"})];
        payload
    }

    #[test]
    fn importer_payload_fiche_sans_etablissement_jamais_reconnue_dans_un_autre_etablissement() {
        // Liste avec le seul « Etab », puis liste vide : poste à deux établissements, aucun deviné.
        for etablissements in [vec![json!({"id": 1, "denomination": "Etab"})], vec![]] {
            let mut dst = base_deux_etablissements();
            dst.execute_batch(
                "INSERT INTO appareil (id, etablissement_id, designation, numero_serie, utilisation_partagee) VALUES (8, 2, 'Scope', 'SN-8', 0);",
            )
            .unwrap();
            let payload = payload_fiches_sans_etablissement(etablissements);

            assert!(appareils_reconnus_en_base(&dst, &payload).unwrap().is_empty());
            assert!(crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap().is_empty());
            let resultat = importer_tout(&mut dst, &payload);

            assert_eq!(resultat.travailleurs_non_rattaches, vec!["Léa Durand".to_string()]);
            for (table, sql) in [
                ("habilitation", "SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 7"),
                ("evaluation", "SELECT COUNT(*) FROM evaluation WHERE travailleur_id = 7"),
                ("travailleur_appareil", "SELECT COUNT(*) FROM travailleur_appareil"),
                ("formation_appareil", "SELECT COUNT(*) FROM formation_appareil"),
                ("controle_qualite", "SELECT COUNT(*) FROM controle_qualite WHERE appareil_id = 8"),
                ("panne", "SELECT COUNT(*) FROM panne"),
                ("mise en service", "SELECT COUNT(*) FROM appareil WHERE id = 8 AND date_mise_en_service IS NOT NULL"),
            ] {
                assert_eq!(compte(&dst, sql), 0, "{table} : rien écrit dans le Cabinet");
            }
        }
    }

    #[test]
    fn importer_payload_fiche_sans_etablissement_reconnue_sur_un_poste_a_un_etablissement_sans_liste() {
        // Ancien fichier sans liste d'établissements, poste à un seul établissement : inchangé.
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "nom": "Dupont", "prenom": "Jean"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.travailleurs_non_rattaches.is_empty());
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 5"), 1);
    }

    // ── Revue sécurité du lot T, cycle 3 : garde de l'import et numéro de série unique ──

    /// Toutes les lignes du Cabinet (établissement n°2) et de ce qui s'y rattache, sous forme
    /// de texte : une écriture dans le Cabinet change l'empreinte.
    fn empreinte_cabinet(conn: &rusqlite::Connection) -> Vec<String> {
        const T: &str = "(SELECT id FROM travailleur WHERE etablissement_id = 2)";
        const A: &str = "(SELECT id FROM appareil WHERE etablissement_id = 2)";
        let requetes = [
            "SELECT * FROM etablissement WHERE id = 2".to_string(),
            "SELECT * FROM etablissement_delai_alerte WHERE etablissement_id = 2 ORDER BY item_type".to_string(),
            "SELECT * FROM travailleur WHERE etablissement_id = 2 ORDER BY id".to_string(),
            "SELECT * FROM appareil WHERE etablissement_id = 2 ORDER BY id".to_string(),
            format!("SELECT * FROM habilitation WHERE travailleur_id IN {T} ORDER BY id"),
            format!("SELECT * FROM evaluation WHERE travailleur_id IN {T} ORDER BY id"),
            format!("SELECT * FROM travailleur_appareil WHERE travailleur_id IN {T} OR appareil_id IN {A} ORDER BY id"),
            format!("SELECT * FROM formation_appareil WHERE travailleur_id IN {T} OR appareil_id IN {A} ORDER BY id"),
            format!("SELECT * FROM verification_technique WHERE appareil_id IN {A} ORDER BY id"),
            format!("SELECT * FROM controle_qualite WHERE appareil_id IN {A} ORDER BY id"),
            format!("SELECT * FROM panne WHERE appareil_id IN {A} ORDER BY id"),
            format!("SELECT * FROM maintenance_preventive WHERE appareil_id IN {A} ORDER BY id"),
            format!(
                "SELECT * FROM document WHERE (entity_type = 'etablissement' AND entity_id = 2) \
                 OR (entity_type = 'travailleur' AND entity_id IN {T}) OR (entity_type = 'appareil' AND entity_id IN {A}) ORDER BY id"
            ),
        ];
        let mut lignes = Vec::new();
        for sql in requetes {
            let mut st = conn.prepare(&sql).unwrap();
            let n = st.column_count();
            let mut rows = st.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                lignes.push(format!("{sql} => {:?}", (0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>()));
            }
        }
        lignes
    }

    /// Poste à deux établissements, Cabinet rempli : Durand Léa (n°7, habilitation), appareil
    /// n°8 « Scope » SN-8 (vérification, panne), affectation, document du travailleur.
    fn base_cabinet_rempli() -> rusqlite::Connection {
        let dst = base_deux_etablissements();
        dst.execute_batch(
            "INSERT INTO appareil (id, etablissement_id, designation, numero_serie, utilisation_partagee, created_at) VALUES (8, 2, 'Scope', 'SN-8', 0, '2020-01-01 00:00:00');
             INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (70, 7, '2025-01-01');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (80, 8, 'annuelle_interne', '2025-02-01');
             INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES (81, 8, 'Tube', '2025-03-01', 'x');
             INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (7, 8);
             INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('travailleur', 7, 'autre', 'a.pdf', 'documents/a.pdf');",
        )
        .unwrap();
        crate::db::completer_delais_etablissements(&dst).unwrap();
        dst
    }

    #[test]
    fn import_fichier_fabrique_jamais_aucune_ecriture_dans_un_etablissement_non_choisi() {
        // Toutes les formes d'`etablissement_id` d'un fichier modifié, pour des fiches qui
        // recopient celles du Cabinet, avec toutes leurs lignes liées et des lignes qui visent
        // le Cabinet. Le Cabinet n'est jamais choisi (liste « Etab » seule, vide, ou « Etab »
        // sous l'id 2 du Cabinet).
        let ids: Vec<serde_json::Value> = vec![
            json!(null), json!(0), json!(-1), json!(1), json!(2), json!("2"), json!(2.0), json!(i64::MAX), json!(i64::MIN), json!(true),
        ];
        let listes = [vec![json!({"id": 1, "denomination": "Etab"})], vec![], vec![json!({"id": 2, "denomination": "Etab"})]];
        for liste in &listes {
            for id in &ids {
                for sans_cle in [false, true] {
                    let mut dst = base_cabinet_rempli();
                    let avant = empreinte_cabinet(&dst);
                    let mut payload = payload_fiches_sans_etablissement(liste.clone());
                    payload.appareils[0]["created_at"] = json!("2020-01-01 00:00:00");
                    for fiche in payload.travailleurs.iter_mut().chain(payload.appareils.iter_mut()) {
                        if !sans_cle {
                            fiche["etablissement_id"] = id.clone();
                        }
                    }
                    // Doublons contradictoires : même id, puis l'établissement choisi.
                    let mut copie = payload.travailleurs[0].clone();
                    copie["etablissement_id"] = json!(1);
                    payload.travailleurs.push(copie);
                    let mut copie = payload.appareils[0].clone();
                    copie["etablissement_id"] = json!(1);
                    payload.appareils.push(copie);
                    payload.verifications = vec![json!({"id": 80, "appareil_id": 8, "type_": "annuelle_interne", "date_realisation": "2025-02-01", "observations": "modifié"})];
                    payload.maintenances_preventives = vec![json!({"id": 4, "appareil_id": 8, "date_maintenance": "2026-01-01"})];
                    payload.delais_alerte = vec![json!({"etablissement_id": 2, "item_type": "visite_medicale", "delai_alerte_mois": 11})];
                    let tx = dst.transaction().unwrap();
                    let _ = importer_payload(&tx, &payload);
                    let _ = tx.commit();
                    assert_eq!(empreinte_cabinet(&dst), avant, "liste {liste:?}, etablissement_id {id:?}, sans clé {sans_cle}");
                    let restants: i64 = dst.query_row("SELECT COUNT(*) FROM sqlite_temp_master", [], |r| r.get(0)).unwrap();
                    assert_eq!(restants, 0, "garde retirée après l'import");
                }
            }
        }
    }

    #[test]
    fn import_garde_retiree_apres_un_import_refuse() {
        let mut dst = base_deux_etablissements();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 9, "denomination": "Inconnu"})];
        payload.rattachements = Some(vec![]);
        let tx = dst.transaction().unwrap();
        let e = importer_payload(&tx, &payload).unwrap_err();
        assert!(e.contains("Import interrompu"), "{e}");
        let restants: i64 = tx.query_row("SELECT COUNT(*) FROM sqlite_temp_master", [], |r| r.get(0)).unwrap();
        assert_eq!(restants, 0);
        drop(tx);
        dst.execute("UPDATE travailleur SET nom = 'Durand' WHERE id = 7", []).unwrap();
    }

    #[test]
    fn import_appareil_nouveau_au_numero_de_serie_deja_pris_non_importe_et_signale() {
        let mut dst = base_cabinet_rempli();
        let avant = empreinte_cabinet(&dst);
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Etab"})];
        // n°30 : numéro du Scope du Cabinet (casse et blancs près) ; n°31 et n°32 : même numéro
        // entre eux (le second est un doublon) ; n°33 : numéro libre.
        payload.appareils = vec![
            json!({"id": 30, "etablissement_id": 1, "designation": "Copie", "numero_serie": " sn-8 ", "utilisation_partagee": 0}),
            json!({"id": 31, "etablissement_id": 1, "designation": "Arceau", "numero_serie": "SN-31", "utilisation_partagee": 0}),
            json!({"id": 32, "etablissement_id": 1, "designation": "Arceau bis", "numero_serie": "sn-31", "utilisation_partagee": 0}),
            json!({"id": 33, "etablissement_id": 1, "designation": "Mobile", "numero_serie": "SN-33", "utilisation_partagee": 0}),
        ];
        payload.pannes = vec![
            json!({"id": 3, "appareil_id": 30, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "x"}),
            json!({"id": 4, "appareil_id": 32, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "x"}),
            json!({"id": 5, "appareil_id": 33, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "x"}),
        ];
        payload.controles_qualite = vec![externe_fichier(30)];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_numero_serie_en_double, vec!["Copie".to_string(), "Arceau bis".to_string()]);
        assert!(resultat.appareils_non_rattaches.is_empty());
        assert_eq!(resultat.appareils_added, 2);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM appareil WHERE id IN (30, 32)"), 0);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM appareil WHERE lower(trim(numero_serie)) = 'sn-8'"), 1);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM appareil WHERE lower(trim(numero_serie)) = 'sn-31'"), 1);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM panne WHERE appareil_id IN (30, 32)"), 0);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM panne WHERE appareil_id = 33"), 1);
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM controle_qualite WHERE appareil_id = 30"), 0);
        assert!(resultat.lignes_non_importees >= 1);
        assert_eq!(empreinte_cabinet(&dst), avant);
    }

    #[test]
    fn import_appareil_deja_en_base_meme_numero_de_serie_toujours_reconnu() {
        // Même appareil (même id, même numéro) : pas un doublon, ses lignes sont importées.
        let mut dst = base_cabinet_rempli();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 2, "denomination": "Cabinet"})];
        payload.appareils = vec![json!({"id": 8, "etablissement_id": 2, "designation": "Scope", "numero_serie": "SN-8", "utilisation_partagee": 0, "created_at": "2020-01-01 00:00:00"})];
        payload.pannes = vec![json!({"id": 3, "appareil_id": 8, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "y"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.appareils_numero_serie_en_double.is_empty());
        assert!(resultat.appareils_non_rattaches.is_empty());
        assert_eq!(compte(&dst, "SELECT COUNT(*) FROM panne WHERE appareil_id = 8"), 2);
    }

    #[test]
    fn importer_payload_meme_travailleur_casse_et_blancs_lignes_liees_importees() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": " dupont ", "prenom": "JEAN"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.travailleurs_non_rattaches.is_empty());
        assert_eq!(resultat.habilitations_added, 1);
    }

    #[test]
    fn meme_travailleur_date_de_naissance_heritee_reenregistree_en_iso_vrai() {
        let base = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1976-04-12"});

        assert!(meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1976-04-12 00:00:00"}), &base));
        assert!(meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "12/04/1976"}), &base));
        assert!(meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1976/04/12"}), &base));
    }

    #[test]
    fn meme_travailleur_date_de_naissance_heritee_differente_faux() {
        let base = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1976-04-12"});

        assert!(!meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1976/04/13"}), &base));
    }

    #[test]
    fn date_enregistree_iso_formats_herites() {
        assert_eq!(date_enregistree_iso("2016/11/02").as_deref(), Some("2016-11-02"));
        assert_eq!(date_enregistree_iso(" 2016.1.2 ").as_deref(), Some("2016-01-02"));
        assert_eq!(date_enregistree_iso("02/11/2016").as_deref(), Some("2016-11-02"));
        assert_eq!(date_enregistree_iso("1976-04-12 00:00:00").as_deref(), Some("1976-04-12"));
        assert_eq!(date_enregistree_iso("2026-11-30T12:00:00Z").as_deref(), Some("2026-11-30"));
    }

    // ── Lot B, revue données 1 : fuseau, BOM ──

    #[test]
    fn date_enregistree_iso_fuseau_explicite_garde_la_date_ecrite() {
        // Indépendant du fuseau du poste : jamais le jour local (veille ou lendemain).
        assert_eq!(date_enregistree_iso("1976-04-11T23:00:00Z").as_deref(), Some("1976-04-11"));
        assert_eq!(date_enregistree_iso("2026-11-30T00:00:00.000Z").as_deref(), Some("2026-11-30"));
        assert_eq!(date_enregistree_iso("2026-11-30T23:30:00-05:00").as_deref(), Some("2026-11-30"));
        assert_eq!(date_enregistree_iso("2026-11-30T00:30:00+14:00").as_deref(), Some("2026-11-30"));
    }

    #[test]
    fn date_enregistree_iso_fuseau_jour_impossible_none() {
        assert_eq!(date_enregistree_iso("2026-02-30T00:00:00Z"), None);
    }

    #[test]
    fn date_enregistree_iso_seconde_intercalaire_garde_la_date_ecrite() {
        assert_eq!(date_enregistree_iso("2016-12-31T23:59:60Z").as_deref(), Some("2016-12-31"));
    }

    #[test]
    fn date_enregistree_iso_bom_retire_comme_trim_js() {
        assert_eq!(date_enregistree_iso("\u{feff}2016/11/02").as_deref(), Some("2016-11-02"));
        assert_eq!(date_enregistree_iso("\u{feff}"), None);
    }

    #[test]
    fn date_enregistree_iso_illisible_none() {
        assert_eq!(date_enregistree_iso("2026-02-30"), None);
        assert_eq!(date_enregistree_iso("12/04/76"), None);
        assert_eq!(date_enregistree_iso("2016-11-02x"), None);
        assert_eq!(date_enregistree_iso(""), None);
    }

    // ── Lot B4 : dates héritées converties en ISO (règle de la migration 6) ──

    #[test]
    fn date_heritee_en_iso_annee_en_tete_avec_barres_convertie() {
        assert_eq!(date_heritee_en_iso("2016/11/02").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_heritee_en_iso_annee_1899_none() {
        assert_eq!(date_heritee_en_iso("31/12/1899"), None);
    }

    #[test]
    fn date_heritee_en_iso_annee_1900_convertie() {
        assert_eq!(date_heritee_en_iso("01/01/1900").as_deref(), Some("1900-01-01"));
    }

    #[test]
    fn date_heritee_en_iso_annee_2200_convertie() {
        assert_eq!(date_heritee_en_iso("2200/12/31").as_deref(), Some("2200-12-31"));
    }

    #[test]
    fn date_heritee_en_iso_annee_2201_none() {
        assert_eq!(date_heritee_en_iso("2201/01/01"), None);
    }

    #[test]
    fn date_heritee_en_iso_jour_impossible_none() {
        assert_eq!(date_heritee_en_iso("31/02/2016"), None);
    }

    #[test]
    fn normaliser_dates_fichier_toutes_les_listes_converties() {
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "irsn_date_envoi": "02/11/2016"})];
        payload.habilitations = vec![json!({"travailleur_id": 1, "visite_medicale_date_peremption": "2016/11/02"})];
        payload.formations_appareils = vec![json!({"travailleur_id": 1, "appareil_id": 1, "date_formation": "02/11/2016"})];
        payload.evaluations = vec![json!({"id": 1, "date_evaluation": "02/11/2016"})];
        payload.verifications = vec![json!({"id": 1, "date_realisation": "2016-11-02 00:00:00"})];
        payload.controles_qualite = vec![json!({"id": 1, "date_echeance": "02/11/2016", "date_realisation": "2016/11/02"})];

        normaliser_dates_fichier(&mut payload);

        assert_eq!(payload.etablissements[0]["irsn_date_envoi"], "2016-11-02");
        assert_eq!(payload.habilitations[0]["visite_medicale_date_peremption"], "2016-11-02");
        assert_eq!(payload.formations_appareils[0]["date_formation"], "2016-11-02");
        assert_eq!(payload.evaluations[0]["date_evaluation"], "2016-11-02");
        assert_eq!(payload.verifications[0]["date_realisation"], "2016-11-02");
        assert_eq!(payload.controles_qualite[0]["date_echeance"], "2016-11-02");
        assert_eq!(payload.controles_qualite[0]["date_realisation"], "2016-11-02");
    }

    #[test]
    fn normaliser_dates_fichier_valeurs_illisibles_et_non_textuelles_inchangees() {
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 1, "date_realisation": "31/02/2016"}), json!({"id": 2, "date_realisation": 20161102})];

        normaliser_dates_fichier(&mut payload);

        assert_eq!(payload.verifications[0]["date_realisation"], "31/02/2016");
        assert_eq!(payload.verifications[1]["date_realisation"], 20161102);
    }

    #[test]
    fn date_enregistree_iso_t_minuscule_garde_la_date_ecrite() {
        assert_eq!(date_enregistree_iso("1976-04-11t23:00:00z").as_deref(), Some("1976-04-11"));
    }

    #[test]
    fn date_enregistree_iso_annee_0999_none() {
        assert_eq!(date_enregistree_iso("0999-01-01"), None);
    }

    #[test]
    fn date_enregistree_iso_annee_1000_lue() {
        assert_eq!(date_enregistree_iso("1000-01-01").as_deref(), Some("1000-01-01"));
    }

    #[test]
    fn normaliser_dates_fichier_ligne_non_objet_ignoree() {
        let mut payload = payload_vide();
        payload.verifications = vec![json!("ligne"), json!(null)];

        normaliser_dates_fichier(&mut payload);

        assert_eq!(payload.verifications, vec![json!("ligne"), json!(null)]);
    }

    #[test]
    fn importer_payload_verification_date_heritee_normalisee_ecrite_en_iso() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 70, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "02/11/2016"})];
        normaliser_dates_fichier(&mut payload);

        importer_tout(&mut dst, &payload);

        let date: String =
            dst.query_row("SELECT date_realisation FROM verification_technique WHERE id = 70", [], |r| r.get(0)).unwrap();
        assert_eq!(date, "2016-11-02");
    }

    fn travailleur_fichier(date_naissance: &str, date_debut_activite: &str) -> serde_json::Value {
        json!({"id": 50, "etablissement_id": 1, "nom": "Martin", "prenom": "Anne",
               "date_naissance": date_naissance, "date_debut_activite": date_debut_activite})
    }

    fn dates_travailleur_50(conn: &rusqlite::Connection) -> (Option<String>, Option<String>) {
        conn.query_row("SELECT date_naissance, date_debut_activite FROM travailleur WHERE id = 50", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
    }

    #[test]
    fn importer_payload_travailleur_dates_anciennes_ecrites_en_iso() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![travailleur_fichier("1976-04-12 00:00:00", "2016/11/02")];
        normaliser_dates_fichier(&mut payload);

        importer_tout(&mut dst, &payload);

        assert_eq!(dates_travailleur_50(&dst), (Some("1976-04-12".into()), Some("2016-11-02".into())));
    }

    #[test]
    fn importer_payload_travailleur_date_illisible_recopiee_telle_quelle() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![travailleur_fichier("12/04/76", "31/02/2016")];
        normaliser_dates_fichier(&mut payload);

        importer_tout(&mut dst, &payload);

        assert_eq!(dates_travailleur_50(&dst), (Some("12/04/76".into()), Some("31/02/2016".into())));
    }

    #[test]
    fn importer_payload_reimport_apres_conversion_meme_travailleur_sans_doublon() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![travailleur_fichier("12/04/1976", "2016/11/02")];
        normaliser_dates_fichier(&mut payload);
        importer_tout(&mut dst, &payload);

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.travailleurs_added, 0);
        assert!(resultat.travailleurs_non_rattaches.is_empty());
        assert_eq!(compter(&dst, "travailleur"), 1);
    }

    #[test]
    fn meme_travailleur_dates_de_naissance_differentes_faux() {
        let base = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"});

        assert!(!meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1981-01-01"}), &base));
        assert!(meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": null}), &base));
    }

    // ── Cycle 15 : fiche copiée (horodatage repris), lignes liées sous un id pris ──

    fn appareil_3_base(dst: &rusqlite::Connection) {
        dst.execute(
            "INSERT INTO appareil (id, etablissement_id, designation, marque, modele, utilisation_partagee, created_at) \
             VALUES (3, 1, 'Arceau', 'GE', 'OEC', 0, '2026-02-01 10:00:00')",
            [],
        ).unwrap();
    }

    fn cq_externe_appareil_3() -> serde_json::Value {
        json!({"id": 40, "appareil_id": 3, "type_": "externe", "date_realisation": "2026-03-01", "date_echeance": "2026-03-01", "statut": "realise"})
    }

    #[test]
    fn importer_payload_appareil_meme_horodatage_renomme_sans_lieu_rattache() {
        let mut dst = db_avec_appareil();
        appareil_3_base(&dst);
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 3, "etablissement_id": 1, "designation": "Arceau bloc 2", "marque": "GE", "modele": "OEC", "utilisation_partagee": 0, "created_at": "2026-02-01 10:00:00"})];
        payload.controles_qualite = vec![cq_externe_appareil_3()];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.appareils_non_rattaches.is_empty());
        assert_eq!(resultat.controles_added, 1);
    }

    #[test]
    fn importer_payload_appareil_horodatages_differents_sans_lieu_ni_annee_non_rattache() {
        let mut dst = db_avec_appareil();
        appareil_3_base(&dst);
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": 3, "etablissement_id": 1, "designation": "Arceau", "marque": "GE", "modele": "OEC", "utilisation_partagee": 0, "created_at": "2026-05-01 08:00:00"})];
        payload.controles_qualite = vec![cq_externe_appareil_3()];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_non_rattaches, vec!["Arceau".to_string()]);
        assert_eq!(resultat.controles_added, 0);
    }

    #[test]
    fn importer_payload_nouvel_appareil_horodatage_du_fichier_repris() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.appareils = vec![
            json!({"id": 3, "etablissement_id": 1, "designation": "Arceau", "utilisation_partagee": 0, "created_at": "2026-02-01 10:00:00"}),
            json!({"id": 4, "etablissement_id": 1, "designation": "Mobile", "utilisation_partagee": 0, "created_at": "pas une date"}),
        ];

        importer_tout(&mut dst, &payload);

        let repris: String = dst.query_row("SELECT created_at FROM appareil WHERE id = 3", [], |r| r.get(0)).unwrap();
        let invalide: String = dst.query_row("SELECT created_at FROM appareil WHERE id = 4", [], |r| r.get(0)).unwrap();
        assert_eq!(repris, "2026-02-01 10:00:00");
        assert_ne!(invalide, "pas une date");
    }

    #[test]
    fn meme_travailleur_nom_corrige_meme_naissance_prenom_et_nir_vrai() {
        let base = json!({"nom": "Dupond", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180017512345678"});

        assert!(meme_travailleur(
            &json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "1 80 01 75 123 456 78"}),
            &base
        ));
    }

    #[test]
    fn meme_travailleur_meme_naissance_nom_et_prenom_differents_faux() {
        let base = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"});

        assert!(!meme_travailleur(&json!({"nom": "Martin", "prenom": "Paul", "date_naissance": "1980-01-01"}), &base));
    }

    #[test]
    fn meme_travailleur_nom_corrige_sans_naissance_faux() {
        let base = json!({"nom": "Dupond", "prenom": "Jean", "date_naissance": null});

        assert!(!meme_travailleur(&json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": null}), &base));
    }

    #[test]
    fn importer_payload_travailleur_meme_horodatage_nom_corrige_lignes_importees() {
        let mut dst = base_travailleur_5();
        dst.execute("UPDATE travailleur SET created_at = '2026-02-01 10:00:00', date_naissance = NULL WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupond", "prenom": "Jean-Pierre", "created_at": "2026-02-01 10:00:00"})];
        payload.formations_appareils = vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.travailleurs_non_rattaches.is_empty());
        assert_eq!(compter(&dst, "formation_appareil"), 1);
    }

    #[test]
    fn importer_payload_un_etablissement_de_chaque_cote_siret_differents_ajoute() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE etablissement SET denomination = 'Clinique Nord', siret = '11111111111111' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Hôpital Sud", "siret": "22222222222222"})];
        payload.appareils = vec![json!({"id": 5, "etablissement_id": 1, "designation": "Scanner", "utilisation_partagee": 0})];

        let resultat = importer_tout(&mut dst, &payload);

        let etablissement: i64 = dst.query_row("SELECT etablissement_id FROM appareil WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.etablissements_added, 1);
        assert_ne!(etablissement, 1);
    }

    #[test]
    fn import_report_observations_contenue_sans_etre_la_suite_deux_notes_gardees() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET observations = 'fuite' WHERE id = 8", []).unwrap();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        let interne = fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap();
        interne["observations"] = json!("pas de fuite");

        importer(&mut dst, &fichier);

        let observations: String = dst.query_row("SELECT observations FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(observations, "fuite\npas de fuite");
    }

    #[test]
    fn import_deux_lignes_detachees_meme_jour_une_seule_fondue() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10', realise_par = 'Dupont' WHERE id = 8", []).unwrap();
        let mut fichier = exporter_cq(&dst);
        for (id, par) in [(30, "Dupont"), (31, "Martin")] {
            let mut detachee = cq_json(id, "partiel_interne", "2026-04-15", None, "realise");
            detachee["date_realisation"] = json!("2026-04-10");
            detachee["realise_par"] = json!(par);
            fichier.push(detachee);
        }

        importer(&mut dst, &fichier);

        assert_eq!(total_cq(&dst), 5);
    }

    #[test]
    fn importer_payload_habilitation_dates_plus_recentes_reportees_plus_anciennes_gardees() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO habilitation (id, travailleur_id, visite_medicale_date, visite_medicale_date_peremption, formation_rp_travailleurs_date) \
             VALUES (12, 5, '2024-01-10', '2026-01-10', '2025-06-01')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.habilitations = vec![json!({
            "id": 3, "travailleur_id": 5, "visite_medicale_date": "2026-01-05",
            "visite_medicale_date_peremption": "2028-01-05", "formation_rp_travailleurs_date": "2024-06-01",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        let dates: (String, String, String) = dst
            .query_row(
                "SELECT visite_medicale_date, visite_medicale_date_peremption, formation_rp_travailleurs_date FROM habilitation WHERE travailleur_id = 5",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(resultat.habilitations_added, 0, "une habilitation complétée n'est pas ajoutée");
        assert_eq!(resultat.habilitations_mises_a_jour, 1);
        assert_eq!(dates, ("2026-01-05".to_string(), "2028-01-05".to_string(), "2025-06-01".to_string()));
    }

    #[test]
    fn importer_payload_verification_id_pris_nouvel_id_reimport_sans_copie() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (12, 1, 'annuelle_interne', '2025-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 12, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01"})];

        let premier = importer_tout(&mut dst, &payload);
        let second = importer_tout(&mut dst, &payload);

        assert_eq!((premier.verifications_added, second.verifications_added), (1, 0));
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_affectation_id_pris_nouvel_id() {
        let mut dst = base_travailleur_5();
        dst.execute_batch(
            "INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (6, 1, 'Martin', 'Paul');
             INSERT INTO travailleur_appareil (id, travailleur_id, appareil_id) VALUES (4, 6, 1);",
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.travailleurs_appareils = vec![json!({"id": 4, "travailleur_id": 5, "appareil_id": 1})];

        importer_tout(&mut dst, &payload);

        assert_eq!(compter(&dst, "travailleur_appareil"), 2);
    }

    // ── Cycle 16 : identité des travailleurs, notes, référentiel, vérifications, lignes détachées ──

    #[test]
    fn meme_travailleur_meme_naissance_meme_prenom_sans_identifiant_faux() {
        let base = json!({"nom": "Martin", "prenom": "Marie", "date_naissance": "1990-05-05"});

        assert!(!meme_travailleur(&json!({"nom": "Durand", "prenom": "Marie", "date_naissance": "1990-05-05"}), &base));
    }

    #[test]
    fn meme_travailleur_meme_nir_rpps_contradictoire_faux() {
        let base = json!({"nom": "Dupond", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180017512345678", "numero_adeli_rpps": "10001"});
        let fichier = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180017512345678", "numero_adeli_rpps": "10002"});

        assert!(!meme_travailleur(&fichier, &base));
    }

    #[test]
    fn importer_payload_jumeaux_meme_id_meme_naissance_lignes_non_importees() {
        let mut dst = base_travailleur_5(); // Dupont Jean, 1980-01-01
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Pierre", "date_naissance": "1980-01-01"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.travailleurs_non_rattaches, vec!["Pierre Dupont".to_string()]);
        assert_eq!(compter(&dst, "habilitation"), 0);
    }

    #[test]
    fn suite_de_mot_complet_seulement() {
        assert!(suite_de("fuite au joint", "fuite"));
        assert!(suite_de(" fuite ", "fuite"));
        assert!(!suite_de("fuites absentes", "fuite"));
        assert!(!suite_de("pas de fuite", "fuite"));
    }

    #[test]
    fn import_report_observations_mot_prolonge_deux_notes_gardees() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET observations = 'fuite' WHERE id = 8", []).unwrap();
        let mut fichier = fichier_interne_8_realise(&dst, "2026-04-10");
        let interne = fichier.iter_mut().find(|c| c["id"] == json!(8)).unwrap();
        interne["observations"] = json!("fuites absentes");

        importer(&mut dst, &fichier);

        let observations: String = dst.query_row("SELECT observations FROM controle_qualite WHERE id = 8", [], |r| r.get(0)).unwrap();
        assert_eq!(observations, "fuite\nfuites absentes");
    }

    #[test]
    fn importer_payload_deux_verifications_meme_jour_deux_lignes_reimport_sans_copie() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 1, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": "contrôle"}),
            json!({"id": 2, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": "contre-contrôle après réparation"}),
        ];

        importer_tout(&mut dst, &payload);
        importer_tout(&mut dst, &payload);

        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_verification_deja_en_base_completee_sans_ecraser() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 3, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": "Dupont", "organisme": "apave"})];

        let resultat = importer_tout(&mut dst, &payload);

        let ligne: (String, String) = dst
            .query_row("SELECT realise_par, organisme FROM verification_technique WHERE id = 12", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(ligne, ("Dupont".to_string(), "Apave".to_string()));
    }

    #[test]
    fn import_deux_lignes_detachees_meme_jour_l_interne_revient_a_la_meme_realisation() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10', realise_par = 'Dupont' WHERE id = 8", []).unwrap();
        let mut fichier = exporter_cq(&dst);
        for (id, par) in [(30, "Martin"), (31, "Dupont")] {
            let mut detachee = cq_json(id, "partiel_interne", "2026-04-15", None, "realise");
            detachee["date_realisation"] = json!("2026-04-10");
            detachee["realise_par"] = json!(par);
            fichier.push(detachee);
        }

        importer(&mut dst, &fichier);

        let detachees: Vec<String> = dst
            .prepare("SELECT realise_par FROM controle_qualite WHERE controle_externe_id IS NULL AND type = 'partiel_interne'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(detachees, vec!["Martin".to_string()]);
    }

    // ── Cycle 17 : homonymes à identifiants différents, notes, copies détachées, vérifications, portée ──

    #[test]
    fn meme_travailleur_meme_nom_prenom_nir_different_faux() {
        let base = json!({"nom": "Martin", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180017512345678"});
        let fichier = json!({"nom": "Martin", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180019912399999"});

        assert!(!meme_travailleur(&fichier, &base));
    }

    #[test]
    fn meme_travailleur_meme_nom_prenom_identifiant_d_un_seul_cote_vrai() {
        let base = json!({"nom": "Martin", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180017512345678"});
        let fichier = json!({"nom": "Martin", "prenom": "Jean", "date_naissance": "1980-01-01"});

        assert!(meme_travailleur(&fichier, &base));
    }

    #[test]
    fn importer_payload_homonyme_nir_different_lignes_non_importees_signale() {
        let mut dst = base_travailleur_5(); // Dupont Jean, 1980-01-01
        dst.execute("UPDATE travailleur SET numero_securite_sociale = '180017512345678' WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_securite_sociale": "180019912399999"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.travailleurs_non_rattaches, vec!["Jean Dupont".to_string()]);
        assert_eq!(compter(&dst, "habilitation"), 0);
    }

    #[test]
    fn importer_payload_nom_corrige_sans_identifiant_signale_lignes_non_importees() {
        let mut dst = base_travailleur_5(); // Dupont Jean, 1980-01-01, aucun identifiant
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupond", "prenom": "Jean", "date_naissance": "1980-01-01"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "visite_medicale_date": "2026-01-10"})];

        let resultat = importer_tout(&mut dst, &payload);

        let nom: String = dst.query_row("SELECT nom FROM travailleur WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.travailleurs_non_rattaches, vec!["Jean Dupond".to_string()]);
        assert_eq!(resultat.lignes_travailleurs_non_importees, 1);
        assert_eq!(compter(&dst, "habilitation"), 0);
        assert_eq!(nom, "Dupont");
    }

    #[test]
    fn suite_de_casse_ignoree_et_ponctuation_suivie_d_un_blanc_vrai() {
        assert!(suite_de("Fuite, au joint", "fuite"));
        assert!(suite_de("fuite.", "Fuite"));
    }

    #[test]
    fn suite_de_decimale_apres_le_prefixe_faux() {
        assert!(!suite_de("Écart 2,5 %", "Écart 2"));
        assert!(!suite_de("Écart 2.5 %", "Écart 2"));
        assert!(suite_de("Écart 2 %", "Écart 2"));
    }

    fn detachees_partiel(dst: &rusqlite::Connection) -> Vec<String> {
        dst.prepare("SELECT realise_par FROM controle_qualite WHERE controle_externe_id IS NULL AND type = 'partiel_interne' ORDER BY realise_par")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn lignes_detachees_martin_puis_dupont() -> Vec<serde_json::Value> {
        [(30, "Martin"), (31, "Dupont")]
            .into_iter()
            .map(|(id, par)| {
                let mut detachee = cq_json(id, "partiel_interne", "2026-04-15", None, "realise");
                detachee["date_realisation"] = json!("2026-04-10");
                detachee["realise_par"] = json!(par);
                detachee
            })
            .collect()
    }

    fn ajouter_copie_detachee_dupont(dst: &rusqlite::Connection) {
        dst.execute(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut, realise_par) \
             VALUES (20, 1, 'partiel_interne', '2026-04-10', '2026-04-15', 'realise', 'Dupont')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn import_deux_lignes_detachees_meme_jour_copie_detachee_en_base_revient_a_la_meme_realisation() {
        let mut dst = base_externe_realise_id_7();
        dst.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10', realise_par = 'Dupont' WHERE id = 8", []).unwrap();
        let mut fichier = exporter_cq(&dst);
        ajouter_copie_detachee_dupont(&dst);
        fichier.extend(lignes_detachees_martin_puis_dupont());

        importer(&mut dst, &fichier);

        assert_eq!(detachees_partiel(&dst), vec!["Dupont".to_string(), "Martin".to_string()]);
    }

    #[test]
    fn import_lignes_detachees_meme_jour_seule_copie_detachee_en_base_sans_doublon() {
        let mut dst = base_externe_realise_id_7();
        let mut fichier = exporter_cq(&dst);
        ajouter_copie_detachee_dupont(&dst);
        fichier.extend(lignes_detachees_martin_puis_dupont());

        importer(&mut dst, &fichier);

        assert_eq!(detachees_partiel(&dst), vec!["Dupont".to_string(), "Martin".to_string()]);
    }

    #[test]
    fn importer_payload_contre_controle_avant_le_controle_notes_non_reportees() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (12, 1, 'triennale_externe', '2026-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 2, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": "après réparation"}),
            json!({"id": 12, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01"}),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        let observations: Option<String> =
            dst.query_row("SELECT observations FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(observations, None);
        assert_eq!(resultat.verifications_added, 1);
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_verification_memes_textes_prioritaire_sur_l_ordre() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'contrôle')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 3, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": "contre-contrôle", "organisme": "Apave"}),
            json!({"id": 4, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": "contrôle"}),
        ];

        importer_tout(&mut dst, &payload);

        let organisme: Option<String> = dst.query_row("SELECT organisme FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(organisme, None);
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_habilitation_deja_a_jour_non_comptee() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2026-01-05')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "visite_medicale_date": "2026-01-05"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!((resultat.habilitations_added, resultat.habilitations_mises_a_jour), (0, 0));
    }

    // ── Cycle 18 : vérifications jamais appariées sur des textes contradictoires, identifiants normalisés ──

    fn verification(id: i64, realise_par: Option<&str>, observations: Option<&str>) -> serde_json::Value {
        json!({"id": id, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "realise_par": realise_par, "observations": observations})
    }

    fn observations_verifications(dst: &rusqlite::Connection) -> Vec<Option<String>> {
        dst.prepare("SELECT observations FROM verification_technique ORDER BY observations")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn importer_payload_verification_meme_id_textes_contradictoires_importee_a_part() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'contrôle');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (13, 1, 'triennale_externe', '2026-03-01', 'contrôle');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification(12, Some("Martin"), Some("contre-contrôle après réparation")),
            verification(13, None, Some("contrôle")),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        let realise_par_12: Option<String> = dst.query_row("SELECT realise_par FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.verifications_added, 1);
        assert_eq!(realise_par_12, None);
        assert_eq!(
            observations_verifications(&dst),
            vec![Some("contre-contrôle après réparation".to_string()), Some("contrôle".to_string()), Some("contrôle".to_string())]
        );
    }

    #[test]
    fn importer_payload_verification_textes_contradictoires_jamais_appariee() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'Dupont')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(1, Some("Martin"), Some("contre-contrôle")), verification(2, Some("Durand"), Some("RAS"))];

        let resultat = importer_tout(&mut dst, &payload);

        let observations_12: Option<String> = dst.query_row("SELECT observations FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.verifications_added, 2);
        assert_eq!(observations_12, None);
    }

    #[test]
    fn importer_payload_verification_texte_prolonge_remplace() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'fuite')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(3, None, Some("fuite au joint, réparée le 02/03"))];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(observations_verifications(&dst), vec![Some("fuite au joint, réparée le 02/03".to_string())]);
    }

    #[test]
    fn importer_payload_verification_texte_plus_court_garde_la_base() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'fuite au joint')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(3, None, Some("fuite"))];

        importer_tout(&mut dst, &payload);

        assert_eq!(observations_verifications(&dst), vec![Some("fuite au joint".to_string())]);
    }

    #[test]
    fn importer_payload_verification_organisme_contradictoire_importee_a_part() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme) VALUES (12, 1, 'triennale_externe', '2026-03-01', 'Apave')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 3, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "realise_par": "Dupont", "organisme": "Bureau Veritas"})];

        let resultat = importer_tout(&mut dst, &payload);

        let realise_par_12: Option<String> = dst.query_row("SELECT realise_par FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.verifications_added, 1);
        assert_eq!(realise_par_12, None);
    }

    #[test]
    fn meme_identifiant_nir_avec_et_sans_cle_egal() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("1800175123456 78"), &json!("1800175123456")), Some(true));
    }

    #[test]
    fn meme_identifiant_adeli_et_rpps_non_comparables() {
        assert_eq!(meme_identifiant("numero_adeli_rpps", &json!("751234567"), &json!("10001234567")), None);
    }

    #[test]
    fn meme_identifiant_separateurs_et_casse_ignores_egal() {
        assert_eq!(meme_identifiant("numero_porteur_dosimetrie_passive", &json!("ab-12 34"), &json!("AB1234")), Some(true));
    }

    #[test]
    fn meme_identifiant_meme_longueur_different_contradictoire() {
        assert_eq!(meme_identifiant("numero_adeli_rpps", &json!("751234567"), &json!("751234568")), Some(false));
    }

    #[test]
    fn meme_identifiant_absent_d_un_cote_non_comparable() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("  "), &json!("180017512345678")), None);
    }

    #[test]
    fn meme_travailleur_adeli_base_rpps_fichier_meme_nom_vrai() {
        let base = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_adeli_rpps": "751234567"});
        let fichier = json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_adeli_rpps": "10001234567"});

        assert!(meme_travailleur(&fichier, &base));
    }

    // ── Cycle 19 : identifiants de forme exacte, vérifications appariées au maximum et par horodatage ──

    #[test]
    fn meme_identifiant_adeli_10_et_rpps_11_contradictoire() {
        assert_eq!(meme_identifiant("numero_adeli_rpps", &json!("7512345678"), &json!("10001234567")), Some(false));
    }

    #[test]
    fn meme_identifiant_9_avec_lettre_et_11_chiffres_contradictoire() {
        assert_eq!(meme_identifiant("numero_adeli_rpps", &json!("75123456A"), &json!("10001234567")), Some(false));
    }

    #[test]
    fn meme_identifiant_nir_prefixe_lettres_jumeaux_contradictoire() {
        assert_eq!(
            meme_identifiant("numero_securite_sociale", &json!("NIR 2 95 03 75 112 001 xx"), &json!("NIR 2 95 03 75 112 002 yy")),
            Some(false)
        );
    }

    #[test]
    fn meme_identifiant_nir_corse_2a_avec_et_sans_cle_egal() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("2 95 03 2A 112 001 47"), &json!("295032a112001")), Some(true));
    }

    #[test]
    fn meme_identifiant_nir_13_et_15_debut_different_contradictoire() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("295037511200147"), &json!("2950375112002")), Some(false));
    }

    #[test]
    fn meme_identifiant_nir_deux_cles_differentes_contradictoire() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("295037511200147"), &json!("295037511200148")), Some(false));
    }

    #[test]
    fn meme_travailleur_matrice_identifiants_regles_ecrites() {
        // (cas, fichier, base, attendu) : règle « travailleurs » de docs/business-logic.md.
        let cas = [
            (
                "homonymes, ADELI de 10 et RPPS de 11 chiffres, sans date de naissance",
                json!({"nom": "Dupont", "prenom": "Jean", "numero_adeli_rpps": "10001234567"}),
                json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_adeli_rpps": "7512345678"}),
                false,
            ),
            (
                "jumeaux, NIR d'une ancienne saisie préfixée, prénoms différents",
                json!({"nom": "Martin", "prenom": "Léa", "date_naissance": "1995-03-01", "numero_securite_sociale": "NIR 2 95 03 75 112 001 47"}),
                json!({"nom": "Martin", "prenom": "Zoé", "date_naissance": "1995-03-01", "numero_securite_sociale": "NIR 2 95 03 75 112 002 18"}),
                false,
            ),
            (
                "même personne, ADELI sur un poste et RPPS sur l'autre",
                json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_adeli_rpps": "10001234567"}),
                json!({"nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01", "numero_adeli_rpps": "751234567"}),
                true,
            ),
            (
                "prénom corrigé, NIR avec et sans clé",
                json!({"nom": "Martin", "prenom": "Léa", "date_naissance": "1995-03-01", "numero_securite_sociale": "2 95 03 75 112 001 47"}),
                json!({"nom": "Martin", "prenom": "Lea-Marie", "date_naissance": "1995-03-01", "numero_securite_sociale": "2950375112001"}),
                true,
            ),
            (
                "prénom corrigé sans identifiant commun",
                json!({"nom": "Martin", "prenom": "Léa", "date_naissance": "1995-03-01"}),
                json!({"nom": "Martin", "prenom": "Lea-Marie", "date_naissance": "1995-03-01"}),
                false,
            ),
        ];

        for (nom, fichier, base, attendu) in cas {
            assert_eq!(meme_travailleur(&fichier, &base), attendu, "{nom}");
        }
    }

    fn verification_textes(id: i64, realise_par: Option<&str>, organisme: Option<&str>) -> serde_json::Value {
        json!({"id": id, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "realise_par": realise_par, "organisme": organisme})
    }

    fn base_dupont_et_apave() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (5, 1, 'triennale_externe', '2026-03-01', 'Dupont');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme) VALUES (6, 1, 'triennale_externe', '2026-03-01', 'Apave');",
        ).unwrap();
        dst
    }

    #[test]
    fn importer_payload_verification_x_puis_y_toutes_reconnues() {
        let mut dst = base_dupont_et_apave();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification_textes(40, Some("Dupont"), Some("Apave")),
            verification_textes(41, Some("Dupont"), Some("Bureau Veritas")),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_verification_y_puis_x_toutes_reconnues() {
        let mut dst = base_dupont_et_apave();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification_textes(41, Some("Dupont"), Some("Bureau Veritas")),
            verification_textes(40, Some("Dupont"), Some("Apave")),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_texte_corrige_reconnue() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) \
             VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        let mut corrigee = verification_textes(12, None, Some("Bureau Veritas"));
        corrigee["created_at"] = json!("2026-03-01 09:00:00");
        payload.verifications = vec![corrigee];

        let resultat = importer_tout(&mut dst, &payload);

        let organisme: String = dst.query_row("SELECT organisme FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(organisme, "Apave");
    }

    #[test]
    fn importer_payload_verification_ajoutee_garde_son_horodatage() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        let mut ligne = verification_textes(12, Some("Dupont"), None);
        ligne["created_at"] = json!("2026-03-01 09:00:00");
        payload.verifications = vec![ligne];

        importer_tout(&mut dst, &payload);

        let creee: String = dst.query_row("SELECT created_at FROM verification_technique WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(creee, "2026-03-01 09:00:00");
    }

    #[test]
    fn importer_payload_verification_texte_prolonge_retour_ligne_remplace() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'triennale_externe', '2026-03-01', ?1)",
            ["Fuite\njoint"],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(3, None, Some("Fuite joint, réparé le 02/03"))];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(observations_verifications(&dst), vec![Some("Fuite joint, réparé le 02/03".to_string())]);
    }

    // ── Cycle 20 : horodatage seulement s'il est unique, appariement maximal avec préférences ──

    fn verification_horodatee(id: i64, realise_par: Option<&str>, organisme: Option<&str>, horodatage: &str) -> serde_json::Value {
        let mut ligne = verification_textes(id, realise_par, organisme);
        ligne["created_at"] = json!(horodatage);
        ligne
    }

    fn texte_verification(dst: &rusqlite::Connection, colonne: &str, id: i64) -> Option<String> {
        dst.query_row(&format!("SELECT {colonne} FROM verification_technique WHERE id = ?1"), [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_deux_lignes_fichier_appariees_par_textes() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) \
             VALUES (6, 1, 'triennale_externe', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification_horodatee(5, Some("Dupont"), None, "2026-03-01 09:00:00"),
            verification_horodatee(6, None, Some("Apave"), "2026-03-01 09:00:00"),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 1);
        assert_eq!(texte_verification(&dst, "realise_par", 6), None);
        assert!(resultat.verifications_a_verifier.is_empty());
    }

    #[test]
    fn importer_payload_verification_horodatage_partage_en_base_appariee_par_textes() {
        let mut dst = base_dupont_et_apave();
        dst.execute("UPDATE verification_technique SET created_at = '2026-03-01 09:00:00'", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification_horodatee(40, None, Some("Apave"), "2026-03-01 09:00:00")];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "organisme", 5), None);
        assert!(resultat.verifications_a_verifier.is_empty());
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_date_corrigee_une_seule_ligne_plus_ancienne_signalee() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, created_at) \
             VALUES (12, 1, 'annuelle_interne', '2026-11-20', '2025-11-20 09:00:00')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        let mut corrigee = verification_horodatee(12, None, None, "2025-11-20 09:00:00");
        corrigee["date_realisation"] = json!("2025-11-20");
        payload.verifications = vec![corrigee];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
        assert_eq!(resultat.verifications_a_verifier, vec!["App — vérification annuelle interne — 20/11/2025".to_string()]);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_textes_corriges_base_intacte_signalee() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) \
             VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification_horodatee(12, Some("Durand"), Some("Bureau Veritas"), "2026-03-01 09:00:00")];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "realise_par", 12), None);
        assert_eq!(resultat.verifications_a_verifier, vec!["App — vérification annuelle interne — 01/03/2026".to_string()]);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_compatible_completee_non_signalee() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) \
             VALUES (12, 1, 'triennale_externe', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification_horodatee(30, Some("Durand"), Some("Apave"), "2026-03-01 09:00:00")];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "realise_par", 12), Some("Durand".to_string()));
        assert!(resultat.verifications_a_verifier.is_empty());
    }

    #[test]
    fn importer_payload_verification_meme_id_ne_prive_pas_une_autre_ligne() {
        let mut dst = base_dupont_et_apave();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification_textes(5, Some("Dupont"), Some("Apave")),
            verification_textes(41, Some("Dupont"), Some("Veritas")),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn meme_identifiant_adeli_corse_2a_et_rpps_non_comparables() {
        assert_eq!(meme_identifiant("numero_adeli_rpps", &json!("2A1234567"), &json!("10001234567")), None);
    }

    #[test]
    fn meme_identifiant_nir_lettre_hors_departement_contradictoire() {
        assert_eq!(meme_identifiant("numero_securite_sociale", &json!("A950375112001"), &json!("A95037511200147")), Some(false));
    }

    // ── Cycle 21 : appariement de poids maximal, date la plus récente, libellés distincts ──

    fn base_dupont_apave_et_dupont() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, organisme) VALUES (5, 1, 'triennale_externe', '2026-03-01', 'Dupont', 'Apave');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (6, 1, 'triennale_externe', '2026-03-01', 'Dupont');",
        ).unwrap();
        dst
    }

    fn ligne_ecart() -> serde_json::Value {
        let mut ligne = verification_textes(5, Some("Dupont"), None);
        ligne["observations"] = json!("écart");
        ligne
    }

    #[test]
    fn importer_payload_verification_paire_memes_textes_jamais_defaite_pour_meme_id() {
        let mut dst = base_dupont_apave_et_dupont();
        let mut payload = payload_vide();
        payload.verifications = vec![verification_textes(40, Some("Dupont"), Some("Apave")), ligne_ecart()];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "observations", 5), None);
        assert_eq!(texte_verification(&dst, "observations", 6), Some("écart".to_string()));
        assert_eq!(texte_verification(&dst, "organisme", 6), None);
    }

    #[test]
    fn importer_payload_verification_ordre_du_fichier_indifferent() {
        let mut dst = base_dupont_apave_et_dupont();
        let mut payload = payload_vide();
        payload.verifications = vec![ligne_ecart(), verification_textes(40, Some("Dupont"), Some("Apave"))];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "observations", 5), None);
        assert_eq!(texte_verification(&dst, "observations", 6), Some("écart".to_string()));
    }

    #[test]
    fn apparier_au_mieux_plus_de_paires_avant_les_preferences() {
        let scores = vec![vec![Some((true, true)), Some((false, false))], vec![Some((false, false)), None]];

        assert_eq!(apparier_au_mieux(&scores), vec![(1, 0), (0, 1)]);
    }

    #[test]
    fn apparier_au_mieux_sans_arete_aucune_paire() {
        assert!(apparier_au_mieux(&[]).is_empty());
        assert!(apparier_au_mieux(&[vec![None]]).is_empty());
    }

    fn base_verification_horodatee(organisme: Option<&str>) -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) \
             VALUES (12, 1, 'annuelle_interne', '2025-11-20', ?1, '2025-11-20 09:00:00')",
            [organisme],
        ).unwrap();
        dst
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_date_plus_recente_ailleurs_base_gardee_signalee() {
        let mut dst = base_verification_horodatee(None);
        let mut payload = payload_vide();
        let mut corrigee = verification_horodatee(12, None, None, "2025-11-20 09:00:00");
        corrigee["date_realisation"] = json!("2026-11-20");
        payload.verifications = vec![corrigee];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
        assert_eq!(resultat.verifications_a_verifier, vec!["App — vérification annuelle interne — 20/11/2025".to_string()]);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_textes_contradictoires_base_gardee() {
        let mut dst = base_verification_horodatee(Some("Apave"));
        let mut payload = payload_vide();
        let mut corrigee = verification_horodatee(12, Some("Durand"), Some("Bureau Veritas"), "2025-11-20 09:00:00");
        corrigee["date_realisation"] = json!("2026-11-20");
        payload.verifications = vec![corrigee];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
        assert_eq!(texte_verification(&dst, "organisme", 12), Some("Apave".to_string()));
        assert_eq!(texte_verification(&dst, "realise_par", 12), None);
        assert_eq!(resultat.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn importer_payload_verifications_a_verifier_libelle_avec_serie_ou_lieu() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE appareil SET designation = 'Scanner', numero_serie = 'S1' WHERE id = 1;
             INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation, utilisation_partagee) VALUES (2, 1, 'Scanner', 'Bloc A', 0);
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, created_at) VALUES (12, 1, 'annuelle_interne', '2026-03-01', '2026-03-01 09:00:00');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, created_at) VALUES (13, 2, 'annuelle_interne', '2026-03-01', '2026-03-01 10:00:00');",
        ).unwrap();
        let mut payload = payload_vide();
        let mut premiere = verification_horodatee(12, None, None, "2026-03-01 09:00:00");
        premiere["date_realisation"] = json!("2026-02-01");
        let mut seconde = verification_horodatee(13, None, None, "2026-03-01 10:00:00");
        seconde["appareil_id"] = json!(2);
        seconde["date_realisation"] = json!("2026-02-01");
        payload.verifications = vec![premiere, seconde];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(
            resultat.verifications_a_verifier,
            vec![
                "Scanner (Bloc A) — vérification annuelle interne — 01/02/2026".to_string(),
                "Scanner (n° S1) — vérification annuelle interne — 01/02/2026".to_string(),
            ]
        );
    }

    // ── Cycle 22 : date la plus ancienne, type corrigé, entrées non fusionnées, coût borné ──

    fn base_verification_datee(date: &str) -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, created_at) \
             VALUES (12, 1, 'annuelle_interne', ?1, '2025-11-20 09:00:00')",
            [date],
        ).unwrap();
        dst
    }

    fn fichier_verification_datee(date: &str) -> ExportPayload {
        let mut payload = payload_vide();
        let mut ligne = verification_horodatee(12, None, None, "2025-11-20 09:00:00");
        ligne["date_realisation"] = json!(date);
        payload.verifications = vec![ligne];
        payload
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_date_fichier_hors_calendrier_base_gardee() {
        let mut dst = base_verification_datee("2025-11-20");
        let payload = fichier_verification_datee("2025-13-40");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
        assert_eq!(resultat.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_date_fichier_texte_base_gardee() {
        let mut dst = base_verification_datee("2025-11-20");
        let payload = fichier_verification_datee("inconnue");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
        assert_eq!(resultat.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_base_invalide_date_fichier_future_base_gardee() {
        let mut dst = base_verification_datee("inconnue");
        let payload = fichier_verification_datee("2150-01-01");

        importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("inconnue".to_string()));
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_base_invalide_date_fichier_valide_retenue() {
        let mut dst = base_verification_datee("inconnue");
        let payload = fichier_verification_datee("2025-11-20");

        importer_tout(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-11-20".to_string()));
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_type_corrige_une_ligne_type_base_signalee() {
        let mut dst = base_verification_datee("2026-03-01");
        let mut payload = fichier_verification_datee("2026-03-01");
        payload.verifications[0]["type_"] = json!("triennale_externe");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "type", 12), Some("annuelle_interne".to_string()));
        assert_eq!(resultat.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn importer_payload_verifications_a_verifier_libelles_identiques_deux_entrees() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 09:00:00');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme, created_at) VALUES (13, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 10:00:00');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            verification_horodatee(12, None, Some("Veritas"), "2026-03-01 09:00:00"),
            verification_horodatee(13, None, Some("Veritas"), "2026-03-01 10:00:00"),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(
            resultat.verifications_a_verifier,
            vec![
                "App — vérification annuelle interne — 01/03/2026".to_string(),
                "App — vérification annuelle interne — 01/03/2026".to_string(),
            ]
        );
    }

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_glouton_par_preference() {
        let n = APPARIEMENT_MAX + 1;
        let scores: Vec<Vec<Option<(bool, bool)>>> =
            (0..n).map(|k| (0..n).map(|j| Some((j == k, false))).collect()).collect();
        let attendu: Vec<(usize, usize)> = (0..n).map(|k| (k, k)).collect();

        assert_eq!(apparier_au_mieux(&scores), attendu);
    }

    fn importer_lignes_sans_id(organismes: [&str; 2]) -> (rusqlite::Connection, ImportResultExtended) {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (5, 1, 'triennale_externe', '2026-03-01', 'Dupont')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = organismes
            .iter()
            .map(|organisme| {
                let mut ligne = verification_textes(0, Some("Dupont"), Some(organisme));
                ligne["id"] = json!(null);
                ligne
            })
            .collect();
        let resultat = importer_tout(&mut dst, &payload);
        (dst, resultat)
    }

    #[test]
    fn importer_payload_verification_lignes_sans_id_ordre_du_fichier_indifferent() {
        let (dst_ab, resultat_ab) = importer_lignes_sans_id(["Apave", "Bureau"]);
        let (dst_ba, resultat_ba) = importer_lignes_sans_id(["Bureau", "Apave"]);

        assert_eq!(resultat_ab.verifications_added, 1);
        assert_eq!(resultat_ba.verifications_added, 1);
        assert_eq!(texte_verification(&dst_ab, "organisme", 5), Some("Apave".to_string()));
        assert_eq!(texte_verification(&dst_ba, "organisme", 5), Some("Apave".to_string()));
    }

    // ── Cycle 23 : chemins augmentants au-delà de 200 lignes, type corrigé et date antérieure ──

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_chemin_augmentant_libere_la_seule_compatible() {
        let n = APPARIEMENT_MAX + 1;
        let mut scores: Vec<Vec<Option<(bool, bool)>>> =
            (0..n).map(|k| (0..n).map(|j| (j == k).then_some((false, false))).collect()).collect();
        scores[0][0] = Some((true, true));
        scores[0][1] = Some((false, false));
        scores[1][1] = None;
        scores[1][0] = Some((false, false));
        let mut attendu: Vec<(usize, usize)> = vec![(0, 1), (1, 0)];
        attendu.extend((2..n).map(|k| (k, k)));

        assert_eq!(apparier_au_mieux(&scores), attendu);
    }

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_ligne_sans_compatible_non_appariee() {
        let n = APPARIEMENT_MAX + 1;
        let mut scores: Vec<Vec<Option<(bool, bool)>>> =
            (0..n).map(|k| (0..n).map(|j| (j == k).then_some((false, false))).collect()).collect();
        scores[0][0] = None;
        let attendu: Vec<(usize, usize)> = (1..n).map(|k| (k, k)).collect();

        assert_eq!(apparier_au_mieux(&scores), attendu);
    }

    #[test]
    fn importer_payload_verification_meme_horodatage_type_corrige_date_anterieure_type_base_date_ancienne() {
        let mut dst = base_verification_datee("2025-11-20");
        let mut payload = fichier_verification_datee("2025-10-20");
        payload.verifications[0]["type_"] = json!("triennale_externe");

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(texte_verification(&dst, "type", 12), Some("annuelle_interne".to_string()));
        assert_eq!(texte_verification(&dst, "date_realisation", 12), Some("2025-10-20".to_string()));
        assert_eq!(resultat.verifications_a_verifier.len(), 1);
    }

    // ── Cycle 24 : chemins augmentants itératifs, arrêt anticipé, arrivée par préférence ──

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_plus_de_lignes_que_de_verifications_arret_anticipe() {
        let scores: Vec<Vec<Option<(bool, bool)>>> = vec![vec![Some((false, false)); 2000]; 3000];

        let paires = apparier_au_mieux(&scores);

        assert_eq!(paires.len(), 2000);
        let mut colonnes: Vec<usize> = paires.iter().map(|&(_, j)| j).collect();
        colonnes.sort_unstable();
        colonnes.dedup();
        assert_eq!(colonnes.len(), 2000);
    }

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_chemin_augmentant_long_tout_apparie() {
        let n = 1000;
        let mut scores: Vec<Vec<Option<(bool, bool)>>> = vec![vec![None; n]; n];
        for (k, ligne) in scores.iter_mut().enumerate() {
            ligne[k] = Some((false, false));
            if k + 1 < n {
                ligne[k + 1] = Some((true, true));
            }
        }
        let attendu: Vec<(usize, usize)> = (0..n).map(|k| (k, k)).collect();

        assert_eq!(apparier_au_mieux(&scores), attendu);
    }

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_ligne_deplacee_vers_la_libre_de_memes_textes() {
        let (lignes, colonnes) = (APPARIEMENT_MAX + 1, APPARIEMENT_MAX + 2);
        let mut scores: Vec<Vec<Option<(bool, bool)>>> = vec![vec![None; colonnes]; lignes];
        for (k, ligne) in scores.iter_mut().enumerate().skip(2) {
            ligne[k] = Some((false, false));
        }
        scores[5][5] = None;
        scores[5][colonnes - 1] = Some((false, false));
        scores[0][0] = Some((true, true));
        scores[0][1] = Some((false, false));
        scores[0][5] = Some((true, false));
        scores[1][0] = Some((false, false));

        let paires = apparier_au_mieux(&scores);

        assert!(paires.contains(&(0, 5)));
        assert!(paires.contains(&(1, 0)));
        assert!(!paires.contains(&(0, 1)));
        assert_eq!(paires.len(), lignes);
    }

    #[test]
    fn apparier_au_mieux_au_dela_du_maximum_recherche_vaine_puis_chemin_ailleurs() {
        let n = APPARIEMENT_MAX + 1;
        let mut scores: Vec<Vec<Option<(bool, bool)>>> = vec![vec![None; n]; n];
        for (k, ligne) in scores.iter_mut().enumerate().skip(4) {
            ligne[k] = Some((false, false));
        }
        scores[0][0] = Some((true, true));
        scores[1][0] = Some((false, false));
        scores[2][3] = Some((true, true));
        scores[2][2] = Some((false, false));
        scores[3][3] = Some((false, false));
        let mut attendu: Vec<(usize, usize)> = vec![(0, 0), (2, 2), (3, 3)];
        attendu.extend((4..n).map(|k| (k, k)));

        assert_eq!(apparier_au_mieux(&scores), attendu);
    }

    // ── Sécurité cycle 1 : fichier non fiable (bornes, dates invalides, lignes orphelines) ──

    fn importer_resultat(conn: &mut rusqlite::Connection, payload: &ExportPayload) -> Result<ImportResultExtended, String> {
        let tx = conn.transaction().unwrap();
        importer_payload(&tx, payload)
    }

    fn verifications_meme_jour(n: usize) -> Vec<serde_json::Value> {
        (0..n)
            .map(|k| json!({"appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-03-01", "observations": format!("ligne {k}")}))
            .collect()
    }

    #[test]
    fn importer_payload_id_au_dela_du_maximum_import_refuse() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": i64::MAX, "denomination": "Autre", "siret": "12345678900011"})];

        let resultat = importer_resultat(&mut dst, &payload);

        assert_eq!(resultat.err().as_deref(), Some(HORS_BORNES));
        assert_eq!(compter(&dst, "etablissement"), 1);
    }

    #[test]
    fn importer_payload_bornes_depassees_aucun_etablissement_ecrit() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 2, "denomination": "Autre", "siret": "12345678900011"})];
        payload.travailleurs = vec![json!({"id": ID_MAX + 1, "etablissement_id": 2, "nom": "Dupont", "prenom": "Jean"})];
        let tx = dst.transaction().unwrap();

        let resultat = importer_payload(&tx, &payload);

        assert_eq!(resultat.err().as_deref(), Some(HORS_BORNES));
        assert_eq!(compter(&tx, "etablissement"), 1, "bornes vérifiées avant l'établissement");
    }

    #[test]
    fn importer_payload_etablissement_sans_nom_travailleurs_importes() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Cabinet Voisin')", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": ""})];
        payload.travailleurs = vec![json!({"id": 50, "etablissement_id": 1, "nom": "Durand", "prenom": "Léa"})];

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.etablissements_added, 1);
        assert_eq!(resultat.travailleurs_added, 1);
    }

    #[test]
    fn importer_payload_id_au_maximum_accepte() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.appareils = vec![json!({"id": ID_MAX, "etablissement_id": 1, "designation": "Neuf", "utilisation_partagee": 0})];

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.appareils_added, 1);
    }

    #[test]
    fn importer_payload_verifications_meme_jour_au_dela_du_plafond_appareil_signale_reste_importe() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = verifications_meme_jour(MAX_VERIFICATIONS_MEME_JOUR + 1);
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(resultat.appareils_hors_limites, vec!["App".to_string()]);
        assert_eq!(resultat.travailleurs_added, 1);
        assert_eq!(resultat.lignes_non_importees, 0);
    }

    #[test]
    fn importer_payload_verifications_meme_jour_au_plafond_accepte() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = verifications_meme_jour(MAX_VERIFICATIONS_MEME_JOUR);

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.verifications_added, MAX_VERIFICATIONS_MEME_JOUR);
    }

    #[test]
    fn importer_payload_cq_meme_echeance_au_dela_du_plafond_cq_de_l_appareil_ignores_signale() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.controles_qualite = (0..=MAX_CQ_MEME_ECHEANCE)
            .map(|_| json!({"appareil_id": 1, "type_": "partiel_interne", "date_echeance": "2026-04-15", "statut": "planifie"}))
            .collect();

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.controles_added, 0);
        assert_eq!(resultat.appareils_hors_limites, vec!["App".to_string()]);
        assert_eq!(resultat.lignes_non_importees, 0);
        assert_eq!(compter(&dst, "controle_qualite"), 0);
    }

    #[test]
    fn importer_payload_cq_par_appareil_au_dela_du_plafond_appareil_signale() {
        let mut dst = db_avec_appareil();
        let debut = chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
        let mut payload = payload_vide();
        payload.controles_qualite = (0..=MAX_CQ_PAR_APPAREIL as i64)
            .map(|k| {
                let echeance = (debut + chrono::Duration::days(k)).format("%Y-%m-%d").to_string();
                json!({"appareil_id": 1, "type_": "partiel_interne", "date_echeance": echeance, "statut": "planifie"})
            })
            .collect();

        let resultat = importer_resultat(&mut dst, &payload).unwrap();

        assert_eq!(resultat.controles_added, 0);
        assert_eq!(resultat.appareils_hors_limites, vec!["App".to_string()]);
    }

    fn etablissements_meme_id(n: usize) -> Vec<serde_json::Value> {
        (0..n).map(|k| json!({"id": 7, "denomination": format!("Etab {k}")})).collect()
    }

    #[test]
    fn importer_payload_id_repete_au_dela_du_plafond_refuse() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.etablissements = etablissements_meme_id(MAX_LIGNES_MEME_ID + 1);

        let resultat = importer_resultat(&mut dst, &payload);

        assert_eq!(resultat.err().as_deref(), Some(HORS_BORNES));
    }

    #[test]
    fn importer_payload_id_repete_au_plafond_accepte() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.etablissements = etablissements_meme_id(MAX_LIGNES_MEME_ID);

        let resultat = importer_resultat(&mut dst, &payload);

        assert!(resultat.is_ok());
    }

    fn etablissements_distincts(n: usize) -> Vec<serde_json::Value> {
        (0..n).map(|k| json!({"denomination": format!("Etab {k}")})).collect()
    }

    #[test]
    fn verifier_bornes_1000_etablissements_accepte() {
        let mut payload = payload_vide();
        payload.etablissements = etablissements_distincts(MAX_ETABLISSEMENTS);

        assert!(verifier_bornes(&payload).is_ok());
    }

    #[test]
    fn verifier_bornes_1001_etablissements_refuse() {
        let mut payload = payload_vide();
        payload.etablissements = etablissements_distincts(MAX_ETABLISSEMENTS + 1);

        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(TROP_D_ETABLISSEMENTS));
    }

    #[test]
    fn importer_payload_habilitation_date_future_ou_invalide_ne_remplace_pas() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO habilitation (id, travailleur_id, visite_medicale_date, dosimetrie_passive_date) VALUES (12, 5, '2025-03-01', '2025-03-01')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.habilitations = vec![json!({
            "id": 3, "travailleur_id": 5, "visite_medicale_date": "2099-12-31", "dosimetrie_passive_date": "zzzzzzzzzz",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        let dates: (String, String) = dst
            .query_row("SELECT visite_medicale_date, dosimetrie_passive_date FROM habilitation WHERE id = 12", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(dates, ("2025-03-01".to_string(), "2025-03-01".to_string()));
        assert_eq!(resultat.habilitations_mises_a_jour, 0);
    }

    fn visite_apres_import(peremption: serde_json::Value, duree: serde_json::Value) -> String {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2024-01-10')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.habilitations = vec![json!({
            "id": 3, "travailleur_id": 5, "visite_medicale_date": "2026-01-05",
            "visite_medicale_date_peremption": peremption, "visite_medicale_duree_mois": duree,
        })];
        importer_tout(&mut dst, &payload);
        dst.query_row("SELECT visite_medicale_date FROM habilitation WHERE id = 12", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn importer_payload_habilitation_visite_peremption_non_iso_gardee() {
        assert_eq!(visite_apres_import(json!("31/12/2030"), json!(null)), "2024-01-10");
    }

    #[test]
    fn importer_payload_habilitation_visite_peremption_avant_la_visite_gardee() {
        assert_eq!(visite_apres_import(json!("2025-12-31"), json!(null)), "2024-01-10");
    }

    #[test]
    fn importer_payload_habilitation_visite_duree_zero_gardee() {
        assert_eq!(visite_apres_import(json!(null), json!(0)), "2024-01-10");
    }

    #[test]
    fn importer_payload_habilitation_visite_duree_121_gardee() {
        assert_eq!(visite_apres_import(json!(null), json!(121)), "2024-01-10");
    }

    #[test]
    fn importer_payload_habilitation_visite_duree_120_reportee() {
        assert_eq!(visite_apres_import(json!("2026-01-05"), json!(120)), "2026-01-05");
    }

    #[test]
    fn importer_payload_habilitation_d_un_travailleur_absent_du_fichier_comptee_orpheline() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2025-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "visite_medicale_date": "2026-11-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        let visite: String = dst.query_row("SELECT visite_medicale_date FROM habilitation WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(visite, "2025-03-01");
        assert_eq!(resultat.lignes_orphelines, 1);
        assert_eq!(resultat.lignes_travailleurs_non_importees, 0);
    }

    // ── Sécurité cycle 2 : lignes orphelines signalées, dates non reprises signalées ──

    fn importer_brut(conn: &mut rusqlite::Connection, payload: &ExportPayload) -> ImportResultExtended {
        let tx = conn.transaction().unwrap();
        let resultat = super::importer_payload(&tx, payload, &[], None, &Default::default(), &Default::default(), &Default::default(), &crate::commands::controle_qualite::aujourd_hui()).unwrap();
        tx.commit().unwrap();
        resultat
    }

    fn jean_dupont() -> serde_json::Value {
        json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})
    }

    #[test]
    fn importer_payload_verification_d_un_appareil_absent_du_fichier_comptee_orpheline() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 3, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01"})];

        let resultat = importer_brut(&mut dst, &payload);

        assert_eq!(compter(&dst, "verification_technique"), 0);
        assert_eq!(resultat.lignes_orphelines, 1);
        assert_eq!(resultat.lignes_non_importees, 0);
    }

    #[test]
    fn importer_payload_cq_d_un_appareil_absent_du_fichier_compte_orphelin() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.controles_qualite = vec![cq_json(7, "externe", "2026-01-15", None, "realise")];

        let resultat = importer_brut(&mut dst, &payload);

        assert_eq!(compter(&dst, "controle_qualite"), 0);
        assert_eq!(resultat.lignes_orphelines, 1);
    }

    #[test]
    fn importer_payload_habilitation_date_future_non_reprise_travailleur_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2025-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "visite_medicale_date": "2099-12-31"})];

        let resultat = importer_tout(&mut dst, &payload);

        let visite: String = dst.query_row("SELECT visite_medicale_date FROM habilitation WHERE id = 12", [], |r| r.get(0)).unwrap();
        assert_eq!(visite, "2025-03-01");
        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_habilitation_formation_invalide_non_reprise_travailleur_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, formation_rp_travailleurs_date) VALUES (12, 5, '2025-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "formation_rp_travailleurs_date": "31/12/2025"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_habilitation_date_future_egale_a_la_base_rien_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2099-12-31')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "visite_medicale_date": "2099-12-31"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.dates_non_reprises.is_empty());
    }

    #[test]
    fn importer_payload_habilitation_date_plus_ancienne_valide_rien_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (id, travailleur_id, visite_medicale_date) VALUES (12, 5, '2025-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.habilitations = vec![json!({"id": 3, "travailleur_id": 5, "visite_medicale_date": "2024-01-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.dates_non_reprises.is_empty());
    }

    fn nouvelle_habilitation(champs: serde_json::Value) -> (rusqlite::Connection, ImportResultExtended) {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        let mut h = json!({"id": 3, "travailleur_id": 5});
        for (cle, v) in champs.as_object().unwrap() {
            h[cle] = v.clone();
        }
        payload.habilitations = vec![h];
        let resultat = importer_tout(&mut dst, &payload);
        (dst, resultat)
    }

    #[test]
    fn importer_payload_nouvelle_habilitation_date_et_duree_invalides_videes_signalees() {
        let (dst, resultat) = nouvelle_habilitation(json!({"visite_medicale_date": "zzzz", "visite_medicale_duree_mois": 0}));

        let ligne: (Option<String>, Option<i64>) = dst
            .query_row("SELECT visite_medicale_date, visite_medicale_duree_mois FROM habilitation WHERE travailleur_id = 5", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(ligne, (None, None));
        assert_eq!(resultat.habilitations_added, 1);
        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_nouvelle_habilitation_peremption_avant_la_visite_videe_signalee() {
        let (dst, resultat) =
            nouvelle_habilitation(json!({"visite_medicale_date": "2026-01-05", "visite_medicale_date_peremption": "2025-12-31"}));

        let peremption: Option<String> =
            dst.query_row("SELECT visite_medicale_date_peremption FROM habilitation WHERE travailleur_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(peremption, None);
        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_nouvelle_habilitation_date_future_gardee_rien_signale() {
        let (dst, resultat) = nouvelle_habilitation(json!({"formation_rp_patients_date": "2099-01-01", "visite_medicale_duree_mois": 24}));

        let formation: Option<String> =
            dst.query_row("SELECT formation_rp_patients_date FROM habilitation WHERE travailleur_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(formation.as_deref(), Some("2099-01-01"));
        assert!(resultat.dates_non_reprises.is_empty());
    }

    #[test]
    fn importer_payload_cq_date_realisation_texte_listee_a_verifier() {
        let mut dst = db_avec_appareil();
        let mut ligne = cq_json(7, "externe", "2025-03-15", None, "planifie");
        ligne["date_realisation"] = json!("15/03/2025");
        let mut payload = payload_vide();
        payload.controles_qualite = vec![ligne];

        let resultat = importer_tout(&mut dst, &payload);

        let statut: String = dst.query_row("SELECT statut FROM controle_qualite WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(statut, "planifie");
        assert_eq!(resultat.controles_a_verifier, vec!["App — contrôle externe — 15/03/2025".to_string()]);
    }

    // ── Textes et ordres importés (revue sécurité cycle 1) ──────────────────

    // ── Lot B, revue sécurité 1 : heure réelle seulement, longueur bornée, revalidation ──

    #[test]
    fn date_enregistree_iso_texte_libre_apres_date_none() {
        assert_eq!(date_enregistree_iso("2016-11-02 2e passage, voir rapport"), None);
    }

    #[test]
    fn date_enregistree_iso_chiffres_qui_ne_sont_pas_une_heure_none() {
        assert_eq!(date_enregistree_iso("1976-04-12 9xyz"), None);
    }

    #[test]
    fn date_enregistree_iso_heure_sans_secondes_lue() {
        assert_eq!(date_enregistree_iso("2016-11-02 10:30").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_fuseau_compact_lu() {
        assert_eq!(date_enregistree_iso("1976-04-11T23:00:00+0100").as_deref(), Some("1976-04-11"));
    }

    #[test]
    fn date_enregistree_iso_fuseau_heure_seule_lu() {
        assert_eq!(date_enregistree_iso("1976-04-11T23:00:00+01").as_deref(), Some("1976-04-11"));
    }

    #[test]
    fn date_enregistree_iso_fuseau_a_trois_chiffres_none() {
        assert_eq!(date_enregistree_iso("2026-11-30T10:00+011"), None);
    }

    #[test]
    fn date_enregistree_iso_fraction_de_dix_chiffres_none() {
        assert_eq!(date_enregistree_iso("2026-11-30T10:00:00.0123456789Z"), None);
    }

    #[test]
    fn date_enregistree_iso_64_octets_lue() {
        let v = format!("{:<64}", "2016/11/02");

        assert_eq!(date_enregistree_iso(&v).as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_65_caracteres_non_blancs_none() {
        let v = format!("2016-11-02T10:00:00{}", "0".repeat(46));

        assert_eq!(date_enregistree_iso(&v), None);
    }

    // ── Lot B, revue sécurité 2 : longueur après les blancs, heures d'exports courants ──

    #[test]
    fn date_enregistree_iso_blancs_autour_au_dela_de_64_lue() {
        let v = format!("{:<70}", "2016/11/02");

        assert_eq!(date_enregistree_iso(&v).as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_espaces_insecables_au_dela_de_64_octets_lue() {
        let v = format!("2016-11-02T10:00:00.000+01:00{}", "\u{a0}".repeat(20));

        assert_eq!(date_enregistree_iso(&v).as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_fuseau_apres_espace_lu() {
        assert_eq!(date_enregistree_iso("2016-11-02 10:00:00 +0100").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_utc_gmt_lus() {
        assert_eq!(date_enregistree_iso("2016-11-02 00:00:00 UTC").as_deref(), Some("2016-11-02"));
        assert_eq!(date_enregistree_iso("2016-11-02T10:00gmt").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_am_pm_lus() {
        assert_eq!(date_enregistree_iso("2016-11-02 10:30 AM").as_deref(), Some("2016-11-02"));
        assert_eq!(date_enregistree_iso("2016-11-02 10:30pm Z").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_fraction_virgule_lue() {
        assert_eq!(date_enregistree_iso("2016-11-02 10:00:00,123").as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn date_enregistree_iso_suffixe_inconnu_ou_double_espace_none() {
        assert_eq!(date_enregistree_iso("2016-11-02 10:00  +0100"), None);
        assert_eq!(date_enregistree_iso("2016-11-02 10:00 CET"), None);
        assert_eq!(date_enregistree_iso("2016-11-02 10:00 UTCx"), None);
        assert_eq!(date_enregistree_iso("2016-11-02 10:00 AM AM"), None);
    }

    #[test]
    fn date_enregistree_iso_millions_de_separateurs_none() {
        assert_eq!(date_enregistree_iso(&"-".repeat(5_000_000)), None);
    }

    #[test]
    fn date_enregistree_iso_multioctet_apres_date_sans_panique() {
        assert_eq!(date_enregistree_iso("2016-11-02 1é:00"), None);
        assert_eq!(date_enregistree_iso("2016-11-02T10:0é"), None);
    }

    // ── Data-integrity cycle 1 (lot E) : numéros et dates d'inscription d'un travailleur reconnu ──

    fn numeros_travailleur_5(conn: &rusqlite::Connection) -> (Option<String>, Option<String>) {
        conn.query_row(
            "SELECT numero_porteur_dosimetrie_passive, numero_dosimetrie_operationnelle FROM travailleur WHERE id = 5",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    fn dates_dosimetrie_travailleur_5(conn: &rusqlite::Connection) -> (Option<String>, Option<String>) {
        conn.query_row(
            "SELECT dosimetrie_passive_date, dosimetrie_operationnelle_date FROM habilitation WHERE travailleur_id = 5",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn importer_payload_meme_travailleur_numeros_dosimetrie_absents_repris() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01",
            "numero_porteur_dosimetrie_passive": " P-7 ", "numero_dosimetrie_operationnelle": "OP-7",
        })];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "dosimetrie_operationnelle_date": "2025-03-01"})];

        importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst), (Some("P-7".to_string()), Some("OP-7".to_string())));
        assert_eq!(dates_dosimetrie_travailleur_5(&dst), (None, Some("2025-03-01".to_string())));
    }

    #[test]
    fn importer_payload_meme_travailleur_numeros_dosimetrie_existants_gardes() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "UPDATE travailleur SET numero_porteur_dosimetrie_passive = 'P-BASE', numero_dosimetrie_operationnelle = 'OP-BASE' WHERE id = 5",
            [],
        )
        .unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01",
            "numero_porteur_dosimetrie_passive": "P-BASE", "numero_dosimetrie_operationnelle": "OP-FICHIER",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst), (Some("P-BASE".to_string()), Some("OP-BASE".to_string())));
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Jean Dupont".to_string()], "OP différent signalé");
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_dosimetrie_trop_long_non_repris() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01",
            "numero_dosimetrie_operationnelle": "O".repeat(51),
        })];

        importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst), (None, None));
    }

    #[test]
    fn importer_payload_dates_inscription_dosimetrie_existantes_jamais_remplacees() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date) VALUES (5, '2020-01-01', '2024-01-01')",
            [],
        )
        .unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})];
        payload.habilitations = vec![json!({
            "id": 1, "travailleur_id": 5, "dosimetrie_passive_date": "2025-06-01", "dosimetrie_operationnelle_date": "2023-01-01",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(dates_dosimetrie_travailleur_5(&dst), (Some("2020-01-01".to_string()), Some("2024-01-01".to_string())));
        assert_eq!(resultat.habilitations_mises_a_jour, 0);        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()], "dates différentes signalées");
    }

    #[test]
    fn importer_payload_date_inscription_dosimetrie_absente_reprise() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (5, '2020-01-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "dosimetrie_operationnelle_date": "2025-03-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(dates_dosimetrie_travailleur_5(&dst), (Some("2020-01-01".to_string()), Some("2025-03-01".to_string())));
        assert_eq!(resultat.habilitations_mises_a_jour, 1);
        assert!(resultat.dates_non_reprises.is_empty());
    }

    // ── Data-integrity cycle 2 (lot E) : inscription future, conflits signalés, numéros filtrés ──

    fn demain() -> String {
        (chrono::Local::now().date_naive() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string()
    }

    fn jean_dupont_5() -> serde_json::Value {
        json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})
    }

    #[test]
    fn importer_payload_nouvelle_habilitation_inscription_future_non_reprise_signalee() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont_5()];
        payload.habilitations = vec![json!({
            "id": 1, "travailleur_id": 5, "dosimetrie_passive_date": "2024-02-01",
            "dosimetrie_operationnelle_date": demain(), "formation_rp_travailleurs_date": "2025-01-10",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.habilitations_added, 1);
        assert_eq!(dates_dosimetrie_travailleur_5(&dst), (Some("2024-02-01".to_string()), None));
        let formation: Option<String> = dst
            .query_row("SELECT formation_rp_travailleurs_date FROM habilitation WHERE travailleur_id = 5", [], |r| r.get(0))
            .unwrap();
        assert_eq!(formation.as_deref(), Some("2025-01-10"));
        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_nouvelle_habilitation_inscription_du_jour_reprise() {
        let mut dst = base_travailleur_5();
        let aujourd_hui = crate::commands::controle_qualite::aujourd_hui();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont_5()];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "dosimetrie_passive_date": aujourd_hui})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(dates_dosimetrie_travailleur_5(&dst).0, Some(aujourd_hui));
        assert!(resultat.dates_non_reprises.is_empty());
    }

    #[test]
    fn importer_payload_inscription_differente_de_la_base_signalee() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (5, '2020-01-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont_5()];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "dosimetrie_passive_date": "2024-05-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(dates_dosimetrie_travailleur_5(&dst).0.as_deref(), Some("2020-01-01"));
        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
        assert_eq!(resultat.habilitations_mises_a_jour, 0);
    }

    #[test]
    fn importer_payload_inscription_identique_a_la_base_non_signalee() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (5, '2020-01-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont_5()];
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 5, "dosimetrie_passive_date": "2020-01-01 00:00:00"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.dates_non_reprises.is_empty());
        assert_eq!(resultat.habilitations_mises_a_jour, 0);
    }

    #[test]
    fn importer_payload_nouveau_travailleur_numeros_dosimetrie_filtres_comme_en_base() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 7, "etablissement_id": 1, "nom": "Martin", "prenom": "Léa",
            "numero_porteur_dosimetrie_passive": "  P-7  ", "numero_dosimetrie_operationnelle": "O".repeat(51),
        })];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.travailleurs_added, 1);
        let numeros: (Option<String>, Option<String>) = dst
            .query_row(
                "SELECT numero_porteur_dosimetrie_passive, numero_dosimetrie_operationnelle FROM travailleur WHERE id = 7",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(numeros, (Some("P-7".to_string()), None));
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Léa Martin".to_string()]);
    }

    #[test]
    fn importer_payload_nouveau_travailleur_numero_avec_caractere_de_controle_non_repris() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 7, "etablissement_id": 1, "nom": "Martin", "prenom": "Léa", "numero_porteur_dosimetrie_passive": "P\u{0}7",
        })];

        let resultat = importer_tout(&mut dst, &payload);

        let passif: Option<String> =
            dst.query_row("SELECT numero_porteur_dosimetrie_passive FROM travailleur WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(passif, None);
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Léa Martin".to_string()]);
    }

    #[test]
    fn importer_payload_nouveau_travailleur_numeros_valides_non_signale() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({
            "id": 7, "etablissement_id": 1, "nom": "Martin", "prenom": "Léa", "numero_dosimetrie_operationnelle": "O".repeat(50),
        })];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.numeros_dosimetrie_non_repris.is_empty());
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_different_garde_et_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("UPDATE travailleur SET numero_dosimetrie_operationnelle = 'OP-BASE' WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_dosimetrie_operationnelle"] = json!("OP-FICHIER");
        payload.travailleurs = vec![travailleur];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst).1.as_deref(), Some("OP-BASE"));
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_identique_aux_separateurs_pres_non_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("UPDATE travailleur SET numero_porteur_dosimetrie_passive = 'AB1234' WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_porteur_dosimetrie_passive"] = json!("ab-12 34");
        payload.travailleurs = vec![travailleur];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst).0.as_deref(), Some("AB1234"));
        assert!(resultat.numeros_dosimetrie_non_repris.is_empty());
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_trop_long_signale() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_porteur_dosimetrie_passive"] = json!("P".repeat(51));
        payload.travailleurs = vec![travailleur];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst), (None, None));
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn numero_dosimetrie_fichier_cas() {
        assert_eq!(numero_dosimetrie_fichier(&json!(null)), Ok(None));
        assert_eq!(numero_dosimetrie_fichier(&json!("   ")), Ok(None));
        assert_eq!(numero_dosimetrie_fichier(&json!(" N-1 ")), Ok(Some("N-1".to_string())));
        assert_eq!(numero_dosimetrie_fichier(&json!("é".repeat(50))), Ok(Some("é".repeat(50))));
        assert_eq!(numero_dosimetrie_fichier(&json!("é".repeat(51))), Err(()));
        assert_eq!(numero_dosimetrie_fichier(&json!("N\t1")), Err(()));
    }

    #[test]
    fn numeros_dosimetrie_differents_base_vide_rien_a_signaler() {
        assert!(!numeros_dosimetrie_differents("numero_porteur_dosimetrie_passive", "P-1234", Some("  ")));
    }

    #[test]
    fn numeros_dosimetrie_differents_base_sans_alphanumerique_signale() {
        assert!(numeros_dosimetrie_differents("numero_porteur_dosimetrie_passive", "P-1234", Some("-")));
    }

    #[test]
    fn numeros_dosimetrie_differents_meme_marque_sans_alphanumerique_egal() {
        assert!(!numeros_dosimetrie_differents("numero_porteur_dosimetrie_passive", "-", Some(" - ")));
    }

    #[test]
    fn numeros_dosimetrie_differents_separateurs_et_casse_egal() {
        assert!(!numeros_dosimetrie_differents("numero_dosimetrie_operationnelle", "op 12", Some("OP-12")));
    }

    #[test]
    fn numeros_dosimetrie_differents_autre_numero_signale() {
        assert!(numeros_dosimetrie_differents("numero_dosimetrie_operationnelle", "OP12", Some("OP13")));
    }

    fn modifications_journal_travailleur_5(conn: &rusqlite::Connection) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM journal_acces WHERE operation = 'MODIFICATION' AND entite = 'travailleur' AND entite_id = 5",
            [],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_complete_trace_au_journal() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_dosimetrie_operationnelle"] = json!("OP-7");
        payload.travailleurs = vec![travailleur];

        importer_tout(&mut dst, &payload);

        assert_eq!(modifications_journal_travailleur_5(&dst), 1);
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_deja_en_base_pas_de_trace() {
        let mut dst = base_travailleur_5();
        dst.execute("UPDATE travailleur SET numero_dosimetrie_operationnelle = 'OP-7' WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_dosimetrie_operationnelle"] = json!("OP-7");
        payload.travailleurs = vec![travailleur];

        importer_tout(&mut dst, &payload);

        assert_eq!(modifications_journal_travailleur_5(&dst), 0);
    }

    #[test]
    fn importer_payload_meme_travailleur_numero_fictif_en_base_different_signale() {
        let mut dst = base_travailleur_5();
        dst.execute("UPDATE travailleur SET numero_porteur_dosimetrie_passive = '-' WHERE id = 5", []).unwrap();
        let mut payload = payload_vide();
        let mut travailleur = jean_dupont_5();
        travailleur["numero_porteur_dosimetrie_passive"] = json!("P-1234");
        payload.travailleurs = vec![travailleur];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(numeros_travailleur_5(&dst), (Some("-".to_string()), None));
        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Jean Dupont".to_string()]);
    }

    #[test]
    fn importer_payload_deux_travailleurs_meme_nom_numeros_invalides_nom_affiche_une_fois() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.travailleurs = vec![
            json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "numero_porteur_dosimetrie_passive": "P".repeat(51)}),
            json!({"id": 6, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "numero_dosimetrie_operationnelle": "O".repeat(51)}),
        ];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.numeros_dosimetrie_non_repris, vec!["Jean Dupont".to_string()]);
    }

    // ── Lot F : évaluations, délais d'alerte (H11) et logo dans la sauvegarde ──

    /// Base : établissement 1, travailleur 1 « Jean Dupont » avec une habilitation dont le délai
    /// personnalisé de visite médicale est 6 mois, délai par défaut de formation RP travailleurs 4.
    fn db_lot_f() -> rusqlite::Connection {
        let conn = db_vide();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (1, 1, 'Dupont', 'Jean');
             INSERT INTO habilitation (travailleur_id, delai_alerte_visite_med) VALUES (1, 6);
             INSERT OR REPLACE INTO habilitation_config (item_type, delai_alerte_mois) VALUES ('formation_rp_travailleur', 4);",
        )
        .unwrap();
        crate::db::completer_delais_etablissements(&conn).unwrap();
        conn
    }

    fn grille(cotation: &str) -> Vec<serde_json::Value> {
        crate::commands::evaluation::ITEMS
            .iter()
            .enumerate()
            .map(|(k, i)| json!({"code": i.code, "section": i.section, "libelle": i.libelle, "ordre": k + 1, "cotation": cotation}))
            .collect()
    }

    fn payload_lot_f() -> ExportPayload {
        ExportPayload {
            etablissements: vec![json!({"id": 1, "denomination": "Etab"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})],
            ..payload_vide()
        }
    }

    fn importer_avec_choix(
        conn: &mut rusqlite::Connection,
        payload: &ExportPayload,
        delais: &crate::commands::import_delais::ChoixDelais,
        evaluations: &crate::commands::evaluation::ChoixEvaluations,
    ) -> Result<ImportResultExtended, String> {
        let tx = conn.transaction().unwrap();
        let r = super::importer_payload(&tx, payload, &[], None, delais, evaluations, &Default::default(), &crate::commands::controle_qualite::aujourd_hui())?;
        tx.commit().unwrap();
        Ok(r)
    }

    fn delai_visite(conn: &rusqlite::Connection) -> Option<i64> {
        conn.query_row("SELECT delai_alerte_visite_med FROM habilitation WHERE travailleur_id = 1", [], |r| r.get(0)).unwrap()
    }

    fn delai_config(conn: &rusqlite::Connection, item: &str) -> Option<i64> {
        use rusqlite::OptionalExtension;
        conn.query_row(
            "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = 1 AND item_type = ?1",
            [item],
            |r| r.get(0),
        )
            .optional()
            .unwrap()
    }

    #[test]
    fn export_puis_import_round_trip_des_evaluations_delais_et_logo() {
        let src = db_lot_f();
        src.execute("INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille, brouillon) VALUES (5, 1, '2026-03-01', 'manipulateur_ci_v1', 1)", []).unwrap();
        src.execute("INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (5, 'epi', 's', 'EPI', 3, 'E')", []).unwrap();
        crate::commands::etablissement_logo::enregistrer_logo(&src, 1, "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQ").unwrap();
        let evaluations = crate::commands::evaluation::exporter(&src).unwrap();
        let config = crate::commands::import_delais::exporter_config(&src).unwrap();
        let logo = crate::commands::etablissement_logo::lire_logo(&src, 1).unwrap().unwrap();

        let mut dst = db_vide();
        let payload = ExportPayload {
            etablissements: vec![json!({"id": 1, "denomination": "Etab", "logo": logo.base64, "logo_mime": logo.mime})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})],
            habilitations: vec![json!({"id": 1, "travailleur_id": 1, "delai_alerte_visite_med": 6})],
            evaluations,
            delais_alerte: config,
            ..payload_vide()
        };
        let gardes = delais_gardes(&crate::commands::import_delais::analyser(&dst, &payload).unwrap());
        let r = importer_avec_choix(&mut dst, &payload, &gardes, &Default::default()).unwrap();

        assert_eq!(r.evaluations_added, 1);
        let ev = crate::commands::evaluation::lister_evaluations(&dst, 1).unwrap();
        assert!(ev[0].brouillon);
        assert_eq!(ev[0].items.len(), 1);
        assert_eq!(delai_visite(&dst), Some(6));
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(4), "établissement créé : délais du fichier, sans question");
        assert_eq!(delai_config(&dst, "visite_medicale"), Some(3), "modèle de ce poste pour le reste");
        assert!(crate::commands::import_delais::analyser(&dst, &payload).unwrap().is_empty());
        assert_eq!(crate::commands::etablissement_logo::lire_logo(&dst, 1).unwrap().unwrap().mime, "image/png");
        // Réimport : rien de plus (identique).
        let gardes = delais_gardes(&crate::commands::import_delais::analyser(&dst, &payload).unwrap());
        let r = importer_avec_choix(&mut dst, &payload, &gardes, &Default::default()).unwrap();
        assert_eq!(r.evaluations_added, 0);
        assert_eq!(compter(&dst, "evaluation"), 1);
    }

    #[test]
    fn import_delai_personnalise_repris_seulement_s_il_manque_ici_sans_question() {
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 1, "delai_alerte_visite_med": 9, "delai_alerte_formation_rp_trav": 5})];

        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        assert_eq!(delai_visite(&dst), Some(6), "délai de ce poste gardé");
        let trav: Option<i64> = dst.query_row("SELECT delai_alerte_formation_rp_trav FROM habilitation WHERE travailleur_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(trav, Some(5), "absent ici : repris");
        assert_eq!(r.delais_modifies, 1);
        let analyse = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        assert!(analyse.is_empty(), "aucun conflit pour un délai personnalisé");
    }

    #[test]
    fn import_delai_personnalise_d_une_autre_personne_au_meme_id_ignore() {
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.travailleurs[0]["nom"] = json!("Martin");
        payload.travailleurs[0]["prenom"] = json!("Anne");
        payload.habilitations = vec![json!({"id": 1, "travailleur_id": 1, "delai_alerte_formation_rp_trav": 5})];

        importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        let trav: Option<i64> = dst.query_row("SELECT delai_alerte_formation_rp_trav FROM habilitation WHERE travailleur_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(trav, None);
    }

    #[test]
    fn import_delai_par_defaut_different_garde_sauf_choix_et_absent_repris() {
        let mut payload = payload_lot_f();
        payload.delais_alerte = vec![
            json!({"item_type": "formation_rp_travailleur", "delai_alerte_mois": 7}),
            json!({"item_type": "dosimetrie_passive", "delai_alerte_mois": 2}),
        ];
        let mut dst = db_lot_f();
        dst.execute("DELETE FROM etablissement_delai_alerte WHERE item_type = 'visite_medicale'", []).unwrap();
        payload.delais_alerte.push(json!({"item_type": "visite_medicale", "delai_alerte_mois": 3}));

        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].cle, "config:1:formation_rp_travailleur");

        let gardes = delais_gardes(&crate::commands::import_delais::analyser(&dst, &payload).unwrap());
        importer_avec_choix(&mut dst, &payload, &gardes, &Default::default()).unwrap();
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(4), "valeur de ce poste gardée par défaut");
        assert_eq!(delai_config(&dst, "visite_medicale"), Some(3), "absent ici : repris");
        assert_ne!(delai_config(&dst, "dosimetrie_passive"), Some(2), "délai de dosimétrie obsolète ignoré");

        let choix = crate::commands::import_delais::ChoixDelais {
            delais_importes: vec!["config:1:formation_rp_travailleur".into()],
            delais_vus: vec![crate::commands::import_delais::DelaiVu {
                cle: "config:1:formation_rp_travailleur".into(),
                valeur_actuelle: Some(4),
                valeur_importee: Some(7),
            }],
        };
        importer_avec_choix(&mut dst, &payload, &choix, &Default::default()).unwrap();
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(7));
    }

    /// Lot H : appareil avec sa date de mise en service, vérification interne avec sa grille,
    /// panne, maintenance préventive, contrôle qualité et documents, importés sous les ids de
    /// ce poste (ids du fichier déjà pris ici par d'autres lignes).
    #[test]
    fn import_lot_h_rattache_grilles_maintenances_et_documents_aux_ids_de_ce_poste() {
        let mut dst = db_vide();
        dst.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (2, 1, 'Autre');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (7, 2, 'triennale_externe', '2025-01-01');
             INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES (3, 2, 'X', '2025-01-01', 'c');",
        )
        .unwrap();
        let mut grille = serde_json::to_value(crate::commands::vt_interne::tests_support::grille("2026-11-02", "AR")).unwrap();
        grille["verification_id"] = json!(7);
        grille["appareil_id"] = json!(10);
        grille["items"] = json!(crate::commands::vt_interne::CODES_ITEMS.iter().map(|c| json!({"code": c, "cotation": "AR"})).collect::<Vec<_>>());
        let pdf = general_purpose::STANDARD.encode(b"%PDF-1.4");
        let payload = ExportPayload {
            version: 4,
            etablissements: vec![json!({"id": 1, "denomination": "Etab"})],
            appareils: vec![json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "date_mise_en_service": "2019-03-15", "annee_mise_en_service": 2019, "utilisation_partagee": 0})],
            verifications: vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin"})],
            controles_qualite: vec![json!({"id": 5, "appareil_id": 10, "type_": "externe", "date_realisation": "2026-01-10", "date_echeance": "2026-01-10", "statut": "realise"})],
            pannes: vec![json!({"id": 3, "appareil_id": 10, "type_panne": "Tube", "date_panne": "2026-10-01", "constat": "Plus d'émission"})],
            maintenances_preventives: vec![json!({"id": 4, "appareil_id": 10, "date_maintenance": "2026-09-01", "constat": null, "intervenant": "Société X"})],
            grilles_vt_interne: vec![grille],
            documents: vec![
                json!({"entity_type": "verification", "entity_id": 7, "type_document": "rapport", "nom_fichier": "vt.pdf", "contenu": pdf}),
                json!({"entity_type": "controle_qualite", "entity_id": 5, "type_document": "rapport", "nom_fichier": "cq.pdf", "contenu": pdf}),
                json!({"entity_type": "panne", "entity_id": 3, "type_document": "bon_intervention", "nom_fichier": "bon.pdf", "contenu": pdf}),
                json!({"entity_type": "preventive", "entity_id": 4, "type_document": "rapport", "nom_fichier": "p.pdf", "contenu": pdf}),
                json!({"entity_type": "appareil", "entity_id": 10, "type_document": "notice", "nom_fichier": "n.pdf", "contenu": pdf}),
            ],
            ..payload_vide()
        };
        let tx = dst.transaction().unwrap();
        let r = super::importer_payload(&tx, &payload, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-12-05").unwrap();
        tx.commit().unwrap();

        assert_eq!((r.pannes_added, r.preventives_added, r.grilles_vt_interne_added), (1, 1, 1));
        assert_eq!((r.documents_added, r.documents_non_importes, r.documents_a_ecrire.len()), (5, 0, 5));
        let date: Option<String> = dst.query_row("SELECT date_mise_en_service FROM appareil WHERE id = 10", [], |r| r.get(0)).unwrap();
        assert_eq!(date.as_deref(), Some("2019-03-15"));
        let vt: i64 = dst
            .query_row("SELECT id FROM verification_technique WHERE appareil_id = 10 AND type = 'annuelle_interne'", [], |r| r.get(0))
            .unwrap();
        assert_ne!(vt, 7, "id du fichier pris ici : nouvel id");
        let grille: i64 = dst.query_row("SELECT verification_id FROM vt_interne_grille", [], |r| r.get(0)).unwrap();
        assert_eq!(grille, vt);
        let panne: i64 = dst.query_row("SELECT id FROM panne WHERE appareil_id = 10", [], |r| r.get(0)).unwrap();
        let cible = |t: &str| -> i64 {
            dst.query_row("SELECT entity_id FROM document WHERE entity_type = ?1", [t], |r| r.get(0)).unwrap()
        };
        assert_eq!(cible("verification"), vt);
        assert_eq!(cible("panne"), panne);
        let cq: i64 = dst.query_row("SELECT id FROM controle_qualite WHERE type = 'externe'", [], |r| r.get(0)).unwrap();
        assert_eq!(cible("controle_qualite"), cq);

        // Réimport : rien de plus, aucun document en double.
        let tx = dst.transaction().unwrap();
        let r = super::importer_payload(&tx, &payload, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-12-05").unwrap();
        tx.commit().unwrap();
        assert_eq!((r.pannes_added, r.preventives_added, r.grilles_vt_interne_added, r.documents_added), (0, 0, 0, 0));
        assert_eq!(compter(&dst, "document"), 5);
    }

    fn dst_lot_h_vt_interne() -> rusqlite::Connection {
        let dst = db_vide();
        dst.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation, utilisation_partagee) VALUES (10, 1, 'Arceau', 'Bloc A', 0);
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, created_at)
                 VALUES (5, 10, 'annuelle_interne', '2026-11-02', 'M. Martin', '2026-11-02 08:00:00');",
        )
        .unwrap();
        dst
    }

    fn payload_lot_h(verifications: Vec<serde_json::Value>) -> ExportPayload {
        ExportPayload {
            version: 4,
            etablissements: vec![json!({"id": 1, "denomination": "Etab"})],
            appareils: vec![json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "lieu_utilisation": "Bloc A", "utilisation_partagee": 0})],
            verifications,
            ..payload_vide()
        }
    }

    fn importer_lot_h(dst: &mut rusqlite::Connection, payload: &ExportPayload) -> ImportResultExtended {
        let tx = dst.transaction().unwrap();
        let r = super::importer_payload(&tx, payload, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-12-05").unwrap();
        tx.commit().unwrap();
        r
    }

    #[test]
    fn import_vt_interne_meme_jour_textes_differents_rattachee_sans_doublon_et_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let mut grille = serde_json::to_value(crate::commands::vt_interne::tests_support::grille("2026-11-02", "C")).unwrap();
        grille["verification_id"] = json!(7);
        grille["appareil_id"] = json!(10);
        grille["intervenant"] = json!("Mme Durand");
        grille["items"] = json!(crate::commands::vt_interne::CODES_ITEMS.iter().map(|c| json!({"code": c, "cotation": "C"})).collect::<Vec<_>>());
        let mut payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "created_at": "2026-11-03 09:00:00"})]);
        payload.grilles_vt_interne = vec![grille];

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(compter(&dst, "verification_technique"), 1, "une seule VT interne par jour");
        assert_eq!(r.verifications_added, 0);
        assert_eq!(r.verifications_a_verifier.len(), 1);
        assert_eq!(r.grilles_vt_interne_added, 1, "grille du fichier posée sur la VT de ce poste");
        let (grille_de, realise_par, observations): (i64, String, String) = dst
            .query_row(
                "SELECT g.verification_id, v.realise_par, v.observations FROM vt_interne_grille g JOIN verification_technique v ON v.id = g.verification_id",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((grille_de, realise_par.as_str()), (5, "Mme Durand"), "réalisé par = intervenant de la grille");
        assert!(observations.contains("M. Martin"), "ancien « Réalisé par » de ce poste gardé : {observations}");
        let trace: i64 = dst
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation = 'MODIFICATION' AND entite = 'verification_technique' AND entite_id = 5", [], |r| r.get(0))
            .unwrap();
        assert!(trace >= 1, "grille ajoutée tracée sur la vérification");
        let autre_entite: i64 =
            dst.query_row("SELECT COUNT(*) FROM journal_acces WHERE entite = 'vt_interne_grille'", [], |r| r.get(0)).unwrap();
        assert_eq!(autre_entite, 0);
    }

    fn grille_fichier_lot_h(verification_id: i64, date: &str, intervenant: &str) -> serde_json::Value {
        let mut grille = serde_json::to_value(crate::commands::vt_interne::tests_support::grille(date, "C")).unwrap();
        grille["verification_id"] = json!(verification_id);
        grille["appareil_id"] = json!(10);
        grille["intervenant"] = json!(intervenant);
        grille["items"] = json!(crate::commands::vt_interne::CODES_ITEMS.iter().map(|c| json!({"code": c, "cotation": "C"})).collect::<Vec<_>>());
        grille
    }

    fn observations_vt(dst: &rusqlite::Connection, id: i64) -> Option<String> {
        dst.query_row("SELECT observations FROM verification_technique WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn import_grille_de_la_vt_reconnue_date_gardee_rattachee_a_elle_jamais_a_l_autre_vt_du_jour() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, created_at) VALUES (6, 10, 'annuelle_interne', '2026-11-01', 'M. Petit', '2026-11-01 08:00:00')",
            [],
        )
        .unwrap();
        dst.execute(
            "INSERT INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, detecteur_numero,              detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, dose_paravent, dose_poste_commande,              dose_salle_reveil) VALUES (6, 'M. Petit', 'Bloc A', 'RaySafe', 'X2', '9', '2026-01-15', '1 m', 70, 2.5, 'Scopie', 1, 0, 0, 0)",
            [],
        )
        .unwrap();
        // VT 5 (même horodatage) corrigée au 01/11 sur l'autre poste, avec sa grille : jour déjà
        // pris ici par la VT 6, la VT 5 garde son 02/11.
        let mut payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-01", "realise_par": "M. Martin", "created_at": "2026-11-02 08:00:00"})]);
        payload.grilles_vt_interne = vec![grille_fichier_lot_h(5, "2026-11-01", "M. Martin")];

        let conflits = crate::commands::import_maintenance::analyser(&dst, &payload, "2026-12-05").unwrap();
        assert!(conflits.is_empty(), "jamais comparée à la grille de la VT 6 : {conflits:?}");
        let r = importer_lot_h(&mut dst, &payload);

        let intervenant_6: String = dst.query_row("SELECT intervenant FROM vt_interne_grille WHERE verification_id = 6", [], |r| r.get(0)).unwrap();
        assert_eq!(intervenant_6, "M. Petit", "grille de la VT 6 intacte");
        let intervenant_5: String = dst.query_row("SELECT intervenant FROM vt_interne_grille WHERE verification_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(intervenant_5, "M. Martin", "grille du fichier posée sur sa vérification");
        assert_eq!(r.grilles_vt_interne_added, 1);
        assert_eq!(r.maintenances_non_importees, 0);
        assert_eq!(r.verifications_a_verifier.len(), 1, "date différente signalée");
    }

    #[test]
    fn import_vt_interne_meme_jour_textes_contradictoires_ajoutes_aux_observations_une_seule_fois() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "observations": "Fuite au joint", "created_at": "2026-11-03 09:00:00"})]);

        importer_lot_h(&mut dst, &payload);
        importer_lot_h(&mut dst, &payload);

        let realise_par: String = dst.query_row("SELECT realise_par FROM verification_technique WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(realise_par, "M. Martin", "textes de ce poste gardés");
        let observations = observations_vt(&dst, 5).unwrap();
        assert_eq!(observations.matches("Fuite au joint").count(), 1, "{observations}");
        assert!(observations.contains("Réalisé par : Mme Durand"), "{observations}");
        let trace: i64 = dst
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation = 'MODIFICATION' AND entite = 'verification_technique' AND entite_id = 5", [], |r| r.get(0))
            .unwrap();
        assert_eq!(trace, 1, "une seule modification (réimport sans effet)");
    }

    #[test]
    fn import_deux_vt_internes_meme_jour_dans_le_fichier_textes_du_second_gardes() {
        let mut dst = db_vide();
        let mut payload = payload_lot_h(vec![
            json!({"id": 1, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": "Martin", "observations": "contrôle", "created_at": "2026-03-01 08:00:00"}),
            json!({"id": 2, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": "Durand", "observations": "contre-contrôle après réparation", "created_at": "2026-03-01 15:00:00"}),
        ]);
        payload.appareils[0]["created_at"] = json!("2026-01-01 08:00:00");

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(compter(&dst, "verification_technique"), 1);
        assert_eq!(r.verifications_added, 1);
        let observations = observations_vt(&dst, 1).unwrap();
        assert!(observations.starts_with("contrôle"), "{observations}");
        assert!(observations.contains("contre-contrôle après réparation") && observations.contains("Durand"), "{observations}");
    }

    #[test]
    fn import_vt_interne_meme_jour_textes_compatibles_completes_sans_signalement() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "organisme": "Apave", "created_at": "2026-11-03 09:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        let organisme: Option<String> = dst.query_row("SELECT organisme FROM verification_technique WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(organisme.as_deref(), Some("Apave"));
        assert_eq!(observations_vt(&dst, 5), None);
        assert!(r.verifications_a_verifier.is_empty());
    }

    #[test]
    fn import_vt_interne_reconnue_jamais_deplacee_sur_un_jour_deja_pris() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, created_at) VALUES (6, 10, 'annuelle_interne', '2026-11-01', '2026-11-01 08:00:00')",
            [],
        )
        .unwrap();
        // Même horodatage que la VT 5, date corrigée au 01/11 sur l'autre poste : jour déjà pris ici.
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-01", "realise_par": "M. Martin", "created_at": "2026-11-02 08:00:00"})]);

        importer_lot_h(&mut dst, &payload);

        let date: String = dst.query_row("SELECT date_realisation FROM verification_technique WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(date, "2026-11-02");
        assert_eq!(compter(&dst, "verification_technique"), 2);
    }

    #[test]
    fn import_appareil_nouveau_annee_deduite_de_la_date_de_mise_en_service() {
        let mut dst = db_vide();
        dst.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab')", []).unwrap();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils = vec![json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "date_mise_en_service": "2019-03-15", "annee_mise_en_service": 2018, "utilisation_partagee": 0})];

        importer_lot_h(&mut dst, &payload);

        let annee: i64 = dst.query_row("SELECT annee_mise_en_service FROM appareil WHERE id = 10", [], |r| r.get(0)).unwrap();
        assert_eq!(annee, 2019);
    }

    #[test]
    fn import_appareil_existant_date_reprise_avec_son_annee_si_aucune_annee_ici() {
        let mut dst = dst_lot_h_vt_interne();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2019-03-15");

        importer_lot_h(&mut dst, &payload);

        let (date, annee): (Option<String>, Option<i64>) =
            dst.query_row("SELECT date_mise_en_service, annee_mise_en_service FROM appareil WHERE id = 10", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((date.as_deref(), annee), (Some("2019-03-15"), Some(2019)));
    }

    #[test]
    fn import_appareil_existant_date_contredisant_l_annee_d_ici_non_reprise() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE appareil SET annee_mise_en_service = 2018 WHERE id = 10", []).unwrap();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2019-03-15");

        importer_lot_h(&mut dst, &payload);

        let (date, annee): (Option<String>, Option<i64>) =
            dst.query_row("SELECT date_mise_en_service, annee_mise_en_service FROM appareil WHERE id = 10", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((date, annee), (None, Some(2018)), "année de ce poste gardée, date incohérente non reprise");
    }

    #[test]
    fn import_appareil_existant_date_non_reprise_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE appareil SET annee_mise_en_service = 2018 WHERE id = 10", []).unwrap();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2019-03-15");

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.mises_en_service_non_reprises, vec!["Arceau (Bloc A)".to_string()]);
    }

    #[test]
    fn import_appareil_existant_date_reprise_rien_de_signale() {
        let mut dst = dst_lot_h_vt_interne();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2019-03-15");

        let r = importer_lot_h(&mut dst, &payload);
        let r2 = importer_lot_h(&mut dst, &payload);

        assert!(r.mises_en_service_non_reprises.is_empty());
        assert!(r2.mises_en_service_non_reprises.is_empty(), "même date déjà saisie : rien à signaler");
    }

    #[test]
    fn import_appareil_nouveau_annee_du_fichier_contredite_reste_reconnu_au_reimport() {
        let mut dst = db_vide();
        dst.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab')", []).unwrap();
        let mut payload = payload_lot_h(vec![json!({"id": 3, "appareil_id": 10, "type_": "triennale_externe", "date_realisation": "2026-03-01", "created_at": "2026-03-01 08:00:00"})]);
        payload.appareils = vec![json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "date_mise_en_service": "2019-03-15", "annee_mise_en_service": 2018, "utilisation_partagee": 0, "created_at": "2019-03-15 08:00:00"})];

        importer_lot_h(&mut dst, &payload);
        let r = importer_lot_h(&mut dst, &payload);

        assert!(r.appareils_non_rattaches.is_empty(), "même fiche (horodatage) : toujours rattaché");
        assert_eq!(compter(&dst, "verification_technique"), 1);
    }

    #[test]
    fn delais_de_rappel_des_appareils_exportes_et_importes_comme_les_autres() {
        let src = db_lot_f();
        src.execute("UPDATE etablissement_delai_alerte SET delai_alerte_mois = 3 WHERE item_type = 'controle_qualite'", []).unwrap();
        let config = crate::commands::import_delais::exporter_config(&src).unwrap();
        for item in ["controle_qualite", "vt_interne", "vt_externe"] {
            assert!(config.iter().any(|c| c["item_type"] == item), "{item} exporté");
        }
        let mut payload = payload_lot_f();
        payload.delais_alerte = config;
        let mut dst = db_lot_f();
        dst.execute("DELETE FROM etablissement_delai_alerte WHERE item_type = 'vt_externe'", []).unwrap();

        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        assert_eq!(conflits.iter().map(|c| c.cle.as_str()).collect::<Vec<_>>(), ["config:1:controle_qualite"]);
        assert!(conflits[0].libelle.contains("contrôle qualité"));
        let gardes = delais_gardes(&conflits);
        importer_avec_choix(&mut dst, &payload, &gardes, &Default::default()).unwrap();
        assert_eq!(delai_config(&dst, "controle_qualite"), Some(2), "valeur de ce poste gardée par défaut");
        assert_eq!(delai_config(&dst, "vt_externe"), Some(3), "absent ici : repris");
    }

    #[test]
    fn import_evaluation_differente_gardee_par_defaut_remplacee_si_choisie() {
        let mut dst = db_lot_f();
        dst.execute("INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille) VALUES (3, 1, '2026-03-01', 'g')", []).unwrap();
        for (k, i) in crate::commands::evaluation::ITEMS.iter().enumerate() {
            dst.execute(
                "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (3, ?1, ?2, ?3, ?4, 'A')",
                rusqlite::params![i.code, i.section, i.libelle, k as i64 + 1],
            )
            .unwrap();
        }
        let mut payload = payload_lot_f();
        payload.evaluations = vec![json!({"id": 9, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "brouillon": false, "items": grille("E")})];

        let gardees = evaluations_gardees(&crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap());
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &gardees).unwrap();
        assert_eq!((r.evaluations_added, r.evaluations_remplacees), (0, 0));
        let cotations = |conn: &rusqlite::Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM evaluation_item WHERE evaluation_id = 3 AND cotation = 'E'", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(cotations(&dst), 0, "valeur de ce poste gardée");

        let conflits = crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap();
        assert_eq!(conflits.len(), 1);
        let choix = crate::commands::evaluation::ChoixEvaluations {
            evaluations_importees: vec![conflits[0].cle.clone()],
            evaluations_vues: conflits
                .iter()
                .map(|c| crate::commands::evaluation::EvaluationVue {
                    cle: c.cle.clone(),
                    empreinte_actuelle: c.empreinte_actuelle.clone(),
                    empreinte_importee: c.empreinte_importee.clone(),
                })
                .collect(),
        };
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &choix).unwrap();
        assert_eq!(r.evaluations_remplacees, 1);
        assert_eq!(cotations(&dst), 14);
        assert_eq!(compter(&dst, "evaluation"), 1);

        // Choix périmé (la base a changé depuis) : import refusé, rien d'écrit.
        dst.execute("UPDATE evaluation_item SET cotation = 'N' WHERE evaluation_id = 3", []).unwrap();
        assert_eq!(
            importer_avec_choix(&mut dst, &payload, &Default::default(), &choix).unwrap_err(),
            crate::commands::evaluation::EVALUATIONS_MODIFIEES
        );
    }

    #[test]
    fn verifier_bornes_trop_de_delais_refuse_avec_le_message_des_delais() {
        let mut payload = payload_vide();
        payload.delais_alerte = (0..=MAX_DELAIS).map(|i| json!({"cle": format!("d{i}")})).collect();

        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(TROP_DE_DELAIS));
    }

    #[test]
    fn verifier_bornes_trop_de_formations_refuse_avec_le_message_des_formations() {
        let mut payload = payload_vide();
        payload.formations_appareils = (0..=MAX_FORMATIONS).map(|_| json!({})).collect();

        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(TROP_DE_FORMATIONS));
    }

    #[test]
    fn verifier_bornes_formations_a_la_limite_acceptees() {
        let mut payload = payload_vide();
        payload.formations_appareils = (0..MAX_FORMATIONS).map(|_| json!({})).collect();

        assert!(verifier_bornes(&payload).is_ok());
    }

    #[test]
    fn import_deux_evaluations_meme_travailleur_meme_date_seule_la_premiere_importee() {
        // Revue de correction : la seconde ne doit pas écraser la version vue aux conflits.
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.evaluations = vec![
            json!({"id": 1, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")}),
            json!({"id": 2, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("N")}),
        ];

        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        assert_eq!((r.evaluations_added, r.evaluations_remplacees, r.evaluations_non_importees), (1, 0, 1));
        let n: i64 = dst.query_row("SELECT COUNT(*) FROM evaluation_item WHERE cotation = 'N'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "la première évaluation du fichier est gardée");
    }

    #[test]
    fn import_evaluation_invalide_ou_d_un_travailleur_absent_non_importee() {
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.evaluations = vec![
            json!({"id": 1, "travailleur_id": 1, "date_evaluation": "2099-01-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")}),
            json!({"id": 2, "travailleur_id": 42, "date_evaluation": "2026-01-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")}),
        ];
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();
        assert_eq!(r.evaluations_added, 0);
        assert_eq!(r.evaluations_non_importees, 1);
        assert_eq!(r.lignes_orphelines, 1);
    }

    #[test]
    fn import_doublon_dont_le_premier_est_identique_aucun_conflit_ni_remplacement() {
        // Revue données cycle 1 : la seconde évaluation de même clé ne doit jamais être proposée
        // aux conflits (son choix serait ignoré à l'import).
        let mut dst = db_lot_f();
        let mut src = payload_lot_f();
        src.evaluations = vec![json!({"id": 1, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")})];
        importer_avec_choix(&mut dst, &src, &Default::default(), &Default::default()).unwrap();
        let mut payload = payload_lot_f();
        payload.evaluations = vec![
            json!({"id": 1, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")}),
            json!({"id": 2, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("E")}),
        ];

        let conflits = crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap();
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        assert!(conflits.is_empty());
        assert_eq!((r.evaluations_added, r.evaluations_remplacees, r.evaluations_non_importees), (0, 0, 1));
        let e: i64 = dst.query_row("SELECT COUNT(*) FROM evaluation_item WHERE cotation = 'E'", [], |r| r.get(0)).unwrap();
        assert_eq!(e, 0);
    }

    #[test]
    fn import_evaluation_ajoutee_journalisee_en_creation() {
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.evaluations = vec![json!({"id": 1, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "items": grille("A")})];

        importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();
        importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        let n: i64 = dst
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation = 'CREATION' AND entite = 'evaluation'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "ajout journalisé, réimport identique non journalisé");
    }

    // ── Lot G : formations aux appareils (analyse des conflits et import) ──────

    const AUJ_FORMATION: &str = "2026-12-05";

    /// Travailleur 5 (Jean Dupont) et appareil 1 en base, formés le 2026-01-01.
    fn base_formation_5_1() -> rusqlite::Connection {
        let dst = base_travailleur_5();
        dst.execute_batch(
            "INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (5, 1);
             INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (5, 1, '2026-01-01');",
        )
        .unwrap();
        dst
    }

    /// Fichier citant le même travailleur 5 et l'appareil 1, avec ces formations.
    fn fichier_formations(conn: &rusqlite::Connection, formations: Vec<serde_json::Value>) -> ExportPayload {
        let mut payload = payload_vide();
        payload.travailleurs =
            vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})];
        payload.formations_appareils = formations;
        fichier_complet(conn, &payload)
    }

    fn date_formation_5_1(conn: &rusqlite::Connection) -> Option<String> {
        conn.query_row("SELECT date_formation FROM formation_appareil WHERE travailleur_id = 5 AND appareil_id = 1", [], |r| r.get(0))
            .ok()
    }

    #[test]
    fn analyser_formation_meme_date_aucun_conflit() {
        let dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-01-01"})]);

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert!(conflits.is_empty());
    }

    #[test]
    fn analyser_formation_date_differente_conflit_avec_noms_et_dates() {
        let dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert_eq!(
            conflits,
            vec![crate::commands::formation::ConflitFormation {
                cle: "formation:5:1".into(),
                travailleur: "Jean Dupont".into(),
                appareil: "App".into(),
                date_actuelle: "2026-01-01".into(),
                date_importee: "2026-03-01".into(),
            }]
        );
    }

    #[test]
    fn analyser_formation_couple_sans_date_en_base_aucun_conflit() {
        let dst = base_travailleur_5();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert!(conflits.is_empty());
    }

    #[test]
    fn analyser_formation_travailleur_autre_personne_aucun_conflit() {
        let dst = base_formation_5_1();
        let mut fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);
        fichier.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Martin", "prenom": "Paul"})];

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert!(conflits.is_empty());
    }

    #[test]
    fn par_id_id_en_double_premiere_ligne_gagne_lignes_sans_id_ignorees() {
        let lignes = vec![json!({"id": 5, "nom": "A"}), json!({"nom": "sans id"}), json!({"id": 5, "nom": "B"}), json!({"id": "7"})];

        let index = par_id(&lignes);

        assert_eq!(index.len(), 1);
        assert_eq!(index[&5]["nom"], "A");
    }

    #[test]
    fn analyser_formation_travailleur_et_appareil_en_double_dans_le_fichier_premiere_ligne_gagne() {
        let dst = base_formation_5_1();
        let mut fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);
        fichier.travailleurs.push(json!({"id": 5, "etablissement_id": 1, "nom": "Martin", "prenom": "Paul"}));
        let premier_appareil = fichier.appareils[0].clone();
        fichier.appareils.push(json!({"id": 1, "etablissement_id": premier_appareil["etablissement_id"], "designation": "Autre"}));

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].travailleur, "Jean Dupont");
        assert_eq!(conflits[0].appareil, "App");
    }

    #[test]
    fn analyser_formation_premiere_date_valide_du_couple_retenue() {
        let dst = base_formation_5_1();
        let fichier = fichier_formations(
            &dst,
            vec![
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2027-01-01"}),
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "pas une date"}),
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"}),
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-04-01"}),
            ],
        );

        let conflits = crate::commands::formation::analyser(&dst, &fichier, AUJ_FORMATION).unwrap();

        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].date_importee, "2026-03-01");
    }

    #[test]
    fn importer_payload_formation_en_conflit_date_du_poste_gardee() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);
        let choix = crate::commands::formation::ChoixFormations {
            formations_importees: vec![],
            formations_vues: vec![crate::commands::formation::FormationVue {
                cle: "formation:5:1".into(),
                date_actuelle: "2026-01-01".into(),
                date_importee: "2026-03-01".into(),
            }],
        };

        let tx = dst.transaction().unwrap();
        let resultat = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &choix, &crate::commands::controle_qualite::aujourd_hui()).unwrap();
        tx.commit().unwrap();

        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-01-01"));
        assert_eq!(resultat.formations_added, 0);
        assert_eq!(resultat.formations_remplacees, 0);
    }

    #[test]
    fn importer_payload_formation_en_conflit_choisie_remplace_la_date() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);
        let choix = crate::commands::formation::ChoixFormations {
            formations_importees: vec!["formation:5:1".into()],
            formations_vues: vec![crate::commands::formation::FormationVue {
                cle: "formation:5:1".into(),
                date_actuelle: "2026-01-01".into(),
                date_importee: "2026-03-01".into(),
            }],
        };

        let tx = dst.transaction().unwrap();
        let resultat = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &choix, &crate::commands::controle_qualite::aujourd_hui()).unwrap();
        tx.commit().unwrap();

        assert_eq!(resultat.formations_remplacees, 1);
        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-03-01"));
    }

    #[test]
    fn importer_payload_formation_choix_perime_refuse_sans_modification() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);
        let choix = crate::commands::formation::ChoixFormations {
            formations_importees: vec!["formation:5:1".into()],
            formations_vues: vec![crate::commands::formation::FormationVue {
                cle: "formation:5:1".into(),
                date_actuelle: "2025-12-01".into(),
                date_importee: "2026-03-01".into(),
            }],
        };

        let tx = dst.transaction().unwrap();
        let erreur = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &choix, &crate::commands::controle_qualite::aujourd_hui()).unwrap_err();
        drop(tx);

        assert_eq!(erreur, crate::commands::formation::FORMATIONS_MODIFIEES);
        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-01-01"));
    }

    #[test]
    fn importer_payload_formation_conflit_non_vu_a_l_analyse_refuse_sans_modification() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);

        let tx = dst.transaction().unwrap();
        let erreur = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &Default::default(), &crate::commands::controle_qualite::aujourd_hui()).unwrap_err();
        drop(tx);

        assert_eq!(erreur, crate::commands::formation::FORMATIONS_MODIFIEES);
        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-01-01"));
    }

    #[test]
    fn importer_payload_formation_future_ou_doublon_non_importee() {
        let mut dst = base_travailleur_5();
        let fichier = fichier_formations(
            &dst,
            vec![
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2999-01-01"}),
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"}),
                json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-04-01"}),
            ],
        );

        let resultat = importer_tout(&mut dst, &fichier);

        assert_eq!(resultat.formations_non_importees, 2);
        assert_eq!(resultat.formations_added, 1);
        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-03-01"));
    }

    #[test]
    fn importer_payload_formation_absente_ajoutee_sans_creer_d_affectation() {
        let mut dst = base_travailleur_5();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-01"})]);

        let resultat = importer_tout(&mut dst, &fichier);

        assert_eq!(resultat.formations_added, 1);
        assert_eq!(compter(&dst, "formation_appareil"), 1);
        assert_eq!(compter(&dst, "travailleur_appareil"), 0);
    }


    // ── Revue données du lot G, cycle 1 : choix vérifiés même sans valeur choisie (H13),
    // jour de référence de l'analyse, format v3 ──

    /// Choix « tout garder » tels que l'étape des conflits les envoie : différences vues, rien choisi.
    fn evaluations_gardees(conflits: &[crate::commands::evaluation::ConflitEvaluation]) -> crate::commands::evaluation::ChoixEvaluations {
        crate::commands::evaluation::ChoixEvaluations {
            evaluations_importees: vec![],
            evaluations_vues: conflits
                .iter()
                .map(|c| crate::commands::evaluation::EvaluationVue {
                    cle: c.cle.clone(),
                    empreinte_actuelle: c.empreinte_actuelle.clone(),
                    empreinte_importee: c.empreinte_importee.clone(),
                })
                .collect(),
        }
    }

    fn delais_gardes(conflits: &[crate::commands::import_delais::ConflitDelai]) -> crate::commands::import_delais::ChoixDelais {
        crate::commands::import_delais::ChoixDelais {
            delais_importes: vec![],
            delais_vus: conflits
                .iter()
                .map(|c| crate::commands::import_delais::DelaiVu {
                    cle: c.cle.clone(),
                    valeur_actuelle: c.valeur_actuelle,
                    valeur_importee: c.valeur_importee,
                })
                .collect(),
        }
    }

    /// Évaluation 3 du travailleur 1 au 2026-03-01, toute cotée « A » ; le fichier la cote « E ».
    fn base_et_fichier_evaluation_en_conflit() -> (rusqlite::Connection, ExportPayload) {
        let dst = db_lot_f();
        dst.execute("INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille) VALUES (3, 1, '2026-03-01', 'g')", []).unwrap();
        for (k, i) in crate::commands::evaluation::ITEMS.iter().enumerate() {
            dst.execute(
                "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (3, ?1, ?2, ?3, ?4, 'A')",
                rusqlite::params![i.code, i.section, i.libelle, k as i64 + 1],
            )
            .unwrap();
        }
        let mut payload = payload_lot_f();
        payload.evaluations = vec![json!({"id": 9, "travailleur_id": 1, "date_evaluation": "2026-03-01", "grille": crate::commands::evaluation::GRILLE_CODE, "brouillon": false, "items": grille("E")})];
        (dst, payload)
    }

    #[test]
    fn importer_payload_evaluation_gardee_puis_supprimee_refuse_sans_ecrire() {
        let (mut dst, payload) = base_et_fichier_evaluation_en_conflit();
        let conflits = crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap();
        let gardees = evaluations_gardees(&conflits);
        dst.execute("DELETE FROM evaluation WHERE id = 3", []).unwrap();

        let erreur = importer_avec_choix(&mut dst, &payload, &Default::default(), &gardees).unwrap_err();

        assert_eq!(erreur, crate::commands::evaluation::EVALUATIONS_MODIFIEES);
        assert_eq!(compter(&dst, "evaluation"), 0, "l'évaluation supprimée ne revient pas sans question");
    }

    #[test]
    fn importer_payload_evaluation_gardee_sans_changement_importe_sans_remplacer() {
        let (mut dst, payload) = base_et_fichier_evaluation_en_conflit();
        let conflits = crate::commands::evaluation::analyser(&dst, &payload, "2026-12-05").unwrap();

        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &evaluations_gardees(&conflits)).unwrap();

        assert_eq!((r.evaluations_added, r.evaluations_remplacees), (0, 0));
    }

    #[test]
    fn importer_payload_delai_garde_puis_modifie_refuse_sans_ecrire() {
        let mut dst = db_lot_f();
        let mut payload = payload_lot_f();
        payload.delais_alerte = vec![json!({"item_type": "formation_rp_travailleur", "delai_alerte_mois": 7})];
        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        let gardes = delais_gardes(&conflits);
        dst.execute("UPDATE etablissement_delai_alerte SET delai_alerte_mois = 5 WHERE item_type = 'formation_rp_travailleur'", []).unwrap();

        let erreur = importer_avec_choix(&mut dst, &payload, &gardes, &Default::default()).unwrap_err();

        assert_eq!(erreur, crate::commands::import_delais::DELAIS_MODIFIES);
        assert_eq!(compter(&dst, "travailleur"), 1, "rien d'écrit");
    }

    #[test]
    fn importer_payload_jour_de_l_analyse_date_devenue_passee_aucun_conflit_nouveau() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-02"})]);
        assert!(crate::commands::formation::analyser(&dst, &fichier, "2026-03-01").unwrap().is_empty(), "date future à l'analyse");

        let tx = dst.transaction().unwrap();
        let resultat = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-03-01").unwrap();
        tx.commit().unwrap();

        assert_eq!(resultat.formations_non_importees, 1, "toujours future pour le jour de l'analyse");
        assert_eq!(date_formation_5_1(&dst).as_deref(), Some("2026-01-01"));
    }

    #[test]
    fn importer_payload_jour_suivant_sans_jour_de_l_analyse_conflit_non_vu_refuse() {
        let mut dst = base_formation_5_1();
        let fichier = fichier_formations(&dst, vec![json!({"travailleur_id": 5, "appareil_id": 1, "date_formation": "2026-03-02"})]);

        let tx = dst.transaction().unwrap();
        let erreur = super::importer_payload(&tx, &fichier, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-03-02").unwrap_err();
        drop(tx);

        assert_eq!(erreur, crate::commands::formation::FORMATIONS_MODIFIEES);
    }

    #[test]
    fn jour_reference_absent_aujourd_hui() {
        assert_eq!(jour_reference(None, "2026-12-05"), "2026-12-05");
    }

    #[test]
    fn jour_reference_meme_jour_garde() {
        assert_eq!(jour_reference(Some("2026-12-05"), "2026-12-05"), "2026-12-05");
    }

    #[test]
    fn jour_reference_veille_gardee() {
        assert_eq!(jour_reference(Some("2026-12-04"), "2026-12-05"), "2026-12-04");
    }

    #[test]
    fn jour_reference_veille_changement_d_annee_gardee() {
        assert_eq!(jour_reference(Some("2026-12-31"), "2027-01-01"), "2026-12-31");
    }

    #[test]
    fn jour_reference_futur_aujourd_hui() {
        assert_eq!(jour_reference(Some("2026-12-06"), "2026-12-05"), "2026-12-05");
    }

    #[test]
    fn jour_reference_avant_veille_aujourd_hui() {
        assert_eq!(jour_reference(Some("2026-12-03"), "2026-12-05"), "2026-12-05");
    }

    #[test]
    fn jour_reference_illisible_aujourd_hui() {
        assert_eq!(jour_reference(Some("05/12/2026"), "2026-12-05"), "2026-12-05");
    }

    #[test]
    fn verifier_format_v2_a_v5_acceptes() {
        assert!(verifier_format(2).is_ok());
        assert!(verifier_format(4).is_ok());
        assert_eq!(FORMAT_EXPORT, 5);
        assert!(verifier_format(FORMAT_EXPORT).is_ok());
    }

    #[test]
    fn verifier_format_v1_refuse() {
        assert!(verifier_format(1).unwrap_err().contains("format v1, attendu v2 à v5"));
    }

    #[test]
    fn verifier_format_v6_refuse() {
        assert!(verifier_format(3).is_ok());
        assert!(verifier_format(6).unwrap_err().contains("format v6, attendu v2 à v5"));
    }

    /// Sauvegarde d'une ancienne version (format v2) avec les anciennes compétences par appareil.
    fn ancien_fichier_json(version: u32) -> String {
        json!({
            "version": version,
            "exported_at": "2026-05-18T00:00:00Z",
            "etablissements": [{"id": 1, "denomination": "Etab"}],
            "travailleurs": [],
            "appareils": [],
            "habilitations": [],
            "verifications": [],
            "controles_qualite": [],
            "travailleurs_appareils": [],
            "competences": [{"id": 1, "libelle": "Arceau", "type": "appareil"}],
            "competences_travailleur": [{"travailleur_id": 1, "competence_id": 1, "date_validation": "2025-01-01"}],
            "appareils_competences_ref": [{"appareil_id": 1, "competence_id": 1}]
        })
        .to_string()
    }

    #[test]
    fn lire_fichier_import_ancien_v2_avec_competences_lu_sans_erreur() {
        let (file_b64, code) = encrypt_json(&ancien_fichier_json(2), "TESTCODE12").unwrap();

        let payload = lire_fichier_import(&file_b64, &code).unwrap();

        assert_eq!(payload.etablissements.len(), 1);
        assert!(payload.formations_appareils.is_empty());
    }

    #[test]
    fn lire_fichier_import_format_inconnu_refuse() {
        let (file_b64, code) = encrypt_json(&ancien_fichier_json(6), "TESTCODE12").unwrap();

        assert!(lire_fichier_import(&file_b64, &code).unwrap_err().contains("non compatible"));
    }

    // ── Lot H, revue data-integrity cycle 3 ──────────────────────────────────

    #[test]
    fn ajouter_note_sans_observations_note_seule() {
        assert_eq!(ajouter_note(None, "Note A"), (Some("Note A".to_string()), true));
    }

    #[test]
    fn ajouter_note_deja_presente_observations_inchangees() {
        let (obs, entiere) = ajouter_note(Some("RAS\n\nNote  A"), "Note A");

        assert_eq!((obs.as_deref(), entiere), (Some("RAS\n\nNote  A"), true));
    }

    // Cycle 4 : une note qui ne tient pas n'est jamais tronquée (remplace la troncature du
    // cycle 3 ; limite de longueur et signalement gardés).
    #[test]
    fn ajouter_note_tient_exactement_a_la_limite_ajoutee() {
        let base = "x".repeat(OBSERVATIONS_MAX - 2 - 10);

        let (obs, entiere) = ajouter_note(Some(&base), &"n".repeat(10));

        assert!(entiere);
        assert_eq!(obs.unwrap().chars().count(), OBSERVATIONS_MAX);
    }

    #[test]
    fn ajouter_note_depasse_d_un_caractere_non_ajoutee_et_signalee() {
        let base = "x".repeat(OBSERVATIONS_MAX - 2 - 10);

        let (obs, entiere) = ajouter_note(Some(&base), &"é".repeat(11));

        assert_eq!((obs, entiere), (Some(base), false));
    }

    #[test]
    fn ajouter_note_prefixe_commun_note_differente_ajoutee() {
        let n1 = format!("{NOTE_AUTRE_SAISIE} — Organisme : Apave");
        let n2 = format!("{NOTE_AUTRE_SAISIE} — Organisme : Bureau Veritas");

        let (obs, entiere) = ajouter_note(Some(&format!("RAS

{n1}")), &n2);

        assert!(entiere);
        assert_eq!(obs.unwrap(), format!("RAS

{n1}

{n2}"));
    }

    #[test]
    fn separer_notes_texte_et_deux_types_de_notes_separes() {
        let obs = format!("Fuite
au joint

{NOTE_AUTRE_SAISIE} — Organisme : X

{NOTE_ANCIEN_REALISE_PAR} : M. Martin");

        let (corps, notes) = separer_notes(Some(&obs));

        assert_eq!(corps.as_deref(), Some("Fuite
au joint"));
        assert_eq!(
            notes,
            vec![format!("{NOTE_AUTRE_SAISIE} — Organisme : X"), format!("{NOTE_ANCIEN_REALISE_PAR} : M. Martin")]
        );
    }

    #[test]
    fn note_autre_saisie_sans_note_realise_par_du_fichier() {
        let v = json!({"organisme": "Apave", "observations": format!("RAS

{NOTE_ANCIEN_REALISE_PAR} : M. Martin")});

        let note = note_autre_saisie(&v).unwrap();

        assert_eq!(note, format!("{NOTE_AUTRE_SAISIE} — Organisme : Apave — Observations : RAS"));
    }

    #[test]
    fn note_autre_saisie_sans_les_notes_d_un_import_precedent_sur_une_ligne() {
        let v = json!({"realise_par": "Mme Durand", "observations": "Fuite\nau joint\n\nAutre saisie de cette vérification (import d'une sauvegarde) — Réalisé par : M. Martin"});

        let note = note_autre_saisie(&v).unwrap();

        assert_eq!(note, "Autre saisie de cette vérification (import d'une sauvegarde) — Réalisé par : Mme Durand — Observations : Fuite au joint");
    }

    /// Sauvegarde d'un poste réduite à ses vérifications (comme `data_export_encrypted`).
    fn payload_du_poste(conn: &rusqlite::Connection) -> ExportPayload {
        let verifications = conn
            .prepare("SELECT id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at FROM verification_technique ORDER BY id")
            .unwrap()
            .query_map([], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "appareil_id": r.get::<_, i64>(1)?, "type_": r.get::<_, String>(2)?, "date_realisation": r.get::<_, String>(3)?,
                    "realise_par": r.get::<_, Option<String>>(4)?, "organisme": r.get::<_, Option<String>>(5)?, "observations": r.get::<_, Option<String>>(6)?,
                    "created_at": r.get::<_, String>(7)?}))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        payload_lot_h(verifications)
    }

    #[test]
    fn import_vt_interne_meme_jour_echanges_dans_les_deux_sens_observations_stables() {
        let mut poste_1 = dst_lot_h_vt_interne();
        let mut poste_2 = db_vide();
        poste_2
            .execute_batch(
                "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
                 INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation, utilisation_partagee) VALUES (10, 1, 'Arceau', 'Bloc A', 0);
                 INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, observations, created_at)
                     VALUES (7, 10, 'annuelle_interne', '2026-11-02', 'Mme Durand', 'Fuite au joint', '2026-11-03 09:00:00');",
            )
            .unwrap();
        for _ in 0..2 {
            importer_lot_h(&mut poste_1, &payload_du_poste(&poste_2));
            importer_lot_h(&mut poste_2, &payload_du_poste(&poste_1));
        }
        let (obs_1, obs_2) = (observations_vt(&poste_1, 5), observations_vt(&poste_2, 7));

        importer_lot_h(&mut poste_1, &payload_du_poste(&poste_2));
        importer_lot_h(&mut poste_2, &payload_du_poste(&poste_1));

        assert_eq!(observations_vt(&poste_1, 5), obs_1, "aucune croissance au fil des échanges");
        assert_eq!(observations_vt(&poste_2, 7), obs_2);
        assert_eq!(obs_1.unwrap().matches("Autre saisie").count(), 1);
        assert_eq!(obs_2.unwrap().matches("Autre saisie").count(), 1);
    }

    #[test]
    fn import_vt_reconnue_par_horodatage_textes_contradictoires_ajoutes_une_seule_fois() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE verification_technique SET observations = 'Fuite au joint' WHERE id = 5", []).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "observations": "Joint remplacé, pas de fuite", "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);
        importer_lot_h(&mut dst, &payload);

        let observations = observations_vt(&dst, 5).unwrap();
        assert!(observations.starts_with("Fuite au joint"), "texte de ce poste gardé : {observations}");
        assert_eq!(observations.matches("Joint remplacé, pas de fuite").count(), 1, "{observations}");
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn import_vt_interne_meme_jour_note_bornee_a_la_longueur_maximale() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&"x".repeat(1900)]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "observations": "o".repeat(300), "created_at": "2026-11-03 09:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        // Cycle 4 : note non ajoutée (jamais tronquée), vérification signalée.
        assert_eq!(observations_vt(&dst, 5).unwrap(), "x".repeat(1900));
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    fn journal_creation(conn: &rusqlite::Connection, entite: &str) -> Vec<i64> {
        conn.prepare("SELECT entite_id FROM journal_acces WHERE operation = 'CREATION' AND entite = ?1 ORDER BY entite_id")
            .unwrap()
            .query_map([entite], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn import_lignes_creees_tracees_dans_le_journal() {
        let mut dst = db_vide();
        let mut payload = payload_lot_h(vec![json!({"id": 3, "appareil_id": 10, "type_": "triennale_externe", "date_realisation": "2026-01-10", "created_at": "2026-01-10 08:00:00"})]);
        payload.travailleurs = vec![json!({"id": 4, "etablissement_id": 1, "nom": "Durand", "prenom": "Léa"})];
        payload.habilitations = vec![json!({"id": 8, "travailleur_id": 4})];
        payload.controles_qualite = vec![json!({"id": 20, "appareil_id": 10, "type_": "externe", "date_realisation": "2026-01-15", "date_echeance": "2026-01-15", "statut": "realise"})];

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!((r.travailleurs_added, r.appareils_added, r.habilitations_added, r.verifications_added), (1, 1, 1, 1));
        assert_eq!(journal_creation(&dst, "travailleur"), vec![4]);
        assert_eq!(journal_creation(&dst, "appareil"), vec![10]);
        assert_eq!(journal_creation(&dst, "habilitation"), vec![8]);
        assert_eq!(journal_creation(&dst, "verification_technique"), vec![3]);
        assert_eq!(journal_creation(&dst, "controle_qualite").len() as i64, compter(&dst, "controle_qualite"));
        assert!(journal_creation(&dst, "controle_qualite").contains(&20));
    }

    #[test]
    fn import_deux_appareils_meme_designation_dates_non_reprises_listees_chacun() {
        let mut dst = db_vide();
        dst.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation, utilisation_partagee, annee_mise_en_service) VALUES (10, 1, 'Arceau', 'Bloc 1', 0, 2018);
             INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation, utilisation_partagee, annee_mise_en_service) VALUES (11, 1, 'Arceau', 'Bloc 2', 0, 2018);",
        )
        .unwrap();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils = vec![
            json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "lieu_utilisation": "Bloc 1", "utilisation_partagee": 0, "date_mise_en_service": "2019-03-15"}),
            json!({"id": 11, "etablissement_id": 1, "designation": "Arceau", "lieu_utilisation": "Bloc 2", "utilisation_partagee": 0, "date_mise_en_service": "2019-03-15"}),
        ];

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.mises_en_service_non_reprises, vec!["Arceau (Bloc 1)".to_string(), "Arceau (Bloc 2)".to_string()]);
    }

    #[test]
    fn import_date_de_mise_en_service_future_du_fichier_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2099-01-01");

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.mises_en_service_non_reprises, vec!["Arceau (Bloc A)".to_string()]);
        let date: Option<String> = dst.query_row("SELECT date_mise_en_service FROM appareil WHERE id = 10", [], |r| r.get(0)).unwrap();
        assert_eq!(date, None);
    }

    #[test]
    fn import_grille_de_la_vt_devenue_externe_ici_signalee_jamais_ecrite_ailleurs() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE verification_technique SET type = 'triennale_externe' WHERE id = 5", []).unwrap();
        let mut payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "created_at": "2026-11-02 08:00:00"})]);
        payload.grilles_vt_interne = vec![grille_fichier_lot_h(5, "2026-11-02", "M. Martin")];

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.grilles_non_rattachees, vec!["Arceau (Bloc A) — VT interne du 02/11/2026".to_string()]);
        assert_eq!(compter(&dst, "vt_interne_grille"), 0);
    }

    #[test]
    fn import_grille_ancien_realise_par_qui_ne_tient_plus_verification_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&"x".repeat(OBSERVATIONS_MAX - 5)]).unwrap();
        let mut payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "created_at": "2026-11-02 08:00:00"})]);
        payload.grilles_vt_interne = vec![grille_fichier_lot_h(5, "2026-11-02", "Mme Durand")];

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.grilles_vt_interne_added, 1);
        assert_eq!(r.verifications_a_verifier, vec!["Arceau (Bloc A) — vérification annuelle interne — 02/11/2026".to_string()]);
        assert!(observations_vt(&dst, 5).unwrap().chars().count() <= OBSERVATIONS_MAX);
    }

    // ── Lot H, revue data-integrity cycle 4 ──────────────────────────────────

    /// Deux postes partageant la VT 5 (même horodatage), organismes différents.
    fn deux_postes_vt5(organisme_1: &str, organisme_2: &str, observations: &str) -> (rusqlite::Connection, rusqlite::Connection) {
        let poste = |organisme: &str| {
            let c = dst_lot_h_vt_interne();
            c.execute("UPDATE verification_technique SET organisme = ?1, observations = ?2 WHERE id = 5", [organisme, observations]).unwrap();
            c
        };
        (poste(organisme_1), poste(organisme_2))
    }

    #[test]
    fn import_vt_note_retiree_sur_un_poste_ne_revient_pas() {
        let (mut poste_1, mut poste_2) = deux_postes_vt5("Apave", "Socotec", "RAS");
        importer_lot_h(&mut poste_1, &payload_du_poste(&poste_2));
        // Poste 2 aligné sur le poste 1 (organisme corrigé, sans note).
        poste_2.execute("UPDATE verification_technique SET organisme = 'Apave' WHERE id = 5", []).unwrap();

        let r = importer_lot_h(&mut poste_2, &payload_du_poste(&poste_1));

        assert_eq!(observations_vt(&poste_2, 5).as_deref(), Some("RAS"), "note du poste 1 jamais recopiée");
        assert!(r.verifications_a_verifier.is_empty());
    }

    #[test]
    fn import_vt_echanges_a_b_a_b_point_fixe_plus_signalee() {
        let (mut poste_1, mut poste_2) = deux_postes_vt5("Apave", "Socotec", "RAS");
        for _ in 0..2 {
            importer_lot_h(&mut poste_1, &payload_du_poste(&poste_2));
            importer_lot_h(&mut poste_2, &payload_du_poste(&poste_1));
        }
        let (obs_1, obs_2) = (observations_vt(&poste_1, 5), observations_vt(&poste_2, 5));

        let r1 = importer_lot_h(&mut poste_1, &payload_du_poste(&poste_2));
        let r2 = importer_lot_h(&mut poste_2, &payload_du_poste(&poste_1));

        assert_eq!(observations_vt(&poste_1, 5), obs_1);
        assert_eq!(observations_vt(&poste_2, 5), obs_2);
        assert_eq!(obs_1.unwrap(), format!("RAS\n\n{NOTE_AUTRE_SAISIE} — Réalisé par : M. Martin — Organisme : Socotec — Observations : RAS"));
        assert!(r1.verifications_a_verifier.is_empty() && r2.verifications_a_verifier.is_empty());
    }

    #[test]
    fn import_vt_meme_jour_contradictoire_deja_notee_non_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "created_at": "2026-11-03 09:00:00"})]);
        let premier = importer_lot_h(&mut dst, &payload);

        let second = importer_lot_h(&mut dst, &payload);

        assert_eq!(premier.verifications_a_verifier.len(), 1);
        assert!(second.verifications_a_verifier.is_empty());
    }

    #[test]
    fn import_vt_note_qui_ne_tient_pas_signalee_a_chaque_import() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&"x".repeat(1990)]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "created_at": "2026-11-03 09:00:00"})]);
        importer_lot_h(&mut dst, &payload);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.verifications_a_verifier.len(), 1);
        assert_eq!(observations_vt(&dst, 5).unwrap(), "x".repeat(1990));
    }

    #[test]
    fn import_vt_compatible_observations_prolongees_notes_locales_gardees() {
        let mut dst = dst_lot_h_vt_interne();
        let note = format!("{NOTE_AUTRE_SAISIE} — Organisme : Socotec");
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&format!("Fuite\n\n{note}")]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "observations": "Fuite au joint", "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(observations_vt(&dst, 5).unwrap(), format!("Fuite au joint\n\n{note}"));
        assert!(r.verifications_a_verifier.is_empty());
    }

    #[test]
    fn import_mise_en_service_appareil_en_double_dans_le_fichier_un_seul_libelle() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("UPDATE appareil SET annee_mise_en_service = 2018 WHERE id = 10", []).unwrap();
        let mut payload = payload_lot_h(vec![]);
        payload.appareils[0]["date_mise_en_service"] = json!("2019-03-15");
        payload.appareils.push(payload.appareils[0].clone());

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.mises_en_service_non_reprises, vec!["Arceau (Bloc A)".to_string()]);
    }

    #[test]
    fn import_grille_de_vt_non_importee_hors_limites_non_listee_non_rattachee() {
        let mut dst = dst_lot_h_vt_interne();
        let mut verifications = vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "created_at": "2026-11-02 08:00:00"})];
        verifications.extend((0..=MAX_VERIFICATIONS_MEME_JOUR).map(|k| json!({"id": 1000 + k, "appareil_id": 10, "type_": "triennale_externe", "date_realisation": "2026-10-01"})));
        let mut payload = payload_lot_h(verifications);
        payload.grilles_vt_interne = vec![grille_fichier_lot_h(5, "2026-11-02", "Mme Durand")];

        let r = importer_lot_h(&mut dst, &payload);

        assert!(r.grilles_non_rattachees.is_empty(), "{:?}", r.grilles_non_rattachees);
        assert_eq!(compter(&dst, "vt_interne_grille"), 0);
    }

    #[test]
    fn import_affectation_creee_tracee_dans_le_journal() {
        let mut dst = dst_lot_h_vt_interne();
        let mut payload = payload_lot_h(vec![]);
        payload.travailleurs = vec![json!({"id": 4, "etablissement_id": 1, "nom": "Durand", "prenom": "Léa"})];
        payload.travailleurs_appareils = vec![json!({"id": 9, "travailleur_id": 4, "appareil_id": 10})];

        importer_lot_h(&mut dst, &payload);

        assert_eq!(compter(&dst, "travailleur_appareil"), 1);
        assert_eq!(journal_creation(&dst, "travailleur_appareil").len(), 1);
    }


    // ── Lot H, revue data-integrity cycle 5 ──────────────────────────────────

    #[test]
    fn import_vt_nouvelle_ici_notes_d_import_de_l_autre_poste_non_recopiees() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("DELETE FROM verification_technique", []).unwrap();
        let obs = format!("RAS\n\n{NOTE_ANCIEN_REALISE_PAR} : M. Martin\n\n{NOTE_AUTRE_SAISIE} — Organisme : X");
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "Mme Durand", "observations": obs, "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(r.verifications_added, 1);
        assert_eq!(observations_vt(&dst, 5).as_deref(), Some("RAS"), "texte saisi gardé, notes de l'autre poste retirées");
    }

    #[test]
    fn import_vt_nouvelle_ici_seulement_des_notes_observations_vides() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("DELETE FROM verification_technique", []).unwrap();
        let obs = format!("{NOTE_AUTRE_SAISIE} — Organisme : X");
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "observations": obs, "created_at": "2026-11-02 08:00:00"})]);

        importer_lot_h(&mut dst, &payload);

        assert_eq!(observations_vt(&dst, 5), None);
    }

    #[test]
    fn import_vt_nouvelle_ici_texte_saisi_sur_plusieurs_lignes_garde_en_entier() {
        let mut dst = dst_lot_h_vt_interne();
        dst.execute("DELETE FROM verification_technique", []).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "observations": "Ligne 1\nLigne 2", "created_at": "2026-11-02 08:00:00"})]);

        importer_lot_h(&mut dst, &payload);

        assert_eq!(observations_vt(&dst, 5).as_deref(), Some("Ligne 1\nLigne 2"));
    }

    /// Base : « Fuite » suivi d'une note d'import de 300 caractères environ ; fichier :
    /// « Fuite … » prolongé jusqu'à `longueur` caractères.
    fn obs_base_et_fichier_prolonge(longueur: usize) -> (String, String) {
        let note = format!("{NOTE_AUTRE_SAISIE} — Organisme : {}", "o".repeat(300));
        let fichier = format!("Fuite {}", "y".repeat(longueur - 6));
        (format!("Fuite\n\n{note}"), fichier)
    }

    #[test]
    fn import_vt_reconnue_fusion_qui_depasserait_la_limite_gardee_et_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let (base, fichier) = obs_base_et_fichier_prolonge(1900);
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&base]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "observations": fichier, "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(observations_vt(&dst, 5), Some(base), "observations de ce poste gardées telles quelles");
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn import_vt_meme_jour_fusion_qui_depasserait_la_limite_gardee_et_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let (base, fichier) = obs_base_et_fichier_prolonge(1900);
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&base]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "observations": fichier, "created_at": "2026-11-03 09:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(observations_vt(&dst, 5), Some(base));
        assert_eq!(compter(&dst, "verification_technique"), 1);
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn import_vt_reconnue_fusion_qui_tient_exactement_completee_non_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        // Texte du fichier + « \n\n » + note de ce poste = OBSERVATIONS_MAX exactement.
        let (base, _) = obs_base_et_fichier_prolonge(10);
        let note_len = base.chars().count() - "Fuite\n\n".chars().count();
        let (_, fichier) = obs_base_et_fichier_prolonge(OBSERVATIONS_MAX - 2 - note_len);
        dst.execute("UPDATE verification_technique SET observations = ?1 WHERE id = 5", [&base]).unwrap();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "observations": fichier.clone(), "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        let obs = observations_vt(&dst, 5).unwrap();
        assert_eq!(obs.chars().count(), OBSERVATIONS_MAX);
        assert!(obs.starts_with(&fichier));
        assert!(r.verifications_a_verifier.is_empty());
    }

    #[test]
    fn importer_payload_verification_future_non_importee() {
        let mut dst = db_avec_appareil();
        let demain = (chrono::Local::now().date_naive() + chrono::Days::new(1)).format("%Y-%m-%d").to_string();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 1, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": demain})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(resultat.lignes_non_importees, 1);
        assert_eq!(compter(&dst, "verification_technique"), 0);
    }

    #[test]
    fn importer_payload_verification_observations_trop_longues_non_importee() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications =
            vec![json!({"id": 1, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-01-01", "observations": "x".repeat(2001)})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(resultat.lignes_non_importees, 1);
    }

    #[test]
    fn importer_payload_verification_valide_textes_normalises() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications =
            vec![json!({"id": 1, "appareil_id": 1, "type_": "triennale_externe", "date_realisation": "2026-01-01", "realise_par": "  Dupont ", "observations": "x".repeat(2000)})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 1);
        let realise_par: Option<String> = dst.query_row("SELECT realise_par FROM verification_technique", [], |r| r.get(0)).unwrap();
        assert_eq!(realise_par.as_deref(), Some("Dupont"));
    }

    // ── Sécurité cycle 2 : textes du fichier bornés comme à la saisie ───────────

    fn vt_fichier(realise_par: &str, organisme: &str, observations: &str) -> serde_json::Value {
        json!({"realise_par": realise_par, "organisme": organisme, "observations": observations})
    }

    #[test]
    fn textes_fichier_saisissables_textes_aux_bornes_vrai() {
        let v = vt_fichier(&"r".repeat(200), &"o".repeat(200), &"x".repeat(OBSERVATIONS_MAX));

        assert!(textes_fichier_saisissables(&v));
    }

    #[test]
    fn textes_fichier_saisissables_realise_par_201_faux() {
        assert!(!textes_fichier_saisissables(&vt_fichier(&"r".repeat(201), "Apave", "RAS")));
    }

    #[test]
    fn textes_fichier_saisissables_organisme_201_faux() {
        assert!(!textes_fichier_saisissables(&vt_fichier("M. Martin", &"o".repeat(201), "RAS")));
    }

    #[test]
    fn textes_fichier_saisissables_observations_2001_faux() {
        assert!(!textes_fichier_saisissables(&vt_fichier("M. Martin", "Apave", &"x".repeat(OBSERVATIONS_MAX + 1))));
    }

    #[test]
    fn textes_fichier_saisissables_caractere_de_controle_faux() {
        assert!(!textes_fichier_saisissables(&vt_fichier("M.\u{1} Martin", "Apave", "RAS")));
    }

    #[test]
    fn textes_fichier_saisissables_notes_import_exclues_vrai() {
        let observations = format!("{}\n\n{NOTE_AUTRE_SAISIE} — Organisme : X", "x".repeat(OBSERVATIONS_MAX));

        assert!(textes_fichier_saisissables(&vt_fichier("M. Martin", "Apave", &observations)));
    }

    #[test]
    fn import_vt_reconnue_par_horodatage_organisme_trop_long_base_gardee_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 5, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "organisme": "o".repeat(201), "created_at": "2026-11-02 08:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "organisme", 5), None);
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn import_vt_interne_meme_jour_caractere_de_controle_base_gardee_signalee() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 7, "appareil_id": 10, "type_": "annuelle_interne", "date_realisation": "2026-11-02", "realise_par": "M. Martin", "organisme": "Apa\u{7}ve", "created_at": "2026-11-03 09:00:00"})]);

        let r = importer_lot_h(&mut dst, &payload);

        assert_eq!(texte_verification(&dst, "organisme", 5), None);
        assert_eq!(r.verifications_a_verifier.len(), 1);
    }

    #[test]
    fn import_vt_nouvelle_date_apres_jour_reference_non_importee() {
        let mut dst = dst_lot_h_vt_interne();
        let payload = payload_lot_h(vec![json!({"id": 8, "appareil_id": 10, "type_": "triennale_externe", "date_realisation": "2026-11-10", "organisme": "Apave", "created_at": "2026-11-10 09:00:00"})]);
        let tx = dst.transaction().unwrap();

        let r = super::importer_payload(&tx, &payload, &[], None, &Default::default(), &Default::default(), &Default::default(), "2026-11-01").unwrap();

        assert_eq!(r.lignes_non_importees, 1);
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM verification_technique", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    /// Revue sécurité 2 : valeurs JSON comptées sans lecture (chaînes et échappements ignorés),
    /// refus au-delà de la borne ; des données réelles en sont loin.
    #[test]
    fn valeurs_json_comptees_et_bornees() {
        // 1 + `{` + `:` + `[` + 2 `,` = 6 (pour 5 valeurs et une clé).
        let json = r#"{"a":[0,1,2]}"#;
        assert!(verifier_valeurs_json_bornees(json, 6).is_ok());
        assert_eq!(verifier_valeurs_json_bornees(json, 5).err().as_deref(), Some(ERREUR_TROP_DE_VALEURS));
        // Ponctuation dans une chaîne, guillemet et barre oblique échappés : non comptés.
        let json = r#"{"a":"x,y:[{\"],\\"}"#;
        assert!(verifier_valeurs_json_bornees(json, 3).is_ok());
        assert!(verifier_valeurs_json_bornees(json, 2).is_err());
        // Données réelles : bien moins d'une valeur pour 8 octets.
        let p = ExportPayload {
            travailleurs: (0..1000)
                .map(|i| json!({"id": i, "etablissement_id": 1, "nom": "Fictif", "prenom": "Zoé", "date_naissance": "1980-01-01",
                    "categorie": "A", "suivi_medical": "SIR", "dosimetrie": true, "notes": null}))
                .collect(),
            ..payload_vide()
        };
        let texte = serde_json::to_string(&p).unwrap();
        assert!(verifier_valeurs_json_bornees(&texte, texte.len() as u64 / 8).is_ok());
        assert!(verifier_valeurs_json(&texte).is_ok());
    }

    #[test]
    fn verifier_exportable_payload_vide_ok() {
        assert!(verifier_exportable(&payload_vide()).is_ok());
    }

    #[test]
    fn verifier_exportable_documents_au_dela_de_max_refuse() {
        let payload = ExportPayload {
            documents: vec![json!({}); crate::commands::import_maintenance::MAX_DOCUMENTS + 1],
            ..payload_vide()
        };

        assert_eq!(verifier_exportable(&payload).unwrap_err(), EXPORT_HORS_BORNES);
    }

    #[test]
    fn verifier_exportable_lignes_au_dela_de_max_refuse() {
        let payload = ExportPayload {
            pannes: vec![json!({}); crate::commands::import_maintenance::MAX_LIGNES + 1],
            ..payload_vide()
        };

        assert_eq!(verifier_exportable(&payload).unwrap_err(), EXPORT_HORS_BORNES);
    }

    // ── Lot T : plusieurs établissements dans la même sauvegarde ─────────────

    fn payload_deux_etablissements(delais: Vec<serde_json::Value>) -> ExportPayload {
        ExportPayload {
            version: FORMAT_EXPORT,
            etablissements: vec![json!({"id": 1, "denomination": "Cabinet"}), json!({"id": 2, "denomination": "Clinique"})],
            travailleurs: vec![
                json!({"id": 1, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"}),
                json!({"id": 2, "etablissement_id": 2, "nom": "Martin", "prenom": "Anne"}),
            ],
            appareils: vec![
                json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "utilisation_partagee": 0}),
                json!({"id": 20, "etablissement_id": 2, "designation": "Scanner", "utilisation_partagee": 0}),
            ],
            travailleurs_appareils: vec![
                json!({"id": 1, "travailleur_id": 1, "appareil_id": 10}),
                json!({"id": 2, "travailleur_id": 2, "appareil_id": 20}),
                // Fichier modifié : lien entre deux établissements, jamais importé.
                json!({"id": 3, "travailleur_id": 1, "appareil_id": 20}),
            ],
            formations_appareils: vec![
                json!({"travailleur_id": 2, "appareil_id": 20, "date_formation": "2026-01-05"}),
                json!({"travailleur_id": 1, "appareil_id": 20, "date_formation": "2026-01-05"}),
            ],
            delais_alerte: delais,
            ..payload_vide()
        }
    }

    fn id_etablissement(conn: &rusqlite::Connection, nom: &str) -> i64 {
        conn.query_row("SELECT id FROM etablissement WHERE denomination = ?1", [nom], |r| r.get(0)).unwrap()
    }

    fn delai_de(conn: &rusqlite::Connection, etab: i64, item: &str) -> Option<i64> {
        use rusqlite::OptionalExtension;
        conn.query_row(
            "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = ?1 AND item_type = ?2",
            rusqlite::params![etab, item],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
    }

    #[test]
    fn import_deux_etablissements_chacun_ses_donnees_et_ses_delais() {
        let mut dst = db_vide();
        let payload = payload_deux_etablissements(vec![
            json!({"etablissement_id": 1, "item_type": "visite_medicale", "delai_alerte_mois": 4}),
            json!({"etablissement_id": 2, "item_type": "visite_medicale", "delai_alerte_mois": 8}),
        ]);

        let r = importer_tout(&mut dst, &payload);

        let (cabinet, clinique) = (id_etablissement(&dst, "Cabinet"), id_etablissement(&dst, "Clinique"));
        let etab_de = |nom: &str| -> i64 {
            dst.query_row("SELECT etablissement_id FROM travailleur WHERE nom = ?1", [nom], |r| r.get(0)).unwrap()
        };
        assert_eq!(etab_de("Dupont"), cabinet);
        assert_eq!(etab_de("Martin"), clinique);
        let app_de = |nom: &str| -> i64 {
            dst.query_row("SELECT etablissement_id FROM appareil WHERE designation = ?1", [nom], |r| r.get(0)).unwrap()
        };
        assert_eq!(app_de("Arceau"), cabinet);
        assert_eq!(app_de("Scanner"), clinique);
        assert_eq!(compter(&dst, "travailleur_appareil"), 2, "lien entre deux établissements ignoré");
        assert_eq!(compter(&dst, "formation_appareil"), 1, "formation entre deux établissements ignorée");
        assert!(r.lignes_non_importees >= 1, "affectation entre deux établissements");
        assert!(r.formations_non_importees >= 1, "formation entre deux établissements");
        assert_eq!(delai_de(&dst, cabinet, "visite_medicale"), Some(4));
        assert_eq!(delai_de(&dst, clinique, "visite_medicale"), Some(8));
        assert_eq!(delai_de(&dst, clinique, "controle_qualite"), Some(2), "absent du fichier : modèle du poste");
        let orphelins: i64 = dst.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(orphelins, 0);
    }

    #[test]
    fn import_ancienne_sauvegarde_v4_delais_globaux_pour_chaque_etablissement() {
        let mut dst = db_vide();
        let mut payload = payload_deux_etablissements(vec![json!({"item_type": "visite_medicale", "delai_alerte_mois": 5})]);
        payload.version = 4;

        importer_tout(&mut dst, &payload);

        assert_eq!(delai_de(&dst, id_etablissement(&dst, "Cabinet"), "visite_medicale"), Some(5));
        assert_eq!(delai_de(&dst, id_etablissement(&dst, "Clinique"), "visite_medicale"), Some(5));
        assert_eq!(compter(&dst, "travailleur"), 2);
    }

    #[test]
    fn import_delais_par_etablissement_conflit_seulement_pour_l_etablissement_qui_differe() {
        let mut dst = db_vide();
        dst.execute_batch("INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet'), (2, 'Clinique');").unwrap();
        crate::db::completer_delais_etablissements(&dst).unwrap();
        let payload = payload_deux_etablissements(vec![
            json!({"etablissement_id": 1, "item_type": "visite_medicale", "delai_alerte_mois": 3}),
            json!({"etablissement_id": 2, "item_type": "visite_medicale", "delai_alerte_mois": 8}),
        ]);

        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();

        assert_eq!(conflits.iter().map(|c| c.cle.as_str()).collect::<Vec<_>>(), ["config:2:visite_medicale"]);
        assert!(conflits[0].libelle.contains("Clinique"));
        let choix = crate::commands::import_delais::ChoixDelais {
            delais_importes: vec!["config:2:visite_medicale".into()],
            delais_vus: vec![crate::commands::import_delais::DelaiVu {
                cle: "config:2:visite_medicale".into(),
                valeur_actuelle: Some(3),
                valeur_importee: Some(8),
            }],
        };
        let tx = dst.transaction().unwrap();
        super::importer_payload(&tx, &fichier_complet(&tx, &payload), &[], None, &choix, &Default::default(), &Default::default(), AUJ_T).unwrap();
        tx.commit().unwrap();
        assert_eq!(delai_de(&dst, 1, "visite_medicale"), Some(3));
        assert_eq!(delai_de(&dst, 2, "visite_medicale"), Some(8));
    }

    #[test]
    fn import_delais_deux_etablissements_du_fichier_sur_le_meme_la_valeur_montree_est_ecrite() {
        // Revue lot T : deux établissements du fichier rattachés au même établissement de la
        // base ; la valeur montrée à l'étape des conflits est celle écrite.
        let mut dst = db_vide();
        dst.execute_batch("INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet'), (2, 'Autre');").unwrap();
        crate::db::completer_delais_etablissements(&dst).unwrap();
        let payload = ExportPayload {
            version: FORMAT_EXPORT,
            etablissements: vec![json!({"id": 5, "denomination": "Cabinet"}), json!({"id": 3, "denomination": "cabinet"})],
            delais_alerte: vec![
                json!({"etablissement_id": 3, "item_type": "visite_medicale", "delai_alerte_mois": 4}),
                json!({"etablissement_id": 5, "item_type": "visite_medicale", "delai_alerte_mois": 8}),
            ],
            ..payload_vide()
        };
        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        assert_eq!(conflits.len(), 1);
        let montree = conflits[0].valeur_importee;
        assert_eq!(montree, Some(8), "premier établissement du fichier");
        let choix = crate::commands::import_delais::ChoixDelais {
            delais_importes: vec![conflits[0].cle.clone()],
            delais_vus: vec![crate::commands::import_delais::DelaiVu {
                cle: conflits[0].cle.clone(),
                valeur_actuelle: conflits[0].valeur_actuelle,
                valeur_importee: montree,
            }],
        };
        let tx = dst.transaction().unwrap();
        super::importer_payload(&tx, &fichier_complet(&tx, &payload), &[], None, &choix, &Default::default(), &Default::default(), AUJ_T).unwrap();
        tx.commit().unwrap();
        assert_eq!(delai_de(&dst, 1, "visite_medicale"), montree);
        assert_eq!(delai_de(&dst, 2, "visite_medicale"), Some(3));
    }

    #[test]
    fn import_plus_de_1000_etablissements_base_comprise_refuse_sans_rien_ecrire() {
        let mut dst = db_vide();
        for i in 1..=MAX_ETABLISSEMENTS as i64 - 1 {
            dst.execute("INSERT INTO etablissement (id, denomination) VALUES (?1, ?2)", rusqlite::params![i, format!("E{i}")]).unwrap();
        }
        let payload = ExportPayload {
            version: FORMAT_EXPORT,
            etablissements: vec![json!({"id": 5000, "denomination": "Nouveau A"}), json!({"id": 5001, "denomination": "Nouveau B"})],
            ..payload_vide()
        };
        let tx = dst.transaction().unwrap();
        let err = super::importer_payload(&tx, &fichier_complet(&tx, &payload), &[], None, &Default::default(), &Default::default(), &Default::default(), AUJ_T).unwrap_err();
        drop(tx);
        assert_eq!(err, TROP_D_ETABLISSEMENTS_APRES_IMPORT);
        let n: i64 = dst.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).unwrap();
        assert_eq!(n, MAX_ETABLISSEMENTS as i64 - 1);
    }

    const AUJ_T: &str = "2026-12-08";

    #[test]
    fn import_fiche_de_meme_id_dans_un_autre_etablissement_jamais_completee() {
        // Revue data lot T : le travailleur 7 et l'appareil 30 du fichier (Cabinet) ont le même
        // id, la même identité et le même n° de série qu'une fiche de la Clinique en base : rien
        // n'est ajouté à la fiche de la Clinique.
        let mut dst = db_vide();
        dst.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet'), (2, 'Clinique');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance) VALUES (7, 2, 'Dupont', 'Jean', '1980-01-01');
             INSERT INTO appareil (id, etablissement_id, designation, numero_serie) VALUES (30, 2, 'Arceau', 'SN-9');",
        )
        .unwrap();
        crate::db::completer_delais_etablissements(&dst).unwrap();
        let payload = ExportPayload {
            version: FORMAT_EXPORT,
            etablissements: vec![json!({"id": 1, "denomination": "Cabinet"})],
            travailleurs: vec![json!({"id": 7, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean", "date_naissance": "1980-01-01"})],
            appareils: vec![json!({"id": 30, "etablissement_id": 1, "designation": "Arceau", "numero_serie": "SN-9", "utilisation_partagee": 0})],
            habilitations: vec![json!({"id": 1, "travailleur_id": 7, "visite_medicale_date": "2026-01-10"})],
            controles_qualite: vec![externe_fichier(30)],
            ..payload_vide()
        };

        let r = importer_tout(&mut dst, &payload);

        assert_eq!(r.travailleurs_non_rattaches, vec!["Jean Dupont".to_string()]);
        assert_eq!(r.appareils_non_rattaches, vec!["Arceau".to_string()]);
        assert_eq!(compter(&dst, "habilitation"), 0);
        assert_eq!(compter(&dst, "controle_qualite"), 0);
        let etab: (i64, i64) = dst
            .query_row(
                "SELECT (SELECT etablissement_id FROM travailleur WHERE id = 7), (SELECT etablissement_id FROM appareil WHERE id = 30)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(etab, (2, 2));
    }

    #[test]
    fn autre_etablissement_seulement_si_les_deux_sont_connus_et_differents() {
        assert!(autre_etablissement(&json!({"etablissement": 1}), &json!({"etablissement": 2})));
        assert!(!autre_etablissement(&json!({"etablissement": 1}), &json!({"etablissement": 1})));
        assert!(!autre_etablissement(&json!({"etablissement": null}), &json!({"etablissement": 2})));
        assert!(!autre_etablissement(&json!({}), &json!({"etablissement": 2})));
    }

    /// Lot V, revue données cycle 1 : des travailleurs importés depuis Excel (fiches et
    /// habilitations) passent sans perte par une sauvegarde au format actuel, restaurée sur un
    /// poste vide.
    #[test]
    fn travailleurs_importes_d_excel_sauvegardes_et_restaures_sans_perte() {
        use crate::commands::import_travailleurs_excel::{analyser_classeur, appliquer, LigneBrute, Valeur, NB_COLONNES};
        let mut poste_1 = db_vide();
        poste_1.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Actif')", []).unwrap();
        let date = |a, m, j| Valeur::Date(chrono::NaiveDate::from_ymd_opt(a, m, j).unwrap());
        let ligne = |numero: u32, cellules: Vec<(usize, Valeur)>| {
            let mut c = vec![Valeur::Vide; NB_COLONNES];
            for (i, v) in cellules {
                c[i] = v;
            }
            LigneBrute { numero, cellules: c }
        };
        let lignes = vec![
            ligne(
                3,
                vec![
                    (0, Valeur::Texte("Dupont".into())),
                    (1, Valeur::Texte("Marie".into())),
                    (2, Valeur::Texte("MERM".into())),
                    (3, date(1985, 3, 15)),
                    (4, Valeur::Entier(285_037_512_345_688)),
                    (7, date(2020, 1, 10)),
                    (12, date(2024, 6, 5)),
                    (17, date(2025, 9, 1)),
                    (18, Valeur::Entier(2)),
                    (22, Valeur::Texte("00123".into())),
                    (23, Valeur::Texte("B".into())),
                    (25, Valeur::Entier(987_654_321)),
                ],
            ),
            ligne(4, vec![(0, Valeur::Texte("Sans".into())), (1, Valeur::Texte("Dates".into()))]),
        ];
        let jour = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        let (apercu, attente) = analyser_classeur(&poste_1, 1, lignes, jour).unwrap();
        assert_eq!(apercu.a_importer, 2, "{:?}", apercu.lignes);
        assert_eq!(appliquer(&mut poste_1, &attente, 1, 2).unwrap(), 2);

        let payload = ExportPayload {
            version: FORMAT_EXPORT,
            exported_at: "2026-12-08T10:00:00Z".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "Actif"})],
            travailleurs: exporter_travailleurs(&poste_1).unwrap(),
            habilitations: exporter_habilitations(&poste_1).unwrap(),
            ..Default::default()
        };
        let relu: ExportPayload = serde_json::from_str(&serde_json::to_string(&payload).unwrap()).unwrap();
        let mut poste_2 = db_vide();
        poste_2.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Actif')", []).unwrap();
        let tx = poste_2.transaction().unwrap();
        importer_payload(&tx, &relu).unwrap();
        tx.commit().unwrap();

        assert_eq!(exporter_travailleurs(&poste_2).unwrap(), payload.travailleurs);
        let sans_id = |v: Vec<serde_json::Value>| -> Vec<serde_json::Value> {
            v.into_iter()
                .map(|mut h| {
                    h.as_object_mut().unwrap().remove("id");
                    h
                })
                .collect()
        };
        assert_eq!(sans_id(exporter_habilitations(&poste_2).unwrap()), sans_id(payload.habilitations.clone()));
        assert_eq!(payload.habilitations.len(), 1);
        assert_eq!(payload.habilitations[0]["visite_medicale_duree_mois"], json!(24));
        assert_eq!(payload.travailleurs.iter().filter(|t| t["numero_suivi_medical"] == json!("00123")).count(), 1);
    }
}

/// Lot W6 : import de la sauvegarde de démonstration écrite par la 1.9.0 (macOS).
#[cfg(test)]
#[path = "export_import_fixture_v1_9_0_tests.rs"]
mod fixture_v1_9_0_tests;
