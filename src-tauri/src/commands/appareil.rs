use crate::db::DbState;
use crate::models::Appareil;
use crate::auth_totp;

pub(crate) const COLONNES: &str = "id, etablissement_id, designation, marque, modele, numero_serie, type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, tension_nominale_kv, intensite_maximale_ma, created_at, updated_at, date_mise_en_service";

pub(crate) fn ligne_appareil(row: &rusqlite::Row) -> rusqlite::Result<Appareil> {
    Ok(Appareil {
        id: row.get(0)?,
        etablissement_id: row.get(1)?,
        designation: row.get(2)?,
        marque: row.get(3)?,
        modele: row.get(4)?,
        numero_serie: row.get(5)?,
        type_: row.get(6)?,
        annee_mise_en_service: row.get(7)?,
        lieu_utilisation: row.get(8)?,
        utilisation_partagee: row.get(9)?,
        tension_nominale_kv: row.get(10)?,
        intensite_maximale_ma: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        date_mise_en_service: row.get(14)?,
    })
}

/// Appareils d'un établissement (lot T : jamais ceux d'un autre établissement).
pub(crate) fn lister_appareils(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<Appareil>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLONNES} FROM appareil WHERE etablissement_id = ?1 ORDER BY id"))?;
    let lignes = stmt.query_map([etablissement_id], ligne_appareil)?;
    lignes.collect()
}

#[tauri::command]
pub async fn appareil_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<Appareil>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_appareils(&conn, etablissement_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn appareil_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Appareil, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare(&format!("SELECT {COLONNES} FROM appareil WHERE id = ?1"))
        .map_err(|e| e.to_string())?;

    let appareil = stmt
        .query_row([id], ligne_appareil)
        .map_err(|e| e.to_string())?;

    Ok(appareil)
}

