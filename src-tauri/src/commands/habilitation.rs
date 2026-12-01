use crate::db::DbState;
use crate::models::{HabilitationStatus, HabilitationDetails, Habilitation, HabilitationConfig};
use crate::auth_totp;
use chrono::{NaiveDate, Months};

/// Désactive (validated = 0, dates conservées) les compétences dont la péremption est atteinte :
/// le jour de péremption compte déjà comme expiré, comme `competenceStatus` côté interface,
/// sur la date locale (Europe/Paris) et non sur la date UTC de SQLite.
pub fn desactiver_competences_perimees(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    desactiver_competences_perimees_au(conn, &today)
}

/// Comme `desactiver_competences_perimees`, mais un échec n'interrompt pas la lecture : il est
/// journalisé, et `verify_competences_ok` applique de toute façon la péremption à la lecture.
pub fn appliquer_peremption_competences(conn: &rusqlite::Connection) {
    if let Err(e) = desactiver_competences_perimees(conn) {
        eprintln!("[ERR] désactivation des compétences périmées : {e}");
    }
}

fn desactiver_competences_perimees_au(conn: &rusqlite::Connection, today: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE competence_travailleur SET validated = 0 WHERE validated = 1 AND date_peremption IS NOT NULL AND date_peremption <= ?1",
        [today],
    )?;
    conn.execute(
        "UPDATE competence_travailleur_general SET validated = 0 WHERE validated = 1 AND date_peremption IS NOT NULL AND date_peremption <= ?1",
        [today],
    )?;
    Ok(())
}

/// (dosimétrie passive, dosimétrie opérationnelle, formation RP travailleurs,
/// formation RP patients, visite médicale, péremption visite, durée visite en mois)
type HabilitationDates = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<i64>);

#[tauri::command]
pub async fn habilitation_compute(travailleur_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<HabilitationStatus, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;

    appliquer_peremption_competences(&conn);

    let habilitation_result: HabilitationDates = match conn
        .query_row(
            "SELECT dosimetrie_passive_date, dosimetrie_operationnelle_date, formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_date_peremption, visite_medicale_duree_mois FROM habilitation WHERE travailleur_id = ?1",
            [travailleur_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
        )
    {
        Ok(hab) => hab,
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            return Ok(HabilitationStatus {
                statut: "non_validee".to_string(),
                details: HabilitationDetails {
                    formation_rp_ok: false,
                    formation_rp_patients_ok: false,
                    dosimetries_ok: false,
                    competences_ok: false,
                    visite_med_ok: false,
                },
            });
        }
        Err(e) => return Err(e.to_string()),
    };

    let habilitation = habilitation_result;

    let (dosim_passive, dosim_op, form_rp_workers, form_rp_patients, visite_med_date, visite_med_date_peremption, visite_med_duree_mois) = habilitation;

    // dosimetries_ok: passive ET opérationnelle toutes deux dans les 2 ans
    let dosimetries_ok = match (&dosim_passive, &dosim_op) {
        (Some(p), Some(o)) => check_date_within_years(p, 2) && check_date_within_years(o, 2),
        _ => false,
    };

    // formation_rp_ok: formation_rp_travailleurs_date dans les 3 ans (CDC §5)
    let formation_rp_ok = if let Some(date_str) = &form_rp_workers {
        check_date_within_years(date_str, 3)
    } else {
        false
    };

    // formation_rp_patients_ok: formation_rp_patients_date dans les 7 ans (CDC §5)
    let formation_rp_patients_ok = if let Some(date_str) = &form_rp_patients {
        check_date_within_years(date_str, 7)
    } else {
        false
    };

    // visite_med_ok
    let visite_med_ok = if let Some(date_peremption) = visite_med_date_peremption {
        check_date_not_expired(&date_peremption)
    } else if let Some(duree_mois) = visite_med_duree_mois {
        if let Some(date_str) = visite_med_date {
            check_date_with_months(&date_str, duree_mois)
        } else {
            false
        }
    } else if let Some(date_str) = visite_med_date {
        check_date_within_years(&date_str, 1)
    } else {
        false
    };

    // competences_ok
    let competences_ok = verify_competences_ok(&conn, travailleur_id).map_err(|e| e.to_string())?;

    let details = HabilitationDetails {
        formation_rp_ok,
        formation_rp_patients_ok,
        dosimetries_ok,
        competences_ok,
        visite_med_ok,
    };

    let statut = if formation_rp_ok && formation_rp_patients_ok && dosimetries_ok && competences_ok && visite_med_ok {
        "validee".to_string()
    } else if (formation_rp_ok as i32) + (formation_rp_patients_ok as i32) + (dosimetries_ok as i32) + (competences_ok as i32) + (visite_med_ok as i32) > 0 {
        "partielle".to_string()
    } else {
        "non_validee".to_string()
    };

    Ok(HabilitationStatus { statut, details })
}

