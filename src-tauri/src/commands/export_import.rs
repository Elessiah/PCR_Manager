use crate::auth_totp;
use crate::db::DbState;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use crate::commands::controle_qualite::{date_trim, non_realise};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use aes_gcm::aead::{Aead, KeyInit};
use argon2::Argon2;
use base64::{engine::general_purpose, Engine};
use flate2::Compression;
use flate2::write::GzEncoder;
use flate2::read::GzDecoder;
use rand::{RngCore, TryRngCore};
use rand::rngs::OsRng;
use std::fs;
use std::io::{Read, Write};

/// Désignation de l'appareil `a` dans les libellés « à vérifier », suivie de son n° de série
/// (sinon de son lieu d'utilisation) pour distinguer deux appareils de même désignation.
macro_rules! libelle_appareil {
    () => {
        "COALESCE(NULLIF(TRIM(a.designation), ''), '(sans désignation)') || COALESCE(' (n° ' || NULLIF(TRIM(a.numero_serie), '') || ')', ' (' || NULLIF(TRIM(a.lieu_utilisation), '') || ')', '')"
    };
}

const MAGIC: &[u8] = b"PCREXP01";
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
    pub competences: Vec<serde_json::Value>,
    pub habilitations: Vec<serde_json::Value>,
    pub verifications: Vec<serde_json::Value>,
    pub controles_qualite: Vec<serde_json::Value>,
    pub competences_travailleur: Vec<serde_json::Value>,
    pub travailleurs_appareils: Vec<serde_json::Value>,
    pub appareils_competences_ref: Vec<serde_json::Value>,
    /// Évaluations des compétences (lot F) avec leurs items. Absentes d'une sauvegarde
    /// antérieure : aucune évaluation importée.
    #[serde(default)]
    pub evaluations: Vec<serde_json::Value>,
    /// Délais d'alerte par défaut (`habilitation_config`, H11). Absents d'une sauvegarde
    /// antérieure : les délais de ce poste sont gardés.
    #[serde(default)]
    pub delais_alerte: Vec<serde_json::Value>,
    /// Validations des anciennes compétences générales (supprimées au lot F) : lues seulement
    /// pour reconnaître une compétence générale d'un très ancien export (sans
    /// `propre_appareil`), qui n'est alors pas importée. Jamais exportées.
    #[serde(default, skip_serializing)]
    pub competences_travailleur_general: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct ImportResultExtended {
    pub travailleurs_added: usize,
    pub appareils_added: usize,
    pub competences_added: usize,
    pub habilitations_added: usize,
    /// Habilitations déjà en base complétées par le fichier (date manquante ou plus récente).
    pub habilitations_mises_a_jour: usize,
    pub etablissements_added: usize,
    /// Champs d'un établissement existant complétés ou remplacés (choix de l'utilisateur).
    pub etablissement_champs_modifies: usize,
    pub verifications_added: usize,
    pub controles_added: usize,
    /// Compétences d'un ancien export importées sans type connu (à vérifier dans la page Compétences).
    pub competences_type_a_verifier: usize,
    /// Validations de compétences dont la péremption du fichier a été recalculée avec la durée de
    /// validité de ce poste (compétence de durée différente sur les deux postes).
    pub peremptions_recalculees: usize,
    /// Désignations des appareils du fichier dont l'id est pris en base par un autre appareil
    /// (ou refusés) : leurs lignes liées ne sont pas importées.
    pub appareils_non_rattaches: Vec<String>,
    /// Contrôles qualité, vérifications, compétences et affectations de ces appareils, non importés.
    pub lignes_non_importees: usize,
    /// Contrôles externes planifiés laissés en base à côté d'un contrôle externe réalisé
    /// importé pour le même appareil et la même échéance (« désignation — JJ/MM/AAAA ») :
    /// doublon probable, à supprimer depuis la fiche de l'appareil.
    pub externes_planifies_en_double: Vec<String>,
    /// Contrôles qualité de la base dont la réalisation contenue dans le fichier n'a pas pu
    /// être reportée (date absente, future ou incohérente avec le cycle) : « désignation —
    /// type — JJ/MM/AAAA (échéance) », à vérifier depuis la fiche de l'appareil.
    pub controles_a_verifier: Vec<String>,
    /// Vérifications de la base reconnues par leur horodatage de création mais dont la date
    /// ou les textes ont été modifiés sur l'autre poste (contradictoires) : la base est gardée
    /// telle quelle, « désignation — type — JJ/MM/AAAA », à vérifier depuis la fiche de
    /// l'appareil.
    pub verifications_a_verifier: Vec<String>,
    /// Travailleurs du fichier dont le numéro est pris en base par une autre personne (nom,
    /// prénom ou date de naissance différents), ou refusés : « Prénom Nom ».
    pub travailleurs_non_rattaches: Vec<String>,
    /// Habilitations, compétences et affectations de ces travailleurs, non importées.
    pub lignes_travailleurs_non_importees: usize,
    /// Lignes liées à un travailleur, un appareil ou une compétence absent de la liste du
    /// fichier (fichier partiel ou modifié), ou à une compétence refusée : non importées.
    pub lignes_orphelines: usize,
    /// Appareils du fichier dont les contrôles qualité ou les vérifications dépassent les
    /// limites d'un export réel (`verifier_bornes`) : ces contrôles ou vérifications ne sont
    /// pas importés, le reste du fichier l'est.
    pub appareils_hors_limites: Vec<String>,
    /// Travailleurs dont une date d'habilitation ou de compétence du fichier (invalide, dans
    /// le futur pour une mise à jour, ou incohérente) n'a pas été reprise : « Prénom Nom ».
    pub dates_non_reprises: Vec<String>,
    /// Travailleurs dont un numéro de dosimétrie du fichier (invalide : plus de 50 caractères ou
    /// caractère de contrôle ; ou différent de celui déjà saisi ici, jamais remplacé) n'a pas
    /// été repris : « Prénom Nom ».
    pub numeros_dosimetrie_non_repris: Vec<String>,
    /// Évaluations des compétences ajoutées (clé : travailleur et date ; une évaluation
    /// identique déjà présente est ignorée).
    pub evaluations_added: usize,
    /// Évaluations de ce poste remplacées par la version du fichier (choisie à l'étape des conflits).
    pub evaluations_remplacees: usize,
    /// Évaluations du fichier invalides (date, grille ou cotations) : non importées.
    pub evaluations_non_importees: usize,
    /// Délais d'alerte repris du fichier (absents de ce poste, ou choisis à l'étape des conflits).
    pub delais_modifies: usize,
}

#[derive(Debug, Serialize)]
pub struct ExportEncryptedResult {
    pub code: String,
    pub file_b64: String,
}

// ────────────────────────────────────────────────────────────────────────────
// Export chiffré (v2 complet)
// ────────────────────────────────────────────────────────────────────────────

fn generate_short_code() -> String {
    let mut code = [0u8; 10];
    OsRng.unwrap_err().fill_bytes(&mut code);
    code.iter()
        .map(|&b| CODE_ALPHABET[(b as usize) % CODE_ALPHABET.len()] as char)
        .collect::<String>()
}

fn format_short_code(code: &str) -> String {
    let code_upper = code.to_uppercase();
    let code_clean: String = code_upper.chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if code_clean.len() >= 10 {
        format!("{}-{}", &code_clean[..5], &code_clean[5..10])
    } else {
        code_clean
    }
}

#[cfg(test)]
fn encrypt_payload(payload: &ExportPayload, code: &str) -> Result<(String, String), String> {
    let json_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
    let plaintext = encoder.finish().map_err(|e| e.to_string())?;

    let code_upper = code.to_uppercase();
    let code_clean: String = code_upper.chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let code_formatted = format_short_code(&code_clean);

    let mut salt = [0u8; 16];
    OsRng.unwrap_err().fill_bytes(&mut salt);

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code_clean.as_bytes(), &salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    let mut nonce_bytes = [0u8; 12];
    OsRng.unwrap_err().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from(nonce_bytes);
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_ref())
        .map_err(|e| { eprintln!("[export] chiffrement: {}", e); "Erreur interne lors du chiffrement de l'export. Réessayez.".to_string() })?;

    let mut file_bytes = Vec::new();
    file_bytes.extend_from_slice(MAGIC);
    file_bytes.extend_from_slice(&salt);
    file_bytes.extend_from_slice(&nonce_bytes);
    file_bytes.extend_from_slice(&ciphertext);

    let file_b64 = general_purpose::STANDARD.encode(&file_bytes);
    Ok((file_b64, code_formatted))
}

#[cfg(test)]
fn decrypt_payload(file_b64: &str, code: &str) -> Result<ExportPayload, String> {
    let file_bytes = general_purpose::STANDARD
        .decode(file_b64)
        .map_err(|e| { eprintln!("[import] base64: {}", e); "Ce fichier n'est pas un export PCR Manager valide (encodage incorrect). Choisissez le fichier .pcrexp produit par « Exporter les données ».".to_string() })?;

    if file_bytes.len() < 8 || &file_bytes[..8] != MAGIC {
        return Err("Ce fichier n'est pas un export PCR Manager valide. Choisissez le fichier .pcrexp produit par « Exporter les données » (sans l'ouvrir ni le modifier).".to_string());
    }

    if file_bytes.len() < 36 {
        return Err("Le fichier d'export est incomplet (tronqué). Refaites l'export sur le poste d'origine et transférez-le à nouveau.".to_string());
    }

    let salt = &file_bytes[8..24];
    let nonce_bytes = &file_bytes[24..36];
    let ciphertext = &file_bytes[36..];

    let code_upper = code.to_uppercase();
    let code_clean: String = code_upper.chars()
        .filter(|c| c.is_alphanumeric())
        .collect();

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code_clean.as_bytes(), salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    let nonce_arr: [u8; 12] = nonce_bytes.try_into().expect("nonce 12 bytes");
    let nonce = Nonce::from(nonce_arr);
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
    let plaintext = cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| "Code incorrect ou fichier modifié. Vérifiez le code à 10 caractères affiché lors de l'export (format XXXXX-XXXXX, les tirets et la casse sont ignorés) et que le fichier .pcrexp est bien celui correspondant à ce code.".to_string())?;

    let mut decoder = GzDecoder::new(&plaintext[..]);
    let mut json_str = String::new();
    decoder.read_to_string(&mut json_str)
        .map_err(|e| { eprintln!("[import] décompression: {}", e); "Le contenu du fichier d'export est illisible (décompression impossible). Refaites l'export sur le poste d'origine.".to_string() })?;

    let payload: ExportPayload = serde_json::from_str(&json_str)
        .map_err(|e| { eprintln!("[import] JSON: {:?} ligne {} colonne {}", e.classify(), e.line(), e.column()); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    Ok(payload)
}

/// Validations de compétences par appareil exportées : toutes les lignes, y compris celles
/// conservées sans lien `appareil_competence_ref` après le retrait d'un appareil concerné
/// (décision C4) ; l'import les reprend telles quelles.
fn exporter_competences_travailleur(conn: &rusqlite::Connection) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, travailleur_id, appareil_id, competence_ref_id, \
             date_validation, validated, date_peremption FROM competence_travailleur",
        )
        .map_err(|e| e.to_string())?;

    let competences_travailleur: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "travailleur_id": row.get::<_, i64>(1)?,
                "appareil_id": row.get::<_, i64>(2)?,
                "competence_ref_id": row.get::<_, i64>(3)?,
                "date_validation": row.get::<_, Option<String>>(4)?,
                "validated": row.get::<_, i64>(5)?,
                "date_peremption": row.get::<_, Option<String>>(6)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(competences_travailleur)
}

/// Référentiel des compétences exporté : portée (générale ou propre à un appareil), durée
/// de validité et délai d'alerte compris (repris à l'import).
fn exporter_competences(conn: &rusqlite::Connection) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois \
             FROM competence_ref ORDER BY ordre",
        )
        .map_err(|e| e.to_string())?;

    let competences: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "libelle": row.get::<_, String>(1)?,
                "ordre": row.get::<_, i64>(2)?,
                "description": row.get::<_, Option<String>>(3)?,
                "propre_appareil": row.get::<_, i64>(4)?,
                "duree_validite_mois": row.get::<_, Option<i64>>(5)?,
                "duree_alerte_mois": row.get::<_, i64>(6)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(competences)
}

#[tauri::command]
pub async fn data_export_encrypted(
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
) -> Result<ExportEncryptedResult, String> {
    auth_totp::ensure_authenticated(&session)?;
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
    let mut stmt = conn
        .prepare(
            "SELECT id, etablissement_id, nom, prenom, sexe, date_naissance, \
             lieu_naissance, pays_naissance, fonction, date_debut_activite, \
             categorie_reglementaire, numero_adeli_rpps, email, telephone, \
             numero_securite_sociale, numero_porteur_dosimetrie_passive, \
             numero_suivi_medical, created_at, numero_dosimetrie_operationnelle FROM travailleur",
        )
        .map_err(|e| e.to_string())?;

    let travailleurs: Vec<serde_json::Value> = stmt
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
        .map_err(|e| e.to_string())?;

    // Appareils
    let mut stmt = conn
        .prepare(
            "SELECT id, etablissement_id, designation, marque, modele, numero_serie, \
             type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, \
             tension_nominale_kv, intensite_maximale_ma, created_at FROM appareil",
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
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    // Compétences
    let competences = exporter_competences(&conn)?;

    // Habilitations
    let mut stmt = conn
        .prepare(
            "SELECT id, travailleur_id, dosimetrie_passive_date, \
             dosimetrie_operationnelle_date, formation_rp_travailleurs_date, \
             formation_rp_patients_date, visite_medicale_date, \
             visite_medicale_date_peremption, visite_medicale_duree_mois, \
             delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med FROM habilitation",
        )
        .map_err(|e| e.to_string())?;

    let habilitations: Vec<serde_json::Value> = stmt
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
        .map_err(|e| e.to_string())?;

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

    // Compétences travailleur (toutes, y compris celles conservées après le retrait d'un
    // appareil concerné, décision C4)
    let competences_travailleur = exporter_competences_travailleur(&conn)?;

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

    // Appareils compétences ref
    let mut stmt = conn
        .prepare("SELECT id, appareil_id, competence_ref_id FROM appareil_competence_ref")
        .map_err(|e| e.to_string())?;

    let appareils_competences_ref: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "appareil_id": row.get::<_, i64>(1)?,
                "competence_ref_id": row.get::<_, i64>(2)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    let evaluations = crate::commands::evaluation::exporter(&conn).map_err(|e| e.to_string())?;
    let delais_alerte = crate::commands::import_delais::exporter_config(&conn).map_err(|e| e.to_string())?;

    let payload = ExportPayload {
        version: 2,
        exported_at: Utc::now().to_rfc3339(),
        etablissements,
        travailleurs,
        appareils,
        competences,
        habilitations,
        verifications,
        controles_qualite,
        competences_travailleur,
        travailleurs_appareils,
        appareils_competences_ref,
        evaluations,
        delais_alerte,
        competences_travailleur_general: vec![],
    };

    // Sérialiser et compresser
    let json_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
    let plaintext = encoder.finish().map_err(|e| e.to_string())?;

    // Générer code et dériver clé
    let code = generate_short_code();
    let mut salt = [0u8; 16];
    OsRng.unwrap_err().fill_bytes(&mut salt);

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code.as_bytes(), &salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    // Chiffrer
    let mut nonce_bytes = [0u8; 12];
    OsRng.unwrap_err().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from(nonce_bytes);
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_ref())
        .map_err(|e| { eprintln!("[export] chiffrement: {}", e); "Erreur interne lors du chiffrement de l'export. Réessayez.".to_string() })?;

    // Construire fichier
    let mut file_bytes = Vec::new();
    file_bytes.extend_from_slice(MAGIC);
    file_bytes.extend_from_slice(&salt);
    file_bytes.extend_from_slice(&nonce_bytes);
    file_bytes.extend_from_slice(&ciphertext);

    Ok(ExportEncryptedResult {
        code: format_short_code(&code),
        file_b64: general_purpose::STANDARD.encode(&file_bytes),
    })
}

// ────────────────────────────────────────────────────────────────────────────
// Import chiffré v2 uniquement
// ────────────────────────────────────────────────────────────────────────────

pub(crate) const IMPORT_FAIL: &str = "Import interrompu, aucune donnée n'a été modifiée";
pub(crate) const IMPORT_FAIL_DETAIL: &str = "le fichier contient des données incohérentes avec la base actuelle (doublon ou élément lié manquant). Vérifiez que le fichier provient bien d'un export PCR Manager v2 non modifié.";