#[tauri::command]
pub async fn appareil_create(
    etablissement_id: i64,
    designation: String,
    marque: Option<String>,
    modele: Option<String>,
    numero_serie: Option<String>,
    type_: Option<String>,
    date_mise_en_service: Option<String>,
    lieu_utilisation: Option<String>,
    utilisation_partagee: i64,
    tension_nominale_kv: Option<f64>,
    intensite_maximale_ma: Option<f64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let numero_serie = check_appareil_fields(&designation, numero_serie, tension_nominale_kv, intensite_maximale_ma)?;
    let (date_mise_en_service, annee_mise_en_service) =
        check_mise_en_service(date_mise_en_service, &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    check_numero_serie_unique(&conn, etablissement_id, numero_serie.as_deref(), None)?;
    let err = || crate::validators::db_err(
        "Impossible de créer l'appareil",
        "un appareil avec ce numéro de série existe déjà.",
        "l'établissement sélectionné n'existe plus. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    tx.execute(
        "INSERT INTO appareil (etablissement_id, designation, marque, modele, numero_serie, type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, tension_nominale_kv, intensite_maximale_ma, date_mise_en_service)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        rusqlite::params![
            etablissement_id,
            designation,
            marque,
            modele,
            numero_serie,
            type_,
            annee_mise_en_service,
            lieu_utilisation,
            utilisation_partagee,
            tension_nominale_kv,
            intensite_maximale_ma,
            date_mise_en_service,
        ],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    crate::db::journaliser(&tx, "CREATION", "appareil", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

/// Modification d'un appareil. L'année de mise en service est déduite de la date ; un appareil
/// sans date (ex. importé d'une sauvegarde v3 avec seulement l'année) garde son année tant
/// qu'aucune date n'est saisie.
const SQL_UPDATE_APPAREIL: &str = "UPDATE appareil SET etablissement_id = ?1, designation = ?2, marque = ?3, modele = ?4, numero_serie = ?5, type = ?6, \
    annee_mise_en_service = CASE WHEN ?12 IS NULL AND date_mise_en_service IS NULL THEN annee_mise_en_service ELSE ?7 END, \
    lieu_utilisation = ?8, utilisation_partagee = ?9, tension_nominale_kv = ?10, intensite_maximale_ma = ?11, date_mise_en_service = ?12 WHERE id = ?13 AND etablissement_id = ?1";

#[tauri::command]
pub async fn appareil_update(
    id: i64,
    etablissement_id: i64,
    designation: String,
    marque: Option<String>,
    modele: Option<String>,
    numero_serie: Option<String>,
    type_: Option<String>,
    date_mise_en_service: Option<String>,
    lieu_utilisation: Option<String>,
    utilisation_partagee: i64,
    tension_nominale_kv: Option<f64>,
    intensite_maximale_ma: Option<f64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let numero_serie = check_appareil_fields(&designation, numero_serie, tension_nominale_kv, intensite_maximale_ma)?;
    let (date_mise_en_service, annee_mise_en_service) =
        check_mise_en_service(date_mise_en_service, &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    check_numero_serie_unique(&conn, etablissement_id, numero_serie.as_deref(), Some(id))?;
    let err = || crate::validators::db_err(
        "Impossible d'enregistrer l'appareil",
        "un appareil avec ce numéro de série existe déjà.",
        "l'établissement sélectionné n'existe plus. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    let n = tx.execute(
        SQL_UPDATE_APPAREIL,
        rusqlite::params![
            etablissement_id,
            designation,
            marque,
            modele,
            numero_serie,
            type_,
            annee_mise_en_service,
            lieu_utilisation,
            utilisation_partagee,
            tension_nominale_kv,
            intensite_maximale_ma,
            date_mise_en_service,
            id,
        ],
    )
    .map_err(err())?;
    if n != 1 {
        // Lot T : un appareil n'est jamais déplacé vers un autre établissement.
        return Err("Impossible d'enregistrer l'appareil : il n'existe plus ou appartient à un autre établissement. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "MODIFICATION", "appareil", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn appareil_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    eprintln!("[AUDIT] appareil_delete id={}", id);
    let mut conn = state.get()?;
    let fichiers = supprimer_appareil(&mut conn, id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Supprime un appareil en une transaction, tracée dans `journal_acces` (identifiants
/// seulement) : l'appareil, puis chacune de ses formations (`ON DELETE CASCADE`) ; ses
/// contrôles, vérifications, pannes et maintenances partent en cascade, et leurs documents
/// (rapports, bons d'intervention) avec eux. Renvoie les chemins des fichiers à supprimer
/// après validation. Un appareil déjà supprimé est refusé (rien n'est tracé).
pub(crate) fn supprimer_appareil(conn: &mut rusqlite::Connection, id: i64) -> Result<Vec<String>, String> {
    let err = || {
        crate::validators::db_err(
            "Impossible de supprimer l'appareil",
            "conflit de données.",
            "il est encore lié à des contrôles qualité ou à des vérifications.",
        )
    };
    let tx = conn.transaction().map_err(err())?;
    crate::db::journaliser(&tx, "SUPPRESSION", "appareil", Some(id), false).map_err(err())?;
    crate::commands::formation::journaliser_cascade(&tx, crate::commands::formation::Cascade::Appareil, id).map_err(err())?;
    // Les internes d'un CQ externe le référencent sans cascade : détachés avant la suppression.
    tx.execute("UPDATE controle_qualite SET controle_externe_id = NULL WHERE appareil_id = ?1", [id]).map_err(err())?;
    if tx.execute("DELETE FROM appareil WHERE id = ?1", [id]).map_err(err())? != 1 {
        return Err("Impossible de supprimer l'appareil : il n'existe plus. Rechargez la page.".to_string());
    }
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

/// Date de mise en service (lot H) : facultative, jamais dans le futur ni avant 1950. Renvoie
/// la date (AAAA-MM-JJ) et l'année de mise en service qui en est dérivée.
pub(crate) fn check_mise_en_service(date: Option<String>, aujourd_hui: &str) -> Result<(Option<String>, Option<i64>), String> {
    let date = date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    let Some(d) = date else { return Ok((None, None)) };
    let d = crate::validators::required_past_date("La date de mise en service", &d, aujourd_hui)?;
    let annee = d[..4].parse::<i64>().ok();
    Ok((Some(d), annee))
}

/// Contrôles de saisie communs à la création et à la modification d'un appareil.
/// Renvoie le numéro de série nettoyé (vide → None).
fn check_appareil_fields(
    designation: &str,
    numero_serie: Option<String>,
    tension_nominale_kv: Option<f64>,
    intensite_maximale_ma: Option<f64>,
) -> Result<Option<String>, String> {
    if designation.trim().is_empty() {
        return Err("La désignation de l'appareil est obligatoire. Ex. Salle 2 – Arceau Philips Allura.".to_string());
    }
    if let Some(kv) = tension_nominale_kv
        && (!kv.is_finite() || kv <= 0.0) {
            return Err("La tension nominale doit être un nombre positif, en kV. Ex. 125.".to_string());
        }
    if let Some(ma) = intensite_maximale_ma
        && (!ma.is_finite() || ma <= 0.0) {
            return Err("L'intensité maximale doit être un nombre positif, en mA. Ex. 1000.".to_string());
        }
    Ok(numero_serie
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

/// Refuse un numéro de série déjà attribué à un autre appareil (comparaison insensible à la casse),
/// tous établissements du poste confondus (un appareil physique n'a qu'un numéro). Lot T : la
/// désignation d'un appareil d'un autre établissement n'est pas citée (aucune donnée d'un
/// établissement affichée depuis un autre).
fn check_numero_serie_unique(
    conn: &rusqlite::Connection,
    etablissement_id: i64,
    numero_serie: Option<&str>,
    exclude_id: Option<i64>,
) -> Result<(), String> {
    let Some(ns) = numero_serie else { return Ok(()) };
    let existing: Option<(String, i64)> = conn
        .query_row(
            "SELECT designation, etablissement_id FROM appareil WHERE lower(trim(numero_serie)) = lower(?1) AND id != ?2
             ORDER BY etablissement_id <> ?3 LIMIT 1",
            rusqlite::params![ns, exclude_id.unwrap_or(-1), etablissement_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })
        .map_err(crate::validators::db_err(
            "Impossible de vérifier le numéro de série",
            "",
            "",
        ))?;
    match existing {
        Some((designation, e)) if e == etablissement_id => Err(format!(
            "Un appareil avec ce numéro de série existe déjà (« {ns} » : {designation}). Vérifiez le numéro sur la plaque signalétique."
        )),
        Some(_) => Err(format!(
            "Le numéro de série « {ns} » est déjà attribué à un appareil d'un autre établissement de ce poste. Vérifiez le numéro sur la plaque signalétique."
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn init_test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory DB");
        conn.execute_batch(include_str!("../schema.sql"))
            .expect("Failed to execute schema");
        conn
    }

    fn modifier(conn: &Connection, date: Option<&str>, annee: Option<i64>) -> (Option<String>, Option<i64>) {
        conn.execute(SQL_UPDATE_APPAREIL, rusqlite::params![1, "Arceau", None::<String>, None::<String>, None::<String>, None::<String>, annee, None::<String>, 0, None::<f64>, None::<f64>, date, 10])
            .unwrap();
        conn.query_row("SELECT date_mise_en_service, annee_mise_en_service FROM appareil WHERE id = 10", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    #[test]
    fn update_sans_date_garde_l_annee_d_un_appareil_sans_date() {
        let conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation, annee_mise_en_service) VALUES (10, 1, 'Arceau', 2019);",
        )
        .unwrap();
        assert_eq!(modifier(&conn, None, None), (None, Some(2019)));
        // Une date saisie remplace l'année, et l'effacer ensuite efface l'année déduite.
        assert_eq!(modifier(&conn, Some("2021-03-04"), Some(2021)), (Some("2021-03-04".into()), Some(2021)));
        assert_eq!(modifier(&conn, None, None), (None, None));
    }

    #[test]
    fn test_ensure_authenticated_when_false_returns_err() {
        let session = auth_totp::SessionState::new();
        assert!(auth_totp::ensure_authenticated(&session).is_err());
    }

    #[test]
    fn test_ensure_authenticated_when_true_returns_ok() {
        let session = auth_totp::SessionState::new();
        *session.authenticated.lock() = true;
        assert!(auth_totp::ensure_authenticated(&session).is_ok());
    }

    #[test]
    fn test_insert_and_list_appareil() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination) VALUES (?1)",
            rusqlite::params!["Test Etab"],
        )
        .expect("Failed to insert etablissement");

        conn.execute(
            "INSERT INTO appareil (etablissement_id, designation, marque, modele, numero_serie, type, annee_mise_en_service, lieu_utilisation, utilisation_partagee, tension_nominale_kv, intensite_maximale_ma)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                1i64,
                "Appareil Test",
                Some("Marque X"),
                Some("Model Y"),
                Some("SN123456"),
                Some("Fixe"),
                Some(2020i64),
                Some("Salle 1"),
                0i64,
                Some(150.0),
                Some(500.0),
            ],
        )
        .expect("Failed to insert appareil");

        let mut stmt = conn
            .prepare("SELECT id, etablissement_id, designation, type FROM appareil WHERE id = ?1")
            .expect("Failed to prepare");

        let (id, etab_id, designation, type_): (i64, i64, String, Option<String>) = stmt
            .query_row([1i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .expect("Failed to query");

        assert_eq!(id, 1);
        assert_eq!(etab_id, 1);
        assert_eq!(designation, "Appareil Test");
        assert_eq!(type_, Some("Fixe".to_string()));
    }

    fn insert_appareil(conn: &Connection, designation: &str, numero_serie: Option<&str>) -> i64 {
        conn.execute(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Test Etab')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO appareil (etablissement_id, designation, numero_serie) VALUES (1, ?1, ?2)",
            rusqlite::params![designation, numero_serie],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    // ── check_numero_serie_unique ──

    #[test]
    fn test_numero_serie_unique_insensible_casse_et_espaces() {
        let conn = init_test_db();
        insert_appareil(&conn, "Arceau Philips", Some("  SN-AbC-001 "));
        let err = check_numero_serie_unique(&conn, 1, Some("sn-abc-001"), None).unwrap_err();
        assert_eq!(
            err,
            "Un appareil avec ce numéro de série existe déjà (« sn-abc-001 » : Arceau Philips). Vérifiez le numéro sur la plaque signalétique."
        );
        assert!(check_numero_serie_unique(&conn, 1, Some("SN-ABC-001"), None).is_err());
    }

    #[test]
    fn test_numero_serie_unique_numero_libre_ou_absent() {
        let conn = init_test_db();
        insert_appareil(&conn, "Sans numéro", None);
        insert_appareil(&conn, "Avec numéro", Some("SN-1"));
        assert!(check_numero_serie_unique(&conn, 1, Some("SN-2"), None).is_ok());
        assert!(check_numero_serie_unique(&conn, 1, None, None).is_ok());
        // Un préfixe ne doit pas être confondu avec le numéro complet
        assert!(check_numero_serie_unique(&conn, 1, Some("SN-"), None).is_ok());
    }

    #[test]
    fn test_numero_serie_unique_exclut_l_appareil_modifie() {
        let conn = init_test_db();
        let id = insert_appareil(&conn, "Arceau", Some("SN-42"));
        // Modification de l'appareil lui-même : pas de conflit, même en changeant la casse
        assert!(check_numero_serie_unique(&conn, 1, Some("sn-42"), Some(id)).is_ok());
        // Un autre appareil ne peut pas reprendre ce numéro
        let autre = insert_appareil(&conn, "Mobile", Some("SN-43"));
        assert!(check_numero_serie_unique(&conn, 1, Some("SN-42"), Some(autre)).is_err());
    }

    #[test]
    fn test_numero_serie_d_un_autre_etablissement_refuse_sans_citer_l_appareil() {
        let conn = init_test_db();
        insert_appareil(&conn, "Scanner secret", Some("SN-77"));
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Autre')", []).unwrap();
        let err = check_numero_serie_unique(&conn, 2, Some("sn-77"), None).unwrap_err();
        assert!(err.contains("autre établissement"), "{err}");
        assert!(!err.contains("Scanner secret"), "{err}");
    }

    // ── check_appareil_fields ──

    #[test]
    fn test_appareil_fields_designation_obligatoire() {
        let err = check_appareil_fields("   ", None, None, None).unwrap_err();
        assert!(err.contains("désignation"), "{err}");
    }

    #[test]
    fn test_appareil_fields_numero_serie_nettoye() {
        assert_eq!(check_appareil_fields("A", Some("  SN 1 ".into()), None, None).unwrap().as_deref(), Some("SN 1"));
        assert_eq!(check_appareil_fields("A", Some("   ".into()), None, None).unwrap(), None);
        assert_eq!(check_appareil_fields("A", None, None, None).unwrap(), None);
    }

    #[test]
    fn test_mise_en_service_date_et_annee_derivee() {
        assert_eq!(check_mise_en_service(None, "2026-12-05").unwrap(), (None, None));
        assert_eq!(check_mise_en_service(Some("  ".into()), "2026-12-05").unwrap(), (None, None));
        assert_eq!(
            check_mise_en_service(Some("2019-03-15".into()), "2026-12-05").unwrap(),
            (Some("2019-03-15".to_string()), Some(2019))
        );
        assert_eq!(
            check_mise_en_service(Some("2026-12-05".into()), "2026-12-05").unwrap().1,
            Some(2026),
            "date du jour acceptée"
        );
        assert!(check_mise_en_service(Some("2026-12-06".into()), "2026-12-05").unwrap_err().contains("futur"));
        assert!(check_mise_en_service(Some("1949-12-31".into()), "2026-12-05").unwrap_err().contains("1950"));
        assert!(check_mise_en_service(Some("2019-02-30".into()), "2026-12-05").is_err());
        assert!(check_mise_en_service(Some("15/03/2019".into()), "2026-12-05").is_err());
    }

    #[test]
    fn test_appareil_fields_tension_intensite_positives() {
        assert!(check_appareil_fields("A", None, Some(125.0), Some(1000.0)).is_ok());
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(check_appareil_fields("A", None, Some(bad), None).unwrap_err().contains("tension"), "{bad}");
            assert!(check_appareil_fields("A", None, None, Some(bad)).unwrap_err().contains("intensité"), "{bad}");
        }
    }

    // ── db_err avec le vrai schéma ──

    #[test]
    fn test_db_err_appareil_check_et_fk() {
        let conn = init_test_db();
        let err = conn
            .execute(
                "INSERT INTO appareil (etablissement_id, designation) VALUES (999, 'X')",
                [],
            )
            .map_err(crate::validators::db_err(
                "Impossible de créer l'appareil",
                "doublon.",
                "l'établissement sélectionné n'existe plus. Rechargez la page.",
            ))
            .unwrap_err();
        assert_eq!(err, "Impossible de créer l'appareil : l'établissement sélectionné n'existe plus. Rechargez la page.");

        insert_appareil(&conn, "A", None);
        let err = conn
            .execute("UPDATE appareil SET type = 'Volant' WHERE id = 1", [])
            .map_err(crate::validators::db_err("Impossible d'enregistrer l'appareil", "", ""))
            .unwrap_err();
        assert!(err.starts_with("Impossible d'enregistrer l'appareil : une valeur saisie n'est pas autorisée"), "{err}");
        assert!(!err.contains("CHECK"), "{err}");
    }
}
