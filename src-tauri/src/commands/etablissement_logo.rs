//! Logo de l'établissement (en-tête des PDF d'évaluation, lot F).
//!
//! Décision de l'utilisateur (05/12/2026) : le logo est stocké DANS la base chiffrée (jamais
//! comme fichier en clair sur le disque), inclus dans la sauvegarde chiffrée ; son type (PNG ou
//! JPEG, reconnu à son contenu) et sa taille sont vérifiés. Sans logo, le PDF n'en a pas.

use crate::auth_totp;
use crate::db::DbState;
use serde::Serialize;

/// Taille maximale d'un logo (octets).
pub const LOGO_MAX: usize = 512 * 1024;

pub const LOGO_TROP_GROS: &str = "Le logo est trop volumineux (512 Ko au plus). Choisissez une image plus légère.";
pub const LOGO_INVALIDE: &str = "Le logo doit être une image PNG ou JPEG. Choisissez un autre fichier.";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LogoEtablissement {
    /// `image/png` ou `image/jpeg`.
    pub mime: String,
    /// Image encodée en base64.
    pub base64: String,
}

/// Type d'une image reconnu à son contenu (signature), `None` si ce n'est ni PNG ni JPEG.
pub(crate) fn type_image(octets: &[u8]) -> Option<&'static str> {
    if octets.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if octets.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// Décode et vérifie un logo reçu en base64 : (octets, type).
pub(crate) fn logo_recu(file_b64: &str) -> Result<(Vec<u8>, &'static str), String> {
    use base64::{engine::general_purpose, Engine};
    if file_b64.len() > LOGO_MAX.div_ceil(3) * 4 {
        return Err(LOGO_TROP_GROS.to_string());
    }
    let octets = general_purpose::STANDARD.decode(file_b64.trim().as_bytes()).map_err(|_| LOGO_INVALIDE.to_string())?;
    if octets.len() > LOGO_MAX {
        return Err(LOGO_TROP_GROS.to_string());
    }
    let mime = type_image(&octets).ok_or_else(|| LOGO_INVALIDE.to_string())?;
    Ok((octets, mime))
}

