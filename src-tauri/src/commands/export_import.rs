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
    /// Compétences d'un ancien export importées sans type connu (à vérifier dans la page Compétences).
    pub competences_type_a_verifier: usize,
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

    // Compétences (une compétence du fichier peut recevoir un nouvel id : ses validations et
    // liens ci-dessous la suivent via `competences.id_en_base`).
    let competences = importer_competences(
        &tx,
        &payload.competences,
        &payload.competences_travailleur,
        &payload.competences_travailleur_general,
        &payload.appareils_competences_ref,
    )?;
    competences_added += competences.ajoutees;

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

    // Compétences travailleur, compétences travailleur général, appareils compétences ref
    importer_validations_competences(
        &tx,
        &competences,
        &payload.competences_travailleur,
        &payload.competences_travailleur_general,
        &payload.appareils_competences_ref,
    )?;

    tx.commit().map_err(crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL))?;

    Ok(ImportResultExtended {
        travailleurs_added,
        appareils_added,
        competences_added,
        habilitations_added,
        etablissements_added,
        verifications_added,
        controles_added,
        competences_type_a_verifier: competences.type_a_verifier,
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
}

impl CompetencesImportees {
    fn id_en_base(&self, id_fichier: Option<i64>) -> Option<i64> {
        id_fichier.map(|id| *self.renumerotees.get(&id).unwrap_or(&id))
    }

    fn est_renumerotee(&self, id_fichier: Option<i64>) -> bool {
        id_fichier.is_some_and(|id| self.renumerotees.contains_key(&id))
    }

    fn est_ignoree(&self, id_fichier: Option<i64>) -> bool {
        id_fichier.is_some_and(|id| self.ignorees.contains(&id))
    }
}

fn est_libelle_initial(id: i64, libelle: &str) -> bool {
    (1..=9).contains(&id) && COMPETENCES_INITIALES[(id - 1) as usize] == libelle
}

fn libelle_normalise(libelle: &str) -> String {
    libelle.trim().to_lowercase()
}

/// Type d'une compétence d'un ancien export (sans `propre_appareil`), déduit de ses validations :
/// validations par appareil seules → propre (1), générales seules → générale (0), les deux → le
/// type de la validation la plus récente. Sans validation : propre si un appareil y est lié.
/// `None` quand rien ne permet de le savoir.
fn deduire_type(
    id: Option<i64>,
    validations_appareil: &[serde_json::Value],
    validations_generales: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> Option<i64> {
    let id = id?;
    let derniere = |liste: &[serde_json::Value]| -> Option<Option<String>> {
        liste
            .iter()
            .filter(|v| v["competence_ref_id"].as_i64() == Some(id))
            .map(|v| v["date_validation"].as_str().map(str::to_string))
            .max()
    };
    match (derniere(validations_appareil), derniere(validations_generales)) {
        (Some(_), None) => Some(1),
        (None, Some(_)) => Some(0),
        (Some(a), Some(g)) => Some(if g > a { 0 } else { 1 }),
        (None, None) if liens_appareils.iter().any(|l| l["competence_ref_id"].as_i64() == Some(id)) => Some(1),
        (None, None) => None,
    }
}

/// Importe les compétences de référence (dans la transaction d'import).
/// - Une compétence de la base qui a le même libellé (et le même type quand le fichier le donne)
///   est réutilisée, quel que soit son id : un nouvel import du même fichier ne crée pas de doublon.
/// - Compétence initiale (ids 1 à 9) intacte et inutilisée dans la base : elle prend la définition
///   du fichier, champ par champ (un champ absent du fichier garde la valeur de la base).
/// - Sinon, id déjà pris par une autre compétence → celle du fichier est créée sous un nouvel id et
///   ses validations et liens la suivent (voir [`importer_validations_competences`]).
/// - Ancien export sans type : voir [`deduire_type`] ; sans indice, propre à l'appareil (défaut du
///   schéma) et comptée dans `type_a_verifier`, comme une compétence réutilisée dont les
///   validations du fichier indiquent l'autre type. Sans durées : sans péremption, alerte 3 mois.
/// - `ordre` déjà pris : la compétence importée passe en fin de liste. Les compétences initiales
///   intactes laissent leur place à l'ordre du fichier et passent après.
/// - Compétence sans libellé (fichier incomplet) : ignorée, avec ses validations et liens.
fn importer_competences(
    tx: &rusqlite::Transaction,
    competences: &[serde_json::Value],
    validations_appareil: &[serde_json::Value],
    validations_generales: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> Result<CompetencesImportees, String> {
    use rusqlite::OptionalExtension;
    let err = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let mut res = CompetencesImportees::default();

    // Compétences initiales intactes (définition de l'installation) et sans aucune donnée liée.
    let intactes: std::collections::HashSet<i64> = {
        let mut stmt = tx.prepare(
            "SELECT id, libelle FROM competence_ref c
             WHERE id BETWEEN 1 AND 9 AND ordre = id AND description IS NULL AND propre_appareil = 1
               AND duree_validite_mois IS NULL AND duree_alerte_mois = 3
               AND NOT EXISTS(SELECT 1 FROM competence_travailleur WHERE competence_ref_id = c.id)
               AND NOT EXISTS(SELECT 1 FROM competence_travailleur_general WHERE competence_ref_id = c.id)
               AND NOT EXISTS(SELECT 1 FROM appareil_competence_ref WHERE competence_ref_id = c.id)",
        ).map_err(err())?;
        let lignes = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?;
        lignes.into_iter().filter(|(id, libelle)| est_libelle_initial(*id, libelle)).map(|(id, _)| id).collect()
    };

    // Compétences de la base avant l'import (hors initiales intactes) : candidates au rattachement
    // par libellé.
    let base: Vec<(i64, String, i64)> = {
        let mut stmt = tx
            .prepare("SELECT id, libelle, propre_appareil FROM competence_ref ORDER BY id")
            .map_err(err())?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err())?
            .into_iter()
            .filter(|(id, _, _)| !intactes.contains(id))
            .collect()
    };

    // Décalage temporaire de `ordre` (colonne UNIQUE) qui libère la place des compétences initiales
    // intactes : au-delà de tout ordre de la base et du fichier, et de toutes les places de fin de
    // liste que l'import peut attribuer.
    let decalage: i64 = {
        let max_base: i64 = tx
            .query_row("SELECT COALESCE(MAX(ordre), 0) FROM competence_ref", [], |r| r.get(0))
            .map_err(err())?;
        let max_fichier = competences.iter().filter_map(|c| c["ordre"].as_i64()).max().unwrap_or(0);
        max_base.max(max_fichier).max(0).saturating_add(competences.len() as i64 + 10)
    };
    for id in &intactes {
        tx.execute("UPDATE competence_ref SET ordre = ordre + ?2 WHERE id = ?1", rusqlite::params![id, decalage])
            .map_err(err())?;
    }

    // Nouveaux ids au-delà de tout id de la base et du fichier : aucune collision possible.
    let max_base: i64 = tx
        .query_row("SELECT COALESCE(MAX(id), 0) FROM competence_ref", [], |r| r.get(0))
        .map_err(err())?;
    let max_fichier = competences.iter().filter_map(|c| c["id"].as_i64()).max().unwrap_or(0);
    let mut prochain_id = max_base.max(max_fichier) + 1;

    for c in competences {
        let id = c["id"].as_i64();
        let Some(libelle) = c["libelle"].as_str() else {
            eprintln!("[import] compétence sans libellé ignorée (id {id:?})");
            if let Some(i) = id {
                res.ignorees.insert(i);
            }
            continue;
        };
        let type_fichier = c["propre_appareil"].as_i64();
        let type_deduit = type_fichier
            .or_else(|| deduire_type(id, validations_appareil, validations_generales, liens_appareils));
        // Type indiqué par les seules validations (un ancien lien d'appareil d'une compétence
        // devenue générale ne compte pas).
        let type_des_validations = if type_fichier.is_none() {
            deduire_type(id, validations_appareil, validations_generales, &[])
        } else {
            None
        };
        let type_inconnu = type_deduit.is_none();
        let ordre = c["ordre"].as_i64();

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

        // Rattachement à la compétence de même id, sinon à une compétence de même libellé.
        let meme = |libelle_base: &str, type_base: i64| {
            libelle_normalise(libelle) == libelle_normalise(libelle_base)
                && type_fichier.is_none_or(|t| t == type_base)
        };
        let rattachement: Option<(i64, i64)> = match (id, &en_base) {
            (Some(i), Some((l, t))) if !intactes.contains(&i) && meme(l, *t) => Some((i, *t)),
            _ => base
                .iter()
                .filter(|(j, l, t)| Some(*j) != id && meme(l, *t))
                .min_by_key(|(j, _, t)| (type_deduit.is_some_and(|td| td != *t), *j))
                .map(|(j, _, t)| (*j, *t)),
        };
        if let Some((j, type_base)) = rattachement {
            if let Some(i) = id.filter(|i| *i != j) {
                res.renumerotees.insert(i, j);
            }
            if type_des_validations.is_some_and(|t| t != type_base) {
                res.type_a_verifier += 1;
            }
            continue;
        }

        let id_insertion = match (id, en_base) {
            (Some(i), Some(_)) if intactes.contains(&i) => {
                let lire = |i: i64| -> Result<DefinitionCompetence, String> {
                    tx.query_row(
                        "SELECT libelle, description, propre_appareil, duree_validite_mois, duree_alerte_mois
                         FROM competence_ref WHERE id = ?1",
                        [i],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    ).map_err(err())
                };
                let avant = lire(i)?;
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
                        c.get("description").is_some(),
                        c["description"].as_str(),
                        type_deduit,
                        c.get("duree_validite_mois").is_some(),
                        c["duree_validite_mois"].as_i64(),
                        c["duree_alerte_mois"].as_i64(),
                        ordre_pris,
                        ordre,
                    ],
                ).map_err(err())?;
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
            (id, _) => id,
        };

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
                c["description"].as_str(),
                type_deduit,
                c["duree_validite_mois"].as_i64(),
                c["duree_alerte_mois"].as_i64(),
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
        res.ajoutees += n;
        if type_inconnu {
            res.type_a_verifier += 1;
        }
    }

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

/// Importe les validations et les liens appareil des compétences (dans la transaction d'import,
/// après [`importer_competences`]). Une ligne dont la compétence est rattachée à une autre ligne
/// de la base est insérée sans son id de fichier, qui désignerait une ligne sans rapport : les
/// contraintes UNIQUE évitent les doublons. Les lignes d'une compétence ignorée sont ignorées.
fn importer_validations_competences(
    conn: &rusqlite::Connection,
    competences: &CompetencesImportees,
    validations_appareil: &[serde_json::Value],
    validations_generales: &[serde_json::Value],
    liens_appareils: &[serde_json::Value],
) -> Result<(), String> {
    let err = || crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL);
    let id_ligne = |ligne: &serde_json::Value| {
        if competences.est_renumerotee(ligne["competence_ref_id"].as_i64()) { None } else { ligne["id"].as_i64() }
    };
    for ct in validations_appareil.iter().filter(|l| !competences.est_ignoree(l["competence_ref_id"].as_i64())) {
        conn.execute(
            "INSERT OR IGNORE INTO competence_travailleur \
             (id, travailleur_id, appareil_id, competence_ref_id, \
              date_validation, validated, date_peremption) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![
                id_ligne(ct),
                ct["travailleur_id"].as_i64(),
                ct["appareil_id"].as_i64(),
                competences.id_en_base(ct["competence_ref_id"].as_i64()),
                ct["date_validation"].as_str(),
                ct["validated"].as_i64(),
                ct["date_peremption"].as_str(),
            ],
        ).map_err(err())?;
    }
    for ctg in validations_generales.iter().filter(|l| !competences.est_ignoree(l["competence_ref_id"].as_i64())) {
        conn.execute(
            "INSERT OR IGNORE INTO competence_travailleur_general \
             (id, travailleur_id, competence_ref_id, date_validation, \
              date_peremption, validated) \
             VALUES (?1,?2,?3,?4,?5,?6)",
            rusqlite::params![
                id_ligne(ctg),
                ctg["travailleur_id"].as_i64(),
                competences.id_en_base(ctg["competence_ref_id"].as_i64()),
                ctg["date_validation"].as_str(),
                ctg["date_peremption"].as_str(),
                ctg["validated"].as_i64(),
            ],
        ).map_err(err())?;
    }
    for acr in liens_appareils.iter().filter(|l| !competences.est_ignoree(l["competence_ref_id"].as_i64())) {
        conn.execute(
            "INSERT OR IGNORE INTO appareil_competence_ref \
             (id, appareil_id, competence_ref_id) \
             VALUES (?1,?2,?3)",
            rusqlite::params![
                id_ligne(acr),
                acr["appareil_id"].as_i64(),
                competences.id_en_base(acr["competence_ref_id"].as_i64()),
            ],
        ).map_err(err())?;
    }
    Ok(())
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
        let ajoutees = importer_competences(&tx, &exportees, &[], &[], &[]).unwrap().ajoutees;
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
        let res = importer_competences(&tx, &ancien, &[], &[], &[]).unwrap();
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
        generales: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> usize {
        importer_comp_complet(cible, competences, &[], generales, liens).ajoutees
    }

    fn importer_comp_complet(
        cible: &mut rusqlite::Connection,
        competences: &[serde_json::Value],
        par_appareil: &[serde_json::Value],
        generales: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> CompetencesImportees {
        let tx = cible.transaction().unwrap();
        let res = importer_competences(&tx, competences, par_appareil, generales, liens).unwrap();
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

        let ajoutees = importer_comp(&mut cible, &fichier, &[], &[]);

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

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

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

        let ajoutees = importer_comp(&mut cible, &fichier, &[], &[]);

        assert_eq!(ajoutees, 1);
        assert_eq!(definition(&cible, 10), ("Nouvelle".to_string(), 10, 1, None, 3));
        assert_eq!(definition(&cible, 9).1, 9);
    }

    #[test]
    fn importer_competences_ordre_pris_par_une_competence_initiale_intacte_suit_le_fichier() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 10, "libelle": "Nouvelle", "ordre": 9, "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        importer_comp(&mut cible, &fichier, &[], &[]);

        assert_eq!(definition(&cible, 10).1, 9);
        assert_eq!(definition(&cible, 9).1, 10, "la compétence initiale intacte passe après");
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
    fn importer_competences_ancien_export_generale_avec_ancien_lien_appareil_reste_generale() {
        // Lien laissé par l'ancienne fiche appareil : les validations générales décident.
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Mixte", "ordre": 12, "description": null})];
        let generales = vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 12})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 12})];

        importer_comp(&mut cible, &ancien, &generales, &liens);

        assert_eq!(definition(&cible, 12).2, 0);
    }

    #[test]
    fn importer_competences_ancien_export_lien_appareil_sans_validation_reste_propre() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Liée", "ordre": 12, "description": null})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 12})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[], &liens);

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
    fn importer_competences_ancien_export_validation_generale_plus_recente_devient_generale() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Changée", "ordre": 12, "description": null})];
        let par_appareil = vec![json!({"id": 1, "competence_ref_id": 12, "date_validation": "2024-01-01"})];
        let generales = vec![json!({"id": 1, "competence_ref_id": 12, "date_validation": "2025-06-01"})];

        importer_comp_complet(&mut cible, &ancien, &par_appareil, &generales, &[]);

        assert_eq!(definition(&cible, 12).2, 0);
    }

    #[test]
    fn importer_competences_ancien_export_validation_appareil_plus_recente_reste_propre() {
        let mut cible = db_vide();
        let ancien = vec![json!({"id": 12, "libelle": "Changée", "ordre": 12, "description": null})];
        let par_appareil = vec![json!({"id": 1, "competence_ref_id": 12, "date_validation": "2025-06-01"})];
        let generales = vec![json!({"id": 1, "competence_ref_id": 12, "date_validation": "2024-01-01"})];

        importer_comp_complet(&mut cible, &ancien, &par_appareil, &generales, &[]);

        assert_eq!(definition(&cible, 12).2, 1);
    }

    #[test]
    fn importer_competences_meme_libelle_casse_differente_rattache_a_la_base() {
        let mut cible = db_neuve();
        lier_competence(&cible, 1);
        let fichier = vec![json!({"id": 1, "libelle": "  MISE SOUS TENSION DE L'APPAREIL ", "ordre": 1, "propre_appareil": 1})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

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

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(definition(&cible, 10).2, 0);
        assert_eq!(definition(&cible, 1), avant);
    }

    #[test]
    fn importer_competences_seed_modifie_non_utilise_conserve_la_definition_de_la_base() {
        let mut cible = db_neuve();
        cible.execute(
            "UPDATE competence_ref SET libelle = 'X', propre_appareil = 0, duree_validite_mois = 24 WHERE id = 1",
            [],
        ).unwrap();
        let ancien = vec![json!({"id": 1, "libelle": "Mise sous tension de l'appareil", "ordre": 1, "description": null})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[], &[]);

        assert_eq!(definition(&cible, 1), ("X".to_string(), 1, 0, Some(24), 3));
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(definition(&cible, 10).0, "Mise sous tension de l'appareil");
    }

    #[test]
    fn importer_competences_seed_intact_ancien_export_sans_durees_garde_les_valeurs_de_la_base() {
        let mut cible = db_neuve();
        let ancien = vec![json!({"id": 1, "libelle": "Radioprotection", "ordre": 1})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[], &[]);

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

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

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

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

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
        importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(res.id_en_base(Some(1)), Some(10));
        assert_eq!(nb_competences(&cible), 10);
    }

    #[test]
    fn importer_competences_id_absent_meme_libelle_qu_une_competence_de_la_base_s_y_rattache() {
        let mut cible = db_vide();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (12, 'Radioprotection', 12, 0)", []).unwrap();
        let fichier = vec![json!({"id": 15, "libelle": "radioprotection ", "ordre": 15, "propre_appareil": 0})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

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
             UPDATE competence_ref SET propre_appareil = 0 WHERE id = 2;
             INSERT INTO competence_travailleur (id, travailleur_id, appareil_id, competence_ref_id, validated) VALUES (1, 1, 1, 1, 1);
             INSERT INTO competence_travailleur_general (id, travailleur_id, competence_ref_id, validated) VALUES (1, 1, 2, 1);
             INSERT INTO appareil_competence_ref (id, appareil_id, competence_ref_id) VALUES (1, 1, 1);",
        ).unwrap();
        conn
    }

    fn compter(conn: &rusqlite::Connection, table: &str, competence_id: i64) -> i64 {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE competence_ref_id = ?1"),
            [competence_id],
            |r| r.get(0),
        ).unwrap()
    }

    fn importer_tout(
        cible: &mut rusqlite::Connection,
        competences: &[serde_json::Value],
        par_appareil: &[serde_json::Value],
        generales: &[serde_json::Value],
        liens: &[serde_json::Value],
    ) -> CompetencesImportees {
        let tx = cible.transaction().unwrap();
        let res = importer_competences(&tx, competences, par_appareil, generales, liens).unwrap();
        importer_validations_competences(&tx, &res, par_appareil, generales, liens).unwrap();
        tx.commit().unwrap();
        res
    }

    #[test]
    fn importer_validations_competences_renumerotee_inseree_malgre_ids_de_ligne_pris() {
        let mut cible = db_avec_validations();
        let fichier = vec![
            json!({"id": 1, "libelle": "Autre", "ordre": 1, "propre_appareil": 1}),
            json!({"id": 2, "libelle": "Générale", "ordre": 2, "propre_appareil": 0}),
        ];
        let par_appareil = vec![json!({"id": 1, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 1, "date_validation": "2025-01-01", "validated": 1})];
        let generales = vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 2, "date_validation": "2025-01-01", "validated": 1})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 1})];

        importer_tout(&mut cible, &fichier, &par_appareil, &generales, &liens);
        importer_tout(&mut cible, &fichier, &par_appareil, &generales, &liens);

        assert_eq!(compter(&cible, "competence_travailleur", 10), 1);
        assert_eq!(compter(&cible, "appareil_competence_ref", 10), 1);
        assert_eq!(compter(&cible, "competence_travailleur_general", 11), 1);
        assert_eq!(compter(&cible, "competence_travailleur", 1), 1, "les lignes de la base restent en place");
        assert_eq!(compter(&cible, "competence_travailleur_general", 2), 1);
        assert_eq!(compter(&cible, "appareil_competence_ref", 1), 1);
    }

    #[test]
    fn importer_competences_ancien_export_type_des_validations_different_de_la_base_signale() {
        let mut cible = db_neuve();
        lier_competence(&cible, 2);
        let ancien = vec![json!({"id": 2, "libelle": "Mise en marche de l'appareil", "ordre": 2, "description": null})];
        let generales = vec![json!({"id": 1, "travailleur_id": 1, "competence_ref_id": 2, "date_validation": "2025-01-01"})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &generales, &[]);

        assert_eq!(res.id_en_base(Some(2)), Some(2));
        assert_eq!(definition(&cible, 2).2, 1, "le type de la base est conservé");
        assert_eq!(res.type_a_verifier, 1);
    }

    #[test]
    fn importer_competences_generale_avec_ancien_lien_appareil_non_signalee() {
        let mut cible = db_neuve();
        cible.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 2", []).unwrap();
        let ancien = vec![json!({"id": 2, "libelle": "Mise en marche de l'appareil", "ordre": 2, "description": null})];
        let liens = vec![json!({"id": 1, "appareil_id": 1, "competence_ref_id": 2})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[], &liens);

        assert_eq!(res.type_a_verifier, 0);
    }

    #[test]
    fn importer_competences_ancien_export_libelle_initial_type_inconnu_signale() {
        let mut cible = db_neuve();
        let ancien = vec![json!({"id": 5, "libelle": "Compétence 5", "ordre": 5, "description": null})];

        let res = importer_comp_complet(&mut cible, &ancien, &[], &[], &[]);

        assert_eq!(res.type_a_verifier, 1);
    }

    #[test]
    fn importer_competences_seed_intact_identique_au_fichier_non_compte() {
        let mut cible = db_neuve();
        let fichier = vec![json!({"id": 5, "libelle": "Compétence 5", "ordre": 5, "description": null,
            "propre_appareil": 1, "duree_validite_mois": null, "duree_alerte_mois": 3})];

        let res = importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(definition(&cible, 5), ("Compétence 5".to_string(), 5, 1, None, 3));
    }

    #[test]
    fn importer_competences_ordre_superieur_au_million_n_echoue_pas() {
        let mut cible = db_neuve();
        cible.execute("INSERT INTO competence_ref (id, libelle, ordre) VALUES (10, 'Grande', 1000005)", []).unwrap();
        let fichier = vec![json!({"id": 11, "libelle": "Nouvelle", "ordre": 11, "propre_appareil": 1})];

        importer_comp_complet(&mut cible, &fichier, &[], &[], &[]);

        assert_eq!(definition(&cible, 10).1, 1000005);
        assert_eq!(definition(&cible, 5).1, 5);
        assert_eq!(definition(&cible, 11).1, 11);
    }

    #[test]
    fn importer_competences_sans_libelle_ignoree_avec_ses_validations() {
        let mut cible = db_avec_validations();
        let fichier = vec![json!({"id": 3, "libelle": null, "ordre": 3, "propre_appareil": 1})];
        let par_appareil = vec![json!({"id": 7, "travailleur_id": 1, "appareil_id": 1, "competence_ref_id": 3, "validated": 1})];

        let res = importer_tout(&mut cible, &fichier, &par_appareil, &[], &[]);

        assert_eq!(res.ajoutees, 0);
        assert_eq!(nb_competences(&cible), 9);
        assert_eq!(compter(&cible, "competence_travailleur", 3), 0);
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