#[tauri::command]
pub async fn habilitation_update(
    travailleur_id: i64,
    dosimetrie_passive_date: Option<String>,
    dosimetrie_operationnelle_date: Option<String>,
    formation_rp_travailleurs_date: Option<String>,
    formation_rp_patients_date: Option<String>,
    visite_medicale_date: Option<String>,
    visite_medicale_duree_mois: Option<i64>,
    visite_medicale_date_peremption: Option<String>,
    delai_alerte_dosimetrie_passive: Option<i64>,
    delai_alerte_dosimetrie_op: Option<i64>,
    delai_alerte_formation_rp_trav: Option<i64>,
    delai_alerte_formation_rp_pat: Option<i64>,
    delai_alerte_visite_med: Option<i64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    use crate::validators::opt_date_field;
    let dosimetrie_passive_date = opt_date_field("Date de dosimétrie passive", dosimetrie_passive_date)?;
    let dosimetrie_operationnelle_date = opt_date_field("Date de dosimétrie opérationnelle", dosimetrie_operationnelle_date)?;
    let formation_rp_travailleurs_date = opt_date_field("Date de formation RP travailleurs", formation_rp_travailleurs_date)?;
    let formation_rp_patients_date = opt_date_field("Date de formation RP patients", formation_rp_patients_date)?;
    let visite_medicale_date = opt_date_field("Date de visite médicale", visite_medicale_date)?;
    let visite_medicale_date_peremption = opt_date_field("Date de péremption de la visite médicale", visite_medicale_date_peremption)?;
    check_habilitation_bornes(
        visite_medicale_date.as_deref(),
        visite_medicale_date_peremption.as_deref(),
        visite_medicale_duree_mois,
        &[
            ("dosimétrie passive", delai_alerte_dosimetrie_passive),
            ("dosimétrie opérationnelle", delai_alerte_dosimetrie_op),
            ("formation RP travailleurs", delai_alerte_formation_rp_trav),
            ("formation RP patients", delai_alerte_formation_rp_pat),
            ("visite médicale", delai_alerte_visite_med),
        ],
    )?;
    let conn = state.get()?;

    conn.execute(
        "INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date, formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption, delai_alerte_dosimetrie_passive, delai_alerte_dosimetrie_op, delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) ON CONFLICT(travailleur_id) DO UPDATE SET dosimetrie_passive_date = excluded.dosimetrie_passive_date, dosimetrie_operationnelle_date = excluded.dosimetrie_operationnelle_date, formation_rp_travailleurs_date = excluded.formation_rp_travailleurs_date, formation_rp_patients_date = excluded.formation_rp_patients_date, visite_medicale_date = excluded.visite_medicale_date, visite_medicale_duree_mois = excluded.visite_medicale_duree_mois, visite_medicale_date_peremption = excluded.visite_medicale_date_peremption, delai_alerte_dosimetrie_passive = excluded.delai_alerte_dosimetrie_passive, delai_alerte_dosimetrie_op = excluded.delai_alerte_dosimetrie_op, delai_alerte_formation_rp_trav = excluded.delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat = excluded.delai_alerte_formation_rp_pat, delai_alerte_visite_med = excluded.delai_alerte_visite_med",
        rusqlite::params![
            travailleur_id,
            dosimetrie_passive_date,
            dosimetrie_operationnelle_date,
            formation_rp_travailleurs_date,
            formation_rp_patients_date,
            visite_medicale_date,
            visite_medicale_duree_mois,
            visite_medicale_date_peremption,
            delai_alerte_dosimetrie_passive,
            delai_alerte_dosimetrie_op,
            delai_alerte_formation_rp_trav,
            delai_alerte_formation_rp_pat,
            delai_alerte_visite_med,
        ],
    ).map_err(crate::validators::db_err(
        "Impossible d'enregistrer l'habilitation",
        "une habilitation existe déjà pour ce travailleur.",
        "le travailleur n'existe plus. Rechargez la page.",
    ))?;

    Ok(())
}