/// Déchiffre et lit un fichier d'export (sans rien écrire) : utilisé par l'analyse
/// (`data_import_analyser`) puis par l'import lui-même.
pub(crate) fn lire_fichier_import(file_b64: &str, code: &str) -> Result<ExportPayload, String> {
    const MAX_B64: usize = 70 * 1024 * 1024;
    if file_b64.len() > MAX_B64 {
        return Err("Le fichier d'import est trop volumineux (70 Mo maximum). Vérifiez que vous avez choisi le bon fichier .pcrexp.".to_string());
    }
    // Décoder base64
    let file_bytes = general_purpose::STANDARD
        .decode(file_b64)
        .map_err(|e| { eprintln!("[import] base64: {}", e); "Ce fichier n'est pas un export PCR Manager valide (encodage incorrect). Choisissez le fichier .pcrexp produit par « Exporter les données ».".to_string() })?;

    // Vérifier magic
    if file_bytes.len() < 8 || &file_bytes[..8] != MAGIC {
        return Err("Ce fichier n'est pas un export PCR Manager valide. Choisissez le fichier .pcrexp produit par « Exporter les données » (sans l'ouvrir ni le modifier).".to_string());
    }

    if file_bytes.len() < 36 {
        return Err("Le fichier d'export est incomplet (tronqué). Refaites l'export sur le poste d'origine et transférez-le à nouveau.".to_string());
    }

    let salt = &file_bytes[8..24];
    let nonce_bytes = &file_bytes[24..36];
    let ciphertext = &file_bytes[36..];

    // Normaliser et dériver clé
    let code_upper = code.to_uppercase();
    let code_clean: String = code_upper.chars()
        .filter(|c| c.is_alphanumeric())
        .collect();

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code_clean.as_bytes(), salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    // Déchiffrer
    let nonce_arr: [u8; 12] = nonce_bytes.try_into().expect("nonce 12 bytes");
    let nonce = Nonce::from(nonce_arr);
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
    let plaintext = cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| "Code incorrect ou fichier modifié. Vérifiez le code à 10 caractères affiché lors de l'export (format XXXXX-XXXXX, les tirets et la casse sont ignorés) et que le fichier .pcrexp est bien celui correspondant à ce code.".to_string())?;

    // Décompresser (borne anti-zip-bomb: on ne lit jamais plus que la limite + 1 octet)
    const MAX_JSON_DEC: u64 = 50 * 1024 * 1024;
    let mut decoder = GzDecoder::new(&plaintext[..]).take(MAX_JSON_DEC + 1);
    let mut json_str = String::new();
    decoder.read_to_string(&mut json_str)
        .map_err(|e| { eprintln!("[import] décompression: {}", e); "Le contenu du fichier d'export est illisible (décompression impossible). Refaites l'export sur le poste d'origine.".to_string() })?;

    if json_str.len() as u64 > MAX_JSON_DEC {
        return Err("Le contenu du fichier d'export est trop volumineux (plus de 50 Mo une fois décompressé). Import refusé par sécurité.".to_string());
    }

    // Parser JSON
    let payload: ExportPayload = serde_json::from_str(&json_str)
        .map_err(|e| { eprintln!("[import] JSON: {:?} ligne {} colonne {}", e.classify(), e.line(), e.column()); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    if payload.version != 2 {
        return Err(format!("Ce fichier d'export a été produit par une version de PCR Manager non compatible (format v{}, attendu v2). Mettez à jour PCR Manager sur les deux postes puis refaites l'export.", payload.version));
    }
    let mut payload = payload;
    normaliser_dates_fichier(&mut payload);
    Ok(payload)
}

/// Dates d'un fichier d'import écrites dans un ancien format (sauvegarde d'une ancienne
/// version : « 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 ») converties en ISO avant
/// toute analyse ou écriture, comme par la migration 6 (`date_heritee_en_iso`), pour toutes
/// les colonnes de date : appariements, doublons et validations voient la même date que la
/// base. Une valeur illisible ou impossible est laissée telle quelle (traitée comme avant).
/// Compétence désactivée à tort par une ancienne version (péremption à venir écrite dans un
/// ancien format) : revalidée, comme par la migration 6 (`db::convertir_dates_heritees`).
pub(crate) fn normaliser_dates_fichier(payload: &mut ExportPayload) {
    normaliser_dates_fichier_au(payload, &crate::commands::controle_qualite::aujourd_hui());
}

fn normaliser_dates_fichier_au(payload: &mut ExportPayload, aujourd_hui: &str) {
    let listes: [(&mut Vec<serde_json::Value>, &[&str]); 7] = [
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
        (&mut payload.competences_travailleur, &["date_validation", "date_peremption"]),
        (&mut payload.verifications, &["date_realisation"]),
        (&mut payload.controles_qualite, &["date_realisation", "date_echeance"]),
        (&mut payload.evaluations, &["date_evaluation"]),
    ];
    for (lignes, champs) in listes {
        for ligne in lignes.iter_mut().filter_map(|l| l.as_object_mut()) {
            for champ in champs {
                if let Some(v) = ligne.get_mut(*champ)
                    && let Some(iso) = v.as_str().and_then(date_heritee_en_iso)
                {
                    let revalider = *champ == "date_peremption"
                        && v.as_str().is_some_and(|brute| crate::db::desactivee_par_comparaison_texte(brute, &iso, aujourd_hui));
                    *v = serde_json::Value::String(iso);
                    if revalider
                        && ligne.get("validated").and_then(|x| x.as_i64()) == Some(0)
                        && crate::db::validation_atteinte(ligne.get("date_validation").and_then(|x| x.as_str()), aujourd_hui)
                    {
                        ligne.insert("validated".into(), serde_json::json!(1));
                    }
                }
            }
        }
    }
}

#[tauri::command]
pub async fn data_import_encrypted(
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
    file_b64: String,
    code: String,
    choix_etablissement: Option<Vec<crate::commands::import_etablissement::ChoixEtablissement>>,
    // Obligatoire : l'import passe toujours par `data_import_analyser`.
    appariement_vu: Vec<String>,
    // Délais d'alerte retenus à l'étape des conflits (H11) ; absent : délais de ce poste gardés.
    choix_delais: Option<crate::commands::import_delais::ChoixDelais>,
    // Évaluations du fichier retenues à l'étape des conflits ; absent : celles de ce poste gardées.
    choix_evaluations: Option<crate::commands::evaluation::ChoixEvaluations>,
) -> Result<ImportResultExtended, String> {
    auth_totp::ensure_authenticated(&session)?;
    // Base ouverte avant de lire le fichier (déchiffrement, décompression).
    let mut conn = state.get()?;
    let payload = lire_fichier_import(&file_b64, &code)?;

    let tx = conn.transaction().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;

    let resultat = importer_payload(
        &tx,
        &payload,
        choix_etablissement.as_deref().unwrap_or(&[]),
        Some(&appariement_vu),
        &choix_delais.unwrap_or_default(),
        &choix_evaluations.unwrap_or_default(),
    )?;
    tx.commit().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    Ok(resultat)
}

/// Importe le contenu d'un fichier d'export (à appeler dans la transaction d'import).
/// `choix` : champs de l'établissement retenus à l'étape des conflits (`data_import_analyser`).
fn importer_payload(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    choix: &[crate::commands::import_etablissement::ChoixEtablissement],
    appariement_vu: Option<&[String]>,
    choix_delais: &crate::commands::import_delais::ChoixDelais,
    choix_evaluations: &crate::commands::evaluation::ChoixEvaluations,
) -> Result<ImportResultExtended, String> {
    // Bornes vérifiées avant toute écriture (établissements compris).
    let bornes = verifier_bornes(payload)?;
    // Délais d'alerte (H11) et évaluations différents, analysés avant toute écriture comme à
    // l'étape des conflits : une valeur choisie doit avoir été vue telle qu'elle est encore.
    let conflits_delais = crate::commands::import_delais::analyser(tx, payload)?;
    crate::commands::import_delais::verifier_choix(&conflits_delais, choix_delais)?;
    let conflits_evaluations =
        crate::commands::evaluation::analyser(tx, payload, &crate::commands::controle_qualite::aujourd_hui())?;
    crate::commands::evaluation::verifier_choix(&conflits_evaluations, choix_evaluations)?;
    let mut travailleurs_added = 0;
    let mut appareils_added = 0;
    let mut competences_added = 0;
    let mut habilitations_added = 0;
    let mut habilitations_mises_a_jour = 0;
    let mut verifications_added = 0;
    let mut controles_added = 0;

    // Établissements : appariement du fichier à la base (SIRET, puis dénomination ; voir
    // `import_etablissement::apparier_etablissements`), puis, pour un établissement déjà en
    // base, reprise des champs vides et des seuls conflits choisis ; sinon création. Les
    // travailleurs et appareils du fichier sont rattachés à l'établissement correspondant de
    // la base, jamais à un autre établissement qui porterait le même id.
    let bilan_etablissements =
        crate::commands::import_etablissement::importer_etablissements(tx, &payload.etablissements, choix, appariement_vu)?;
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
    // fichier (ancien export) garde son id ; un établissement refusé (donnée invalide) n'en a
    // aucun (la ligne est refusée, comme avant).
    let ids_etablissements_fichier: std::collections::HashSet<i64> =
        payload.etablissements.iter().filter_map(|e| e["id"].as_i64()).collect();
    let etablissement_base = |ligne: &serde_json::Value| {
        let id = ligne["etablissement_id"].as_i64()?;
        if ids_etablissements_fichier.contains(&id) {
            etablissements_base.get(&id).copied()
        } else {
            Some(id)
        }
    };

    // Travailleurs. Travailleur du fichier dont l'id est pris en base par une autre personne
    // (`meme_travailleur`) : ses habilitations, compétences et affectations ne sont pas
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
        if let (true, Some(id)) = (rows > 0, t["id"].as_i64()) {
            travailleurs_rattaches.insert(id);
        }
        if rows > 0 && numeros_dosimetrie.iter().any(Result::is_err) {
            numeros_dosimetrie_non_repris.insert(nom_travailleur_fichier(t));
        }
        if let (0, Some(id)) = (rows, t["id"].as_i64()) {
            let en_base = travailleur_en_base(tx, id)
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            if en_base.is_none_or(|base| !meme_travailleur(t, &base)) {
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
    for a in &payload.appareils {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO appareil \
             (id, etablissement_id, designation, marque, modele, numero_serie, \
              type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, \
              tension_nominale_kv, intensite_maximale_ma, created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,COALESCE(?13, datetime('now')))",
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
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        appareils_added += rows;
        if let (0, Some(id)) = (rows, a["id"].as_i64()) {
            let en_base: Option<serde_json::Value> = tx
                .query_row(
                    "SELECT a.designation, a.marque, a.modele, a.numero_serie, a.etablissement_id, a.lieu_utilisation, a.annee_mise_en_service, a.created_at \
                     FROM appareil a WHERE a.id = ?1",
                    [id],
                    |r| Ok(json!({
                        "designation": r.get::<_, Option<String>>(0)?,
                        "marque": r.get::<_, Option<String>>(1)?,
                        "modele": r.get::<_, Option<String>>(2)?,
                        "numero_serie": r.get::<_, Option<String>>(3)?,
                        "etablissement": r.get::<_, Option<i64>>(4)?,
                        "lieu_utilisation": r.get::<_, Option<String>>(5)?,
                        "annee_mise_en_service": r.get::<_, Option<i64>>(6)?,
                        "created_at": r.get::<_, Option<String>>(7)?,
                    })),
                )
                .map(Some)
                .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
                .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
            // Autre appareil sous cet id, ou appareil du fichier refusé (donnée invalide, aucune
            // ligne sous cet id) : ses lignes liées ne sont rattachées à rien.
            // Établissement du fichier : celui de la base qui lui correspond (SIRET, sinon
            // dénomination), comparé par id.
            let mut fichier = a.clone();
            fichier["etablissement"] = json!(etablissement_base(a));
            if en_base.is_none_or(|base| !meme_appareil(&fichier, &base)) {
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

    // Compétences (référentiel) : `importer_competences` (lot C) rattache chaque compétence du
    // fichier à la base (même id et libellé, sinon même libellé et même type, compétence
    // initiale intacte prenant la définition du fichier, sinon ajoutée sous un nouvel id ;
    // portée et durées reprises, bornées). Les validations et liens ci-dessous suivent
    // `competences.id_en_base`.
    // Le type d'un ancien export se déduit des seules lignes qui seront importées (travailleur
    // et appareil rattachés).
    let lignes_retenues = |lignes: &[serde_json::Value], par_travailleur: bool, par_appareil: bool| -> Vec<serde_json::Value> {
        lignes
            .iter()
            .filter(|l| (!par_travailleur || !travailleur_ignore(l)) && (!par_appareil || !appareil_ignore(l)))
            .cloned()
            .collect()
    };
    // Compétences générales (lot F) : supprimées, remplacées par l'évaluation des compétences ;
    // une compétence générale du fichier n'est pas importée (ses lignes liées non plus).
    // Un très ancien export (sans `propre_appareil`) ne dit pas le type : une compétence dont
    // la validation générale est la plus récente y était générale (règle d'avant le lot F).
    let generales_anciennes = generales_ancien_export(
        &lignes_retenues(&payload.competences_travailleur, true, true),
        &lignes_retenues(&payload.competences_travailleur_general, true, false),
    );
    let competences_appareil: Vec<serde_json::Value> = payload
        .competences
        .iter()
        .filter(|c| match type_fichier(c) {
            Some(t) => t != 0,
            None => !c["id"].as_i64().is_some_and(|id| generales_anciennes.contains(&id)),
        })
        .cloned()
        .collect();
    let competences = importer_competences(
        tx,
        &competences_appareil,
        &lignes_retenues(&payload.competences_travailleur, true, true),
        &lignes_retenues(&payload.appareils_competences_ref, false, true),
    )?;
    competences_added += competences.ajoutees;
    lignes_orphelines += competences.doublons;
    // Compétence de la base d'une ligne du fichier.
    let competence_base = |ligne: &serde_json::Value| competences.id_en_base(ligne["competence_ref_id"].as_i64());
    // Compétence de la liste du fichier refusée (donnée invalide), ou absente de la liste du
    // fichier (fichier partiel ou modifié : cet id peut désigner une autre compétence en base) :
    // ses lignes liées ne sont pas importées.
    let competences_du_fichier: std::collections::HashSet<i64> = competences_appareil.iter().filter_map(|c| c["id"].as_i64()).collect();
    let competence_refusee = |ligne: &serde_json::Value| {
        let id = ligne["competence_ref_id"].as_i64();
        competences.est_ignoree(id) || id.is_some_and(|id| !competences_du_fichier.contains(&id))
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
    let textes_verification = |realise_par: Option<&str>, organisme: Option<&str>, observations: Option<&str>| -> TextesVerification {
        [realise_par, organisme, observations]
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
    let aujourd_hui_verifications = crate::commands::controle_qualite::aujourd_hui();
    // Lignes reconnues par leur horodatage dont la date ou les textes diffèrent : signalées.
    let mut verifications_divergentes = std::collections::BTreeSet::new();
    let cle_horodatage = |v: &serde_json::Value| (v["appareil_id"].as_i64(), horodatage(&v["created_at"]));
    let mut horodatages_fichier: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    for v in payload.verifications.iter().filter(|v| !verification_ignoree(v)) {
        *horodatages_fichier.entry(cle_horodatage(v)).or_default() += 1;
    }
    for (i, v) in payload.verifications.iter().enumerate() {
        let [(id, date, base)] = memes_horodatages_de(i) else { continue };
        if horodatages_fichier.get(&cle_horodatage(v)) == Some(&1) {
            verification_reconnue[i] = Some(*id);
            let type_base: Option<String> =
                tx.query_row("SELECT type FROM verification_technique WHERE id = ?1", [id], |r| r.get(0)).map_err(fail())?;
            if *date != date_fichier(&v["date_realisation"])
                || type_base.as_deref() != v["type_"].as_str()
                || !compatibles(base, &textes_fichier(v))
            {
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
            // Champ vide en base : texte du fichier ; texte du fichier qui prolonge celui de la
            // base (note complétée sur l'autre poste) : texte du fichier ; sinon celui de la base.
            // Textes contradictoires (même horodatage) : ceux de la base, inchangés.
            let (base, date_base): ([Option<String>; 3], Option<String>) = tx
                .query_row(
                    "SELECT realise_par, organisme, observations, date_realisation FROM verification_technique WHERE id = ?1",
                    [id],
                    |r| Ok(([r.get(0)?, r.get(1)?, r.get(2)?], r.get(3)?)),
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
            let date = if valide(&jour_fichier) && (!valide(&jour_base) || jour_fichier < jour_base) { jour_fichier } else { date_base };
            let contradictoires = !compatibles(
                &textes_verification(base[0].as_deref(), base[1].as_deref(), base[2].as_deref()),
                &textes_fichier(v),
            );
            let [realise_par, organisme, observations] = if contradictoires {
                base
            } else {
                [(&base[0], "realise_par"), (&base[1], "organisme"), (&base[2], "observations")].map(|(b, c)| {
                    let fichier = v[c].as_str().map(str::trim).filter(|t| !t.is_empty());
                    // Blancs réduits comme pour l'appariement : un retour à la ligne en base ne
                    // fait pas perdre la suite saisie sur l'autre poste.
                    let blancs = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
                    match (b.as_deref().map(str::trim).filter(|t| !t.is_empty()), fichier) {
                        (Some(b), Some(f)) if blancs(f).chars().count() > blancs(b).chars().count() && suite_de(&blancs(f), &blancs(b)) => {
                            Some(f.to_string())
                        }
                        (None, Some(f)) => Some(f.to_string()),
                        _ => b.clone(),
                    }
                })
            };
            tx.execute(
                "UPDATE verification_technique SET realise_par = ?2, organisme = ?3, observations = ?4, date_realisation = ?5 WHERE id = ?1",
                rusqlite::params![id, realise_par, organisme, observations, date],
            )
            .map_err(fail())?;
            continue;
        }
        let rows = tx.execute(
            "INSERT OR IGNORE INTO verification_technique \
             (id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,COALESCE(?8, datetime('now')))",
            rusqlite::params![
                id_libre(id_pris!("verification_technique"), v["id"].as_i64())?,
                v["appareil_id"].as_i64(),
                v["type_"].as_str(),
                v["date_realisation"].as_str(),
                v["realise_par"].as_str(),
                v["organisme"].as_str(),
                v["observations"].as_str(),
                horodatage(&v["created_at"]),
            ],
        ).map_err(fail())?;
        verifications_added += rows;
    }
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

    // Nouvelle validation de compétence : dates au format AAAA-MM-JJ (future permise, comme la
    // saisie), statut 0 ou 1 (absent ou invalide : non validée) ; une valeur invalide n'est pas
    // reprise (vide, ou non validée), signalée. (date de validation, statut, péremption), invalide.
    let competence_nouvelle = |l: &serde_json::Value| {
        let mut invalide = false;
        let mut date = |v: &serde_json::Value| {
            date_facultative(v).unwrap_or_else(|| {
                invalide = true;
                None
            })
        };
        let validation = date(&l["date_validation"]);
        let peremption = date(&l["date_peremption"]);
        let validated = entier_facultatif(&l["validated"], 0..=1).unwrap_or_else(|| {
            invalide = true;
            None
        });
        ((validation, validated.unwrap_or(0), peremption), invalide)
    };
    // Validation du fichier qui peut remplacer celle de la base : date valide et passée,
    // statut (0 / 1) et péremption valides ou absents.
    let competence_acceptee = |l: &serde_json::Value| match (
        date_valide(&l["date_validation"]),
        entier_facultatif(&l["validated"], 0..=1),
        date_facultative(&l["date_peremption"]),
    ) {
        (Some(validation), Some(validated), Some(peremption)) => Some((validation, validated, peremption)),
        _ => None,
    };
    // Péremption gardée : celle du fichier, sauf pour une compétence rattachée à une compétence
    // de la base de durée de validité différente (`peremption_a_recalculer`) : recalculée depuis
    // la date de validation avec la durée de la base, comme une validation saisie ici. Le statut
    // suit alors la nouvelle péremption (jour local) : validée si elle est absente ou après
    // aujourd'hui, sinon non validée (désactivation à la péremption), même si le fichier portait
    // une validation désactivée à sa propre péremption. (péremption, statut recalculé ou None).
    let aujourd_hui = aujourd_hui_import.as_str();
    let mut peremptions_recalculees = 0usize;
    // Statut écrit sur une validation de la base remplacée par celle du fichier (dates du
    // fichier) : péremption recalculée → le statut qui la suit, sinon celui du fichier ; absent
    // → non validée, comme une nouvelle ligne (jamais le statut de la base sur les dates du
    // fichier). Un statut invalide ne remplace rien (`competence_acceptee`) : la validation de
    // la base est gardée et le travailleur signalé « Date(s) non reprise(s) ».
    let statut_recalcule = |statut_ici: Option<i64>, recalculee: bool, du_fichier: Option<i64>| {
        if recalculee { statut_ici.unwrap_or(0) } else { du_fichier.unwrap_or(0) }
    };
    let peremption_ici = |l: &serde_json::Value, du_fichier: Option<String>| -> (Option<String>, Option<i64>, bool) {
        let validation = date_facultative(&l["date_validation"]).flatten();
        // Une validation invalidée à la main (non validée, sans péremption) le reste.
        // Statut absent, nul ou invalide : non repris (non validée, comme sans recalcul).
        let statut_valide = matches!(entier_facultatif(&l["validated"], 0..=1), Some(Some(_)));
        let a_recalculer = competences.recalcule_peremption(l["competence_ref_id"].as_i64())
            && (l["validated"].as_i64() == Some(1) || du_fichier.is_some());
        match (a_recalculer, validation, competence_base(l)) {
            (true, Some(v), Some(id)) => match crate::commands::competence::calc_date_peremption(tx, id, &v) {
                Ok(p) => {
                    let valide = p.as_deref().is_none_or(|p| p > aujourd_hui);
                    // Statut du fichier invalide (non repris, signalé) : la ligne reste non validée.
                    (p, statut_valide.then_some(i64::from(valide)), true)
                }
                Err(_) => (du_fichier, None, false),
            },
            _ => (du_fichier, None, false),
        }
    };

    // Compétences travailleur (une par travailleur, appareil et compétence) : importée sous
    // son id s'il est libre, sinon sous un nouvel id ; déjà en base : la validation la plus
    // récente des deux postes est gardée.
    for ct in &payload.competences_travailleur {
        if appareil_ignore(ct) {
            if appareil_absent(ct) {
                lignes_orphelines += 1;
            } else {
                lignes_non_importees += 1;
            }
            continue;
        }
        if travailleur_ignore(ct) {
            if travailleur_absent(ct) {
                lignes_orphelines += 1;
            } else {
                lignes_travailleurs_non_importees += 1;
            }
            continue;
        }
        if competence_refusee(ct) {
            lignes_orphelines += 1;
            continue;
        }
        let (nouvelle, invalide) = competence_nouvelle(ct);
        let (peremption_nouvelle, statut_ici, recalculee) = peremption_ici(ct, nouvelle.2.clone());
        let rows = tx.execute(
            "INSERT OR IGNORE INTO competence_travailleur \
             (id, travailleur_id, appareil_id, competence_ref_id, \
              date_validation, validated, date_peremption) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![
                id_libre(id_pris!("competence_travailleur"), ct["id"].as_i64())?,
                ct["travailleur_id"].as_i64(),
                ct["appareil_id"].as_i64(),
                competence_base(ct),
                nouvelle.0,
                statut_ici.unwrap_or(nouvelle.1),
                peremption_nouvelle,
            ],
        ).map_err(fail())?;
        if rows > 0 && invalide {
            dates_non_reprises.insert(nom_travailleur(ct));
        }
        if rows > 0 && recalculee && peremption_nouvelle != nouvelle.2 {
            peremptions_recalculees += 1;
        }
        // Validation plus récente : date valide et passée, statut (0 / 1) et péremption
        // valides ou absents ; sinon la ligne de la base est gardée telle quelle (signalée si
        // sa date diffère).
        let acceptee = competence_acceptee(ct);
        if rows == 0 && acceptee.is_none() {
            let base: Option<String> = tx
                .query_row(
                    "SELECT date_validation FROM competence_travailleur \
                     WHERE travailleur_id IS ?1 AND appareil_id IS ?2 AND competence_ref_id IS ?3",
                    rusqlite::params![ct["travailleur_id"].as_i64(), ct["appareil_id"].as_i64(), competence_base(ct)],
                    |r| r.get(0),
                )
                .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
                .map_err(fail())?;
            if date_fichier(&ct["date_validation"]).is_some_and(|d| Some(d) != crate::commands::controle_qualite::jour_saisi(base.as_deref())) {
                dates_non_reprises.insert(nom_travailleur(ct));
            }
        }
        if rows == 0
            && let Some((validation, validated, peremption)) = acceptee
        {
            let peremption_fichier = peremption.clone();
            let (peremption, statut_ici, recalculee) = peremption_ici(ct, peremption);
            let n = tx.execute(
                "UPDATE competence_travailleur SET date_validation = ?4, validated = ?5, \
                 date_peremption = ?6 WHERE travailleur_id IS ?1 AND appareil_id IS ?2 AND competence_ref_id IS ?3 \
                 AND (NULLIF(TRIM(date_validation), '') IS NULL OR substr(TRIM(date_validation), 1, 10) < ?4)",
                rusqlite::params![
                    ct["travailleur_id"].as_i64(),
                    ct["appareil_id"].as_i64(),
                    competence_base(ct),
                    validation,
                    statut_recalcule(statut_ici, recalculee, validated),
                    peremption,
                ],
            ).map_err(fail())?;
            if n > 0 && recalculee && peremption != peremption_fichier {
                peremptions_recalculees += 1;
            }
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
        tx.execute(
            "INSERT OR IGNORE INTO travailleur_appareil \
             (id, travailleur_id, appareil_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                id_libre(id_pris!("travailleur_appareil"), ta["id"].as_i64())?,
                ta["travailleur_id"].as_i64(),
                ta["appareil_id"].as_i64(),
            ],
        ).map_err(fail())?;
    }

    // Appareils compétences ref (une par appareil et compétence).
    for acr in &payload.appareils_competences_ref {
        if appareil_ignore(acr) {
            if appareil_absent(acr) {
                lignes_orphelines += 1;
            } else {
                lignes_non_importees += 1;
            }
            continue;
        }
        if competence_refusee(acr) {
            lignes_orphelines += 1;
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO appareil_competence_ref \
             (id, appareil_id, competence_ref_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                id_libre(id_pris!("appareil_competence_ref"), acr["id"].as_i64())?,
                acr["appareil_id"].as_i64(),
                competence_base(acr),
            ],
        ).map_err(fail())?;
    }

    // Délais d'alerte (H11) : délais par défaut absents de ce poste ou choisis à l'étape des
    // conflits, délais personnalisés absents de ce poste (après les habilitations).
    let delais_modifies = crate::commands::import_delais::appliquer(tx, payload, &conflits_delais, choix_delais)?;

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
            (e["travailleur_id"].as_i64(), crate::commands::evaluation::evaluation_fichier(e, &aujourd_hui_import))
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

    Ok(ImportResultExtended {
        travailleurs_added,
        appareils_added,
        competences_added,
        habilitations_added,
        habilitations_mises_a_jour,
        etablissements_added: bilan_etablissements.ajoutes,
        etablissement_champs_modifies: bilan_etablissements.champs_modifies,
        verifications_added,
        controles_added,
        competences_type_a_verifier: competences.type_a_verifier,
        peremptions_recalculees,
        appareils_non_rattaches,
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
        evaluations_added,
        evaluations_remplacees,
        evaluations_non_importees,
        delais_modifies,
    })
}

/// Fiche de la base portant cet id, avec les champs comparés par `meme_travailleur`.
fn travailleur_en_base(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<Option<serde_json::Value>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT nom, prenom, date_naissance, created_at, numero_securite_sociale, numero_adeli_rpps, numero_suivi_medical, numero_porteur_dosimetrie_passive FROM travailleur WHERE id = ?1",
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
            }))
        },
    )
    .optional()
}

/// Travailleur du fichier déjà en base sous le même id (même personne, `meme_travailleur`) :
/// ses lignes liées complètent la fiche de la base.
pub(crate) fn travailleur_reconnu_en_base(conn: &rusqlite::Connection, t: &serde_json::Value) -> Result<bool, String> {
    let Some(id) = t["id"].as_i64() else { return Ok(false) };
    let en_base = travailleur_en_base(conn, id).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    Ok(en_base.is_some_and(|base| meme_travailleur(t, &base)))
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
/// habilitations, compétences et affectations ne doivent pas être rattachées à celle de la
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
pub(crate) const TROP_D_ETABLISSEMENTS: &str = "Import refusé : le fichier contient plus de 1000 établissements. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
pub(crate) const MAX_COMPETENCES: usize = 10_000;
pub(crate) const TROP_DE_COMPETENCES: &str = "Import refusé : le fichier contient plus de 10 000 compétences. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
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
        &payload.competences,
        &payload.habilitations,
        &payload.verifications,
        &payload.controles_qualite,
        &payload.competences_travailleur,
        &payload.travailleurs_appareils,
        &payload.appareils_competences_ref,
        &payload.evaluations,
        // Très anciens exports seulement (jamais réexportée) : mêmes bornes que les autres listes.
        &payload.competences_travailleur_general,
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
    // L'application gère un établissement par poste : au-delà, fichier modifié (l'appariement
    // des établissements compare chaque ligne à toutes les autres).
    if payload.etablissements.len() > MAX_ETABLISSEMENTS {
        return Err(TROP_D_ETABLISSEMENTS.to_string());
    }
    // Référentiel des compétences : quelques dizaines en pratique ; au-delà, fichier modifié
    // (temps d'import borné).
    if payload.competences.len() > MAX_COMPETENCES {
        return Err(TROP_DE_COMPETENCES.to_string());
    }
    // Évaluations : quelques-unes par travailleur ; au-delà, fichier modifié (temps borné).
    if payload.evaluations.len() > MAX_EVALUATIONS {
        return Err(TROP_D_EVALUATIONS.to_string());
    }
    // Délais d'alerte : quelques-uns par travailleur ; au-delà, fichier modifié.
    if payload.delais_alerte.len() > MAX_COMPETENCES {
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
fn horodatage(v: &serde_json::Value) -> Option<String> {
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
    ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL));
    let libre = |id: Option<i64>, utilises: &std::collections::HashSet<i64>| id.is_some_and(|i| !utilises.contains(&i));
    // Externes d'abord, puis internes rattachés, puis internes détachés (copies d'un import
    // précédent : l'interne du cycle qu'elles copient est réalisé avant, `copie_detachee`).
    let est_externe = |c: &&serde_json::Value| c["type_"].as_str() == Some("externe");
    let rattache = |c: &&serde_json::Value| !est_externe(c) && !c["controle_externe_id"].is_null();
    let externes_d_abord = controles.iter().filter(est_externe)
        .chain(controles.iter().filter(rattache))
        .chain(controles.iter().filter(|c| !est_externe(c) && !rattache(c)));
    for cq in externes_d_abord {
        let id_fichier = cq["id"].as_i64();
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
        let rows = inserer(cq, id, controle_externe_id)?;
        if rows > 0 {
            let nouvel = conn.last_insert_rowid();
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
    Ok(BilanImportCq { ajoutes: added, externes_planifies_en_double, controles_a_verifier })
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

/// Libellés des 9 compétences créées à l'installation (`schema.sql`), ids 1 à 9, ordre = id.
const COMPETENCES_INITIALES: [&str; 9] = [
    "Mise sous tension de l'appareil",
    "Mise en marche de l'appareil",
    "Enregistrement patient (vérification identité)",
    "Détection patients à risque",
    "Compétence 5",
    "Compétence 6",
    "Compétence 7",
    "Compétence 8",
    "Compétence 9",
];

/// libellé, description, propre_appareil, duree_validite_mois, duree_alerte_mois.
type DefinitionCompetence = (String, Option<String>, i64, Option<i64>, i64);

/// Résultat de l'import des compétences de référence.
#[derive(Debug, Default)]
struct CompetencesImportees {
    /// Compétences créées, ou compétences initiales dont la définition a changé avec le fichier.
    ajoutees: usize,
    /// Compétences d'un ancien export dont le type n'a pu être déduit (propre à l'appareil par
    /// défaut), ou dont les validations du fichier indiquent un autre type que celui de la base.
    type_a_verifier: usize,
    /// id du fichier → id en base, quand la compétence du fichier est une autre ligne de la base
    /// (nouvel id, ou compétence de même libellé sous un autre id).
    renumerotees: std::collections::HashMap<i64, i64>,
    /// ids du fichier des compétences non importées (fichier incomplet) : leurs validations et
    /// liens sont ignorés.
    ignorees: std::collections::HashSet<i64>,
    /// ids du fichier des compétences rattachées à une compétence de la base de durée de
    /// validité différente : la péremption de leurs validations est recalculée avec la durée de
    /// la base (comme une validation saisie sur ce poste).
    peremption_a_recalculer: std::collections::HashSet<i64>,
    /// Lignes du fichier écartées parce qu'une ligne précédente de même id (avec libellé) a été
    /// retenue : comptées « ligne(s) du fichier non importée(s) » (`lignes_orphelines`).
    doublons: usize,
}

impl CompetencesImportees {
    fn id_en_base(&self, id_fichier: Option<i64>) -> Option<i64> {
        id_fichier.map(|id| *self.renumerotees.get(&id).unwrap_or(&id))
    }

    fn est_ignoree(&self, id_fichier: Option<i64>) -> bool {
        id_fichier.is_some_and(|id| self.ignorees.contains(&id))
    }

    fn recalcule_peremption(&self, id_fichier: Option<i64>) -> bool {
        id_fichier.is_some_and(|id| self.peremption_a_recalculer.contains(&id))
    }
}

fn est_libelle_initial(id: i64, libelle: &str) -> bool {
    (1..=9).contains(&id) && COMPETENCES_INITIALES[(id - 1) as usize] == libelle
}

/// Lettres latines accentuées (minuscules) et leur lettre sans signe diacritique : table
/// générée depuis `normalizeLibelle` de la page Compétences (NFD puis `\p{Diacritic}` retirés),
/// pour les blocs latins (U+00C0–U+024F, U+1E00–U+1EFF).
const LETTRES_ACCENTUEES: &str = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿāăąćĉċčďēĕėęěĝğġģĥĩīĭįĵķĺļľńņňōŏőŕŗřśŝşšţťũūŭůűųŵŷźżžơưǎǐǒǔǖǘǚǜǟǡǣǧǩǫǭǯǰǵǹǻǽǿȁȃȅȇȉȋȍȏȑȓȕȗșțȟȧȩȫȭȯȱȳḁḃḅḇḉḋḍḏḑḓḕḗḙḛḝḟḡḣḥḧḩḫḭḯḱḳḵḷḹḻḽḿṁṃṅṇṉṋṍṏṑṓṕṗṙṛṝṟṡṣṥṧṩṫṭṯṱṳṵṷṹṻṽṿẁẃẅẇẉẋẍẏẑẓẕẖẗẘẙẛạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ";
const LETTRES_SANS_ACCENT: &str = "aaaaaaceeeeiiiinooooouuuuyyaaaccccdeeeeegggghiiiijklllnnnooorrrssssttuuuuuuwyzzzouaiouuuuuaaægkooʒjgnaæøaaeeiioorruusthaeooooyabbbcdddddeeeeefghhhhhiikkkllllmmmnnnnoooopprrrrsssssttttuuuuuvvwwwwwxxyzzzhtwyſaaaaaaaaaaaaeeeeeeeeiioooooooooooouuuuuuuyyyy";

static SANS_ACCENT: std::sync::LazyLock<std::collections::HashMap<char, char>> =
    std::sync::LazyLock::new(|| LETTRES_ACCENTUEES.chars().zip(LETTRES_SANS_ACCENT.chars()).collect());

/// Signe diacritique isolé (`\p{Diacritic}` jusqu'à U+036F : accents combinants d'une saisie
/// décomposée, modificateurs et accents ASCII/Latin-1), retiré comme par la page Compétences.
fn est_diacritique(c: char) -> bool {
    matches!(c as u32, 0x5E | 0x60 | 0xA8 | 0xAF | 0xB4 | 0xB7 | 0xB8 | 0x2B0..=0x34E | 0x350..=0x357 | 0x35D..=0x362)
}

/// Libellé comparé : casse, accents et blancs ignorés (blancs internes réduits à un seul, comme
/// au lot A). Accents retirés comme `normalizeLibelle` de la page Compétences pour les lettres
/// latines et les signes isolés jusqu'à U+0362 (saisie décomposée) ; les autres écritures
/// (cyrillique, grec…) gardent leurs accents ici : deux libellés qui n'en diffèrent que par là
/// sont deux compétences à l'import (la page refusera d'enregistrer l'une sans la renommer).
/// Libellé de seuls signes (« · », « ^ »), suffixé ou non par un import (« · (générale) 2 ») :
/// les signes sont gardés, sans quoi il serait vide ou réduit au suffixe, sans racine pour
/// retrouver sa copie au nouvel import.
fn libelle_normalise(libelle: &str) -> String {
    let normaliser = |retirer_signes: bool| sans_accents(libelle, retirer_signes);
    let normalise = normaliser(true);
    let sans_numero = normalise
        .rsplit_once(' ')
        .filter(|(_, n)| n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(normalise.as_str(), |(avant, _)| avant);
    let sans_racine = normalise.is_empty() || ["(generale)", "(propre a l'appareil)"].contains(&sans_numero);
    let avec_signes = if sans_racine { normaliser(false) } else { String::new() };
    if sans_racine && avec_signes != normalise { avec_signes } else { normalise }
}

/// Libellé en minuscules, sans accents (lettres latines), blancs réduits ; `retirer_signes` :
/// sans les signes isolés non plus.
fn sans_accents(libelle: &str, retirer_signes: bool) -> String {
    let sans_accent: String = libelle
        .to_lowercase()
        .chars()
        .filter(|c| !retirer_signes || !est_diacritique(*c))
        .map(|c| *SANS_ACCENT.get(&c).unwrap_or(&c))
        .collect();
    sans_accent.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Libellé comparé comme le contrôle de doublon de la page Compétences (`normalizeLibelle`,
/// signes retirés même d'un libellé de seuls signes) pour les lettres latines : un libellé
/// attribué par l'import n'est pas refusé ensuite comme doublon par la page, sauf s'il ne diffère
/// d'un autre que par les accents d'une autre écriture (grec, cyrillique…, voir `libelle_normalise`).
fn libelle_page(libelle: &str) -> String {
    sans_accents(libelle, true)
}

/// Libellé comparé en gardant les accents (casse et blancs ignorés) : départage deux
/// compétences de la base qui ne diffèrent que par leurs accents.
fn libelle_exact(libelle: &str) -> String {
    libelle.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Suffixe d'une compétence importée dont le libellé est déjà porté par une compétence de
/// l'autre type (la page Compétences refuse deux libellés égaux) ; un nouvel import du même
/// fichier la retrouve sous ce libellé.
fn suffixe_type(propre_appareil: i64) -> &'static str {
    if propre_appareil == 0 { " (générale)" } else { " (propre à l'appareil)" }
}

/// Racine d'un libellé normalisé donné par un import (`LibellesPris::libre`) : sans le suffixe
/// d'un type, suivi ou non d'un numéro (« x (generale) 2 » → « x »). Libellé sans suffixe :
/// lui-même. Une compétence et ses copies suffixées ou numérotées ont la même racine, quel que
/// soit leur type actuel, et ne se multiplient pas d'un import à l'autre ; un numéro sans
/// suffixe (« niveau 2 ») fait partie du libellé.
fn racine_libelle(normalise: &str) -> &str {
    let sans_numero = normalise
        .rsplit_once(' ')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map(|(avant, _)| avant);
    for t in [0, 1] {
        let suffixe = libelle_normalise(suffixe_type(t));
        for l in [Some(normalise), sans_numero].into_iter().flatten() {
            if let Some(r) = l.strip_suffix(format!(" {suffixe}").as_str()).filter(|r| !r.is_empty()) {
                return r;
            }
        }
    }
    normalise
}

/// Libellé sans le suffixe de type ni le numéro donnés par un import (texte d'origine, avant la
/// parenthèse du suffixe) : « X (générale) 2 » → « X ». Le suffixe d'une nouvelle copie remplace
/// celui du fichier au lieu de s'y ajouter (jamais « X (générale) (générale) »).
fn sans_suffixe(libelle: &str) -> &str {
    let normalise = libelle_normalise(libelle);
    let racine = racine_libelle(&normalise);
    if racine == normalise {
        return libelle;
    }
    libelle
        .char_indices()
        .rev()
        .filter(|(_, c)| *c == '(')
        .map(|(i, _)| libelle[..i].trim_end())
        .find(|debut| libelle_normalise(debut) == racine)
        .unwrap_or(libelle)
}

/// Libellés de la base (normalisés, avec leur nombre) : un libellé importé n'en duplique aucun.
#[derive(Default)]
struct LibellesPris {
    pris: std::collections::HashMap<String, usize>,
    /// Libellé suffixé normalisé → premier numéro encore à essayer (la recherche d'un numéro
    /// libre ne repart pas de 1 : temps linéaire même pour 10 000 libellés égaux).
    prochain_numero: std::collections::HashMap<String, u64>,
}

impl LibellesPris {
    fn ajouter(&mut self, libelle: &str) {
        *self.pris.entry(libelle_page(libelle)).or_default() += 1;
    }
    fn retirer(&mut self, libelle: &str) {
        let cle = libelle_page(libelle);
        if let Some(n) = self.pris.get_mut(&cle) {
            *n -= 1;
            if *n == 0 {
                self.pris.remove(&cle);
            }
        }
    }
    fn pris(&self, libelle: &str) -> bool {
        self.pris.contains_key(&libelle_page(libelle))
    }
    /// Libellé libre : celui du fichier, sinon suffixé du type, sinon numéroté.
    fn libre(&mut self, libelle: &str, propre_appareil: i64) -> String {
        if !self.pris(libelle) {
            return libelle.to_string();
        }
        let suffixe = format!("{}{}", sans_suffixe(libelle), suffixe_type(propre_appareil));
        let cle = libelle_page(&suffixe);
        let debut = *self.prochain_numero.get(&cle).unwrap_or(&1);
        let (n, libre) = (debut..)
            .map(|n| (n, if n == 1 { suffixe.clone() } else { format!("{suffixe} {n}") }))
            .find(|(_, l)| !self.pris(l))
            .unwrap_or((debut, suffixe));
        self.prochain_numero.insert(cle, n);
        libre
    }
}

/// `ordre` du fichier retenu : un ordre hors de 1..=ORDRE_MAX (fichier modifié) est traité comme
/// absent (la compétence passe en fin de liste), jamais utilisé dans un calcul.
const ORDRE_MAX: i64 = 1_000_000_000;

fn ordre_fichier(c: &serde_json::Value) -> Option<i64> {
    c["ordre"].as_i64().filter(|o| (1..=ORDRE_MAX).contains(o))
}

/// Base dont un `ordre` est hors de 1..=ORDRE_MAX ou non entier (import d'un fichier modifié
/// fait avant ces bornes) : les compétences sont renumérotées 1..n dans leur ordre actuel, pour
/// que le décalage temporaire de l'import ne déborde jamais (débordement → `ordre` décimal,
/// illisible par `competence_list`). Rien ne change sinon. Deux passes (`ordre` est UNIQUE) :
/// toutes les lignes passent d'abord sur une plage libre (sous 1, sinon au-delà d'ORDRE_MAX).
fn normaliser_ordres_competences(tx: &rusqlite::Connection) -> rusqlite::Result<()> {
    let hors_bornes: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM competence_ref
                       WHERE typeof(ordre) <> 'integer' OR ordre < 1 OR ordre > ?1)",
        [ORDRE_MAX],
        |r| r.get(0),
    )?;
    if !hors_bornes {
        return Ok(());
    }
    let ids: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT id FROM competence_ref ORDER BY ordre, id")?;
        stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let n = ids.len() as i64;
    let occupee = |debut: i64, fin: i64| -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM competence_ref WHERE ordre BETWEEN ?1 AND ?2)",
            [debut, fin],
            |r| r.get(0),
        )
    };
    // Plage libre de n valeurs : sous 1 en descendant, sinon au-delà d'ORDRE_MAX en montant ; à
    // chaque essai la plage passe au-delà d'une valeur prise (au plus n + 1 essais par sens).
    let mut plage: Option<i64> = None;
    let mut fin = 0i64;
    while let Some(debut) = fin.checked_sub(n - 1) {
        if !occupee(debut, fin)? {
            plage = Some(debut);
            break;
        }
        let min: i64 = tx.query_row(
            "SELECT CAST(MIN(ordre) AS INTEGER) FROM competence_ref WHERE ordre BETWEEN ?1 AND ?2",
            [debut, fin],
            |r| r.get(0),
        )?;
        match min.checked_sub(1) {
            Some(f) => fin = f,
            None => break,
        }
    }
    if plage.is_none() {
        let mut debut = ORDRE_MAX + 1;
        while let Some(fin) = debut.checked_add(n - 1) {
            if !occupee(debut, fin)? {
                plage = Some(debut);
                break;
            }
            let max: i64 = tx.query_row(
                "SELECT CAST(MAX(ordre) AS INTEGER) FROM competence_ref WHERE ordre BETWEEN ?1 AND ?2",
                [debut, fin],
                |r| r.get(0),
            )?;
            match max.checked_add(1) {
                Some(d) => debut = d,
                None => break,
            }
        }
    }
    let Some(debut) = plage else {
        // Aucune plage libre (base impossible à atteindre en pratique) : inchangée ; au pire
        // l'import échoue sans rien écrire (transaction annulée), sans plantage.
        return Ok(());
    };
    for (rang, id) in ids.iter().enumerate() {
        tx.execute("UPDATE competence_ref SET ordre = ?2 WHERE id = ?1", [*id, debut + rang as i64])?;
    }
    for (rang, id) in ids.iter().enumerate() {
        tx.execute("UPDATE competence_ref SET ordre = ?2 WHERE id = ?1", [*id, rang as i64 + 1])?;
    }
    Ok(())
}

/// Type d'une compétence d'un fichier sans `propre_appareil`, déduit de ses validations : une
/// validation par appareil → propre (1). Sans validation : propre si un appareil y est lié.
/// `None` quand rien ne permet de le savoir. `avec_liens` faux : seules les validations
/// comptent. (Les compétences générales n'existent plus depuis le lot F.)
fn deduire_type(id: Option<i64>, indices: &IndicesTypes, avec_liens: bool) -> Option<i64> {
    let i = indices.get(&id?)?;
    if i.appareil.is_some() || (avec_liens && i.lien) { Some(1) } else { None }
}

/// Ids des compétences d'un très ancien export (sans `propre_appareil`) qui étaient générales :
/// validées comme générales, sans validation par appareil plus récente (règle d'avant le lot F).
fn generales_ancien_export(
    validations_appareil: &[serde_json::Value],
    validations_generales: &[serde_json::Value],
) -> std::collections::HashSet<i64> {
    let plus_recentes = |lignes: &[serde_json::Value]| {
        let mut m: std::collections::HashMap<i64, Option<String>> = std::collections::HashMap::new();
        for v in lignes {
            if let Some(id) = v["competence_ref_id"].as_i64() {
                let date = v["date_validation"].as_str().map(str::to_string);
                let d = m.entry(id).or_insert(None);
                if date > *d {
                    *d = date;
                }
            }
        }
        m
    };
    let appareil = plus_recentes(validations_appareil);
    plus_recentes(validations_generales)
        .into_iter()
        .filter(|(id, g)| appareil.get(id).is_none_or(|a| g > a))
        .map(|(id, _)| id)
        .collect()
}

/// Par id de compétence du fichier : date de la plus récente validation par appareil
/// (`Some(None)` : validation sans date), et présence d'un lien d'appareil. Calculé une fois pour
/// tout le fichier (temps linéaire, quel que soit le nombre de compétences).
#[derive(Default)]
struct IndiceType {
    appareil: Option<Option<String>>,
    lien: bool,
}

type IndicesTypes = std::collections::HashMap<i64, IndiceType>;

fn indices_types(
    validations_appareil: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> IndicesTypes {
    let mut indices = IndicesTypes::new();
    let garder = |derniere: &mut Option<Option<String>>, v: &serde_json::Value| {
        let date = v["date_validation"].as_str().map(str::to_string);
        if derniere.as_ref().is_none_or(|d| date > *d) {
            *derniere = Some(date);
        }
    };
    for v in validations_appareil {
        if let Some(id) = v["competence_ref_id"].as_i64() {
            garder(&mut indices.entry(id).or_default().appareil, v);
        }
    }
    for l in liens_appareils {
        if let Some(id) = l["competence_ref_id"].as_i64() {
            indices.entry(id).or_default().lien = true;
        }
    }
    indices
}

/// Libellé d'une compétence du fichier, sans les blancs du début et de la fin ; absent ou vide
/// (blancs seuls) : `None`, refusé comme à la saisie (`competence_create`). Plus long que
/// `TEXTE_IMPORT_MAX` ou avec un caractère de contrôle (fichier modifié) : `None` aussi, comme
/// les autres textes importés (`texte_importe`).
fn libelle_fichier(c: &serde_json::Value) -> Option<&str> {
    c["libelle"]
        .as_str()
        .map(str::trim)
        .filter(|l| !l.is_empty() && crate::validators::texte_importe_valide(l))
}

/// Description d'une compétence du fichier : `Some(valeur)` à reprendre (null ou blancs seuls :
/// `Some(None)`) ; absente, non textuelle, plus longue que `TEXTE_IMPORT_MAX` ou avec un
/// caractère de contrôle (fichier modifié) : `None`, traitée comme absente.
fn description_fichier(c: &serde_json::Value) -> Option<Option<String>> {
    match c.get("description")? {
        serde_json::Value::Null => Some(None),
        serde_json::Value::String(d) => match d.trim() {
            "" => Some(None),
            t => crate::validators::texte_importe(t).map(Some),
        },
        _ => None,
    }
}

/// Type d'une compétence du fichier (0 générale, 1 propre à l'appareil) ; absent ou invalide : `None`.
fn type_fichier(c: &serde_json::Value) -> Option<i64> {
    c["propre_appareil"].as_i64().filter(|p| matches!(p, 0 | 1))
}

/// Compétence de la base candidate au rattachement : id, type, libellé normalisé, libellé aux
/// accents près.
type CandidateLibelle = (i64, i64, String, String);

/// Rattachement par libellé des lignes du fichier (rang → id et type en base), décidé pour tout
/// le fichier avant l'import, dans l'ordre `lignes` (par id) : l'ordre du fichier ne change rien.
/// Une compétence de la base n'est rattachée qu'à un seul id du fichier, et un id du fichier qu'à
/// une seule compétence de la base (deux compétences du fichier ne fusionnent jamais). Type du
/// fichier toujours exigé quand il est donné. Tours successifs :
/// 0. même id et même libellé normalisé ; ou même id, compétence de la base suffixée (copie
///    créée par un import de cet id) de même racine, quand aucune compétence de la base ne porte
///    le libellé normalisé du fichier : son historique reste le sien même si l'autre poste a créé
///    depuis un libellé égal à celui de la copie (une compétence de la base non suffixée n'est
///    jamais prise ainsi par une ligne suffixée qui n'a que l'id en commun) ;
/// 1. même libellé normalisé et type déduit ; 2. même racine et type déduit ;
/// 3. même libellé normalisé ; 4. même racine.
///
/// Préférence dans un tour : type déduit, libellé identique aux accents près, même id, plus petit
/// id. Candidates indexées (temps quasi linéaire, même pour 10 000 libellés de même racine).
fn rattacher_par_libelle(
    competences: &[serde_json::Value],
    lignes: &[usize],
    base: &[CandidateLibelle],
    indices: &IndicesTypes,
) -> std::collections::HashMap<usize, (i64, i64)> {
    use std::collections::{BTreeSet, HashMap, HashSet};
    type Index = HashMap<(String, i64), BTreeSet<i64>>;
    let (mut exact, mut normalise, mut racine): (Index, Index, Index) = Default::default();
    let mut par_id: HashMap<i64, &CandidateLibelle> = HashMap::new();
    for cand in base {
        let (j, t, nb, xb) = cand;
        exact.entry((xb.clone(), *t)).or_default().insert(*j);
        normalise.entry((nb.clone(), *t)).or_default().insert(*j);
        racine.entry((racine_libelle(nb).to_string(), *t)).or_default().insert(*j);
        par_id.insert(*j, cand);
    }

    struct Ligne {
        k: usize,
        id: Option<i64>,
        types: Vec<i64>,
        type_deduit: Option<i64>,
        n: String,
        x: String,
        racine: String,
        reserve: bool,
    }
    let lignes: Vec<Ligne> = lignes
        .iter()
        .filter_map(|&k| {
            let c = &competences[k];
            let libelle = libelle_fichier(c)?;
            let id = c["id"].as_i64();
            let type_fichier = type_fichier(c);
            let types = type_fichier.map_or(vec![0, 1], |t| vec![t]);
            let n = libelle_normalise(libelle);
            let racine_n = racine_libelle(&n).to_string();
            // Même id, compétence de la base suffixée (copie créée par un import) de même racine,
            // aucun libellé normalisé égal en base (types admis).
            let reserve = id.and_then(|i| par_id.get(&i)).is_some_and(|(_, t, nb, _)| {
                types.contains(t)
                    && racine_libelle(nb) != nb.as_str()
                    && racine_libelle(nb) == racine_n
                    && types.iter().all(|t| normalise.get(&(n.clone(), *t)).is_none_or(BTreeSet::is_empty))
            });
            Some(Ligne {
                k,
                id,
                type_deduit: type_fichier.or_else(|| deduire_type(id, indices, true)),
                types,
                x: libelle_exact(libelle),
                racine: racine_n,
                n,
                reserve,
            })
        })
        .collect();

    let mut rattachements: HashMap<usize, (i64, i64)> = HashMap::new();
    let mut ids_rattaches: HashSet<i64> = HashSet::new();
    let mut prises: HashSet<i64> = HashSet::new();
    for tour in 0..5 {
        for l in &lignes {
            if rattachements.contains_key(&l.k) || l.id.is_some_and(|i| ids_rattaches.contains(&i)) {
                continue;
            }
            let choisie: Option<(i64, i64)> = if tour == 0 {
                l.id.and_then(|i| par_id.get(&i))
                    .filter(|(j, t, nb, _)| !prises.contains(j) && l.types.contains(t) && (*nb == l.n || l.reserve))
                    .map(|(j, t, _, _)| (*j, *t))
            } else {
                let (index, cle) = if matches!(tour, 1 | 3) { (&normalise, &l.n) } else { (&racine, &l.racine) };
                // Meilleure candidate d'un ensemble : même id si présent, sinon plus petit id.
                let meilleure = |s: Option<&BTreeSet<i64>>| -> Option<i64> {
                    let s = s?;
                    l.id.filter(|i| s.contains(i)).or_else(|| s.first().copied())
                };
                l.types
                    .iter()
                    .filter(|t| !matches!(tour, 1 | 2) || l.type_deduit.is_none_or(|td| td == **t))
                    .filter_map(|&t| {
                        let (j, autre_libelle) = match meilleure(exact.get(&(l.x.clone(), t))) {
                            Some(j) => (j, false),
                            None => (meilleure(index.get(&(cle.clone(), t)))?, true),
                        };
                        Some(((l.type_deduit.is_some_and(|td| td != t), autre_libelle, Some(j) != l.id, j), t))
                    })
                    .min()
                    .map(|((_, _, _, j), t)| (j, t))
            };
            if let Some((j, t)) = choisie {
                let (_, _, nb, xb) = par_id[&j];
                for (index, cle) in [(&mut exact, xb.clone()), (&mut normalise, nb.clone()), (&mut racine, racine_libelle(nb).to_string())] {
                    if let Some(s) = index.get_mut(&(cle, t)) {
                        s.remove(&j);
                    }
                }
                prises.insert(j);
                if let Some(i) = l.id {
                    ids_rattaches.insert(i);
                }
                rattachements.insert(l.k, (j, t));
            }
        }
    }
    rattachements
}

/// Importe les compétences de référence (dans la transaction d'import).
/// - Une compétence de la base qui a le même libellé (et le même type quand le fichier le donne)
///   est réutilisée, quel que soit son id : un nouvel import du même fichier ne crée pas de doublon.
/// - Compétence initiale (ids 1 à 9) intacte et inutilisée dans la base : elle prend la définition
///   du fichier, champ par champ (un champ absent du fichier garde la valeur de la base).
/// - Sinon, id déjà pris par une autre compétence → celle du fichier est créée sous un nouvel id et
///   ses validations et liens la suivent (`id_en_base`, dans `importer_payload`).
/// - Ancien export sans type : voir [`deduire_type`] ; sans indice, propre à l'appareil (défaut du
///   schéma) et comptée dans `type_a_verifier`, comme une compétence réutilisée dont les
///   validations du fichier indiquent l'autre type. Sans durées : sans péremption, alerte 3 mois.
/// - `ordre` déjà pris : la compétence importée passe en fin de liste. Les compétences initiales
///   intactes laissent leur place à l'ordre du fichier et passent après.
/// - Compétence sans libellé (fichier incomplet) : ignorée, avec ses validations et liens.
fn importer_competences(
    tx: &rusqlite::Connection,
    competences: &[serde_json::Value],
    validations_appareil: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> Result<CompetencesImportees, String> {
    use rusqlite::OptionalExtension;
    let err = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let mut res = CompetencesImportees::default();
    let indices = indices_types(validations_appareil, liens_appareils);

    // Tous les libellés de la base : une compétence ajoutée n'en reprend aucun.
    let mut libelles = LibellesPris::default();
    {
        let mut stmt = tx.prepare("SELECT libelle FROM competence_ref").map_err(err())?;
        let lignes = stmt
            .query_map([], |r| r.get::<_, Option<String>>(0))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?;
        lignes.iter().flatten().for_each(|l| libelles.ajouter(l));
    }

    // Compétences initiales intactes (définition de l'installation) et sans aucune donnée liée.
    let intactes: std::collections::HashMap<i64, String> = {
        let mut stmt = tx.prepare(
            "SELECT id, libelle FROM competence_ref c
             WHERE id BETWEEN 1 AND 9 AND ordre = id AND description IS NULL AND propre_appareil = 1
               AND duree_validite_mois IS NULL AND duree_alerte_mois = 3
               AND NOT EXISTS(SELECT 1 FROM competence_travailleur WHERE competence_ref_id = c.id)
               AND NOT EXISTS(SELECT 1 FROM appareil_competence_ref WHERE competence_ref_id = c.id)",
        ).map_err(err())?;
        let lignes = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?;
        lignes.into_iter().filter(|(id, libelle)| est_libelle_initial(*id, libelle)).collect()
    };

    // Compétences de la base avant l'import (hors initiales intactes) : candidates au
    // rattachement par libellé (`rattacher_par_libelle`).
    let mut base: Vec<CandidateLibelle> = Vec::new();
    {
        let mut stmt = tx
            .prepare("SELECT id, libelle, propre_appareil FROM competence_ref ORDER BY id")
            .map_err(err())?;
        let lignes = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?;
        for (id, libelle, type_) in lignes.into_iter().filter(|(id, _, _)| !intactes.contains_key(id)) {
            base.push((id, type_, libelle_normalise(&libelle), libelle_exact(&libelle)));
        }
    }

    // Décalage temporaire de `ordre` (colonne UNIQUE) qui libère la place des compétences initiales
    // intactes : au-delà de tout ordre de la base et du fichier, et de toutes les places de fin de
    // liste que l'import peut attribuer.
    normaliser_ordres_competences(tx).map_err(err())?;
    let decalage: i64 = {
        let max_base: i64 = tx
            .query_row("SELECT COALESCE(MAX(ordre), 0) FROM competence_ref", [], |r| r.get(0))
            .map_err(err())?;
        let max_fichier = competences.iter().filter_map(ordre_fichier).max().unwrap_or(0);
        max_base.max(max_fichier).max(0).saturating_add(competences.len() as i64 + 10)
    };
    for id in intactes.keys() {
        tx.execute("UPDATE competence_ref SET ordre = ordre + ?2 WHERE id = ?1", rusqlite::params![id, decalage])
            .map_err(err())?;
    }

    // Nouveaux ids au-delà de tout id de la base et du fichier : aucune collision possible.
    let max_base: i64 = tx
        .query_row("SELECT COALESCE(MAX(id), 0) FROM competence_ref", [], |r| r.get(0))
        .map_err(err())?;
    let max_fichier = competences.iter().filter_map(|c| c["id"].as_i64()).max().unwrap_or(0);
    let mut prochain_id = max_base.max(max_fichier) + 1;
    // ids du fichier rattachés ou importés : une autre ligne de même id sans libellé (fichier
    // modifié, jusqu'à 50 lignes par id) ne les fait pas ignorer.
    let mut resolues: std::collections::HashSet<i64> = std::collections::HashSet::new();

    // Lignes du fichier triées par id (puis rang) : rattachement, import et libellés attribués ne
    // dépendent pas de l'ordre des lignes. Une seule ligne par id, la première qui a un libellé :
    // le rattachement et l'import décident sur la même ligne.
    let mut lignes: Vec<usize> = (0..competences.len()).collect();
    lignes.sort_by_key(|k| (competences[*k]["id"].as_i64(), *k));
    let mut ids_vus: std::collections::HashSet<i64> = std::collections::HashSet::new();
    lignes.retain(|&k| {
        let id = competences[k]["id"].as_i64();
        if libelle_fichier(&competences[k]).is_none() {
            eprintln!("[import] compétence sans libellé valide ignorée (id {id:?})");
            if let Some(i) = id {
                res.ignorees.insert(i);
            }
            return false;
        }
        let retenue = id.is_none_or(|i| ids_vus.insert(i));
        if !retenue {
            eprintln!("[import] compétence en double ignorée (id {id:?})");
            res.doublons += 1;
        }
        retenue
    });
    let rattachements = rattacher_par_libelle(competences, &lignes, &base, &indices);

    // Libellés des compétences initiales intactes que le fichier redéfinit : libres avant l'import
    // (aucune ne garde un libellé que le fichier donne à une autre, quel que soit l'ordre des ids).
    for &k in &lignes {
        let redefinie = competences[k]["id"].as_i64().and_then(|i| intactes.get(&i));
        if let Some(libelle) = redefinie.filter(|_| !rattachements.contains_key(&k)) {
            libelles.retirer(libelle);
        }
    }

    for &k in &lignes {
        let c = &competences[k];
        let id = c["id"].as_i64();
        let Some(libelle) = libelle_fichier(c) else {
            continue;
        };
        // Valeurs du fichier bornées (lot A) : une valeur invalide est traitée comme absente.
        let type_fichier = type_fichier(c);
        let duree_validite = c["duree_validite_mois"].as_i64().filter(|d| (1..=600).contains(d));
        let duree_validite_reprise = c.get("duree_validite_mois").is_some_and(|v| v.is_null() || duree_validite.is_some());
        let duree_alerte = c["duree_alerte_mois"].as_i64().filter(|d| (0..=120).contains(d));
        let type_deduit = type_fichier.or_else(|| deduire_type(id, &indices, true));
        // Type indiqué par les seules validations (un ancien lien d'appareil d'une compétence
        // devenue générale ne compte pas).
        let type_des_validations = if type_fichier.is_none() {
            deduire_type(id, &indices, false)
        } else {
            None
        };
        let type_inconnu = type_deduit.is_none();
        let ordre = ordre_fichier(c);
        let description = description_fichier(c);

        let en_base: Option<(String, i64)> = match id {
            Some(i) => tx
                .query_row(
                    "SELECT libelle, propre_appareil FROM competence_ref WHERE id = ?1",
                    [i],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err())?,
            None => None,
        };

        let rattachement = rattachements.get(&k).copied();
        if let Some((j, type_base)) = rattachement {
            // Durée de validité différente sur les deux postes : les péremptions du fichier
            // suivent celle de la base (durée absente ou invalide dans le fichier : gardées).
            let duree_base: Option<i64> = tx
                .query_row("SELECT duree_validite_mois FROM competence_ref WHERE id = ?1", [j], |r| r.get(0))
                .map_err(err())?;
            if let Some(i) = id.filter(|_| duree_validite_reprise && duree_validite != duree_base) {
                res.peremption_a_recalculer.insert(i);
            }
            if let Some(i) = id {
                resolues.insert(i);
            }
            if let Some(i) = id.filter(|i| *i != j) {
                res.renumerotees.insert(i, j);
            }
            if type_des_validations.is_some_and(|t| t != type_base) {
                res.type_a_verifier += 1;
            }
            continue;
        }

        let id_insertion = match (id, en_base) {
            (Some(i), Some(_)) if intactes.contains_key(&i) => {
                let lire = |i: i64| -> Result<DefinitionCompetence, String> {
                    tx.query_row(
                        "SELECT libelle, description, propre_appareil, duree_validite_mois, duree_alerte_mois
                         FROM competence_ref WHERE id = ?1",
                        [i],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    ).map_err(err())
                };
                let avant = lire(i)?;
                let libelle = libelles.libre(libelle, type_deduit.unwrap_or(avant.2));
                libelles.ajouter(&libelle);
                let ordre_pris: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM competence_ref WHERE ordre = ?1 AND id <> ?2)",
                    rusqlite::params![ordre, i],
                    |r| r.get(0),
                ).map_err(err())?;
                tx.execute(
                    "UPDATE competence_ref SET libelle = ?2,
                       description = CASE WHEN ?3 THEN ?4 ELSE description END,
                       propre_appareil = COALESCE(?5, propre_appareil),
                       duree_validite_mois = CASE WHEN ?6 THEN ?7 ELSE duree_validite_mois END,
                       duree_alerte_mois = COALESCE(?8, duree_alerte_mois),
                       ordre = CASE WHEN ?9 OR ?10 IS NULL THEN ordre ELSE ?10 END
                     WHERE id = ?1",
                    rusqlite::params![
                        i,
                        libelle,
                        description.is_some(),
                        description.clone().flatten(),
                        type_deduit,
                        duree_validite_reprise,
                        duree_validite,
                        duree_alerte,
                        ordre_pris,
                        ordre,
                    ],
                ).map_err(err())?;
                resolues.insert(i);
                if lire(i)? != avant {
                    res.ajoutees += 1;
                }
                if type_inconnu {
                    res.type_a_verifier += 1;
                }
                continue;
            }
            (Some(i), Some(_)) => {
                let nouvel_id = prochain_id;
                prochain_id += 1;
                res.renumerotees.insert(i, nouvel_id);
                Some(nouvel_id)
            }
            // Sans id : un nouvel id de la même suite (l'auto-incrément pourrait prendre celui
            // réservé à une ligne suivante, alors refusée avec ses validations et liens).
            (None, _) => {
                prochain_id += 1;
                Some(prochain_id - 1)
            }
            (Some(i), None) => Some(i),
        };

        // Libellé déjà porté par une compétence de la base (autre type, ou accents différents) :
        // suffixé, la page Compétences refusant deux libellés égaux.
        let libelle = libelles.libre(libelle, type_deduit.unwrap_or(1));
        let ordre_pris: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM competence_ref WHERE ordre = ?1 AND id IS NOT ?2)",
            rusqlite::params![ordre, id_insertion],
            |r| r.get(0),
        ).map_err(err())?;
        let n = tx.execute(
            "INSERT OR IGNORE INTO competence_ref
             (id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois)
             VALUES (?1, ?2,
                     CASE WHEN ?3 OR ?4 IS NULL
                          THEN (SELECT COALESCE(MAX(CASE WHEN ordre >= ?9 THEN ordre - ?9 ELSE ordre END), 0) + 1
                                FROM competence_ref)
                          ELSE ?4 END,
                     ?5, COALESCE(?6, 1), ?7, COALESCE(?8, 3))",
            rusqlite::params![
                id_insertion,
                libelle,
                ordre_pris,
                ordre,
                description.flatten(),
                type_deduit,
                duree_validite,
                duree_alerte,
                decalage,
            ],
        ).map_err(err())?;
        if n == 0 {
            // Ligne refusée (fichier incomplet) : ses validations et liens ne doivent pas être
            // rattachés à une autre compétence.
            eprintln!("[import] compétence non importée (id {id:?})");
            if let Some(i) = id {
                res.renumerotees.remove(&i);
                res.ignorees.insert(i);
            }
            continue;
        }
        if let Some(i) = id {
            resolues.insert(i);
        }
        libelles.ajouter(&libelle);
        res.ajoutees += n;
        if type_inconnu {
            res.type_a_verifier += 1;
        }
    }

    // Un id importé ou rattaché par une autre de ses lignes garde ses validations et liens.
    res.ignorees.retain(|i| !resolues.contains(i));

    // Les compétences initiales encore décalées reprennent leur place si elle est libre, sinon
    // passent en fin de liste.
    let restantes: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id FROM competence_ref WHERE ordre >= ?1 ORDER BY ordre")
            .map_err(err())?;
        stmt.query_map([decalage], |r| r.get(0))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?
    };
    for id in restantes {
        tx.execute(
            "UPDATE competence_ref AS c SET ordre = CASE
                 WHEN EXISTS(SELECT 1 FROM competence_ref o WHERE o.ordre = c.ordre - ?2)
                 THEN (SELECT MAX(CASE WHEN o.ordre >= ?2 THEN o.ordre - ?2 ELSE o.ordre END) + 1 FROM competence_ref o)
                 ELSE c.ordre - ?2 END
             WHERE c.id = ?1",
            rusqlite::params![id, decalage],
        ).map_err(err())?;
    }
    Ok(res)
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

#[tauri::command]
pub async fn save_export_file(
    session: tauri::State<'_, auth_totp::SessionState>,
    file_b64: String,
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

    let bytes = general_purpose::STANDARD.decode(&file_b64).map_err(|e| {
        eprintln!("[export] base64: {}", e);
        "Le contenu de l'export est invalide. Relancez l'export.".to_string()
    })?;
    fs::write(&dest_path, &bytes).map_err(|e| {
        eprintln!("[export] écriture {}: {}", dest_path, e);
        "Impossible d'enregistrer le fichier à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier (ex. Documents ou Bureau) et qu'il reste de l'espace disque.".to_string()
    })?;
    Ok(dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fichier complet, comme un export réel : appareils et compétences de la base cités par
    /// une ligne du fichier mais absents de ses listes y sont ajoutés (mêmes données, même
    /// horodatage de création, donc reconnus). Les tests des lignes orphelines appellent
    /// `super::importer_payload` sur le fichier tel quel.
    fn fichier_complet(conn: &rusqlite::Connection, payload: &ExportPayload) -> ExportPayload {
        let mut complet: ExportPayload = serde_json::from_value(serde_json::to_value(payload).unwrap()).unwrap();
        let cites = |listes: &[&Vec<serde_json::Value>], cle: &str| -> std::collections::BTreeSet<i64> {
            listes.iter().flat_map(|l| l.iter().filter_map(|x| x[cle].as_i64())).collect()
        };
        let appareils_cites = cites(
            &[
                &payload.verifications,
                &payload.controles_qualite,
                &payload.competences_travailleur,
                &payload.travailleurs_appareils,
                &payload.appareils_competences_ref,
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
        let competences_citees = cites(
            &[&payload.competences_travailleur, &payload.appareils_competences_ref],
            "competence_ref_id",
        );
        let base = exporter_competences(conn).unwrap();
        for id in competences_citees {
            if payload.competences.iter().any(|c| c["id"].as_i64() == Some(id)) {
                continue;
            }
            if let Some(c) = base.iter().find(|c| c["id"].as_i64() == Some(id)) {
                complet.competences.push(c.clone());
            }
        }
        complet
    }

    /// Import d'un fichier complet (`fichier_complet`).
    fn importer_payload(tx: &rusqlite::Connection, payload: &ExportPayload) -> Result<ImportResultExtended, String> {
        super::importer_payload(tx, &fichier_complet(tx, payload), &[], None, &Default::default(), &Default::default())
    }

    #[test]
    fn test_export_import_chiffre_roundtrip() {
        let payload = ExportPayload {
            version: 2,
            exported_at: "2026-05-18T00:00:00Z".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "Test Etab"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})],
            appareils: vec![],
            competences: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            competences_travailleur: vec![],
            travailleurs_appareils: vec![],
            appareils_competences_ref: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            competences_travailleur_general: vec![],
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
        conn.execute("DELETE FROM competence_ref", []).unwrap();
        conn
    }

    #[test]
    fn exporter_importer_competences_round_trip_conserve_type_et_validite() {
        let source = db_vide();
        source.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois, duree_alerte_mois) VALUES (1, 'Générale', 1, 0, 24, 2), (2, 'Par appareil', 2, 1, NULL, 0)",
            [],
        ).unwrap();
        let exportees = exporter_competences(&source).unwrap();
        let mut cible = db_vide();

        let tx = cible.transaction().unwrap();
        let ajoutees = importer_competences(&tx, &exportees, &[], &[]).unwrap().ajoutees;
        tx.commit().unwrap();

        assert_eq!(ajoutees, 2);
        let mut stmt = cible.prepare("SELECT id, propre_appareil, duree_validite_mois, duree_alerte_mois FROM competence_ref ORDER BY id").unwrap();
        let lignes: Vec<(i64, i64, Option<i64>, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
            .collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(lignes, vec![(1, 0, Some(24), 2), (2, 1, None, 0)]);
    }

    #[test]
    fn importer_competences_ancien_export_sans_type_ni_validite_valeurs_par_defaut() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 7, "libelle": "Ancienne", "ordre": 7, "description": null})];

        let tx = cible.transaction().unwrap();
        let res = importer_competences(&tx, &ancien, &[], &[]).unwrap();
        tx.commit().unwrap();
        assert_eq!(res.type_a_verifier, 1, "type inconnu signalé à l'utilisateur");

        let ligne: (i64, Option<i64>, i64) = cible.query_row(
            "SELECT propre_appareil, duree_validite_mois, duree_alerte_mois FROM competence_ref WHERE id = 7",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).unwrap();
        assert_eq!(ligne, (1, None, 3));
    }

    /// Base neuve : schéma complet, avec les 9 compétences créées à l'installation.
    fn db_neuve() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn
    }

    fn importer_comp(
        cible: &mut rusqlite::Connection,
        competences: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> usize {
        importer_comp_complet(cible, competences, &[], liens).ajoutees
    }

    fn importer_comp_complet(
        cible: &mut rusqlite::Connection,
        competences: &[serde_json::Value],
        par_appareil: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> CompetencesImportees {
        let tx = cible.transaction().unwrap();
        let res = importer_competences(&tx, competences, par_appareil, liens).unwrap();
        tx.commit().unwrap();
        res
    }

    fn definition(conn: &rusqlite::Connection, id: i64) -> (String, i64, i64, Option<i64>, i64) {
        conn.query_row(
            "SELECT libelle, ordre, propre_appareil, duree_validite_mois, duree_alerte_mois FROM competence_ref WHERE id = ?1",
            [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ).unwrap()
    }

    #[test]
    fn importer_competences_seed_non_utilise_prend_la_definition_du_fichier() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 1, "libelle": "Radioprotection", "ordre": 1, "description": null,
            "propre_appareil": 0, "duree_validite_mois": 24, "duree_alerte_mois": 2})];

        let ajoutees = importer_comp(&mut cible, &fichier, &[]);

        assert_eq!(ajoutees, 1, "la définition appliquée est comptée dans le résumé");
        assert_eq!(definition(&cible, 1), ("Radioprotection".to_string(), 1, 0, Some(24), 2));
    }

    #[test]
    fn importer_competences_competence_utilisee_conserve_la_base() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (1, 1, 'App');
             INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (1, 1);",
        ).unwrap();
        let avant = definition(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "Autre", "ordre": 1, "propre_appareil": 0, "duree_validite_mois": 24, "duree_alerte_mois": 2})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(definition(&cible, 1), avant);
        // Compétence différente sous le même id : créée sous un nouvel id, ses données la suivent.
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(definition(&cible, 10), ("Autre".to_string(), 10, 0, Some(24), 2));
        assert_eq!(definition(&cible, 2).1, 2, "les compétences initiales gardent leur place");
    }

    #[test]
    fn importer_competences_ordre_deja_pris_ajoute_en_fin_de_liste() {
        let mut cible = db_neuve();
        // La compétence 9 est utilisée : elle garde son ordre.
        cible.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (1, 1, 'App');
             INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (1, 9);",
        ).unwrap();
        let fichier = vec![json!({"id": 10, "libelle": "Nouvelle", "ordre": 9, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        let ajoutees = importer_comp(&mut cible, &fichier, &[]);

        assert_eq!(ajoutees, 1);
        assert_eq!(definition(&cible, 10), ("Nouvelle".to_string(), 10, 1, None, 3));
        assert_eq!(definition(&cible, 9).1, 9);
    }

    #[test]
    fn importer_competences_ordre_pris_par_une_competence_initiale_intacte_suit_le_fichier() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 10, "libelle": "Nouvelle", "ordre": 9, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        importer_comp(&mut cible, &fichier, &[]);

        assert_eq!(definition(&cible, 10).1, 9);
        assert_eq!(definition(&cible, 9).1, 10, "la compétence initiale intacte passe après");
    }

    #[test]
    fn importer_competences_ancien_export_lien_appareil_sans_validation_reste_propre() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Liée", "ordre": 12, "description": null})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 12})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &liens);

        assert_eq!(definition(&cible, 12).2, 1);
        assert_eq!(res.type_a_verifier, 0);
    }

    fn lier_competence(conn: &rusqlite::Connection, competence_id: i64) {
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT OR IGNORE INTO appareil (id, etablissement_id, designation) VALUES (1, 1, 'App');",
        ).unwrap();
        conn.execute(
            "INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (1, ?1)",
            [competence_id],
        ).unwrap();
    }

    fn nb_competences(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM competence_ref", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn importer_competences_ancien_export_validation_appareil_plus_recente_reste_propre() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Changée", "ordre": 12, "description": null})];
        let par_appareil = vec![json!({"id": 1, "competence_ref_id": 12, "date_validation": "2025-06-01"})];

        importer_comp_complet(&mut cible, &ancien, &par_appareil, &[]);

        assert_eq!(definition(&cible, 12).2, 1);
    }

    #[test]
    fn importer_competences_meme_libelle_casse_differente_rattache_a_la_base() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "  MISE SOUS TENSION DE L'APPAREIL ", "ordre": 1, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(res.id_en_base(Some(1)), Some(1));
        assert_eq!(nb_competences(&cible), 9);
    }

    #[test]
    fn importer_competences_meme_libelle_type_different_cree_un_nouvel_id() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let avant = definition(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "Mise sous tension de l'appareil", "ordre": 1, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(definition(&cible, 10).2, 0);
        assert_eq!(definition(&cible, 10).0, "Mise sous tension de l'appareil (générale)", "libellé distinct : modifiable dans la page Compétences");
        assert_eq!(definition(&cible, 1), avant);
    }

    #[test]
    fn importer_competences_libelle_suffixe_reimport_ne_duplique_pas() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "Mise sous tension de l'appareil", "ordre": 1, "propre_appareil": 0})];
        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn importer_competences_libelle_accents_differents_rattache_a_la_base() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, 'Étalonnage', 10, 1)", []).unwrap();
        let fichier = vec![json!({"id": 20, "libelle": "Etalonnage", "ordre": 20, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(20)), Some(10));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn importer_competences_libelle_blanc_ignoree() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 20, "libelle": "   ", "ordre": 20, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert!(res.est_ignoree(Some(20)));
        assert_eq!(nb_competences(&cible), 9);
    }

    #[test]
    fn importer_competences_seed_modifie_non_utilise_conserve_la_definition_de_la_base() {
        let mut cible = db_neuve();
        cible.execute(
            "UPDATE competence_ref SET libelle = 'X', propre_appareil = 0, duree_validite_mois = 24 WHERE id = 1",
            [],
        ).unwrap();
        let ancien = vec![json!({"id": 1, "libelle": "Mise sous tension de l'appareil", "ordre": 1, "description": null})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[]);

        assert_eq!(definition(&cible, 1), ("X".to_string(), 1, 0, Some(24), 3));
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(definition(&cible, 10).0, "Mise sous tension de l'appareil");
    }

    #[test]
    fn importer_competences_seed_intact_ancien_export_sans_durees_garde_les_valeurs_de_la_base() {
        let mut cible = db_neuve();
        let ancien = vec![json!({"id": 1, "libelle": "Radioprotection", "ordre": 1})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[]);

        assert_eq!(definition(&cible, 1), ("Radioprotection".to_string(), 1, 1, None, 3));
        assert_eq!(res.type_a_verifier, 1);
    }

    #[test]
    fn importer_competences_restauration_permutation_d_ordre_conservee() {
        let mut cible = db_neuve();
        let fichier = vec![
            json!({"id": 1, "libelle": "Un", "ordre": 10, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3}),
            json!({"id": 2, "libelle": "Deux", "ordre": 2, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3}),
            json!({"id": 3, "libelle": "Trois", "ordre": 3, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3}),
            json!({"id": 4, "libelle": "Quatre", "ordre": 4, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3}),
            json!({"id": 9, "libelle": "Neuf", "ordre": 1, "propre_appareil": 0, "duree_validite_mois": 12, "duree_alerte_mois": 2}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 5);
        let ordres: Vec<(i64, i64)> = cible
            .prepare("SELECT id, ordre FROM competence_ref ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(ordres, vec![(1, 10), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6), (7, 7), (8, 8), (9, 1)]);
    }

    #[test]
    fn importer_competences_nouvel_id_sans_collision_avec_un_id_du_fichier() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let fichier = vec![
            json!({"id": 1, "libelle": "Autre", "ordre": 1, "propre_appareil": 1}),
            json!({"id": 10, "libelle": "Dix", "ordre": 10, "propre_appareil": 1}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(1)), Some(11));
        assert_eq!(res.id_en_base(Some(10)), Some(10));
        assert_eq!(definition(&cible, 11).0, "Autre");
        assert_eq!(definition(&cible, 10).0, "Dix");
    }

    #[test]
    fn importer_competences_reimport_du_meme_fichier_ne_duplique_pas() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "Autre", "ordre": 1, "propre_appareil": 0, "duree_validite_mois": 24, "duree_alerte_mois": 2})];
        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn importer_competences_id_absent_meme_libelle_qu_une_competence_de_la_base_s_y_rattache() {
        let mut cible = db_vide();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (12, 'Radioprotection', 12, 0)", []).unwrap();
        let fichier = vec![json!({"id": 15, "libelle": "radioprotection ", "ordre": 15, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(res.id_en_base(Some(15)), Some(12));
        assert_eq!(nb_competences(&cible), 1);
    }

    /// Base avec un travailleur 1, un appareil 1 et des lignes d'id 1 sur les compétences 1 et 2.
    fn db_avec_validations() -> rusqlite::Connection {
        let conn = db_neuve();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (1, 1, 'App');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (1, 1, 'A', 'B');
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, validated) VALUES (1, 1, 1, 1, 1);
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, validated) VALUES (2, 1, 1, 2, 1);
             INSERT INTO appareil_competence_ref (id, appareil_id, competence_ref_id) VALUES (1, 1, 1);",
        ).unwrap();
        conn
    }

    fn compter_comp(conn: &rusqlite::Connection, table: &str, competence_id: i64) -> i64 {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE competence_ref_id = ?1"),
            [competence_id],
            |r| r.get(0),
        ).unwrap()
    }

    /// Import complet (`importer_payload`) des compétences, validations et liens donnés, avec
    /// l'établissement, le travailleur et l'appareil de `db_avec_validations`.
    fn importer_comp_tout(
        cible: &mut rusqlite::Connection,
        competences: &[serde_json::Value],
        par_appareil: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> ImportResultExtended {
        let payload = ExportPayload {
            version: 2,
            exported_at: "2026-05-18T00:00:00Z".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "E"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "A", "prenom": "B"})],
            appareils: vec![],
            competences: competences.to_vec(),
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            competences_travailleur: par_appareil.to_vec(),
            travailleurs_appareils: vec![],
            appareils_competences_ref: liens.to_vec(),
            evaluations: vec![],
            delais_alerte: vec![],
            competences_travailleur_general: vec![],
        };
        let tx = cible.transaction().unwrap();
        let res = importer_payload(&tx, &payload).unwrap();
        tx.commit().unwrap();
        res
    }

    #[test]
    fn importer_competences_libelle_blancs_internes_differents_rattachee() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (10, 'Radio pro', 10)", []).unwrap();
        let fichier = vec![json!({"id": 20, "libelle": "Radio   pro", "ordre": 20, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(20)), Some(10));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn import_meme_id_ligne_sans_libelle_puis_importee_validations_gardees() {
        let mut cible = db_avec_validations();
        let fichier = vec![
            json!({"id": 12, "libelle": null, "ordre": 12}),
            json!({"id": 12, "libelle": "Nouvelle", "ordre": 12, "propre_appareil": 1}),
        ];
        let par_appareil = vec![json!({"id": 7, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 12, "date_validation": "2025-01-01", "validated": 1})];

        let res = importer_comp_tout(&mut cible, &fichier, &par_appareil, &[]);

        assert_eq!(compter_comp(&cible, "competence_travailleur", 12), 1);
        assert_eq!(res.lignes_orphelines, 0);
    }

    #[test]
    fn importer_competences_ordre_hors_bornes_traite_comme_absent() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 20, "libelle": "Grande", "ordre": i64::MAX, "propre_appareil": 1})];

        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(definition(&cible, 20).1, 10, "en fin de liste");
        assert_eq!(definition(&cible, 5).1, 5);
    }

    #[test]
    fn import_ancien_export_type_deduit_des_seules_lignes_importees() {
        let mut cible = db_avec_validations();
        let ancien = vec![json!({"id": 15, "libelle": "Ancienne", "ordre": 15})];
        // Validation par appareil (plus récente) d'un travailleur absent du fichier : non importée.
        let par_appareil = vec![json!({"id": 8, "travailleur_id": 99, "appareil_id": 1, "competence_ref_id": 15, "date_validation": "2026-01-01", "validated": 1})];

        let res = importer_comp_tout(&mut cible, &ancien, &par_appareil, &[]);

        assert_eq!(definition(&cible, 15).2, 1, "aucune ligne importée : type par défaut");
        assert_eq!(res.competences_type_a_verifier, 1, "type à vérifier");
    }

    /// Décision C4 : une validation conservée après le retrait de l'appareil concerné (aucun
    /// lien) est exportée et réimportée telle quelle, toujours sans lien.
    #[test]
    fn export_import_validation_conservee_sans_lien_aller_retour() {
        let source = db_avec_validations();
        source.execute_batch(
            "UPDATE competence_travailleur SET date_validation = '2026-01-15', date_peremption = '2099-01-15';
             DELETE FROM appareil_competence_ref;",
        ).unwrap();
        let competences = exporter_competences(&source).unwrap();
        let par_appareil = exporter_competences_travailleur(&source).unwrap();
        let mut cible = db_avec_validations();
        cible.execute_batch("DELETE FROM competence_travailleur; DELETE FROM appareil_competence_ref;").unwrap();

        importer_comp_tout(&mut cible, &competences, &par_appareil, &[]);

        let ligne: (i64, i64, Option<String>, i64, Option<String>) = cible.query_row(
            "SELECT appareil_id, competence_ref_id, date_validation, validated, date_peremption FROM competence_travailleur",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ).unwrap();
        assert_eq!(ligne, (1, 1, Some("2026-01-15".to_string()), 1, Some("2099-01-15".to_string())));
        assert_eq!(compter_comp(&cible, "appareil_competence_ref", 1), 0, "toujours sans lien");
    }

    #[test]
    fn import_validations_competence_renumerotee_inseree_malgre_ids_de_ligne_pris() {
        let mut cible = db_avec_validations();
        let fichier = vec![
            json!({"id": 1, "libelle": "Autre", "ordre": 1, "propre_appareil": 1}),
            json!({"id": 2, "libelle": "Seconde", "ordre": 2, "propre_appareil": 1}),
        ];
        let par_appareil = vec![
            json!({"id": 1, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2025-01-01", "validated": 1}),
            json!({"id": 2, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 2, "date_validation": "2025-01-01", "validated": 1}),
        ];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 1})];

        importer_comp_tout(&mut cible, &fichier, &par_appareil, &liens);
        importer_comp_tout(&mut cible, &fichier, &par_appareil, &liens);

        assert_eq!(compter_comp(&cible, "competence_travailleur", 10), 1);
        assert_eq!(compter_comp(&cible, "appareil_competence_ref", 10), 1);
        assert_eq!(compter_comp(&cible, "competence_travailleur", 11), 1);
        assert_eq!(compter_comp(&cible, "competence_travailleur", 1), 1, "les lignes de la base restent en place");
        assert_eq!(compter_comp(&cible, "competence_travailleur", 2), 1);
        assert_eq!(compter_comp(&cible, "appareil_competence_ref", 1), 1);
    }

    #[test]
    fn importer_competences_ancien_export_libelle_initial_type_inconnu_signale() {
        let mut cible = db_neuve();
        let ancien = vec![json!({"id": 5, "libelle": "Compétence 5", "ordre": 5, "description": null})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[]);

        assert_eq!(res.type_a_verifier, 1);
    }

    #[test]
    fn importer_competences_seed_intact_identique_au_fichier_non_compte() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 5, "libelle": "Compétence 5", "ordre": 5, "description": null,
            "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(definition(&cible, 5), ("Compétence 5".to_string(), 5, 1, None, 3));
    }

    #[test]
    fn importer_competences_ordre_superieur_au_million_n_echoue_pas() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (10, 'Grande', 1000005)", []).unwrap();
        let fichier = vec![json!({"id": 11, "libelle": "Nouvelle", "ordre": 11, "propre_appareil": 1})];

        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(definition(&cible, 10).1, 1000005);
        assert_eq!(definition(&cible, 5).1, 5);
        assert_eq!(definition(&cible, 11).1, 11);
    }

    /// Base : « Radio pro » propre à l'appareil valable `duree_base` mois (id 20) ; fichier : la même sous
    /// l'id 30, valable 12 mois, validée le 15/01/2025 (péremption du fichier 15/01/2026).
    fn importer_radio_pro(duree_base: i64, validation_en_base: bool) -> rusqlite::Connection {
        let mut cible = db_avec_validations();
        cible.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, ?1)",
            [duree_base],
        ).unwrap();
        if validation_en_base {
            cible.execute(
                "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, date_validation, validated, date_peremption) VALUES (1, 1, 20, '2024-01-15', 1, '2027-01-15')",
                [],
            ).unwrap();
        }
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": 12, "duree_alerte_mois": 3})];
        let validations = vec![json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 1, "date_peremption": "2026-01-15"})];
        importer_comp_tout(&mut cible, &fichier, &validations, &[]);
        cible
    }

    fn peremption_radio_pro(conn: &rusqlite::Connection) -> Option<String> {
        conn.query_row(
            "SELECT date_peremption FROM competence_travailleur WHERE travailleur_id = 1 AND competence_ref_id = 20",
            [], |r| r.get(0),
        ).unwrap()
    }

    #[test]
    fn importer_payload_competence_duree_differente_nouvelle_validation_peremption_recalculee() {
        let cible = importer_radio_pro(36, false);

        assert_eq!(peremption_radio_pro(&cible).as_deref(), Some("2028-01-15"), "durée de la base : 36 mois");
    }

    #[test]
    fn importer_payload_competence_duree_differente_validation_plus_recente_peremption_recalculee() {
        let cible = importer_radio_pro(36, true);

        assert_eq!(peremption_radio_pro(&cible).as_deref(), Some("2028-01-15"));
    }

    #[test]
    fn importer_payload_competence_duree_differente_invalidee_a_la_main_reste_sans_peremption() {
        let mut cible = db_avec_validations();
        cible.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, 36)",
            [],
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": 12})];
        let validations = vec![json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 0, "date_peremption": null})];

        importer_comp_tout(&mut cible, &fichier, &validations, &[]);

        assert_eq!(peremption_radio_pro(&cible), None);
    }

    #[test]
    fn importer_payload_competence_meme_duree_peremption_du_fichier_gardee() {
        let cible = importer_radio_pro(12, false);

        assert_eq!(peremption_radio_pro(&cible).as_deref(), Some("2026-01-15"));
    }

    #[test]
    fn libelle_normalise_saisie_decomposee_egale_a_la_forme_composee() {
        assert_eq!(libelle_normalise("Contro\u{0302}le"), "controle");
        assert_eq!(libelle_normalise("Contrôle"), "controle");
    }

    #[test]
    fn libelle_normalise_lettres_latin_etendu_sans_accent_comme_la_page_competences() {
        assert_eq!(libelle_normalise("Čerenkov ő ž ă"), "cerenkov o z a");
        assert_eq!(libelle_normalise("Łódź"), "łodz", "ł n'a pas de décomposition (comme NFD côté page)");
    }

    #[test]
    fn libelle_normalise_signe_isole_retire_avant_reduction_des_blancs() {
        assert_eq!(libelle_normalise("a ^ b"), "a b");
    }

    #[test]
    fn racine_libelle_suffixe_et_numero_retires() {
        assert_eq!(racine_libelle("x (generale)"), "x");
        assert_eq!(racine_libelle("x (propre a l'appareil) 3"), "x");
    }

    #[test]
    fn racine_libelle_numero_sans_suffixe_garde() {
        assert_eq!(racine_libelle("niveau 2"), "niveau 2");
        assert_eq!(racine_libelle("(generale)"), "(generale)");
    }

    #[test]
    fn libre_libelles_egaux_numerotes_dans_l_ordre() {
        let mut libelles = LibellesPris::default();
        libelles.ajouter("X");
        let premier = libelles.libre("X", 0);
        libelles.ajouter(&premier);
        let deuxieme = libelles.libre("X", 0);
        libelles.ajouter(&deuxieme);
        let troisieme = libelles.libre("X", 0);

        assert_eq!([premier, deuxieme, troisieme], ["X (générale)", "X (générale) 2", "X (générale) 3"]);
    }

    #[test]
    fn importer_competences_aller_retour_libelle_suffixe_du_fichier_rattache_a_la_base() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (20, 'Radio pro', 20, 0)", []).unwrap();
        let fichier = vec![json!({"id": 10, "libelle": "Radio pro (générale)", "ordre": 10, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(10)), Some(20));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn importer_competences_deux_variantes_d_accents_prefere_le_libelle_exact() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (15, 'Etalonnage', 15, 1);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (18, 'Étalonnage', 18, 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 40, "libelle": "Étalonnage", "ordre": 40, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(40)), Some(18));
    }

    /// Base : « Radio pro » propre à l'appareil de durée `duree_base` (id 20) ; fichier : la même sous l'id
    /// 30, de durée `duree_fichier`, avec une validation du travailleur 1 sur l'appareil 1.
    fn importer_validation_radio_pro(
        duree_base: Option<i64>,
        duree_fichier: i64,
        validation: serde_json::Value,
    ) -> (rusqlite::Connection, ImportResultExtended) {
        let mut cible = db_avec_validations();
        cible.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, ?1)",
            [duree_base],
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": duree_fichier})];
        let res = importer_comp_tout(&mut cible, &fichier, &[validation], &[]);
        (cible, res)
    }

    fn validation_radio_pro(conn: &rusqlite::Connection) -> (i64, Option<String>) {
        conn.query_row(
            "SELECT validated, date_peremption FROM competence_travailleur WHERE travailleur_id = 1 AND competence_ref_id = 20",
            [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap()
    }

    #[test]
    fn importer_payload_competence_duree_differente_desactivee_a_peremption_redevient_valide() {
        let desactivee = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 0, "date_peremption": "2026-01-15"});

        let (cible, _) = importer_validation_radio_pro(Some(36), 12, desactivee);

        assert_eq!(validation_radio_pro(&cible), (1, Some("2028-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_duree_base_permanente_desactivee_redevient_valide_sans_peremption() {
        let desactivee = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 0, "date_peremption": "2026-01-15"});

        let (cible, _) = importer_validation_radio_pro(None, 12, desactivee);

        assert_eq!(validation_radio_pro(&cible), (1, None));
    }

    #[test]
    fn importer_payload_competence_duree_differente_peremption_recalculee_passee_desactivee() {
        let valide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2020-01-15", "validated": 1, "date_peremption": "2030-01-15"});

        let (cible, _) = importer_validation_radio_pro(Some(12), 120, valide);

        assert_eq!(validation_radio_pro(&cible), (0, Some("2021-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_duree_differente_peremptions_recalculees_comptees() {
        let valide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 1, "date_peremption": "2026-01-15"});

        let (_, res) = importer_validation_radio_pro(Some(36), 12, valide);

        assert_eq!(res.peremptions_recalculees, 1);
    }

    #[test]
    fn importer_payload_competence_meme_duree_aucune_peremption_recalculee() {
        let valide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 1, "date_peremption": "2026-01-15"});

        let (cible, res) = importer_validation_radio_pro(Some(12), 12, valide);

        assert_eq!(res.peremptions_recalculees, 0);
        assert_eq!(validation_radio_pro(&cible), (1, Some("2026-01-15".to_string())));
    }

    fn libelle_competence(conn: &rusqlite::Connection, id: i64) -> String {
        conn.query_row("SELECT libelle FROM competence_ref WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    fn base_radioprotection() -> rusqlite::Connection {
        let cible = db_neuve();
        cible.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, 'Radioprotection', 10, 0)",
            [],
        ).unwrap();
        cible
    }

    #[test]
    fn importer_competences_deux_competences_meme_racine_ne_fusionnent_pas() {
        let mut cible = base_radioprotection();
        let fichier = vec![
            json!({"id": 10, "libelle": "Radioprotection", "ordre": 10, "propre_appareil": 0}),
            json!({"id": 11, "libelle": "Radioprotection (générale)", "ordre": 11, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(10)), Some(10));
        assert_eq!(libelle_competence(&cible, res.id_en_base(Some(11)).unwrap()), "Radioprotection (générale)");
    }

    #[test]
    fn importer_competences_deux_competences_meme_racine_ordre_inverse_ne_fusionnent_pas() {
        let mut cible = base_radioprotection();
        let fichier = vec![
            json!({"id": 11, "libelle": "Radioprotection (générale)", "ordre": 11, "propre_appareil": 0}),
            json!({"id": 10, "libelle": "Radioprotection", "ordre": 10, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(10)), Some(10));
        assert_eq!(libelle_competence(&cible, res.id_en_base(Some(11)).unwrap()), "Radioprotection (générale)");
    }

    #[test]
    fn importer_competences_ids_echanges_suit_le_libelle_exact() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, 'X', 10, 0);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (11, 'X (générale)', 11, 0);",
        ).unwrap();
        let fichier = vec![
            json!({"id": 10, "libelle": "X (générale)", "ordre": 10, "propre_appareil": 0}),
            json!({"id": 11, "libelle": "X", "ordre": 11, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(10)), Some(11));
        assert_eq!(res.id_en_base(Some(11)), Some(10));
    }

    #[test]
    fn importer_competences_copie_suffixee_d_un_autre_type_sans_double_suffixe() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (20, 'Radio pro', 20, 1);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (21, 'Radio pro (générale)', 21, 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro (générale)", "ordre": 30, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(libelle_competence(&cible, res.id_en_base(Some(30)).unwrap()), "Radio pro (générale) 2");
    }

    #[test]
    fn importer_competences_copie_suffixee_d_un_autre_type_reimport_ne_duplique_pas() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (20, 'Radio pro', 20, 1);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (21, 'Radio pro (générale)', 21, 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 21, "libelle": "Radio pro (générale)", "ordre": 30, "propre_appareil": 0})];
        importer_comp_complet(&mut cible, &fichier, &[], &[]);
        let apres_premier = nb_competences(&cible);

        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(nb_competences(&cible), apres_premier);
    }

    #[test]
    fn importer_competences_libelle_de_signes_diacritiques_importe() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 30, "libelle": "·", "ordre": 30, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert!(!res.est_ignoree(Some(30)));
        assert_eq!(libelle_competence(&cible, 30), "·");
    }

    #[test]
    fn importer_competences_libelle_de_signes_copie_suffixee_reimport_ne_duplique_pas() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, '·', 10, 1)", []).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "·", "ordre": 30, "propre_appareil": 0})];
        let premier = importer_comp_complet(&mut cible, &fichier, &[], &[]);
        let apres_premier = nb_competences(&cible);

        let second = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(libelle_competence(&cible, premier.id_en_base(Some(30)).unwrap()), "· (générale)");
        assert_eq!(nb_competences(&cible), apres_premier);
        assert_eq!(second.id_en_base(Some(30)), premier.id_en_base(Some(30)));
    }

    #[test]
    fn importer_competences_copie_de_meme_id_garde_son_historique_malgre_libelle_egal_cree_ailleurs() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, 'X', 10, 1);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (15, 'X (générale)', 50, 0);",
        ).unwrap();
        let fichier = vec![
            json!({"id": 15, "libelle": "X", "ordre": 15, "propre_appareil": 0}),
            json!({"id": 16, "libelle": "X (générale)", "ordre": 16, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(15)), Some(15));
        assert_ne!(res.id_en_base(Some(16)), Some(15));
    }

    #[test]
    fn importer_payload_competence_statut_absent_peremption_recalculee_reste_non_validee() {
        let sans_statut = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "date_peremption": "2026-01-15"});

        let (cible, _) = importer_validation_radio_pro(Some(36), 12, sans_statut);

        assert_eq!(validation_radio_pro(&cible), (0, Some("2028-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_statut_invalide_peremption_recalculee_comptee() {
        let statut_invalide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": "1", "date_peremption": "2026-01-15"});

        let (_, res) = importer_validation_radio_pro(Some(36), 12, statut_invalide);

        assert_eq!(res.peremptions_recalculees, 1);
    }

    /// Base : validation générale de « Radio pro » (id 20, durée `duree_base`) au 2024-01-01
    /// de statut `statut_base` ; import d'une validation plus récente du fichier (compétence 30,
    /// durée `duree_fichier`).
    fn remplacer_validation_radio_pro(
        duree_base: i64,
        statut_base: i64,
        duree_fichier: i64,
        validation: serde_json::Value,
    ) -> rusqlite::Connection {
        let mut cible = db_avec_validations();
        cible.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, ?1)",
            [duree_base],
        ).unwrap();
        cible.execute(
            "INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, date_peremption, validated)              VALUES (3, 1, 1, 20, '2024-01-01', '2027-01-01', ?1)",
            [statut_base],
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": duree_fichier})];
        importer_comp_tout(&mut cible, &fichier, &[validation], &[]);
        cible
    }

    #[test]
    fn importer_payload_competence_maj_sans_statut_ni_peremption_duree_differente_sans_recalcul_non_validee() {
        let sans_statut = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15"});

        let cible = remplacer_validation_radio_pro(36, 1, 12, sans_statut);

        assert_eq!(validation_radio_pro(&cible), (0, None));
    }

    #[test]
    fn importer_payload_competence_maj_meme_duree_sans_statut_non_validee() {
        let sans_statut = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "date_peremption": "2099-01-15"});

        let cible = remplacer_validation_radio_pro(36, 1, 36, sans_statut);

        assert_eq!(validation_radio_pro(&cible), (0, Some("2099-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_maj_meme_duree_statut_valide_repris() {
        let validee = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 1, "date_peremption": "2099-01-15"});

        let cible = remplacer_validation_radio_pro(36, 0, 36, validee);

        assert_eq!(validation_radio_pro(&cible), (1, Some("2099-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_appareil_maj_sans_statut_non_validee() {
        let mut cible = db_avec_validations();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (40, 'Radio app', 40, 1);
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, validated)
                 VALUES (3, 1, 1, 40, '2024-01-01', 1);",
        ).unwrap();
        let cree_le: String = cible.query_row("SELECT created_at FROM appareil WHERE id = 1", [], |r| r.get(0)).unwrap();
        let payload = ExportPayload {
            etablissements: vec![json!({"id": 1, "denomination": "E"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "A", "prenom": "B"})],
            appareils: vec![json!({"id": 1, "etablissement_id": 1, "designation": "App", "created_at": cree_le})],
            competences: vec![json!({"id": 40, "libelle": "Radio app", "ordre": 40, "propre_appareil": 1})],
            competences_travailleur: vec![json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 40, "date_validation": "2025-01-15"})],
            ..payload_vide()
        };

        importer_tout(&mut cible, &payload);

        let ligne: (String, i64) = cible.query_row(
            "SELECT date_validation, validated FROM competence_travailleur WHERE travailleur_id = 1 AND appareil_id = 1 AND competence_ref_id = 40",
            [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        assert_eq!(ligne, ("2025-01-15".to_string(), 0));
    }

    #[test]
    fn importer_payload_competence_meme_id_deux_libelles_seconde_ligne_comptee_orpheline() {
        let mut cible = db_avec_validations();
        let avant = nb_competences(&cible);
        let fichier = vec![
            json!({"id": 30, "libelle": "Radio", "ordre": 30, "propre_appareil": 1}),
            json!({"id": 30, "libelle": "Scanner", "ordre": 31, "propre_appareil": 1}),
        ];

        let res = importer_comp_tout(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.lignes_orphelines, 1);
        assert_eq!(res.lignes_non_importees, 0);
        assert_eq!(nb_competences(&cible), avant + 1);
    }

    #[test]
    fn importer_payload_competence_maj_sans_statut_peremption_recalculee_non_validee() {
        let sans_statut = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "date_peremption": "2026-01-15"});

        let cible = remplacer_validation_radio_pro(36, 1, 12, sans_statut);

        assert_eq!(validation_radio_pro(&cible), (0, Some("2028-01-15".to_string())));
    }

    #[test]
    fn importer_payload_competence_maj_statut_invalide_validation_base_gardee_signalee() {
        let mut cible = db_avec_validations();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, 36);
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, date_peremption, validated)
                 VALUES (3, 1, 1, 20, '2024-01-01', '2027-01-01', 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": 36})];
        let statut_invalide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 2, "date_peremption": "2028-01-15"});

        let res = importer_comp_tout(&mut cible, &fichier, &[statut_invalide], &[]);

        assert_eq!(validation_radio_pro(&cible), (1, Some("2027-01-01".to_string())));
        assert_eq!(res.dates_non_reprises.len(), 1);
    }

    #[test]
    fn importer_payload_competence_meme_id_premiere_ligne_type_invalide_validations_importees() {
        let mut cible = db_avec_validations();
        let fichier = vec![
            json!({"id": 30, "libelle": "Radio", "ordre": 30, "propre_appareil": 5}),
            json!({"id": 30, "libelle": "Radio", "ordre": 30, "propre_appareil": 1}),
        ];
        let validation = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": 1});

        let res = importer_comp_tout(&mut cible, &fichier, &[validation], &[]);

        let validations: i64 = cible.query_row(
            "SELECT COUNT(*) FROM competence_travailleur g JOIN competence_ref c ON c.id = g.competence_ref_id              WHERE g.travailleur_id = 1 AND c.libelle = 'Radio'",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(validations, 1);
        assert_eq!(res.lignes_orphelines, 1);
    }

    #[test]
    fn importer_competences_meme_id_ligne_sans_libelle_pas_comptee_en_doublon() {
        let mut cible = base_a_et_b();
        let fichier = vec![
            json!({"id": 30, "libelle": "Radio", "ordre": 30, "propre_appareil": 1}),
            json!({"id": 30, "ordre": 31, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.doublons, 0);
    }

    fn base_a_et_b() -> rusqlite::Connection {
        let cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, 'A', 10, 0);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (11, 'B', 11, 0);",
        ).unwrap();
        cible
    }

    #[test]
    fn importer_competences_meme_id_deux_lignes_un_seul_rattachement() {
        let mut cible = base_a_et_b();
        let fichier = vec![
            json!({"id": 5, "libelle": "B", "ordre": 5, "propre_appareil": 0}),
            json!({"id": 5, "libelle": "A", "ordre": 5, "propre_appareil": 0}),
            json!({"id": 7, "libelle": "A", "ordre": 7, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(5)), Some(11), "la première ligne de l'id décide");
        assert_eq!(res.id_en_base(Some(7)), Some(10), "la compétence A reste libre pour un autre id");
    }

    #[test]
    fn importer_competences_meme_id_deux_lignes_ordre_inverse_meme_resultat() {
        let mut cible = base_a_et_b();
        let fichier = vec![
            json!({"id": 7, "libelle": "A", "ordre": 7, "propre_appareil": 0}),
            json!({"id": 5, "libelle": "B", "ordre": 5, "propre_appareil": 0}),
            json!({"id": 5, "libelle": "A", "ordre": 5, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(5)), Some(11));
        assert_eq!(res.id_en_base(Some(7)), Some(10));
    }

    fn importer_seed_renomme(fichier: &[serde_json::Value]) -> String {
        let mut cible = db_neuve();
        importer_comp_complet(&mut cible, fichier, &[], &[]);
        libelle_competence(&cible, 12)
    }

    #[test]
    fn importer_competences_libelles_crees_independants_de_l_ordre_des_lignes() {
        let seed = json!({"id": 2, "libelle": "Foo", "ordre": 2, "propre_appareil": 1});
        let copie = json!({"id": 12, "libelle": COMPETENCES_INITIALES[1], "ordre": 12, "propre_appareil": 1});

        let copie_d_abord = importer_seed_renomme(&[copie.clone(), seed.clone()]);
        let seed_d_abord = importer_seed_renomme(&[seed, copie]);

        assert_eq!(copie_d_abord, COMPETENCES_INITIALES[1]);
        assert_eq!(seed_d_abord, COMPETENCES_INITIALES[1]);
    }

    #[test]
    fn importer_competences_meme_id_premiere_ligne_sans_rattachement_ne_prend_pas_la_base_d_un_autre_id() {
        let mut cible = base_a_et_b();
        let avant = nb_competences(&cible);
        let fichier = vec![
            json!({"id": 5, "libelle": "B (générale)", "ordre": 5, "propre_appareil": 0}),
            json!({"id": 5, "libelle": "A", "ordre": 5, "propre_appareil": 0}),
            json!({"id": 7, "libelle": "A", "ordre": 7, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(5)), Some(11), "la première ligne de l'id décide, par sa racine");
        assert_eq!(res.id_en_base(Some(7)), Some(10));
        assert_eq!(nb_competences(&cible), avant, "aucune copie créée");
    }

    #[test]
    fn importer_competences_ligne_suffixee_de_meme_id_ne_prend_pas_une_base_non_suffixee() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (15, 'X', 15, 0)", []).unwrap();
        let fichier = vec![
            json!({"id": 15, "libelle": "X (générale)", "ordre": 15, "propre_appareil": 0}),
            json!({"id": 20, "libelle": "X", "ordre": 20, "propre_appareil": 0}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.id_en_base(Some(20)), Some(15));
        let copie = res.id_en_base(Some(15)).unwrap();
        assert_ne!(copie, 15);
        assert_eq!(libelle_competence(&cible, copie), "X (générale)");
    }

    #[test]
    fn importer_competences_ligne_sans_id_puis_id_pris_les_deux_importees() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (12, 'Autre', 12, 1)", []).unwrap();
        let avant = nb_competences(&cible);
        let fichier = vec![
            json!({"libelle": "Z", "ordre": 40, "propre_appareil": 1}),
            json!({"id": 12, "libelle": "Q", "ordre": 41, "propre_appareil": 1}),
        ];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        let q = res.id_en_base(Some(12)).unwrap();
        assert_ne!(q, 12);
        assert_eq!(libelle_competence(&cible, q), "Q");
        assert!(res.ignorees.is_empty());
        assert_eq!(nb_competences(&cible), avant + 2);
    }

    #[test]
    fn importer_competences_libelle_cree_jamais_doublon_pour_la_page() {
        let mut cible = db_neuve();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (10, '(générale)', 10, 1);
             INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (11, '·', 11, 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "·", "ordre": 30, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(libelle_competence(&cible, res.id_en_base(Some(30)).unwrap()), "· (générale) 2");
    }

    #[test]
    fn importer_payload_competence_maj_statut_absent_peremption_recalculee_non_validee() {
        let mut cible = db_avec_validations();
        cible.execute_batch(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois) VALUES (20, 'Radio pro', 20, 1, 36);
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, date_peremption, validated)
                 VALUES (3, 1, 1, 20, '2024-01-01', '2027-01-01', 1);",
        ).unwrap();
        let fichier = vec![json!({"id": 30, "libelle": "Radio pro", "ordre": 30, "propre_appareil": 1, "duree_validite_mois": 12})];
        let sans_statut = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "date_peremption": "2026-01-15"});

        importer_comp_tout(&mut cible, &fichier, &[sans_statut], &[]);

        assert_eq!(validation_radio_pro(&cible), (0, Some("2028-01-15".to_string())));
    }

    #[test]
    fn importer_competences_seed_prend_le_libelle_d_un_autre_seed_redefini() {
        let mut cible = db_neuve();
        let fichier = vec![
            json!({"id": 1, "libelle": COMPETENCES_INITIALES[1], "ordre": 1, "propre_appareil": 1}),
            json!({"id": 2, "libelle": "Foo", "ordre": 2, "propre_appareil": 1}),
        ];

        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(libelle_competence(&cible, 1), COMPETENCES_INITIALES[1]);
        assert_eq!(libelle_competence(&cible, 2), "Foo");
    }

    #[test]
    fn importer_competences_dix_mille_libelles_de_meme_racine_rapide_sans_doublon() {
        let mut cible = db_neuve();
        let fichier: Vec<serde_json::Value> = (100..10_100)
            .map(|i| json!({"id": i, "libelle": format!("X (générale) {i}"), "ordre": i, "propre_appareil": 0}))
            .collect();
        importer_comp_complet(&mut cible, &fichier, &[], &[]);
        let apres_premier = nb_competences(&cible);
        let debut = std::time::Instant::now();

        importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert!(debut.elapsed() < std::time::Duration::from_secs(20), "{:?}", debut.elapsed());
        assert_eq!(nb_competences(&cible), apres_premier);
    }

    #[test]
    fn importer_payload_competence_statut_invalide_peremption_recalculee_reste_non_validee() {
        let statut_invalide = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 30, "date_validation": "2025-01-15", "validated": "1", "date_peremption": "2026-01-15"});

        let (cible, _) = importer_validation_radio_pro(Some(36), 12, statut_invalide);

        assert_eq!(validation_radio_pro(&cible).0, 0);
    }

    #[test]
    fn verifier_bornes_competences_au_maximum_accepte() {
        let mut payload = payload_vide();
        payload.competences = (1..=MAX_COMPETENCES as i64).map(|i| json!({"id": i, "libelle": format!("C{i}")})).collect();

        assert!(verifier_bornes(&payload).is_ok());
    }

    #[test]
    fn verifier_bornes_competences_au_dela_du_maximum_refuse() {
        let mut payload = payload_vide();
        payload.competences = (1..=MAX_COMPETENCES as i64 + 1).map(|i| json!({"id": i, "libelle": format!("C{i}")})).collect();

        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(TROP_DE_COMPETENCES));
    }

    #[test]
    fn importer_competences_sans_libelle_ignoree_avec_ses_validations() {
        let mut cible = db_avec_validations();
        let fichier = vec![json!({"id": 3, "libelle": null, "ordre": 3, "propre_appareil": 1})];
        let par_appareil = vec![json!({"id": 7, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 3, "validated": 1})];

        let res = importer_comp_tout(&mut cible, &fichier, &par_appareil, &[]);

        assert_eq!(res.competences_added, 0);
        assert_eq!(nb_competences(&cible), 9);
        assert_eq!(compter_comp(&cible, "competence_travailleur", 3), 0);
    }

    #[test]
    fn test_decrypt_avec_code_incorrect_echoue() {
        let payload = ExportPayload {
            version: 2,
            exported_at: "2026-05-18T00:00:00Z".to_string(),
            etablissements: vec![],
            travailleurs: vec![],
            appareils: vec![],
            competences: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            competences_travailleur: vec![],
            travailleurs_appareils: vec![],
            appareils_competences_ref: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            competences_travailleur_general: vec![],
        };

        let (file_b64, _) = encrypt_payload(&payload, "CORRECT12").unwrap();

        let result = decrypt_payload(&file_b64, "WRONGCODE5");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Code incorrect"));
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
            competences: vec![],
            habilitations: vec![],
            verifications: vec![],
            controles_qualite: vec![],
            competences_travailleur: vec![],
            travailleurs_appareils: vec![],
            appareils_competences_ref: vec![],
            evaluations: vec![],
            delais_alerte: vec![],
            competences_travailleur_general: vec![],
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
        payload.competences_travailleur = vec![json!({"id": 1, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 1, "validated": 0})];
        payload.travailleurs_appareils = vec![json!({"id": 1, "travailleur_id": 1, "appareil_id": 1})];
        payload.appareils_competences_ref = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.appareils_non_rattaches, vec!["App B".to_string()]);
        assert_eq!(resultat.lignes_non_importees, 5);
        assert_eq!(compter(&dst, "controle_qualite"), 0);
        assert_eq!(compter(&dst, "verification_technique"), 0);
        assert_eq!(compter(&dst, "competence_travailleur"), 0);
        assert_eq!(compter(&dst, "travailleur_appareil"), 0);
        assert_eq!(compter(&dst, "appareil_competence_ref"), 0);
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
    fn importer_payload_etablissement_renomme_meme_siret_rattache() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE etablissement SET siret = '12345678901234' WHERE id = 1;
             UPDATE appareil SET lieu_utilisation = 'Bloc A' WHERE id = 1;
             INSERT INTO etablissement (id, denomination) VALUES (3, 'Autre');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Clinique Nord", "siret": "12345678901234"})];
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
    fn importer_payload_etablissement_siret_prioritaire_sur_denomination() {
        let mut dst = db_avec_appareil();
        dst.execute_batch(
            "UPDATE etablissement SET denomination = 'Clinique' WHERE id = 1;
             INSERT INTO etablissement (id, denomination, siret) VALUES (2, 'Clinique Centrale', '12345678901234');",
        ).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "Clinique", "siret": "12345678901234"})];
        payload.appareils = vec![json!({"id": 5, "etablissement_id": 1, "designation": "Scanner", "utilisation_partagee": 0})];

        let resultat = importer_tout(&mut dst, &payload);

        let etablissement: i64 = dst.query_row("SELECT etablissement_id FROM appareil WHERE id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.etablissements_added, 0);
        assert_eq!(etablissement, 2);
    }

    #[test]
    fn importer_payload_un_etablissement_de_chaque_cote_noms_differents_meme_etablissement() {
        let mut dst = db_avec_appareil();
        dst.execute("UPDATE etablissement SET denomination = 'CHU de Lyon' WHERE id = 1", []).unwrap();
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "CHU Lyon"})];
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
        payload.competences_travailleur = vec![json!({"id": 1, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "validated": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        let habilitations: i64 = dst.query_row("SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.travailleurs_non_rattaches, vec!["Paul Martin".to_string()]);
        assert_eq!(resultat.lignes_travailleurs_non_importees, 2);
        assert_eq!(habilitations, 0);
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
        payload.competences_travailleur = vec![json!({"id": 1, "date_validation": "02/11/2016"})];
        payload.evaluations = vec![json!({"id": 1, "date_evaluation": "02/11/2016"})];
        payload.verifications = vec![json!({"id": 1, "date_realisation": "2016-11-02 00:00:00"})];
        payload.controles_qualite = vec![json!({"id": 1, "date_echeance": "02/11/2016", "date_realisation": "2016/11/02"})];

        normaliser_dates_fichier(&mut payload);

        assert_eq!(payload.etablissements[0]["irsn_date_envoi"], "2016-11-02");
        assert_eq!(payload.habilitations[0]["visite_medicale_date_peremption"], "2016-11-02");
        assert_eq!(payload.competences_travailleur[0]["date_validation"], "2016-11-02");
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
    fn normaliser_dates_fichier_au_competence_peremption_future_ancien_format_revalidee() {
        let mut payload = payload_vide();
        payload.competences_travailleur =
            vec![json!({"id": 1, "date_validation": "15/03/2025", "date_peremption": "15/03/2027", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 1);
    }

    #[test]
    fn normaliser_dates_fichier_au_competence_peremption_passee_reste_desactivee() {
        let mut payload = payload_vide();
        payload.competences_travailleur = vec![json!({"id": 1, "date_peremption": "15/03/2025", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
    }

    #[test]
    fn normaliser_dates_fichier_au_competence_peremption_annee_en_tete_reste_desactivee() {
        // « 2027/03/15 » n'a jamais été lue atteinte en texte : désactivée pour une autre raison.
        let mut payload = payload_vide();
        payload.competences_travailleur = vec![json!({"id": 1, "date_peremption": "2027/03/15", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["date_peremption"], "2027-03-15");
        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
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
    fn normaliser_dates_fichier_au_competence_peremption_iso_inchangee() {
        let mut payload = payload_vide();
        payload.competences_travailleur = vec![json!({"id": 1, "date_peremption": "2027-03-15", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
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
        payload.competences_travailleur = vec![json!({"id": 1, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "validated": 1, "date_validation": "2026-03-01"})];

        let resultat = importer_tout(&mut dst, &payload);

        assert!(resultat.travailleurs_non_rattaches.is_empty());
        assert_eq!(compter(&dst, "competence_travailleur"), 1);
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
    fn importer_payload_competence_meme_id_autre_libelle_ajoutee_lignes_rattachees() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (10, 'Mammographe', 10)", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.competences = vec![json!({"id": 10, "libelle": "Scanner", "ordre": 10})];
        payload.competences_travailleur = vec![json!({"id": 1, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 10, "validated": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        let libelle: String = dst
            .query_row(
                "SELECT r.libelle FROM competence_travailleur g JOIN competence_ref r ON r.id = g.competence_ref_id WHERE g.travailleur_id = 5",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(resultat.competences_added, 1);
        assert_eq!(libelle, "Scanner");
    }

    #[test]
    fn importer_payload_competence_autre_id_meme_libelle_rattachee() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (10, 'Scanner', 10)", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.competences = vec![json!({"id": 12, "libelle": " scanner ", "ordre": 12})];
        payload.competences_travailleur = vec![json!({"id": 1, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 12, "validated": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        let competence: i64 = dst.query_row("SELECT competence_ref_id FROM competence_travailleur WHERE travailleur_id = 5", [], |r| r.get(0)).unwrap();
        assert_eq!(resultat.competences_added, 0);
        assert_eq!(competence, 10);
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
    fn importer_payload_competence_travailleur_validation_plus_recente_gardee() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, validated) VALUES (7, 5, 1, 1, '2024-01-01', 1)",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.competences_travailleur = vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2026-01-01", "validated": 1, "date_peremption": "2029-01-01"})];

        importer_tout(&mut dst, &payload);

        let dates: (String, String) = dst
            .query_row("SELECT date_validation, date_peremption FROM competence_travailleur WHERE id = 7", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(dates, ("2026-01-01".to_string(), "2029-01-01".to_string()));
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

    fn competence_ref_ajoutee(dst: &rusqlite::Connection) -> (i64, Option<i64>, i64) {
        dst.query_row(
            "SELECT propre_appareil, duree_validite_mois, duree_alerte_mois FROM competence_ref WHERE libelle = 'Radioprotection générale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }

    #[test]
    fn importer_payload_competence_ajoutee_portee_et_durees_reprises() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.competences = vec![json!({"id": 50, "libelle": "Radioprotection générale", "ordre": 50, "propre_appareil": 1, "duree_validite_mois": 24, "duree_alerte_mois": 2})];

        importer_tout(&mut dst, &payload);

        assert_eq!(competence_ref_ajoutee(&dst), (1, Some(24), 2));
    }

    #[test]
    fn importer_payload_competence_generale_du_fichier_ignoree_avec_ses_validations() {
        let mut cible = db_avec_validations();
        let avant = nb_competences(&cible);
        let fichier = vec![json!({"id": 50, "libelle": "Générale", "ordre": 50, "propre_appareil": 0})];
        let validation = json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 50, "date_validation": "2025-01-15", "validated": 1});

        importer_comp_tout(&mut cible, &fichier, &[validation], &[]);

        assert_eq!(nb_competences(&cible), avant);
        let generales: i64 = cible.query_row("SELECT COUNT(*) FROM competence_ref WHERE propre_appareil = 0", [], |r| r.get(0)).unwrap();
        assert_eq!(generales, 0);
        let validations: i64 = cible.query_row("SELECT COUNT(*) FROM competence_travailleur", [], |r| r.get(0)).unwrap();
        assert_eq!(validations, 2, "validation de la compétence générale non importée");
    }

    #[test]
    fn importer_payload_competence_ancien_fichier_valeurs_par_defaut() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.competences = vec![json!({"id": 50, "libelle": "Radioprotection générale", "ordre": 50})];

        importer_tout(&mut dst, &payload);

        assert_eq!(competence_ref_ajoutee(&dst), (1, None, 3));
    }

    #[test]
    fn importer_payload_competence_valeurs_invalides_par_defaut_sans_echec() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.competences = vec![json!({"id": 50, "libelle": "Radioprotection générale", "ordre": 50, "propre_appareil": 7, "duree_validite_mois": 0, "duree_alerte_mois": -1})];

        importer_tout(&mut dst, &payload);

        assert_eq!(competence_ref_ajoutee(&dst), (1, None, 3));
    }

    #[test]
    fn exporter_competences_portee_et_durees_exportees() {
        let dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO competence_ref (id, libelle, ordre, propre_appareil, duree_validite_mois, duree_alerte_mois) VALUES (50, 'Radioprotection générale', 50, 0, 24, 2)",
            [],
        ).unwrap();

        let competences = exporter_competences(&dst).unwrap();

        let exportee = competences.iter().find(|c| c["id"] == json!(50)).unwrap();
        assert_eq!(
            (&exportee["propre_appareil"], &exportee["duree_validite_mois"], &exportee["duree_alerte_mois"]),
            (&json!(0), &json!(24), &json!(2))
        );
    }

    #[test]
    fn importer_payload_deux_verifications_meme_jour_deux_lignes_reimport_sans_copie() {
        let mut dst = db_avec_appareil();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 1, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": "contrôle"}),
            json!({"id": 2, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": "contre-contrôle après réparation"}),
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
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (12, 1, 'annuelle_interne', '2026-03-01')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 2, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": "après réparation"}),
            json!({"id": 12, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01"}),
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
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'contrôle')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![
            json!({"id": 3, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": "contre-contrôle", "organisme": "Apave"}),
            json!({"id": 4, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": "contrôle"}),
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
        json!({"id": id, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": realise_par, "observations": observations})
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
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'contrôle');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (13, 1, 'annuelle_interne', '2026-03-01', 'contrôle');",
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
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Dupont')", []).unwrap();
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
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'fuite')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(3, None, Some("fuite au joint, réparée le 02/03"))];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.verifications_added, 0);
        assert_eq!(observations_verifications(&dst), vec![Some("fuite au joint, réparée le 02/03".to_string())]);
    }

    #[test]
    fn importer_payload_verification_texte_plus_court_garde_la_base() {
        let mut dst = db_avec_appareil();
        dst.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'fuite au joint')", []).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![verification(3, None, Some("fuite"))];

        importer_tout(&mut dst, &payload);

        assert_eq!(observations_verifications(&dst), vec![Some("fuite au joint".to_string())]);
    }

    #[test]
    fn importer_payload_verification_organisme_contradictoire_importee_a_part() {
        let mut dst = db_avec_appareil();
        dst.execute(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme) VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave')",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.verifications = vec![json!({"id": 3, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": "Dupont", "organisme": "Bureau Veritas"})];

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

    #[test]
    fn importer_payload_competence_ancien_fichier_non_referencee_propre_a_un_appareil() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.competences = vec![json!({"id": 50, "libelle": "Radioprotection générale", "ordre": 50})];

        importer_tout(&mut dst, &payload);

        assert_eq!(competence_ref_ajoutee(&dst).0, 1);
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
        json!({"id": id, "appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "realise_par": realise_par, "organisme": organisme})
    }

    fn base_dupont_et_apave() -> rusqlite::Connection {
        let dst = db_avec_appareil();
        dst.execute_batch(
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (5, 1, 'annuelle_interne', '2026-03-01', 'Dupont');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, organisme) VALUES (6, 1, 'annuelle_interne', '2026-03-01', 'Apave');",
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
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, observations) VALUES (12, 1, 'annuelle_interne', '2026-03-01', ?1)",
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
             VALUES (6, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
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
             VALUES (12, 1, 'annuelle_interne', '2026-03-01', 'Apave', '2026-03-01 09:00:00')",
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
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, organisme) VALUES (5, 1, 'annuelle_interne', '2026-03-01', 'Dupont', 'Apave');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (6, 1, 'annuelle_interne', '2026-03-01', 'Dupont');",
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
            "INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par) VALUES (5, 1, 'annuelle_interne', '2026-03-01', 'Dupont')",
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
            .map(|k| json!({"appareil_id": 1, "type_": "annuelle_interne", "date_realisation": "2026-03-01", "observations": format!("ligne {k}")}))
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

    #[test]
    fn importer_payload_competence_validation_future_gardee() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, validated) VALUES (7, 5, 1, 1, '2024-01-01', 1)",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.competences_travailleur = vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2099-01-01", "validated": 1})];

        importer_tout(&mut dst, &payload);

        let date: String = dst.query_row("SELECT date_validation FROM competence_travailleur WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(date, "2024-01-01");
    }

    #[test]
    fn importer_payload_competence_refusee_lignes_liees_non_importees() {
        let mut dst = base_travailleur_5();
        dst.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (900, 'Autre formation', 900)", []).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![json!({"id": 5, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})];
        payload.competences = vec![json!({"id": 900, "libelle": null})];
        payload.competences_travailleur =
            vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 900, "date_validation": "2026-01-01", "validated": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        let rattachees: i64 =
            dst.query_row("SELECT COUNT(*) FROM competence_travailleur WHERE competence_ref_id = 900", [], |r| r.get(0)).unwrap();
        assert_eq!(rattachees, 0);
        assert_eq!(resultat.competences_added, 0);
    }

    // ── Sécurité cycle 2 : lignes orphelines signalées, dates non reprises signalées ──

    fn importer_brut(conn: &mut rusqlite::Connection, payload: &ExportPayload) -> ImportResultExtended {
        let tx = conn.transaction().unwrap();
        let resultat = super::importer_payload(&tx, payload, &[], None, &Default::default(), &Default::default()).unwrap();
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
    fn importer_payload_competence_absente_du_fichier_ligne_orpheline() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.competences_travailleur =
            vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2026-01-01", "validated": 1})];

        let resultat = importer_brut(&mut dst, &payload);

        assert_eq!(compter(&dst, "competence_travailleur"), 0);
        assert_eq!(resultat.lignes_orphelines, 1);
    }

    #[test]
    fn importer_payload_competence_refusee_ligne_comptee_orpheline() {
        let mut dst = base_travailleur_5();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.competences = vec![json!({"id": 900, "libelle": null})];
        payload.competences_travailleur =
            vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 900, "date_validation": "2026-01-01", "validated": 1})];

        let resultat = importer_brut(&mut dst, &payload);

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
    fn importer_payload_competence_validation_future_non_reprise_signalee() {
        let mut dst = base_travailleur_5();
        dst.execute(
            "INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, date_validation, validated) VALUES (7, 5, 1, 1, '2024-01-01', 1)",
            [],
        ).unwrap();
        let mut payload = payload_vide();
        payload.travailleurs = vec![jean_dupont()];
        payload.competences_travailleur = vec![json!({"id": 2, "travailleur_id": 5, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2099-01-01", "validated": 1})];

        let resultat = importer_tout(&mut dst, &payload);

        assert_eq!(resultat.dates_non_reprises, vec!["Jean Dupont".to_string()]);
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

    #[test]
    fn description_fichier_absente_ou_non_textuelle_non_reprise() {
        assert_eq!(description_fichier(&json!({"libelle": "A"})), None);
        assert_eq!(description_fichier(&json!({"description": 12})), None);
    }

    #[test]
    fn description_fichier_null_ou_blancs_reprise_vide() {
        assert_eq!(description_fichier(&json!({"description": null})), Some(None));
        assert_eq!(description_fichier(&json!({"description": "   "})), Some(None));
    }

    #[test]
    fn description_fichier_500_caracteres_reprise() {
        let d = "d".repeat(crate::validators::TEXTE_IMPORT_MAX);

        assert_eq!(description_fichier(&json!({"description": d.clone()})), Some(Some(d)));
    }

    #[test]
    fn description_fichier_trop_longue_ou_controle_non_reprise() {
        let d = "d".repeat(crate::validators::TEXTE_IMPORT_MAX + 1);

        assert_eq!(description_fichier(&json!({"description": d})), None);
        assert_eq!(description_fichier(&json!({"description": "a\nb"})), None);
    }

    #[test]
    fn libelle_fichier_500_caracteres_accepte() {
        let l = "l".repeat(crate::validators::TEXTE_IMPORT_MAX);
        let c = json!({"libelle": l.clone()});

        assert_eq!(libelle_fichier(&c), Some(l.as_str()));
    }

    #[test]
    fn libelle_fichier_trop_long_ou_controle_refuse() {
        let l = "l".repeat(crate::validators::TEXTE_IMPORT_MAX + 1);

        assert_eq!(libelle_fichier(&json!({"libelle": l})), None);
        assert_eq!(libelle_fichier(&json!({"libelle": "a\u{0}b"})), None);
    }

    #[test]
    fn importer_competences_libelle_trop_long_ignore() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 20, "libelle": "x".repeat(501), "ordre": 20, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert!(res.ignorees.contains(&20));
        let n: i64 = cible.query_row("SELECT COUNT(*) FROM competence_ref WHERE id = 20", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn importer_competences_description_invalide_insere_sans_description() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 20, "libelle": "Nouvelle", "ordre": 20, "propre_appareil": 1,
            "description": "ligne 1\u{7}ligne 2"})];

        importer_comp(&mut cible, &fichier, &[]);

        let actual: Option<String> = cible.query_row("SELECT description FROM competence_ref WHERE id = 20", [], |r| r.get(0)).unwrap();
        assert_eq!(actual, None);
    }

    #[test]
    fn importer_competences_description_invalide_garde_celle_de_la_competence_initiale() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 1, "libelle": "Radioprotection", "ordre": 1, "propre_appareil": 1,
            "description": "d".repeat(501)})];

        importer_comp(&mut cible, &fichier, &[]);

        let actual: (String, Option<String>) = cible
            .query_row("SELECT libelle, description FROM competence_ref WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(actual, ("Radioprotection".to_string(), None));
    }

    fn ordres(conn: &rusqlite::Connection) -> Vec<(i64, String)> {
        let mut stmt = conn.prepare("SELECT id, CAST(ordre AS TEXT) || ':' || typeof(ordre) FROM competence_ref ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    #[test]
    fn normaliser_ordres_competences_bornes_respectees_ne_change_rien() {
        let cible = db_neuve();
        let avant = ordres(&cible);

        normaliser_ordres_competences(&cible).unwrap();

        assert_eq!(ordres(&cible), avant);
    }

    #[test]
    fn normaliser_ordres_competences_ordre_enorme_renumerote_dans_l_ordre() {
        let cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (20, 'Vieille', 9223372036854775000)", []).unwrap();
        cible.execute("UPDATE competence_ref SET ordre = 1000 WHERE id = 1", []).unwrap();

        normaliser_ordres_competences(&cible).unwrap();

        let actual: Vec<i64> = cible
            .prepare("SELECT id FROM competence_ref ORDER BY ordre").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(actual, vec![2, 3, 4, 5, 6, 7, 8, 9, 1, 20]);
        let max: i64 = cible.query_row("SELECT MAX(ordre) FROM competence_ref", [], |r| r.get(0)).unwrap();
        assert_eq!(max, 10);
    }

    #[test]
    fn normaliser_ordres_competences_ordre_negatif_et_reel_renumerote() {
        let cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (20, 'Négative', -5)", []).unwrap();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (21, 'Réelle', 2.5)", []).unwrap();

        normaliser_ordres_competences(&cible).unwrap();

        let actual: Vec<(i64, String)> = ordres(&cible).into_iter().filter(|(id, _)| [1, 2, 3, 20, 21].contains(id)).collect();
        assert_eq!(actual, vec![
            (1, "2:integer".to_string()),
            (2, "3:integer".to_string()),
            (3, "5:integer".to_string()),
            (20, "1:integer".to_string()),
            (21, "4:integer".to_string()),
        ]);
    }

    #[test]
    fn importer_competences_ordre_enorme_en_base_import_reussit_ordres_entiers() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (20, 'Vieille', 9223372036854775000)", []).unwrap();
        let fichier = vec![
            json!({"id": 1, "libelle": "Une", "ordre": 2, "propre_appareil": 1}),
            json!({"id": 2, "libelle": "Deux", "ordre": 1, "propre_appareil": 1}),
        ];

        let tx = cible.transaction().unwrap();
        let actual = importer_competences(&tx, &fichier, &[], &[]);
        tx.commit().unwrap();

        assert!(actual.is_ok(), "{:?}", actual.err());
        let hors_bornes: i64 = cible
            .query_row("SELECT COUNT(*) FROM competence_ref WHERE typeof(ordre) <> 'integer' OR ordre NOT BETWEEN 1 AND ?1", [ORDRE_MAX], |r| r.get(0))
            .unwrap();
        assert_eq!(hors_bornes, 0);
        assert_eq!(definition(&cible, 1).0, "Une");
        assert_eq!(definition(&cible, 2).0, "Deux");
    }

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

    #[test]
    fn normaliser_dates_fichier_au_competence_sans_date_validation_reste_desactivee() {
        let mut payload = payload_vide();
        payload.competences_travailleur = vec![json!({"id": 1, "date_peremption": "15/03/2027", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
    }

    #[test]
    fn normaliser_dates_fichier_au_competence_validation_illisible_reste_desactivee() {
        let mut payload = payload_vide();
        payload.competences_travailleur =
            vec![json!({"id": 1, "date_validation": "oui", "date_peremption": "15/03/2027", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
    }

    #[test]
    fn normaliser_dates_fichier_au_competence_validation_a_venir_reste_desactivee() {
        let mut payload = payload_vide();
        payload.competences_travailleur =
            vec![json!({"id": 1, "date_validation": "02/12/2026", "date_peremption": "15/03/2027", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 0);
    }

    #[test]
    fn normaliser_dates_fichier_au_competence_validation_aujourdhui_revalidee() {
        let mut payload = payload_vide();
        payload.competences_travailleur =
            vec![json!({"id": 1, "date_validation": "01/12/2026", "date_peremption": "15/03/2027", "validated": 0})];

        normaliser_dates_fichier_au(&mut payload, "2026-12-01");

        assert_eq!(payload.competences_travailleur[0]["validated"], 1);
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
        let r = super::importer_payload(&tx, payload, &[], None, delais, evaluations)?;
        tx.commit().unwrap();
        Ok(r)
    }

    fn delai_visite(conn: &rusqlite::Connection) -> Option<i64> {
        conn.query_row("SELECT delai_alerte_visite_med FROM habilitation WHERE travailleur_id = 1", [], |r| r.get(0)).unwrap()
    }

    fn delai_config(conn: &rusqlite::Connection, item: &str) -> Option<i64> {
        use rusqlite::OptionalExtension;
        conn.query_row("SELECT delai_alerte_mois FROM habilitation_config WHERE item_type = ?1", [item], |r| r.get(0))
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
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        assert_eq!(r.evaluations_added, 1);
        let ev = crate::commands::evaluation::lister_evaluations(&dst, 1).unwrap();
        assert!(ev[0].brouillon);
        assert_eq!(ev[0].items.len(), 1);
        assert_eq!(delai_visite(&dst), Some(6));
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(1), "délai par défaut différent : conflit, valeur de ce poste gardée");
        assert_eq!(crate::commands::import_delais::analyser(&dst, &payload).unwrap().len(), 1);
        assert_eq!(crate::commands::etablissement_logo::lire_logo(&dst, 1).unwrap().unwrap().mime, "image/png");
        // Réimport : rien de plus (identique).
        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();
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
        dst.execute("DELETE FROM habilitation_config WHERE item_type = 'visite_medicale'", []).unwrap();
        payload.delais_alerte.push(json!({"item_type": "visite_medicale", "delai_alerte_mois": 3}));

        let conflits = crate::commands::import_delais::analyser(&dst, &payload).unwrap();
        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].cle, "config:formation_rp_travailleur");

        importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(4), "valeur de ce poste gardée par défaut");
        assert_eq!(delai_config(&dst, "visite_medicale"), Some(3), "absent ici : repris");
        assert_ne!(delai_config(&dst, "dosimetrie_passive"), Some(2), "délai de dosimétrie obsolète ignoré");

        let choix = crate::commands::import_delais::ChoixDelais {
            delais_importes: vec!["config:formation_rp_travailleur".into()],
            delais_vus: vec![crate::commands::import_delais::DelaiVu {
                cle: "config:formation_rp_travailleur".into(),
                valeur_actuelle: Some(4),
                valeur_importee: Some(7),
            }],
        };
        importer_avec_choix(&mut dst, &payload, &choix, &Default::default()).unwrap();
        assert_eq!(delai_config(&dst, "formation_rp_travailleur"), Some(7));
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

        let r = importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();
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
        payload.delais_alerte = (0..=MAX_COMPETENCES).map(|i| json!({"cle": format!("d{i}")})).collect();

        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(TROP_DE_DELAIS));
    }

    #[test]
    fn verifier_bornes_validations_generales_d_un_ancien_export_bornees_comme_les_autres_listes() {
        // Revue sécurité cycle 1 : cette liste était lue sans les contrôles d'id des autres.
        let mut payload = payload_vide();
        payload.competences_travailleur_general = vec![json!({"id": ID_MAX + 1, "travailleur_id": 1})];
        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(HORS_BORNES));

        payload.competences_travailleur_general = (0..=MAX_LIGNES_MEME_ID).map(|_| json!({"id": 1})).collect();
        assert_eq!(verifier_bornes(&payload).err().as_deref(), Some(HORS_BORNES));

        payload.competences_travailleur_general = vec![json!({"id": 1, "travailleur_id": 1})];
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

    #[test]
    fn import_ancien_export_competence_generale_sans_type_non_importee() {
        // Revue données cycle 1 : un très ancien export (sans `propre_appareil`) ne doit pas
        // ramener une compétence générale comme compétence d'appareil.
        let mut dst = db_lot_f();
        let avant = nb_competences(&dst);
        let mut payload = payload_lot_f();
        payload.competences = vec![json!({"id": 50, "libelle": "Radioprotection ancienne", "ordre": 50})];
        payload.competences_travailleur_general =
            vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 50, "date_validation": "2024-01-01", "validated": 1})];

        importer_avec_choix(&mut dst, &payload, &Default::default(), &Default::default()).unwrap();

        assert_eq!(nb_competences(&dst), avant);
    }

    #[test]
    fn import_ancien_export_validation_appareil_plus_recente_reste_competence_d_appareil() {
        let mut dst = db_avec_appareil();
        let avant = nb_competences(&dst);
        let mut payload = payload_vide();
        payload.etablissements = vec![json!({"id": 1, "denomination": "E"})];
        payload.travailleurs = vec![json!({"id": 1, "etablissement_id": 1, "nom": "A", "prenom": "B"})];
        payload.competences = vec![json!({"id": 50, "libelle": "Compétence mixte", "ordre": 50})];
        payload.competences_travailleur = vec![json!({"id": 9, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 50, "date_validation": "2025-01-15", "validated": 1})];
        payload.competences_travailleur_general =
            vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 50, "date_validation": "2024-01-01", "validated": 1})];

        importer_tout(&mut dst, &payload);

        assert_eq!(nb_competences(&dst), avant + 1);
    }

    #[test]
    fn generales_ancien_export_generale_plus_recente_ou_seule_retenue() {
        let appareil = vec![
            json!({"competence_ref_id": 1, "date_validation": "2025-01-01"}),
            json!({"competence_ref_id": 2, "date_validation": "2023-01-01"}),
        ];
        let generales = vec![
            json!({"competence_ref_id": 1, "date_validation": "2024-01-01"}),
            json!({"competence_ref_id": 2, "date_validation": "2024-01-01"}),
            json!({"competence_ref_id": 3, "date_validation": null}),
        ];

        let ids = generales_ancien_export(&appareil, &generales);

        assert_eq!(ids, [2, 3].into_iter().collect());
    }

    #[test]
    fn export_payload_ne_serialise_pas_les_validations_generales() {
        let mut payload = payload_vide();
        payload.competences_travailleur_general = vec![json!({"id": 1})];

        let texte = serde_json::to_string(&payload).unwrap();

        assert!(!texte.contains("competences_travailleur_general"));
    }
}
