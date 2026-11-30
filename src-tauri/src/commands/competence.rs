use crate::db::DbState;
use crate::models::{AppareilCompetenceLink, CompetenceRef, CompetenceTravailleur, CompetenceTravailleurGeneral};
use crate::auth_totp;
use chrono::{NaiveDate, Months};

#[tauri::command]
pub async fn competence_ref_create(
    libelle: String,
    ordre: i64,
    description: Option<String>,
    propre_appareil: i64,
    duree_validite_mois: Option<i64>,
    duree_alerte_mois: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<CompetenceRef, String> {
    auth_totp::ensure_authenticated(&session)?;
    check_competence_ref_fields(&libelle, ordre, duree_validite_mois, duree_alerte_mois)?;
    let conn = state.get()?;
    conn.execute(
        "INSERT INTO competence_ref (libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois],
    )
    .map_err(crate::validators::db_err(
        "Impossible de créer la compétence",
        "une compétence porte déjà ce numéro d'ordre. Choisissez un autre numéro.",
        "référence invalide.",
    ))?;
    let id = conn.last_insert_rowid();
    Ok(CompetenceRef { id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois })
}

#[tauri::command]
pub async fn competence_ref_update(
    id: i64,
    libelle: String,
    ordre: i64,
    description: Option<String>,
    propre_appareil: i64,
    duree_validite_mois: Option<i64>,
    duree_alerte_mois: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    check_competence_ref_fields(&libelle, ordre, duree_validite_mois, duree_alerte_mois)?;
    let conn = state.get()?;
    conn.execute(
        "UPDATE competence_ref SET libelle = ?1, ordre = ?2, description = ?3, propre_appareil = ?4, duree_validite_mois = ?5, duree_alerte_mois = ?6 WHERE id = ?7",
        rusqlite::params![libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois, id],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer la compétence",
        "une compétence porte déjà ce numéro d'ordre. Choisissez un autre numéro.",
        "référence invalide.",
    ))?;
    Ok(())
}

#[tauri::command]
pub async fn competence_ref_delete(
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.execute("DELETE FROM competence_ref WHERE id = ?1", rusqlite::params![id])
        .map_err(crate::validators::db_err(
            "Impossible de supprimer la compétence",
            "conflit de données.",
            "elle est encore liée à des appareils ou à des validations de travailleurs.",
        ))?;
    Ok(())
}

