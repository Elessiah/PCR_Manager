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
pub const LOGO_TROP_GRAND: &str = "Le logo est trop grand (4000 × 4000 pixels au plus). Réduisez l'image puis choisissez-la à nouveau.";

/// Côté maximal d'un logo (pixels) : une petite image compressée de très grandes dimensions
/// (« bombe de décompression ») bloquerait la génération du PDF, qui la décode en entier.
pub const LOGO_COTE_MAX: u32 = 4000;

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

/// Dimensions (largeur, hauteur) d'une image PNG (en-tête IHDR) ou JPEG (premier segment SOF),
/// lues sans décoder l'image ; `None` si l'en-tête est absent ou illisible.
pub(crate) fn dimensions_image(octets: &[u8], mime: &str) -> Option<(u32, u32)> {
    let be16 = |o: &[u8], i: usize| o.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let be32 = |o: &[u8], i: usize| o.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    match mime {
        "image/png" => {
            // Signature (8) + longueur (4) + « IHDR » (4) + largeur (4) + hauteur (4).
            if octets.get(12..16)? != b"IHDR" {
                return None;
            }
            Some((be32(octets, 16)?, be32(octets, 20)?))
        }
        "image/jpeg" => {
            let mut i = 2;
            loop {
                // Octets de remplissage 0xFF avant le marqueur.
                while *octets.get(i)? == 0xFF && *octets.get(i + 1)? == 0xFF {
                    i += 1;
                }
                if *octets.get(i)? != 0xFF {
                    return None;
                }
                let marqueur = *octets.get(i + 1)?;
                match marqueur {
                    // Marqueurs sans longueur (RSTn, TEM).
                    0xD0..=0xD7 | 0x01 => i += 2,
                    // Fin d'image ou début des données sans SOF : illisible.
                    0xD9 | 0xDA => return None,
                    // SOF0..SOF15 sauf DHT (C4), JPG (C8), DAC (CC).
                    0xC0..=0xCF if !matches!(marqueur, 0xC4 | 0xC8 | 0xCC) => {
                        let hauteur = be16(octets, i + 5)?;
                        let largeur = be16(octets, i + 7)?;
                        return Some((u32::from(largeur), u32::from(hauteur)));
                    }
                    _ => {
                        let longueur = usize::from(be16(octets, i + 2)?);
                        if longueur < 2 {
                            return None;
                        }
                        i += 2 + longueur;
                    }
                }
            }
        }
        _ => None,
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
    let (largeur, hauteur) = dimensions_image(&octets, mime).ok_or_else(|| LOGO_INVALIDE.to_string())?;
    if largeur == 0 || hauteur == 0 {
        return Err(LOGO_INVALIDE.to_string());
    }
    if largeur > LOGO_COTE_MAX || hauteur > LOGO_COTE_MAX {
        return Err(LOGO_TROP_GRAND.to_string());
    }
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

    /// PNG 16 × 16 (signature + en-tête IHDR).
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x10\0\0\0\x10";
    /// JPEG 32 × 16 : SOI, segment APP0 (16 octets), SOF0.
    const JPEG: &[u8] = &[
        0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xC0, 0, 0x11, 8, 0, 0x10, 0, 0x20, 3,
    ];

    fn png(largeur: u32, hauteur: u32) -> Vec<u8> {
        let mut o = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        o.extend_from_slice(&largeur.to_be_bytes());
        o.extend_from_slice(&hauteur.to_be_bytes());
        o
    }

    fn jpeg(largeur: u16, hauteur: u16) -> Vec<u8> {
        let mut o = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 4, 0, 0, 0xFF, 0xFF, 0xC2, 0, 0x11, 8];
        o.extend_from_slice(&hauteur.to_be_bytes());
        o.extend_from_slice(&largeur.to_be_bytes());
        o.push(3);
        o
    }

    #[test]
    fn dimensions_image_lues_dans_l_en_tete() {
        assert_eq!(dimensions_image(PNG, "image/png"), Some((16, 16)));
        assert_eq!(dimensions_image(JPEG, "image/jpeg"), Some((32, 16)));
        assert_eq!(dimensions_image(&jpeg(640, 480), "image/jpeg"), Some((640, 480)), "APP1 puis remplissage 0xFF puis SOF2");
        assert_eq!(dimensions_image(&PNG[..20], "image/png"), None, "IHDR tronqué");
        assert_eq!(dimensions_image(b"\x89PNG\r\n\x1a\n\0\0\0\rIDAT\0\0\0\x10\0\0\0\x10", "image/png"), None, "pas d'IHDR");
        assert_eq!(dimensions_image(&[0xFF, 0xD8, 0xFF, 0xD9], "image/jpeg"), None, "fin d'image sans SOF");
        assert_eq!(dimensions_image(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 1], "image/jpeg"), None, "longueur de segment invalide");
        assert_eq!(dimensions_image(&[0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xFF], "image/jpeg"), None, "segment hors du fichier");
        assert_eq!(dimensions_image(&[0xFF, 0xD8, 0x00], "image/jpeg"), None, "pas de marqueur");
        assert_eq!(
            dimensions_image(&[0xFF, 0xD8, 0xFF, 0xC4, 0, 4, 0, 0, 0xFF, 0xC0, 0, 0x11, 8, 0, 2, 0, 3], "image/jpeg"),
            Some((3, 2)),
            "DHT ignoré"
        );
    }

    #[test]
    fn logo_recu_refuse_une_image_trop_grande_ou_sans_dimension() {
        // Revue sécurité cycle 1 : petite image compressée de très grandes dimensions.
        assert!(logo_recu(&b64(&png(LOGO_COTE_MAX, LOGO_COTE_MAX))).is_ok(), "côté maximal accepté");
        assert_eq!(logo_recu(&b64(&png(30_000, 30_000))).unwrap_err(), LOGO_TROP_GRAND);
        assert_eq!(logo_recu(&b64(&png(16, LOGO_COTE_MAX + 1))).unwrap_err(), LOGO_TROP_GRAND);
        assert_eq!(logo_recu(&b64(&jpeg(LOGO_COTE_MAX as u16 + 1, 10))).unwrap_err(), LOGO_TROP_GRAND);
        assert_eq!(logo_recu(&b64(&png(0, 16))).unwrap_err(), LOGO_INVALIDE);
        assert_eq!(logo_recu(&b64(b"\x89PNG\r\n\x1a\n")).unwrap_err(), LOGO_INVALIDE, "signature seule");
        assert_eq!(logo_recu(&b64(&[0xFF, 0xD8, 0xFF])).unwrap_err(), LOGO_INVALIDE);
    }

    #[test]
    fn importer_logo_trop_grand_ignore() {
        let conn = base();
        assert!(!importer_logo(&conn, 1, &serde_json::json!({"logo": b64(&png(30_000, 30_000))})).unwrap());
        assert_eq!(lire_logo(&conn, 1).unwrap(), None);
    }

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