pub(crate) fn lire_logo(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Option<LogoEtablissement>> {
    use base64::{engine::general_purpose, Engine};
    use rusqlite::OptionalExtension;
    let ligne: Option<(Option<Vec<u8>>, Option<String>)> = conn
        .query_row("SELECT logo, logo_mime FROM etablissement WHERE id = ?1", [etablissement_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(match ligne {
        Some((Some(octets), Some(mime))) => Some(LogoEtablissement { mime, base64: general_purpose::STANDARD.encode(octets) }),
        _ => None,
    })
}

const ENREGISTRER: &str = "Impossible d'enregistrer le logo";

/// Enregistre (ou remplace) le logo d'un établissement. Tracé dans le journal.
pub(crate) fn enregistrer_logo(conn: &rusqlite::Connection, etablissement_id: i64, file_b64: &str) -> Result<(), String> {
    let (octets, mime) = logo_recu(file_b64)?;
    let n = conn
        .execute(
            "UPDATE etablissement SET logo = ?2, logo_mime = ?3 WHERE id = ?1",
            rusqlite::params![etablissement_id, octets, mime],
        )
        .map_err(crate::validators::db_err(ENREGISTRER, "", ""))?;
    if n == 0 {
        return Err(format!("{ENREGISTRER} : l'établissement n'existe plus. Rechargez la page."));
    }
    crate::db::log_acces(conn, "MODIFICATION", "etablissement_logo", Some(etablissement_id), false);
    Ok(())
}

/// Retire le logo d'un établissement. Tracé dans le journal.
pub(crate) fn supprimer_logo(conn: &rusqlite::Connection, etablissement_id: i64) -> Result<(), String> {
    conn.execute("UPDATE etablissement SET logo = NULL, logo_mime = NULL WHERE id = ?1", [etablissement_id])
        .map_err(crate::validators::db_err("Impossible de retirer le logo", "", ""))?;
    crate::db::log_acces(conn, "SUPPRESSION", "etablissement_logo", Some(etablissement_id), false);
    Ok(())
}

/// Logo d'un établissement du fichier d'import, vérifié comme une saisie (`None` : absent ou
/// invalide, ignoré).
pub(crate) fn logo_fichier(e: &serde_json::Value) -> Option<(Vec<u8>, &'static str)> {
    logo_recu(e["logo"].as_str()?).ok()
}

/// Import : le logo du fichier est repris seulement si l'établissement de la base n'en a pas.
/// Renvoie vrai si le logo a été repris.
pub(crate) fn importer_logo(tx: &rusqlite::Connection, etablissement_base: i64, e: &serde_json::Value) -> rusqlite::Result<bool> {
    let Some((octets, mime)) = logo_fichier(e) else { return Ok(false) };
    let n = tx.execute(
        "UPDATE etablissement SET logo = ?2, logo_mime = ?3 WHERE id = ?1 AND logo IS NULL",
        rusqlite::params![etablissement_base, octets, mime],
    )?;
    if n > 0 {
        // Écriture tracée comme une saisie (`enregistrer_logo`).
        crate::db::log_acces(tx, "MODIFICATION", "etablissement_logo", Some(etablissement_base), false);
    }
    Ok(n > 0)
}

#[tauri::command]
pub async fn etablissement_logo_get(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Option<LogoEtablissement>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lire_logo(&conn, etablissement_id).map_err(crate::validators::db_err("Impossible de lire le logo", "", ""))
}

#[tauri::command]
pub async fn etablissement_logo_set(
    etablissement_id: i64,
    file_b64: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    enregistrer_logo(&conn, etablissement_id, &file_b64)
}

#[tauri::command]
pub async fn etablissement_logo_delete(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    supprimer_logo(&conn, etablissement_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose, Engine};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];

    fn b64(o: &[u8]) -> String {
        general_purpose::STANDARD.encode(o)
    }

    fn base() -> rusqlite::Connection {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut conn).unwrap();
        conn.execute("INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E')", []).unwrap();
        conn
    }

    #[test]
    fn type_image_reconnu_au_contenu() {
        assert_eq!(type_image(PNG), Some("image/png"));
        assert_eq!(type_image(JPEG), Some("image/jpeg"));
        assert_eq!(type_image(b"GIF89a"), None);
        assert_eq!(type_image(b"<svg"), None);
        assert_eq!(type_image(b""), None);
    }

    #[test]
    fn logo_recu_verifie_encodage_type_et_taille() {
        assert_eq!(logo_recu(&b64(PNG)).unwrap(), (PNG.to_vec(), "image/png"));
        assert_eq!(logo_recu(&b64(b"%PDF-1.3")).unwrap_err(), LOGO_INVALIDE);
        assert_eq!(logo_recu("pas du base64 !").unwrap_err(), LOGO_INVALIDE);
        let mut gros = PNG.to_vec();
        gros.resize(LOGO_MAX + 1, 0);
        assert_eq!(logo_recu(&b64(&gros)).unwrap_err(), LOGO_TROP_GROS);
        let mut juste = PNG.to_vec();
        juste.resize(LOGO_MAX, 0);
        assert!(logo_recu(&b64(&juste)).is_ok(), "taille maximale acceptée");
    }

    #[test]
    fn enregistrer_lire_remplacer_et_supprimer_le_logo_trace() {
        let conn = base();
        assert_eq!(lire_logo(&conn, 1).unwrap(), None);
        enregistrer_logo(&conn, 1, &b64(PNG)).unwrap();
        assert_eq!(lire_logo(&conn, 1).unwrap(), Some(LogoEtablissement { mime: "image/png".into(), base64: b64(PNG) }));
        enregistrer_logo(&conn, 1, &b64(JPEG)).unwrap();
        assert_eq!(lire_logo(&conn, 1).unwrap().unwrap().mime, "image/jpeg");
        supprimer_logo(&conn, 1).unwrap();
        assert_eq!(lire_logo(&conn, 1).unwrap(), None);
        let journal: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE entite = 'etablissement_logo'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(journal, 3);
    }

    #[test]
    fn enregistrer_refuse_un_fichier_invalide_ou_un_etablissement_absent() {
        let conn = base();
        assert_eq!(enregistrer_logo(&conn, 1, &b64(b"GIF89a")).unwrap_err(), LOGO_INVALIDE);
        assert_eq!(lire_logo(&conn, 1).unwrap(), None);
        assert!(enregistrer_logo(&conn, 99, &b64(PNG)).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn la_base_refuse_un_type_inconnu() {
        let conn = base();
        assert!(conn.execute("UPDATE etablissement SET logo = x'00', logo_mime = 'image/gif' WHERE id = 1", []).is_err());
    }

    #[test]
    fn importer_logo_seulement_si_la_base_n_en_a_pas() {
        let conn = base();
        assert!(!importer_logo(&conn, 1, &serde_json::json!({"logo": b64(b"GIF89a")})).unwrap(), "invalide : ignoré");
        assert!(!importer_logo(&conn, 1, &serde_json::json!({})).unwrap());
        assert!(importer_logo(&conn, 1, &serde_json::json!({"logo": b64(PNG)})).unwrap());
        assert!(!importer_logo(&conn, 1, &serde_json::json!({"logo": b64(JPEG)})).unwrap(), "logo de ce poste gardé");
        let journal: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation = 'MODIFICATION' AND entite = 'etablissement_logo' AND entite_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(journal, 1, "seul le logo repris est journalisé");
        assert_eq!(lire_logo(&conn, 1).unwrap().unwrap().mime, "image/png");
    }
}
