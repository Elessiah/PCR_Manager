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
    auth_totp::ensure_authenticated(&session)?;
    eprintln!("[AUDIT] competence_set travailleur_id={} appareil_id={}", travailleur_id, appareil_id);
    crate::validators::valider_statut_competence(validated)?;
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
    // Même état que habilitation_compute : une validation périmée est lue désactivée.
    crate::commands::habilitation::appliquer_peremption_competences(&conn);
    list_competences_travailleur(&conn, travailleur_id).map_err(|e| e.to_string())
}

/// Validations par appareil d'un travailleur. `requis` : l'appareil est encore affecté au
/// travailleur ET exige encore la compétence, toujours propre à l'appareil (sinon la validation
/// est conservée mais n'est plus exigée : ni l'Habilitation, ni les échéances ne la montrent,
/// comme `verify_competences_ok`).
fn list_competences_travailleur(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<CompetenceTravailleur>> {
    let mut stmt = conn.prepare(
        "SELECT ct.id, ct.travailleur_id, ct.appareil_id, ct.competence_ref_id, ct.date_validation, ct.validated, ct.date_peremption,          EXISTS(SELECT 1 FROM travailleur_appareil ta WHERE ta.travailleur_id = ct.travailleur_id AND ta.appareil_id = ct.appareil_id)          AND EXISTS(SELECT 1 FROM appareil_competence_ref acr WHERE acr.appareil_id = ct.appareil_id AND acr.competence_ref_id = ct.competence_ref_id)          AND EXISTS(SELECT 1 FROM competence_ref cr WHERE cr.id = ct.competence_ref_id AND cr.propre_appareil = 1)          FROM competence_travailleur ct WHERE ct.travailleur_id = ?1 ORDER BY ct.id",
    )?;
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
                requis: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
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
    crate::validators::valider_statut_competence(validated)?;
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
    crate::commands::habilitation::appliquer_peremption_competences(&conn);
    list_competences_generales(&conn, travailleur_id).map_err(|e| e.to_string())
}

/// Validations générales d'un travailleur. `requis` : la compétence est toujours générale ET le
/// travailleur a au moins un appareil (décision C3 : sans appareil, aucune compétence n'est
/// exigée, comme `verify_competences_ok`) ; sinon ni les échéances ni le tableau de bord ne la
/// comptent.
fn list_competences_generales(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<CompetenceTravailleurGeneral>> {
    let mut stmt = conn.prepare(
        "SELECT ctg.id, ctg.travailleur_id, ctg.competence_ref_id, ctg.date_validation, ctg.date_peremption, ctg.validated,
                EXISTS(SELECT 1 FROM travailleur_appareil ta WHERE ta.travailleur_id = ctg.travailleur_id)
                AND EXISTS(SELECT 1 FROM competence_ref cr WHERE cr.id = ctg.competence_ref_id AND cr.propre_appareil = 0)
         FROM competence_travailleur_general ctg WHERE ctg.travailleur_id = ?1 ORDER BY ctg.id",
    )?;
    let competences = stmt
        .query_map([travailleur_id], |row| {
            Ok(CompetenceTravailleurGeneral {
                id: row.get(0)?,
                travailleur_id: row.get(1)?,
                competence_ref_id: row.get(2)?,
                date_validation: row.get(3)?,
                date_peremption: row.get(4)?,
                validated: row.get(5)?,
                requis: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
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
    let mut conn = state.get()?;
    maj_liens_competence(&mut conn, competence_ref_id, &[], &[appareil_id]).map_err(crate::validators::db_err(
        "Impossible de retirer la compétence de l'appareil",
        "conflit de données.",
        "elle est encore liée à d'autres données.",
    ))
}

/// Ajoute et retire en une seule transaction les appareils qui exigent la compétence
/// `competence_ref_id` (page Compétences). `retraits` ne contient que les appareils décochés
/// par l'utilisateur dans la liste affichée : un lien absent de son affichage n'est jamais
/// supprimé. Les validations des travailleurs sont conservées (décision C4).
#[tauri::command]
pub async fn appareil_competence_update_links(
    competence_ref_id: i64,
    ajouts: Vec<i64>,
    retraits: Vec<i64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    crate::validators::valider_liens_competence(competence_ref_id, &ajouts, &retraits)?;
    verifier_competence_liable(&conn, competence_ref_id, &ajouts)?;
    maj_liens_competence(&mut conn, competence_ref_id, &ajouts, &retraits).map_err(crate::validators::db_err(
        "Impossible d'enregistrer les appareils concernés",
        "conflit de données.",
        "un appareil ou la compétence n'existe plus. Rechargez la page.",
    ))
}

/// Un appareil n'est coché que pour une compétence existante et propre à l'appareil : un lien
/// vers une compétence générale serait ignoré (`verify_competences_ok`, `requis`) sans que
/// l'utilisateur le sache. Les retraits seuls restent permis (nettoyage d'anciens liens).
fn verifier_competence_liable(conn: &rusqlite::Connection, competence_ref_id: i64, ajouts: &[i64]) -> Result<(), String> {
    use rusqlite::OptionalExtension;
    if ajouts.is_empty() {
        return Ok(());
    }
    let type_: Option<i64> = conn
        .query_row("SELECT propre_appareil FROM competence_ref WHERE id = ?1", [competence_ref_id], |r| r.get(0))
        .optional()
        .map_err(crate::validators::db_err("Impossible d'enregistrer les appareils concernés", "", ""))?;
    match type_ {
        None => Err("Impossible d'enregistrer les appareils concernés : un appareil ou la compétence n'existe plus. Rechargez la page.".to_string()),
        Some(1) => Ok(()),
        Some(_) => Err("Impossible d'enregistrer les appareils concernés : la compétence n'est plus propre à l'appareil. Rechargez la page.".to_string()),
    }
}

/// Tout ou rien. Décision C4 (30/11/2026) : le retrait d'un lien ne supprime jamais les
/// validations des travailleurs pour ce couple appareil + compétence. Elles sont conservées à
/// part : plus exigées (`requis` faux, ignorées par `verify_competences_ok`), ni affichées ni
/// comptées comme manquantes, exportées ; cocher de nouveau l'appareil les retrouve telles
/// quelles.
fn maj_liens_competence(
    conn: &mut rusqlite::Connection,
    competence_ref_id: i64,
    ajouts: &[i64],
    retraits: &[i64],
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    for appareil_id in ajouts {
        tx.execute(
            "INSERT OR IGNORE INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, ?2)",
            rusqlite::params![appareil_id, competence_ref_id],
        )?;
    }
    for appareil_id in retraits {
        tx.execute(
            "DELETE FROM appareil_competence_ref WHERE appareil_id = ?1 AND competence_ref_id = ?2",
            rusqlite::params![appareil_id, competence_ref_id],
        )?;
    }
    tx.commit()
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

pub(crate) fn calc_date_peremption(conn: &rusqlite::Connection, competence_ref_id: i64, date_validation: &str) -> Result<Option<String>, String> {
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
    fn appareil_competence_remove_lien_retire_validation_conservee() {
        let mut conn = setup_db();
        let (trav, [app, _, _]) = setup_trois_appareils(&conn);
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, 1, 1)",
            [trav, app],
        ).unwrap();

        maj_liens_competence(&mut conn, 1, &[], &[app]).unwrap();

        assert_eq!(liens_de(&conn, 1), Vec::<i64>::new());
        assert_eq!(validations(&conn), vec![(app, 1)], "décision C4 : la validation est conservée");
    }

    /// Établissement + travailleur + 3 appareils ; renvoie (travailleur, [appareils]).
    fn setup_trois_appareils(conn: &rusqlite::Connection) -> (i64, [i64; 3]) {
        conn.execute("INSERT INTO etablissement (denomination) VALUES ('E')", []).unwrap();
        let etab = conn.last_insert_rowid();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (?1, 'A', 'B')", [etab]).unwrap();
        let trav = conn.last_insert_rowid();
        let mut apps = [0i64; 3];
        for (i, app) in apps.iter_mut().enumerate() {
            conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, ?2)", rusqlite::params![etab, format!("A{i}")]).unwrap();
            *app = conn.last_insert_rowid();
        }
        (trav, apps)
    }

    fn liens_de(conn: &rusqlite::Connection, comp: i64) -> Vec<i64> {
        let mut stmt = conn.prepare("SELECT appareil_id FROM appareil_competence_ref WHERE competence_ref_id = ?1 ORDER BY appareil_id").unwrap();
        stmt.query_map([comp], |r| r.get(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    fn validations(conn: &rusqlite::Connection) -> Vec<(i64, i64)> {
        let mut stmt = conn.prepare("SELECT appareil_id, competence_ref_id FROM competence_travailleur ORDER BY appareil_id, competence_ref_id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    #[test]
    fn maj_liens_competence_ajouts_et_retraits_conserve_toutes_les_validations() {
        let mut conn = setup_db();
        let (trav, [a1, a2, a3]) = setup_trois_appareils(&conn);
        for app in [a1, a2] {
            conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        }
        for (app, comp) in [(a1, 1i64), (a1, 2), (a2, 1)] {
            conn.execute(
                "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, ?3, 1)",
                rusqlite::params![trav, app, comp],
            ).unwrap();
        }

        maj_liens_competence(&mut conn, 1, &[a3], &[a1]).unwrap();

        assert_eq!(liens_de(&conn, 1), vec![a2, a3]);
        assert_eq!(validations(&conn), vec![(a1, 1), (a1, 2), (a2, 1)], "décision C4 : aucune validation supprimée");
    }

    /// Travailleur affecté à A1 qui exige la compétence 1, validée le 15/01/2026 (péremption 2099).
    fn setup_validation_exigee(conn: &rusqlite::Connection) -> (i64, i64) {
        let (trav, [a1, _, _]) = setup_trois_appareils(conn);
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [trav, a1]).unwrap();
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [a1]).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, date_validation, validated, date_peremption)              VALUES (?1, ?2, 1, '2026-01-15', 1, '2099-01-15')",
            [trav, a1],
        ).unwrap();
        (trav, a1)
    }

    #[test]
    fn maj_liens_competence_retrait_validation_conservee_non_requise() {
        let mut conn = setup_db();
        let (trav, a1) = setup_validation_exigee(&conn);

        maj_liens_competence(&mut conn, 1, &[], &[a1]).unwrap();

        let requis: Vec<(i64, bool)> = list_competences_travailleur(&conn, trav).unwrap()
            .into_iter().map(|c| (c.appareil_id, c.requis)).collect();
        assert_eq!(requis, vec![(a1, false)]);
        assert!(crate::commands::habilitation::verify_competences_ok(&conn, trav).unwrap(), "plus exigée : pas manquante");
    }

    #[test]
    fn maj_liens_competence_recoche_apres_retrait_validation_retrouvee_telle_quelle() {
        let mut conn = setup_db();
        let (trav, a1) = setup_validation_exigee(&conn);
        conn.execute("UPDATE competence_travailleur SET validated = 0", []).unwrap();

        maj_liens_competence(&mut conn, 1, &[], &[a1]).unwrap();
        assert!(crate::commands::habilitation::verify_competences_ok(&conn, trav).unwrap(), "non validée mais plus exigée");
        maj_liens_competence(&mut conn, 1, &[a1], &[]).unwrap();

        let c = list_competences_travailleur(&conn, trav).unwrap().remove(0);
        assert_eq!(
            (c.date_validation.as_deref(), c.validated, c.date_peremption.as_deref(), c.requis),
            (Some("2026-01-15"), 0, Some("2099-01-15"), true),
        );
        assert!(!crate::commands::habilitation::verify_competences_ok(&conn, trav).unwrap(), "de nouveau exigée, non validée");
    }

    #[test]
    fn maj_liens_competence_ajout_invalide_rien_n_est_applique() {
        let mut conn = setup_db();
        conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let (trav, [a1, _, _]) = setup_trois_appareils(&conn);
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [a1]).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, 1, 1)",
            [trav, a1],
        ).unwrap();

        let res = maj_liens_competence(&mut conn, 1, &[999_999], &[a1]);

        assert!(res.is_err(), "appareil inconnu : clé étrangère");
        assert_eq!(liens_de(&conn, 1), vec![a1], "transaction annulée : le lien est conservé");
        assert_eq!(validations(&conn), vec![(a1, 1)], "transaction annulée : la validation est conservée");
    }

    #[test]
    fn list_competences_travailleur_requis_vrai_seulement_si_appareil_affecte_et_lien_present() {
        let conn = setup_db();
        let (trav, [affecte_lie, affecte_non_lie, non_affecte_lie]) = setup_trois_appareils(&conn);
        for app in [affecte_lie, affecte_non_lie] {
            conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [trav, app]).unwrap();
        }
        for app in [affecte_lie, non_affecte_lie] {
            conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        }
        for app in [affecte_lie, affecte_non_lie, non_affecte_lie] {
            conn.execute(
                "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, 1, 1)",
                [trav, app],
            ).unwrap();
        }

        let requis: Vec<(i64, bool)> = list_competences_travailleur(&conn, trav).unwrap()
            .into_iter().map(|c| (c.appareil_id, c.requis)).collect();

        assert_eq!(requis, vec![(affecte_lie, true), (affecte_non_lie, false), (non_affecte_lie, false)]);
    }

    #[test]
    fn list_competences_travailleur_competence_devenue_generale_non_requise() {
        let conn = setup_db();
        let (trav, _) = setup_validation_exigee(&conn);
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 1", []).unwrap();

        let c = list_competences_travailleur(&conn, trav).unwrap().remove(0);

        assert!(!c.requis, "lien hérité ignoré, comme verify_competences_ok");
    }

    /// Travailleur avec une validation générale de la compétence 2 (rendue générale).
    fn setup_validation_generale(conn: &rusqlite::Connection) -> (i64, i64) {
        let (trav, [a1, _, _]) = setup_trois_appareils(conn);
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 2", []).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, validated) VALUES (?1, 2, 1)",
            [trav],
        ).unwrap();
        (trav, a1)
    }

    #[test]
    fn list_competences_generales_travailleur_sans_appareil_non_requise() {
        let conn = setup_db();
        let (trav, _) = setup_validation_generale(&conn);

        let c = list_competences_generales(&conn, trav).unwrap().remove(0);

        assert!(!c.requis, "décision C3 : sans appareil, rien n'est exigé");
    }

    #[test]
    fn list_competences_generales_travailleur_avec_appareil_requise() {
        let conn = setup_db();
        let (trav, a1) = setup_validation_generale(&conn);
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [trav, a1]).unwrap();

        let c = list_competences_generales(&conn, trav).unwrap().remove(0);

        assert!(c.requis);
    }

    #[test]
    fn list_competences_generales_competence_devenue_propre_non_requise() {
        let conn = setup_db();
        let (trav, a1) = setup_validation_generale(&conn);
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [trav, a1]).unwrap();
        conn.execute("UPDATE competence_ref SET propre_appareil = 1 WHERE id = 2", []).unwrap();

        let c = list_competences_generales(&conn, trav).unwrap().remove(0);

        assert!(!c.requis);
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

    // ── verifier_competence_liable (revue sécurité cycle 1) ─────────────────

    #[test]
    fn verifier_competence_liable_competence_propre_avec_ajouts_accepte() {
        let conn = setup_db();

        let actual = verifier_competence_liable(&conn, 1, &[1]);

        assert_eq!(actual, Ok(()));
    }

    #[test]
    fn verifier_competence_liable_competence_generale_avec_ajouts_refuse() {
        let conn = setup_db();
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 1", []).unwrap();

        let actual = verifier_competence_liable(&conn, 1, &[1]).unwrap_err();

        assert_eq!(actual, "Impossible d'enregistrer les appareils concernés : la compétence n'est plus propre à l'appareil. Rechargez la page.");
    }

    #[test]
    fn verifier_competence_liable_competence_inconnue_avec_ajouts_refuse() {
        let conn = setup_db();

        let actual = verifier_competence_liable(&conn, 999, &[1]).unwrap_err();

        assert_eq!(actual, "Impossible d'enregistrer les appareils concernés : un appareil ou la compétence n'existe plus. Rechargez la page.");
    }

    #[test]
    fn verifier_competence_liable_sans_ajout_accepte_meme_generale_ou_inconnue() {
        let conn = setup_db();
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 1", []).unwrap();

        assert_eq!(verifier_competence_liable(&conn, 1, &[]), Ok(()));
        assert_eq!(verifier_competence_liable(&conn, 999, &[]), Ok(()));
    }
}