#[tauri::command]
pub async fn competence_list(session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<CompetenceRef>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, libelle, ordre, description, propre_appareil, duree_validite_mois, duree_alerte_mois FROM competence_ref ORDER BY ordre")
        .map_err(|e| e.to_string())?;

    let competences = stmt
        .query_map([], |row| {
            Ok(CompetenceRef {
                id: row.get(0)?,
                libelle: row.get(1)?,
                ordre: row.get(2)?,
                description: row.get(3)?,
                propre_appareil: row.get(4)?,
                duree_validite_mois: row.get(5)?,
                duree_alerte_mois: row.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(competences)
}

#[tauri::command]
pub async fn competence_set(
    travailleur_id: i64,
    appareil_id: i64,
    competence_ref_id: i64,
    date_validation: Option<String>,
    validated: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    eprintln!("[AUDIT] competence_set travailleur_id={} appareil_id={}", travailleur_id, appareil_id);
    auth_totp::ensure_authenticated(&session)?;
    let date_validation = crate::validators::opt_date_field("Date de validation", date_validation)?;
    let conn = state.get()?;

    let date_peremption = if validated == 1 {
        match &date_validation {
            Some(dv) => calc_date_peremption(&conn, competence_ref_id, dv)?,
            None => {
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                calc_date_peremption(&conn, competence_ref_id, &today)?
            }
        }
    } else {
        None
    };

    conn.execute(
        "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, date_validation, validated, date_peremption)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(travailleur_id, appareil_id, competence_ref_id) DO UPDATE SET
         date_validation = ?4, validated = ?5, date_peremption = ?6",
        rusqlite::params![travailleur_id, appareil_id, competence_ref_id, date_validation, validated, date_peremption],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer la compétence",
        "cette compétence est déjà enregistrée.",
        "le travailleur, l'appareil ou la compétence n'existe plus. Rechargez la page.",
    ))?;

    Ok(())
}

#[tauri::command]
pub async fn competence_get_for_travailleur(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<CompetenceTravailleur>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, travailleur_id, appareil_id, competence_ref_id, date_validation, validated, date_peremption FROM competence_travailleur WHERE travailleur_id = ?1 ORDER BY id")
        .map_err(|e| e.to_string())?;

    let competences = stmt
        .query_map([travailleur_id], |row| {
            Ok(CompetenceTravailleur {
                id: row.get(0)?,
                travailleur_id: row.get(1)?,
                appareil_id: row.get(2)?,
                competence_ref_id: row.get(3)?,
                date_validation: row.get(4)?,
                validated: row.get(5)?,
                date_peremption: row.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(competences)
}

// ─────────────────────────────────────────────────────────────────────────────
// Compétences générales (table competence_travailleur_general, V6)
// ─────────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn competence_general_set(
    travailleur_id: i64,
    competence_ref_id: i64,
    date_validation: Option<String>,
    validated: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let date_validation = crate::validators::opt_date_field("Date de validation", date_validation)?;
    let conn = state.get()?;

    let date_peremption = if validated == 1 {
        match &date_validation {
            Some(dv) => calc_date_peremption(&conn, competence_ref_id, dv)?,
            None => {
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                calc_date_peremption(&conn, competence_ref_id, &today)?
            }
        }
    } else {
        None
    };

    conn.execute(
        "INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, date_validation, validated, date_peremption)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(travailleur_id, competence_ref_id) DO UPDATE SET
         date_validation = ?3, validated = ?4, date_peremption = ?5",
        rusqlite::params![travailleur_id, competence_ref_id, date_validation, validated, date_peremption],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer la compétence",
        "cette compétence est déjà enregistrée.",
        "le travailleur ou la compétence n'existe plus. Rechargez la page.",
    ))?;

    Ok(())
}

#[tauri::command]
pub async fn competence_general_get_for_travailleur(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<CompetenceTravailleurGeneral>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, travailleur_id, competence_ref_id, date_validation, date_peremption, validated FROM competence_travailleur_general WHERE travailleur_id = ?1 ORDER BY id")
        .map_err(|e| e.to_string())?;

    let competences = stmt
        .query_map([travailleur_id], |row| {
            Ok(CompetenceTravailleurGeneral {
                id: row.get(0)?,
                travailleur_id: row.get(1)?,
                competence_ref_id: row.get(2)?,
                date_validation: row.get(3)?,
                date_peremption: row.get(4)?,
                validated: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(competences)
}

// ─────────────────────────────────────────────────────────────────────────────
// Compétences requises par appareil (table appareil_competence_ref, V4)
// ─────────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn appareil_competence_add(
    appareil_id: i64,
    competence_ref_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.execute(
        "INSERT OR IGNORE INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, ?2)",
        rusqlite::params![appareil_id, competence_ref_id],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'ajouter la compétence à l'appareil",
        "elle est déjà requise pour cet appareil.",
        "l'appareil ou la compétence n'existe plus. Rechargez la page.",
    ))?;
    Ok(())
}

#[tauri::command]
pub async fn appareil_competence_remove(
    appareil_id: i64,
    competence_ref_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.execute(
        "DELETE FROM appareil_competence_ref WHERE appareil_id = ?1 AND competence_ref_id = ?2",
        rusqlite::params![appareil_id, competence_ref_id],
    )
    .map_err(crate::validators::db_err(
        "Impossible de retirer la compétence de l'appareil",
        "conflit de données.",
        "elle est encore liée à d'autres données.",
    ))?;
    // Supprime les validations des travailleurs pour cet appareil+compétence
    // (la compétence n'étant plus requise, ces enregistrements n'ont plus de sens)
    conn.execute(
        "DELETE FROM competence_travailleur WHERE appareil_id = ?1 AND competence_ref_id = ?2",
        rusqlite::params![appareil_id, competence_ref_id],
    )
    .map_err(crate::validators::db_err(
        "Impossible de retirer la compétence de l'appareil",
        "conflit de données.",
        "elle est encore liée à d'autres données.",
    ))?;
    Ok(())
}

#[tauri::command]
pub async fn appareil_competence_list(
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<i64>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare(
            "SELECT competence_ref_id FROM appareil_competence_ref \
             WHERE appareil_id = ?1 ORDER BY competence_ref_id",
        )
        .map_err(|e| e.to_string())?;

    let ids = stmt
        .query_map([appareil_id], |row| row.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(ids)
}

/// Tous les liens appareil ↔ compétence requise : la page Compétences gère ces liens
/// (la fiche appareil ne les affiche plus).
#[tauri::command]
pub async fn appareil_competence_links(
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<AppareilCompetenceLink>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    list_appareil_competence_links(&conn).map_err(|e| e.to_string())
}

fn list_appareil_competence_links(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<AppareilCompetenceLink>> {
    let mut stmt = conn.prepare(
        "SELECT appareil_id, competence_ref_id FROM appareil_competence_ref          ORDER BY competence_ref_id, appareil_id",
    )?;
    let links = stmt
        .query_map([], |row| {
            Ok(AppareilCompetenceLink { appareil_id: row.get(0)?, competence_ref_id: row.get(1)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(links)
}

/// Contrôles de saisie d'une compétence de référence.
fn check_competence_ref_fields(
    libelle: &str,
    ordre: i64,
    duree_validite_mois: Option<i64>,
    duree_alerte_mois: i64,
) -> Result<(), String> {
    if libelle.trim().is_empty() {
        return Err("Le libellé de la compétence est obligatoire. Ex. Mise sous tension de l'appareil.".to_string());
    }
    if ordre < 1 {
        return Err(format!("Le numéro d'ordre doit être un entier positif (saisi : {ordre}). Ex. 10."));
    }
    if let Some(m) = duree_validite_mois
        && !(1..=600).contains(&m) {
            return Err(format!("La durée de validité doit être comprise entre 1 et 600 mois (saisi : {m}). Ex. 36. Laissez vide si la compétence n'expire pas."));
        }
    if !(0..=120).contains(&duree_alerte_mois) {
        return Err(format!("Le délai d'alerte doit être compris entre 0 et 120 mois (saisi : {duree_alerte_mois}). Ex. 3."));
    }
    Ok(())
}

fn calc_date_peremption(conn: &rusqlite::Connection, competence_ref_id: i64, date_validation: &str) -> Result<Option<String>, String> {
    let mut stmt = conn
        .prepare("SELECT duree_validite_mois FROM competence_ref WHERE id = ?1")
        .map_err(|e| e.to_string())?;

    let duree_validite_mois: Option<i64> = stmt
        .query_row([competence_ref_id], |row| row.get(0))
        .map_err(crate::validators::db_err(
            "Impossible de calculer la date de péremption",
            "",
            "",
        ))?;

    match duree_validite_mois {
        None => Ok(None),
        Some(months) => {
            crate::validators::validate_date_field("Date de validation", date_validation)?;
            let base_date = NaiveDate::parse_from_str(date_validation, "%Y-%m-%d")
                .map_err(|_| "Date de validation invalide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/2025.".to_string())?;
            let peremption_date = u32::try_from(months)
                .ok()
                .and_then(|m| base_date.checked_add_months(Months::new(m)))
                .ok_or_else(|| "Impossible de calculer la date de péremption : vérifiez la durée de validité de la compétence (en mois).".to_string())?;
            Ok(Some(peremption_date.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn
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
    fn test_calc_date_peremption_avec_duree_12_mois() {
        let conn = setup_db();

        conn.execute(
            "UPDATE competence_ref SET duree_validite_mois = 12 WHERE id = 1",
            [],
        ).unwrap();

        let result = calc_date_peremption(&conn, 1, "2026-01-15").unwrap();

        assert_eq!(result, Some("2027-01-15".to_string()));
    }

    #[test]
    fn test_calc_date_peremption_avec_duree_null_retourne_none() {
        let conn = setup_db();

        let result = calc_date_peremption(&conn, 1, "2026-01-15").unwrap();

        assert_eq!(result, None);
    }

    #[test]
    fn test_suppression_competence_ref_cascade_competence_travailleur() {
        let conn = setup_db();

        let etab_id = {
            conn.execute("INSERT INTO etablissement (denomination) VALUES (?1)", rusqlite::params!["Test"]).unwrap();
            conn.last_insert_rowid()
        };
        let trav_id = {
            conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (?1, ?2, ?3)", rusqlite::params![etab_id, "A", "B"]).unwrap();
            conn.last_insert_rowid()
        };
        let app_id = {
            conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, ?2)", rusqlite::params![etab_id, "App"]).unwrap();
            conn.last_insert_rowid()
        };
        let comp_id = 1i64;

        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, ?3, 1)",
            rusqlite::params![trav_id, app_id, comp_id],
        ).unwrap();

        let count_before: i64 = conn.query_row(
            "SELECT COUNT(*) FROM competence_travailleur WHERE competence_ref_id = ?1",
            rusqlite::params![comp_id], |r| r.get(0),
        ).unwrap();
        assert_eq!(count_before, 1);

        conn.execute("DELETE FROM competence_ref WHERE id = ?1", rusqlite::params![comp_id]).unwrap();

        let count_after: i64 = conn.query_row(
            "SELECT COUNT(*) FROM competence_travailleur WHERE competence_ref_id = ?1",
            rusqlite::params![comp_id], |r| r.get(0),
        ).unwrap();
        assert_eq!(count_after, 0, "La suppression de competence_ref doit cascader vers competence_travailleur");
    }

    #[test]
    fn test_retrait_competence_appareil_supprime_validations_travailleur() {
        let conn = setup_db();

        let etab_id = {
            conn.execute("INSERT INTO etablissement (denomination) VALUES (?1)", rusqlite::params!["Test"]).unwrap();
            conn.last_insert_rowid()
        };
        let trav_id = {
            conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (?1, ?2, ?3)", rusqlite::params![etab_id, "A", "B"]).unwrap();
            conn.last_insert_rowid()
        };
        let app_id = {
            conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, ?2)", rusqlite::params![etab_id, "App"]).unwrap();
            conn.last_insert_rowid()
        };
        let comp_id = 1i64;

        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, ?2)", rusqlite::params![app_id, comp_id]).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, ?3, 1)",
            rusqlite::params![trav_id, app_id, comp_id],
        ).unwrap();

        // Simule appareil_competence_remove
        conn.execute("DELETE FROM appareil_competence_ref WHERE appareil_id = ?1 AND competence_ref_id = ?2", rusqlite::params![app_id, comp_id]).unwrap();
        conn.execute("DELETE FROM competence_travailleur WHERE appareil_id = ?1 AND competence_ref_id = ?2", rusqlite::params![app_id, comp_id]).unwrap();

        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM competence_travailleur WHERE appareil_id = ?1 AND competence_ref_id = ?2",
            rusqlite::params![app_id, comp_id], |r| r.get(0),
        ).unwrap();
        assert_eq!(count, 0, "Le retrait d'une compétence d'un appareil doit supprimer les validations associées");
    }

    #[test]
    fn test_list_appareil_competence_links_retourne_tous_les_liens_tries() {
        let conn = setup_db();
        conn.execute("INSERT INTO etablissement (denomination) VALUES ('E')", []).unwrap();
        let etab = conn.last_insert_rowid();
        conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, 'A1')", [etab]).unwrap();
        let a1 = conn.last_insert_rowid();
        conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, 'A2')", [etab]).unwrap();
        let a2 = conn.last_insert_rowid();
        assert!(list_appareil_competence_links(&conn).unwrap().is_empty());
        for (app, comp) in [(a2, 2i64), (a1, 2), (a2, 1)] {
            conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, ?2)", rusqlite::params![app, comp]).unwrap();
        }
        let links: Vec<(i64, i64)> = list_appareil_competence_links(&conn).unwrap()
            .into_iter().map(|l| (l.competence_ref_id, l.appareil_id)).collect();
        assert_eq!(links, vec![(1, a2), (2, a1), (2, a2)]);
    }

    // ── check_competence_ref_fields ──

    #[test]
    fn test_competence_ref_fields_valides() {
        assert!(check_competence_ref_fields("Mise sous tension", 1, None, 0).is_ok());
        assert!(check_competence_ref_fields("X", 10, Some(1), 120).is_ok());
        assert!(check_competence_ref_fields("X", 10, Some(600), 3).is_ok());
    }

    #[test]
    fn test_competence_ref_fields_libelle_obligatoire() {
        let err = check_competence_ref_fields("  ", 1, None, 3).unwrap_err();
        assert!(err.contains("libellé"), "{err}");
    }

    #[test]
    fn test_competence_ref_fields_ordre_positif() {
        let err = check_competence_ref_fields("X", 0, None, 3).unwrap_err();
        assert!(err.contains("saisi : 0"), "{err}");
        assert!(check_competence_ref_fields("X", -3, None, 3).is_err());
    }

    #[test]
    fn test_competence_ref_fields_bornes_validite() {
        let err = check_competence_ref_fields("X", 1, Some(0), 3).unwrap_err();
        assert!(err.contains("entre 1 et 600 mois"), "{err}");
        assert!(check_competence_ref_fields("X", 1, Some(601), 3).is_err());
        assert!(check_competence_ref_fields("X", 1, Some(-12), 3).is_err());
    }

    #[test]
    fn test_competence_ref_fields_bornes_alerte() {
        let err = check_competence_ref_fields("X", 1, None, -1).unwrap_err();
        assert!(err.contains("entre 0 et 120 mois"), "{err}");
        assert!(err.contains("saisi : -1"), "{err}");
        assert!(check_competence_ref_fields("X", 1, None, 121).is_err());
    }

    // ── calc_date_peremption ──

    #[test]
    fn test_calc_date_peremption_fin_de_mois() {
        let conn = setup_db();
        conn.execute("UPDATE competence_ref SET duree_validite_mois = 1 WHERE id = 1", []).unwrap();
        assert_eq!(calc_date_peremption(&conn, 1, "2024-01-31").unwrap().as_deref(), Some("2024-02-29"));
    }

    #[test]
    fn test_calc_date_peremption_date_invalide_nomme_le_champ() {
        let conn = setup_db();
        conn.execute("UPDATE competence_ref SET duree_validite_mois = 12 WHERE id = 1", []).unwrap();
        let err = calc_date_peremption(&conn, 1, "2024-02-30").unwrap_err();
        assert!(err.starts_with("Date de validation :"), "{err}");
        assert!(err.contains("30/02/2024"), "{err}");
        assert!(calc_date_peremption(&conn, 1, "15/03/2024").unwrap_err().starts_with("Date de validation :"));
    }

    #[test]
    fn test_calc_date_peremption_duree_negative_message_lisible() {
        let conn = setup_db();
        conn.execute("UPDATE competence_ref SET duree_validite_mois = -1 WHERE id = 1", []).unwrap();
        let err = calc_date_peremption(&conn, 1, "2024-01-15").unwrap_err();
        assert!(err.contains("durée de validité"), "{err}");
    }

    #[test]
    fn test_calc_date_peremption_competence_inexistante() {
        let conn = setup_db();
        let err = calc_date_peremption(&conn, 9999, "2024-01-15").unwrap_err();
        assert_eq!(
            err,
            "Impossible de calculer la date de péremption : l'élément n'existe plus (il a peut-être été supprimé). Rechargez la page."
        );
    }

    #[test]
    fn test_db_err_ordre_competence_deja_utilise() {
        let conn = setup_db();
        let err = conn
            .execute("INSERT INTO competence_ref (libelle, ordre) VALUES ('Doublon', 1)", [])
            .map_err(crate::validators::db_err(
                "Impossible de créer la compétence",
                "une compétence porte déjà ce numéro d'ordre. Choisissez un autre numéro.",
                "référence invalide.",
            ))
            .unwrap_err();
        assert_eq!(err, "Impossible de créer la compétence : une compétence porte déjà ce numéro d'ordre. Choisissez un autre numéro.");
    }
}