#[tauri::command]
pub async fn habilitation_get_for_travailleur(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Habilitation, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;

    let result = conn.query_row(
        "SELECT id, travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date, formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_date_peremption, visite_medicale_duree_mois, updated_at, delai_alerte_dosimetrie_passive, delai_alerte_dosimetrie_op, delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med FROM habilitation WHERE travailleur_id = ?1",
        [travailleur_id],
        |row| {
            Ok(Habilitation {
                id: row.get(0)?,
                travailleur_id: row.get(1)?,
                dosimetrie_passive_date: row.get(2)?,
                dosimetrie_operationnelle_date: row.get(3)?,
                formation_rp_travailleurs_date: row.get(4)?,
                formation_rp_patients_date: row.get(5)?,
                visite_medicale_date: row.get(6)?,
                visite_medicale_date_peremption: row.get(7)?,
                visite_medicale_duree_mois: row.get(8)?,
                updated_at: row.get(9)?,
                delai_alerte_dosimetrie_passive: row.get(10)?,
                delai_alerte_dosimetrie_op: row.get(11)?,
                delai_alerte_formation_rp_trav: row.get(12)?,
                delai_alerte_formation_rp_pat: row.get(13)?,
                delai_alerte_visite_med: row.get(14)?,
            })
        }
    );

    match result {
        Ok(hab) => Ok(hab),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            Ok(Habilitation {
                id: 0,
                travailleur_id,
                dosimetrie_passive_date: None,
                dosimetrie_operationnelle_date: None,
                formation_rp_travailleurs_date: None,
                formation_rp_patients_date: None,
                visite_medicale_date: None,
                visite_medicale_date_peremption: None,
                visite_medicale_duree_mois: None,
                updated_at: String::new(),
                delai_alerte_dosimetrie_passive: None,
                delai_alerte_dosimetrie_op: None,
                delai_alerte_formation_rp_trav: None,
                delai_alerte_formation_rp_pat: None,
                delai_alerte_visite_med: None,
            })
        }
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub async fn habilitation_config_get(
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<HabilitationConfig>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT item_type, delai_alerte_mois FROM habilitation_config ORDER BY item_type")
        .map_err(|e| e.to_string())?;
    let configs = stmt
        .query_map([], |row| {
            Ok(HabilitationConfig {
                item_type: row.get(0)?,
                delai_alerte_mois: row.get(1)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(configs)
}

#[tauri::command]
pub async fn habilitation_alerte_propagate(
    item_type: String,
    delai_mois: i64,
    scope: String, // "all" | "default"
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    if !(1..=120).contains(&delai_mois) {
        return Err(format!("Délai d'alerte invalide : il doit être compris entre 1 et 120 mois (saisi : {delai_mois}). Ex. 3."));
    }
    let col = match item_type.as_str() {
        "dosimetrie_passive"        => "delai_alerte_dosimetrie_passive",
        "dosimetrie_operationnelle" => "delai_alerte_dosimetrie_op",
        "formation_rp_travailleur"  => "delai_alerte_formation_rp_trav",
        "formation_rp_patient"      => "delai_alerte_formation_rp_pat",
        "visite_medicale"           => "delai_alerte_visite_med",
        _ => return Err("Type d'item d'habilitation inconnu".into()),
    };
    let conn = state.get()?;

    conn.execute(
        "INSERT INTO habilitation_config (item_type, delai_alerte_mois) VALUES (?1, ?2) ON CONFLICT(item_type) DO UPDATE SET delai_alerte_mois = excluded.delai_alerte_mois",
        rusqlite::params![item_type, delai_mois],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer le délai d'alerte",
        "conflit de données.",
        "référence invalide.",
    ))?;

    if scope == "all" {
        // Réinitialise tous les délais par travailleur → héritage du nouveau défaut global
        conn.execute(
            &format!("UPDATE habilitation SET {} = NULL", col),
            [],
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

/// Contrôles de cohérence d'une habilitation (après normalisation des dates ISO) :
/// péremption de la visite ≥ date de visite, durée de visite et délais d'alerte entre 1 et 120 mois.
fn check_habilitation_bornes(
    visite_medicale_date: Option<&str>,
    visite_medicale_date_peremption: Option<&str>,
    visite_medicale_duree_mois: Option<i64>,
    delais_alerte: &[(&str, Option<i64>)],
) -> Result<(), String> {
    if let (Some(v), Some(p)) = (visite_medicale_date, visite_medicale_date_peremption)
        && p < v
    {
        return Err("La date de péremption de la visite médicale doit être postérieure à la date de la visite.".to_string());
    }
    if let Some(m) = visite_medicale_duree_mois
        && !(1..=120).contains(&m)
    {
        return Err(format!("La durée de validité de la visite médicale doit être comprise entre 1 et 120 mois (saisi : {m}). Ex. 24."));
    }
    for &(label, d) in delais_alerte {
        if let Some(m) = d
            && !(1..=120).contains(&m)
        {
            return Err(format!("Délai d'alerte « {label} » : doit être compris entre 1 et 120 mois (saisi : {m}). Ex. 3."));
        }
    }
    Ok(())
}

pub(crate) fn verify_competences_ok(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<bool> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    verify_competences_ok_au(conn, travailleur_id, &today)
}

/// Une validation n'est retenue que si elle est active ET non périmée au jour `today` (date
/// locale) : le statut reste juste même si la désactivation automatique n'a pas pu s'exécuter.
fn verify_competences_ok_au(conn: &rusqlite::Connection, travailleur_id: i64, today: &str) -> rusqlite::Result<bool> {
    let has_appareils: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM travailleur_appareil WHERE travailleur_id = ?1",
            [travailleur_id],
            |row| row.get(0),
        )
        .unwrap_or(false);

    if !has_appareils {
        return Ok(true); // Vacuous truth: no appareils assigned = no competence requirements = OK
    }

    let mut stmt = conn.prepare(
        "SELECT DISTINCT appareil_id FROM travailleur_appareil WHERE travailleur_id = ?1"
    )?;

    let appareil_ids: Vec<i64> = stmt
        .query_map([travailleur_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;

    for appareil_id in appareil_ids {
        let mut stmt = conn.prepare(
            // Seules les compétences « propres à l'appareil » se valident par appareil : un lien
            // hérité vers une compétence générale est ignoré (comme dans l'onglet Habilitation).
            "SELECT DISTINCT acr.competence_ref_id FROM appareil_competence_ref acr              JOIN competence_ref cr ON cr.id = acr.competence_ref_id              WHERE acr.appareil_id = ?1 AND cr.propre_appareil = 1"
        )?;

        let competence_ids: Vec<i64> = stmt
            .query_map([appareil_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;

        for competence_id in competence_ids {
            let exists: bool = conn
                .query_row(
                    "SELECT COUNT(*) > 0 FROM competence_travailleur WHERE travailleur_id = ?1 AND appareil_id = ?2 AND competence_ref_id = ?3 AND validated = 1 AND (date_peremption IS NULL OR date_peremption > ?4)",
                    rusqlite::params![travailleur_id, appareil_id, competence_id, today],
                    |row| row.get(0),
                )
                .unwrap_or(false);

            if !exists {
                return Ok(false);
            }
        }
    }

    let mut stmt = conn.prepare(
        "SELECT id FROM competence_ref WHERE propre_appareil = 0"
    )?;

    let general_competence_ids: Vec<i64> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;

    for competence_id in general_competence_ids {
        let is_validated: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM competence_travailleur_general WHERE travailleur_id = ?1 AND competence_ref_id = ?2 AND validated = 1 AND (date_peremption IS NULL OR date_peremption > ?3)",
                rusqlite::params![travailleur_id, competence_id, today],
                |row| row.get(0),
            )
            .unwrap_or(false);

        if !is_validated {
            return Ok(false);
        }
    }

    Ok(true)
}

fn check_date_not_expired(date_str: &str) -> bool {
    if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let now = chrono::Local::now().naive_local().date();
        now <= date
    } else {
        false
    }
}

fn check_date_within_years(date_str: &str, years: i32) -> bool {
    if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let now = chrono::Local::now().naive_local().date();
        let threshold = date
            .checked_add_months(Months::new(12 * years as u32))
            .unwrap_or(date);
        date <= now && now <= threshold
    } else {
        false
    }
}

fn check_date_with_months(date_str: &str, months: i64) -> bool {
    if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let now = chrono::Local::now().naive_local().date();
        let threshold = date
            .checked_add_months(Months::new(months as u32))
            .unwrap_or(date);
        date <= now && now <= threshold
    } else {
        false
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
    fn test_desactiver_competences_perimees_passe_validated_a_zero() {
        let conn = setup_db();

        let etab_id = {
            conn.execute(
                "INSERT INTO etablissement (denomination) VALUES (?1)",
                rusqlite::params!["Test Etab"],
            ).unwrap();
            conn.last_insert_rowid()
        };

        let trav_id = {
            conn.execute(
                "INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (?1, ?2, ?3)",
                rusqlite::params![etab_id, "Dupont", "Jean"],
            ).unwrap();
            conn.last_insert_rowid()
        };

        let app_id = {
            conn.execute(
                "INSERT INTO appareil (etablissement_id, designation) VALUES (?1, ?2)",
                rusqlite::params![etab_id, "Appareil Test"],
            ).unwrap();
            conn.last_insert_rowid()
        };

        let comp_id = 1i64;

        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated, date_peremption) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![trav_id, app_id, comp_id, 1, "2020-01-01"],
        ).unwrap();

        desactiver_competences_perimees(&conn).unwrap();

        let validated: i64 = conn.query_row(
            "SELECT validated FROM competence_travailleur WHERE travailleur_id = ?1 AND appareil_id = ?2",
            rusqlite::params![trav_id, app_id],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(validated, 0);
    }

    #[test]
    fn test_desactiver_competences_perimees_le_jour_de_peremption_compte_comme_expire() {
        let conn = setup_db();
        let (trav, app) = setup_travailleur_avec_appareil(&conn);
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated, date_peremption) VALUES (?1, ?2, 1, 1, '2026-11-30'), (?1, ?2, 2, 1, '2026-12-01')",
            [trav, app],
        ).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, validated, date_peremption) VALUES (?1, 1, 1, '2026-11-30'), (?1, 2, 1, '2026-12-01')",
            [trav],
        ).unwrap();
        desactiver_competences_perimees_au(&conn, "2026-11-30").unwrap();
        let v = |table: &str, comp: i64| -> i64 {
            conn.query_row(&format!("SELECT validated FROM {table} WHERE competence_ref_id = ?1"), [comp], |r| r.get(0)).unwrap()
        };
        assert_eq!(v("competence_travailleur", 1), 0, "péremption aujourd'hui : expirée");
        assert_eq!(v("competence_travailleur", 2), 1, "péremption demain : encore valide");
        assert_eq!(v("competence_travailleur_general", 1), 0);
        assert_eq!(v("competence_travailleur_general", 2), 1);
        let date: String = conn.query_row("SELECT date_peremption FROM competence_travailleur WHERE competence_ref_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(date, "2026-11-30", "la date est conservée");
    }

    #[test]
    fn test_competences_ok_faux_le_jour_de_peremption() {
        let conn = setup_db();
        let (trav, app) = setup_travailleur_avec_appareil(&conn);
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated, date_peremption) VALUES (?1, ?2, 1, 1, ?3)",
            rusqlite::params![trav, app, today],
        ).unwrap();
        assert!(!verify_competences_ok(&conn, trav).unwrap(), "expirée le jour même, même avant la désactivation automatique");
        desactiver_competences_perimees(&conn).unwrap();
        assert!(!verify_competences_ok(&conn, trav).unwrap(), "expirée le jour même, comme l'onglet Habilitation");
    }

    #[test]
    fn test_competences_ok_applique_la_peremption_meme_si_validated_reste_a_un() {
        // La désactivation automatique a échoué (validated = 1 sur des validations périmées).
        let conn = setup_db();
        let (trav, app) = setup_travailleur_avec_appareil(&conn);
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id <> 1", []).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated, date_peremption) VALUES (?1, ?2, 1, 1, '2026-12-01')",
            [trav, app],
        ).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, validated, date_peremption) SELECT ?1, id, 1, CASE WHEN id = 2 THEN '2026-12-01' END FROM competence_ref WHERE id <> 1",
            [trav],
        ).unwrap();
        assert!(verify_competences_ok_au(&conn, trav, "2026-11-30").unwrap(), "péremption demain : encore valide");
        assert!(!verify_competences_ok_au(&conn, trav, "2026-12-01").unwrap(), "péremption atteinte : non valide");
        conn.execute("UPDATE competence_travailleur SET date_peremption = NULL", []).unwrap();
        assert!(!verify_competences_ok_au(&conn, trav, "2026-12-01").unwrap(), "compétence générale périmée : non valide");
        conn.execute("UPDATE competence_travailleur_general SET date_peremption = NULL", []).unwrap();
        assert!(verify_competences_ok_au(&conn, trav, "2026-12-01").unwrap(), "sans péremption : valide");
    }

    /// Établissement + travailleur + appareil assigné ; renvoie (travailleur, appareil).
    fn setup_travailleur_avec_appareil(conn: &rusqlite::Connection) -> (i64, i64) {
        conn.execute("INSERT INTO etablissement (denomination) VALUES ('E')", []).unwrap();
        let etab = conn.last_insert_rowid();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (?1, 'A', 'B')", [etab]).unwrap();
        let trav = conn.last_insert_rowid();
        conn.execute("INSERT INTO appareil (etablissement_id, designation) VALUES (?1, 'App')", [etab]).unwrap();
        let app = conn.last_insert_rowid();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [trav, app]).unwrap();
        (trav, app)
    }

    #[test]
    fn test_competences_ok_exige_les_competences_propres_requises_par_l_appareil() {
        let conn = setup_db();
        let (trav, app) = setup_travailleur_avec_appareil(&conn);
        assert!(verify_competences_ok(&conn, trav).unwrap(), "aucune compétence requise");
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        assert!(!verify_competences_ok(&conn, trav).unwrap(), "compétence requise non validée");
        conn.execute(
            "INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (?1, ?2, 1, 1)",
            [trav, app],
        ).unwrap();
        assert!(verify_competences_ok(&conn, trav).unwrap(), "compétence requise validée");
    }

    #[test]
    fn test_competences_ok_ignore_un_lien_appareil_vers_une_competence_generale() {
        let conn = setup_db();
        let (trav, app) = setup_travailleur_avec_appareil(&conn);
        // Compétence 1 rendue générale et validée ; le lien hérité vers l'appareil est conservé.
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 1", []).unwrap();
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
        conn.execute(
            "INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, validated) VALUES (?1, 1, 1)",
            [trav],
        ).unwrap();
        assert!(verify_competences_ok(&conn, trav).unwrap(), "le lien vers une compétence générale ne bloque plus le statut");
        let liens: i64 = conn.query_row("SELECT COUNT(*) FROM appareil_competence_ref", [], |r| r.get(0)).unwrap();
        assert_eq!(liens, 1, "aucune donnée supprimée");
    }

    #[test]
    fn test_check_date_within_years_rejects_future_date() {
        let now = chrono::Local::now().naive_local().date();
        let future_date = (now + chrono::Duration::days(365)).format("%Y-%m-%d").to_string();
        assert!(!check_date_within_years(&future_date, 2));
    }

    #[test]
    fn test_check_date_within_years_accepts_recent_past_within_window() {
        let now = chrono::Local::now().naive_local().date();
        let past_date = (now - chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
        assert!(check_date_within_years(&past_date, 2));
    }

    #[test]
    fn test_check_date_within_years_rejects_date_older_than_window() {
        let now = chrono::Local::now().naive_local().date();
        let old_date = (now - chrono::Duration::days(1095)).format("%Y-%m-%d").to_string(); // 3 years ago
        assert!(!check_date_within_years(&old_date, 2));
    }

    #[test]
    fn test_check_date_with_months_rejects_future_date() {
        let now = chrono::Local::now().naive_local().date();
        let future_date = (now + chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
        assert!(!check_date_with_months(&future_date, 12));
    }

    // ── check_habilitation_bornes ──

    const DELAIS_OK: [(&str, Option<i64>); 5] = [
        ("dosimétrie passive", Some(3)),
        ("dosimétrie opérationnelle", None),
        ("formation RP travailleurs", Some(1)),
        ("formation RP patients", Some(120)),
        ("visite médicale", None),
    ];

    #[test]
    fn test_bornes_habilitation_valeurs_valides() {
        assert!(check_habilitation_bornes(Some("2024-01-15"), Some("2026-01-15"), Some(24), &DELAIS_OK).is_ok());
        assert!(check_habilitation_bornes(None, None, None, &[]).is_ok());
    }

    #[test]
    fn test_bornes_habilitation_peremption_egale_visite_acceptee() {
        assert!(check_habilitation_bornes(Some("2024-01-15"), Some("2024-01-15"), None, &[]).is_ok());
    }

    #[test]
    fn test_bornes_habilitation_peremption_anterieure_refusee() {
        let err = check_habilitation_bornes(Some("2024-01-15"), Some("2024-01-14"), None, &[]).unwrap_err();
        assert_eq!(err, "La date de péremption de la visite médicale doit être postérieure à la date de la visite.");
        // Comparaison chronologique (ISO), pas seulement sur le jour
        assert!(check_habilitation_bornes(Some("2024-12-01"), Some("2023-12-31"), None, &[]).is_err());
    }

    #[test]
    fn test_bornes_habilitation_une_seule_date_ne_bloque_pas() {
        assert!(check_habilitation_bornes(Some("2024-01-15"), None, None, &[]).is_ok());
        assert!(check_habilitation_bornes(None, Some("2000-01-01"), None, &[]).is_ok());
    }

    #[test]
    fn test_bornes_habilitation_duree_visite() {
        assert!(check_habilitation_bornes(None, None, Some(1), &[]).is_ok());
        assert!(check_habilitation_bornes(None, None, Some(120), &[]).is_ok());
        let err = check_habilitation_bornes(None, None, Some(0), &[]).unwrap_err();
        assert!(err.contains("entre 1 et 120 mois"), "{err}");
        assert!(err.contains("saisi : 0"), "{err}");
        assert!(check_habilitation_bornes(None, None, Some(121), &[]).is_err());
        assert!(check_habilitation_bornes(None, None, Some(-5), &[]).is_err());
    }

    #[test]
    fn test_bornes_habilitation_delai_alerte_nomme_le_champ() {
        let err = check_habilitation_bornes(None, None, None, &[("dosimétrie passive", Some(3)), ("visite médicale", Some(0))]).unwrap_err();
        assert_eq!(err, "Délai d'alerte « visite médicale » : doit être compris entre 1 et 120 mois (saisi : 0). Ex. 3.");
        let err = check_habilitation_bornes(None, None, None, &[("formation RP patients", Some(121))]).unwrap_err();
        assert!(err.contains("« formation RP patients »"), "{err}");
        assert!(err.contains("saisi : 121"), "{err}");
    }
}
