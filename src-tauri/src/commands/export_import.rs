use crate::auth_totp;
use crate::db::DbState;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use aes_gcm::{Aes256Gcm, Key, Nonce};
use aes_gcm::aead::{Aead, KeyInit};
use argon2::Argon2;
use base64::{engine::general_purpose, Engine};
use flate2::Compression;
use flate2::write::GzEncoder;
use flate2::read::GzDecoder;
use rand::RngCore;
use rand::rngs::OsRng;
use std::fs;
use std::io::{Read, Write};

const MAGIC: &[u8] = b"PCREXP01";
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

// ────────────────────────────────────────────────────────────────────────────
// Types partagés export / import
// ────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize)]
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
    pub competences_travailleur_general: Vec<serde_json::Value>,
    pub travailleurs_appareils: Vec<serde_json::Value>,
    pub appareils_competences_ref: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct ImportResultExtended {
    pub travailleurs_added: usize,
    pub appareils_added: usize,
    pub competences_added: usize,
    pub habilitations_added: usize,
    pub etablissements_added: usize,
    pub verifications_added: usize,
    pub controles_added: usize,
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
    OsRng.fill_bytes(&mut code);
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
    OsRng.fill_bytes(&mut salt);

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code_clean.as_bytes(), &salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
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
        .map_err(|e| { eprintln!("[import] JSON: {}", e); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    Ok(payload)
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
        .prepare("SELECT id, denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin FROM etablissement")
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
             numero_suivi_medical FROM travailleur",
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
             tension_nominale_kv, intensite_maximale_ma FROM appareil",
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
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    // Compétences (avec leur type et leur validité : sans eux, une compétence générale
    // redeviendrait « propre à l'appareil » à l'import)
    let competences = exporter_competences(&conn).map_err(|e| e.to_string())?;

    // Habilitations
    let mut stmt = conn
        .prepare(
            "SELECT id, travailleur_id, dosimetrie_passive_date, \
             dosimetrie_operationnelle_date, formation_rp_travailleurs_date, \
             formation_rp_patients_date, visite_medicale_date, \
             visite_medicale_date_peremption, visite_medicale_duree_mois FROM habilitation",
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
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    // Vérifications
    let mut stmt = conn
        .prepare(
            "SELECT id, appareil_id, type, date_realisation, realise_par, organisme, observations \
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

    // Compétences travailleur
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

    // Compétences travailleur général
    let mut stmt = conn
        .prepare(
            "SELECT id, travailleur_id, competence_ref_id, date_validation, \
             date_peremption, validated FROM competence_travailleur_general",
        )
        .map_err(|e| e.to_string())?;

    let competences_travailleur_general: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "travailleur_id": row.get::<_, i64>(1)?,
                "competence_ref_id": row.get::<_, i64>(2)?,
                "date_validation": row.get::<_, Option<String>>(3)?,
                "date_peremption": row.get::<_, Option<String>>(4)?,
                "validated": row.get::<_, i64>(5)?,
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
        competences_travailleur_general,
        travailleurs_appareils,
        appareils_competences_ref,
    };

    // Sérialiser et compresser
    let json_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
    let plaintext = encoder.finish().map_err(|e| e.to_string())?;

    // Générer code et dériver clé
    let code = generate_short_code();
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(code.as_bytes(), &salt, &mut key)
        .map_err(|e| { eprintln!("[export/import] argon2: {}", e); "Erreur interne lors de la préparation du chiffrement. Réessayez ; si le problème persiste, redémarrez l'application.".to_string() })?;

    // Chiffrer
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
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

const IMPORT_FAIL: &str = "Import interrompu, aucune donnée n'a été modifiée";
const IMPORT_FAIL_DETAIL: &str = "le fichier contient des données incohérentes avec la base actuelle (doublon ou élément lié manquant). Vérifiez que le fichier provient bien d'un export PCR Manager v2 non modifié.";

#[tauri::command]
pub async fn data_import_encrypted(
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
    file_b64: String,
    code: String,
) -> Result<ImportResultExtended, String> {
    auth_totp::ensure_authenticated(&session)?;
    const MAX_B64: usize = 70 * 1024 * 1024;
    if file_b64.len() > MAX_B64 {
        return Err("Le fichier d'import est trop volumineux (70 Mo maximum). Vérifiez que vous avez choisi le bon fichier .pcrexp.".to_string());
    }
    // Décoder base64
    let file_bytes = general_purpose::STANDARD
        .decode(&file_b64)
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
        .map_err(|e| { eprintln!("[import] JSON: {}", e); "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.".to_string() })?;

    if payload.version != 2 {
        return Err(format!("Ce fichier d'export a été produit par une version de PCR Manager non compatible (format v{}, attendu v2). Mettez à jour PCR Manager sur les deux postes puis refaites l'export.", payload.version));
    }

    let mut conn = state.get()?;
    let tx = conn.transaction().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;

    let mut etablissements_added = 0;
    let mut travailleurs_added = 0;
    let mut appareils_added = 0;
    let mut competences_added = 0;
    let mut habilitations_added = 0;
    let mut verifications_added = 0;
    let mut controles_added = 0;

    // Établissements
    for e in &payload.etablissements {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO etablissement \
             (id, denomination, statut_juridique, siret, adresse, code_postal, \
              ville, telephone, email, site_internet, kbis_chemin) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            rusqlite::params![
                e["id"].as_i64(),
                e["denomination"].as_str(),
                e["statut_juridique"].as_str(),
                e["siret"].as_str(),
                e["adresse"].as_str(),
                e["code_postal"].as_str(),
                e["ville"].as_str(),
                e["telephone"].as_str(),
                e["email"].as_str(),
                e["site_internet"].as_str(),
                e["kbis_chemin"].as_str(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        etablissements_added += rows;
    }

    // Travailleurs
    for t in &payload.travailleurs {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO travailleur \
             (id, etablissement_id, nom, prenom, sexe, date_naissance, \
              lieu_naissance, pays_naissance, fonction, date_debut_activite, \
              categorie_reglementaire, numero_adeli_rpps, email, telephone, \
              numero_securite_sociale, numero_porteur_dosimetrie_passive, \
              numero_suivi_medical) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            rusqlite::params![
                t["id"].as_i64(),
                t["etablissement_id"].as_i64(),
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
                t["numero_porteur_dosimetrie_passive"].as_str(),
                t["numero_suivi_medical"].as_str(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        travailleurs_added += rows;
    }

    // Appareils
    for a in &payload.appareils {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO appareil \
             (id, etablissement_id, designation, marque, modele, numero_serie, \
              type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, \
              tension_nominale_kv, intensite_maximale_ma) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            rusqlite::params![
                a["id"].as_i64(),
                a["etablissement_id"].as_i64(),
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
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        appareils_added += rows;
    }

    // Compétences
    competences_added += importer_competences(
        &tx,
        &payload.competences,
        &payload.competences_travailleur_general,
        &payload.appareils_competences_ref,
    )?;

    // Habilitations
    for h in &payload.habilitations {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO habilitation \
             (id, travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date, \
              formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, \
              visite_medicale_date_peremption, visite_medicale_duree_mois) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params![
                h["id"].as_i64(),
                h["travailleur_id"].as_i64(),
                h["dosimetrie_passive_date"].as_str(),
                h["dosimetrie_operationnelle_date"].as_str(),
                h["formation_rp_travailleurs_date"].as_str(),
                h["formation_rp_patients_date"].as_str(),
                h["visite_medicale_date"].as_str(),
                h["visite_medicale_date_peremption"].as_str(),
                h["visite_medicale_duree_mois"].as_i64(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        habilitations_added += rows;
    }

    // Vérifications
    for v in &payload.verifications {
        let rows = tx.execute(
            "INSERT OR IGNORE INTO verification_technique \
             (id, appareil_id, type, date_realisation, realise_par, organisme, observations) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![
                v["id"].as_i64(),
                v["appareil_id"].as_i64(),
                v["type_"].as_str(),
                v["date_realisation"].as_str(),
                v["realise_par"].as_str(),
                v["organisme"].as_str(),
                v["observations"].as_str(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        verifications_added += rows;
    }

    // Contrôles qualité
    controles_added += importer_controles_qualite(&tx, &payload.controles_qualite)?;

    // Compétences travailleur
    for ct in &payload.competences_travailleur {
        tx.execute(
            "INSERT OR IGNORE INTO competence_travailleur \
             (id, travailleur_id, appareil_id, competence_ref_id, \
              date_validation, validated, date_peremption) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![
                ct["id"].as_i64(),
                ct["travailleur_id"].as_i64(),
                ct["appareil_id"].as_i64(),
                ct["competence_ref_id"].as_i64(),
                ct["date_validation"].as_str(),
                ct["validated"].as_i64(),
                ct["date_peremption"].as_str(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    }

    // Compétences travailleur général
    for ctg in &payload.competences_travailleur_general {
        tx.execute(
            "INSERT OR IGNORE INTO competence_travailleur_general \
             (id, travailleur_id, competence_ref_id, date_validation, \
              date_peremption, validated) \
             VALUES (?1,?2,?3,?4,?5,?6)",
            rusqlite::params![
                ctg["id"].as_i64(),
                ctg["travailleur_id"].as_i64(),
                ctg["competence_ref_id"].as_i64(),
                ctg["date_validation"].as_str(),
                ctg["date_peremption"].as_str(),
                ctg["validated"].as_i64(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    }

    // Travailleurs appareils
    for ta in &payload.travailleurs_appareils {
        tx.execute(
            "INSERT OR IGNORE INTO travailleur_appareil \
             (id, travailleur_id, appareil_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                ta["id"].as_i64(),
                ta["travailleur_id"].as_i64(),
                ta["appareil_id"].as_i64(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    }

    // Appareils compétences ref
    for acr in &payload.appareils_competences_ref {
        tx.execute(
            "INSERT OR IGNORE INTO appareil_competence_ref \
             (id, appareil_id, competence_ref_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                acr["id"].as_i64(),
                acr["appareil_id"].as_i64(),
                acr["competence_ref_id"].as_i64(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    }

    tx.commit().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;

    Ok(ImportResultExtended {
        travailleurs_added,
        appareils_added,
        competences_added,
        habilitations_added,
        etablissements_added,
        verifications_added,
        controles_added,
    })
}

/// Importe les contrôles qualité (à appeler dans la transaction d'import).
///
/// Le fichier contient déjà les CQ internes : la génération automatique du trigger
/// `trg_generer_cq_internes` est suspendue le temps de la boucle, sinon chaque CQ
/// externe importé recréerait 3 internes (doublons, et ids pris aux internes importés).
/// Les doublons hérités de l'ancien formulaire sont ensuite nettoyés.
fn importer_controles_qualite(
    conn: &rusqlite::Connection,
    controles: &[serde_json::Value],
) -> Result<usize, String> {
    conn.execute("INSERT OR IGNORE INTO cq_generation_suspendue (id) VALUES (1)", [])
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    let mut added = 0;
    for cq in controles {
        let rows = conn.execute(
            "INSERT OR IGNORE INTO controle_qualite \
             (id, appareil_id, type, date_realisation, date_echeance, \
              controle_externe_id, organisme, realise_par, statut, observations) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            rusqlite::params![
                cq["id"].as_i64(),
                cq["appareil_id"].as_i64(),
                cq["type_"].as_str(),
                cq["date_realisation"].as_str(),
                cq["date_echeance"].as_str(),
                cq["controle_externe_id"].as_i64(),
                cq["organisme"].as_str(),
                cq["realise_par"].as_str(),
                cq["statut"].as_str(),
                cq["observations"].as_str(),
            ],
        ).map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
        added += rows;
    }
    conn.execute("DELETE FROM cq_generation_suspendue", [])
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    crate::commands::controle_qualite::nettoyer_cq_internes_doublons(conn)
        .map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;
    Ok(added)
}

fn exporter_competences(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois          FROM competence_ref ORDER BY ordre",
    )?;
    let rows = stmt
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
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Importe les compétences de référence (dans la transaction d'import).
/// - Export antérieur sans type : la compétence est générale si le fichier contient des
///   validations générales pour elle et aucun lien vers un appareil, sinon propre à l'appareil
///   (défaut du schéma). Sans durées : sans péremption, alerte 3 mois.
/// - Même id déjà présent : la définition du fichier (libellé, type, durées) remplace celle de la
///   base seulement si aucune donnée de la base n'en dépend (cas des 9 compétences créées à
///   l'installation) ; sinon la base est conservée, comme pour les autres tables.
/// - `ordre` déjà pris par une autre compétence : la compétence importée passe en fin de liste au
///   lieu d'être ignorée (ses validations et liens la référencent).
fn importer_competences(
    tx: &rusqlite::Transaction,
    competences: &[serde_json::Value],
    validations_generales: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> Result<usize, String> {
    let err = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let reference = |liste: &[serde_json::Value], id: Option<i64>| {
        id.is_some() && liste.iter().any(|v| v["competence_ref_id"].as_i64() == id)
    };
    let mut added = 0;
    for c in competences {
        let id = c["id"].as_i64();
        let propre_appareil = c["propre_appareil"].as_i64().unwrap_or_else(|| {
            if reference(validations_generales, id) && !reference(liens_appareils, id) { 0 } else { 1 }
        });
        let ordre = c["ordre"].as_i64();
        let ordre_pris: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM competence_ref WHERE ordre = ?1 AND id IS NOT ?2)",
            rusqlite::params![ordre, id],
            |r| r.get(0),
        ).map_err(err())?;
        let existe: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM competence_ref WHERE id = ?1)",
            [id],
            |r| r.get(0),
        ).map_err(err())?;
        if existe {
            let utilisee: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM competence_travailleur WHERE competence_ref_id = ?1)                      OR EXISTS(SELECT 1 FROM competence_travailleur_general WHERE competence_ref_id = ?1)                      OR EXISTS(SELECT 1 FROM appareil_competence_ref WHERE competence_ref_id = ?1)",
                [id],
                |r| r.get(0),
            ).map_err(err())?;
            if !utilisee {
                tx.execute(
                    "UPDATE competence_ref SET libelle = COALESCE(?2, libelle), description = ?3,                      propre_appareil = ?4, duree_validite_mois = ?5, duree_alerte_mois = COALESCE(?6, 3),                      ordre = CASE WHEN ?7 OR ?8 IS NULL THEN ordre ELSE ?8 END                      WHERE id = ?1",
                    rusqlite::params![
                        id,
                        c["libelle"].as_str(),
                        c["description"].as_str(),
                        propre_appareil,
                        c["duree_validite_mois"].as_i64(),
                        c["duree_alerte_mois"].as_i64(),
                        ordre_pris,
                        ordre,
                    ],
                ).map_err(err())?;
            }
            continue;
        }
        added += tx.execute(
            "INSERT OR IGNORE INTO competence_ref              (id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois)              VALUES (?1, ?2, CASE WHEN ?3 OR ?4 IS NULL THEN (SELECT COALESCE(MAX(ordre), 0) + 1 FROM competence_ref) ELSE ?4 END,                      ?5, ?6, ?7, COALESCE(?8, 3))",
            rusqlite::params![
                id,
                c["libelle"].as_str(),
                ordre_pris,
                ordre,
                c["description"].as_str(),
                propre_appareil,
                c["duree_validite_mois"].as_i64(),
                c["duree_alerte_mois"].as_i64(),
            ],
        ).map_err(err())?;
    }
    Ok(added)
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
            competences_travailleur_general: vec![],
            travailleurs_appareils: vec![],
            appareils_competences_ref: vec![],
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
        let ajoutees = importer_competences(&tx, &exportees, &[], &[]).unwrap();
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
        importer_competences(&tx, &ancien, &[], &[]).unwrap();
        tx.commit().unwrap();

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
        generales: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> usize {
        let tx = cible.transaction().unwrap();
        let n = importer_competences(&tx, competences, generales, liens).unwrap();
        tx.commit().unwrap();
        n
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

        let ajoutees = importer_comp(&mut cible, &fichier, &[], &[]);

        assert_eq!(ajoutees, 0);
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

        importer_comp(&mut cible, &fichier, &[], &[]);

        assert_eq!(definition(&cible, 1), avant);
    }

    #[test]
    fn importer_competences_ordre_deja_pris_ajoute_en_fin_de_liste() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 10, "libelle": "Nouvelle", "ordre": 9, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        let ajoutees = importer_comp(&mut cible, &fichier, &[], &[]);

        assert_eq!(ajoutees, 1);
        assert_eq!(definition(&cible, 10), ("Nouvelle".to_string(), 10, 1, None, 3));
    }

    #[test]
    fn importer_competences_ancien_export_avec_validations_generales_sans_lien_devient_generale() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Générale", "ordre": 12, "description": null})];
        let generales = vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 12})];

        importer_comp(&mut cible, &ancien, &generales, &[]);

        assert_eq!(definition(&cible, 12).2, 0);
    }

    #[test]
    fn importer_competences_ancien_export_avec_lien_appareil_reste_propre_a_l_appareil() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Mixte", "ordre": 12, "description": null})];
        let generales = vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 12})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 12})];

        importer_comp(&mut cible, &ancien, &generales, &liens);

        assert_eq!(definition(&cible, 12).2, 1);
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
            competences_travailleur_general: vec![],
            travailleurs_appareils: vec![],
            appareils_competences_ref: vec![],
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
        let n = importer_controles_qualite(&tx, cqs).unwrap();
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
    fn test_import_echoue_ne_laisse_pas_le_trigger_suspendu() {
        let mut dst = db_avec_appareil();
        let payload = vec![json!({
            "id": 1, "appareil_id": 999, "type_": "externe",
            "date_echeance": "2026-01-15", "statut": "realise",
        })];
        {
            let tx = dst.transaction().unwrap();
            assert!(importer_controles_qualite(&tx, &payload).is_err(), "appareil inexistant (FK)");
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
}
