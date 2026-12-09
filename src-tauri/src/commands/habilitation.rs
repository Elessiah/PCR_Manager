use crate::db::DbState;
use crate::models::{HabilitationStatus, HabilitationDetails, Habilitation, HabilitationConfig};
use crate::auth_totp;
use chrono::{NaiveDate, Months};

/// (dosimétrie passive, dosimétrie opérationnelle, formation RP travailleurs,
/// formation RP patients, visite médicale, péremption visite, durée visite en mois)
type HabilitationDates = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<i64>);

#[tauri::command]
pub async fn habilitation_compute(travailleur_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<HabilitationStatus, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    statut_travailleur(&conn, travailleur_id)
}

/// Statut d'habilitation d'un travailleur, calculé sur la base (`habilitation_compute`).
pub(crate) fn statut_travailleur(conn: &rusqlite::Connection, travailleur_id: i64) -> Result<HabilitationStatus, String> {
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
                    evaluation_ok: crate::commands::evaluation::evaluation_ok(conn, travailleur_id).map_err(|e| e.to_string())?,
                    formations_ok: crate::commands::formation::formations_ok(conn, travailleur_id).map_err(|e| e.to_string())?,
                },
            });
        }
        Err(e) => return Err(e.to_string()),
    };

    let habilitation = habilitation_result;

    let (dosim_passive, dosim_op, form_rp_workers, form_rp_patients, visite_med_date, visite_med_date_peremption, visite_med_duree_mois) = habilitation;

    // dosimetries_ok : inscrit aux dosimétries passive ET opérationnelle (lot E : sans échéance).
    let dosimetries_ok = dosimetries_inscrites(dosim_passive.as_deref(), dosim_op.as_deref());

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

    // Évaluation des compétences (lot F) : exigée pour un travailleur affecté à un appareil
    // (dernière évaluation entièrement « A ») ; comptée dans competences_ok.
    let evaluation_ok = crate::commands::evaluation::evaluation_ok(conn, travailleur_id).map_err(|e| e.to_string())?;
    // Formation aux appareils (lot G) : chaque appareil assigné a une date de formation.
    let formations_ok = crate::commands::formation::formations_ok(conn, travailleur_id).map_err(|e| e.to_string())?;
    // competences_ok : évaluation des compétences ET formation à chaque appareil assigné.
    let competences_ok = evaluation_ok && formations_ok;

    let details = HabilitationDetails {
        formation_rp_ok,
        formation_rp_patients_ok,
        dosimetries_ok,
        competences_ok,
        visite_med_ok,
        evaluation_ok,
        formations_ok,
    };

    let statut = statut_habilitation(&details).to_string();

    Ok(HabilitationStatus { statut, details })
}

/// Statut global : « validee » si tout est valide (`competences_ok` comprend l'évaluation des
/// compétences et la formation aux appareils) ; « partielle » si au moins un item est valide ;
/// sinon « non_validee ».
fn statut_habilitation(d: &HabilitationDetails) -> &'static str {
    if d.formation_rp_ok && d.formation_rp_patients_ok && d.dosimetries_ok && d.competences_ok && d.visite_med_ok {
        "validee"
    } else if (d.formation_rp_ok as i32) + (d.formation_rp_patients_ok as i32) + (d.dosimetries_ok as i32) + (d.competences_ok as i32) + (d.visite_med_ok as i32) > 0 {
        "partielle"
    } else {
        "non_validee"
    }
}

/// Écriture de l'habilitation par l'écran (`habilitation_update`) : tous les champs saisissables
/// sont réécrits. Partagée avec les tests qui comparent l'import Excel à une saisie à l'écran.
pub(crate) const SQL_HABILITATION_UPDATE: &str = "INSERT INTO habilitation (travailleur_id, formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption, delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(travailleur_id) DO UPDATE SET formation_rp_travailleurs_date = excluded.formation_rp_travailleurs_date, formation_rp_patients_date = excluded.formation_rp_patients_date, visite_medicale_date = excluded.visite_medicale_date, visite_medicale_duree_mois = excluded.visite_medicale_duree_mois, visite_medicale_date_peremption = excluded.visite_medicale_date_peremption, delai_alerte_formation_rp_trav = excluded.delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat = excluded.delai_alerte_formation_rp_pat, delai_alerte_visite_med = excluded.delai_alerte_visite_med";

#[tauri::command]
pub async fn habilitation_update(
    travailleur_id: i64,
    formation_rp_travailleurs_date: Option<String>,
    formation_rp_patients_date: Option<String>,
    visite_medicale_date: Option<String>,
    visite_medicale_duree_mois: Option<i64>,
    visite_medicale_date_peremption: Option<String>,
    delai_alerte_formation_rp_trav: Option<i64>,
    delai_alerte_formation_rp_pat: Option<i64>,
    delai_alerte_visite_med: Option<i64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    use crate::validators::opt_date_field;
    let formation_rp_travailleurs_date = opt_date_field("Date de formation RP travailleurs", formation_rp_travailleurs_date)?;
    let formation_rp_patients_date = opt_date_field("Date de formation RP patients", formation_rp_patients_date)?;
    let visite_medicale_date = opt_date_field("Date de visite médicale", visite_medicale_date)?;
    let visite_medicale_date_peremption = opt_date_field("Date de péremption de la visite médicale", visite_medicale_date_peremption)?;
    check_habilitation_bornes(
        visite_medicale_date.as_deref(),
        visite_medicale_date_peremption.as_deref(),
        visite_medicale_duree_mois,
        &[
            ("formation RP travailleurs", delai_alerte_formation_rp_trav),
            ("formation RP patients", delai_alerte_formation_rp_pat),
            ("visite médicale", delai_alerte_visite_med),
        ],
    )?;
    let conn = state.get()?;

    conn.execute(
        // Dosimétries (lot E) : enregistrées seulement par `habilitation_dosimetrie_set`, jamais
        // réécrites ici (une valeur en cache côté écran ne peut pas annuler une inscription).
        SQL_HABILITATION_UPDATE,
        rusqlite::params![
            travailleur_id,
            formation_rp_travailleurs_date,
            formation_rp_patients_date,
            visite_medicale_date,
            visite_medicale_duree_mois,
            visite_medicale_date_peremption,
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
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<HabilitationConfig>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    delais_etablissement(&conn, etablissement_id).map_err(|e| e.to_string())
}

/// Délais d'alerte par défaut d'un établissement (lot T) ; un item qui lui manquerait prend la
/// valeur du modèle (`habilitation_config`).
pub(crate) fn delais_etablissement(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<HabilitationConfig>> {
    let mut stmt = conn.prepare(
        "SELECT c.item_type, COALESCE(d.delai_alerte_mois, c.delai_alerte_mois) FROM habilitation_config c \
         LEFT JOIN etablissement_delai_alerte d ON d.item_type = c.item_type AND d.etablissement_id = ?1 \
         ORDER BY c.item_type",
    )?;
    let lignes = stmt.query_map([etablissement_id], |row| {
        Ok(HabilitationConfig { item_type: row.get(0)?, delai_alerte_mois: row.get(1)? })
    })?;
    lignes.collect()
}

/// Enregistre le délai par défaut d'un item pour un établissement ; `scope == "all"` remet au
/// délai par défaut les délais personnalisés des seuls travailleurs de cet établissement.
pub(crate) fn enregistrer_delai(
    conn: &mut rusqlite::Connection,
    etablissement_id: i64,
    item_type: &str,
    delai_mois: i64,
    scope: &str,
) -> Result<(), String> {
    let col = colonne_delai_travailleur(item_type)?;
    let err = || {
        crate::validators::db_err(
            "Impossible d'enregistrer le délai d'alerte",
            "conflit de données.",
            "l'établissement n'existe plus. Rechargez la page.",
        )
    };
    let tx = conn.transaction().map_err(err())?;
    tx.execute(
        "INSERT INTO etablissement_delai_alerte (etablissement_id, item_type, delai_alerte_mois) VALUES (?1, ?2, ?3) \
         ON CONFLICT(etablissement_id, item_type) DO UPDATE SET delai_alerte_mois = excluded.delai_alerte_mois",
        rusqlite::params![etablissement_id, item_type, delai_mois],
    )
    .map_err(err())?;
    if let Some(col) = col
        && scope == "all"
    {
        // Colonne issue de `colonne_delai_travailleur` (constante, jamais saisie).
        tx.execute(
            &format!("UPDATE habilitation SET {col} = NULL WHERE travailleur_id IN (SELECT id FROM travailleur WHERE etablissement_id = ?1)"),
            [etablissement_id],
        )
        .map_err(err())?;
    }
    tx.commit().map_err(err())
}

#[tauri::command]
pub async fn habilitation_alerte_propagate(
    etablissement_id: i64,
    item_type: String,
    delai_mois: i64,
    scope: String, // "all" | "default"
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let max = crate::commands::import_delais::delai_max(&item_type);
    if !(1..=max).contains(&delai_mois) {
        return Err(format!("Délai d'alerte invalide : il doit être compris entre 1 et {max} mois (saisi : {delai_mois}). Ex. 3."));
    }
    let mut conn = state.get()?;
    enregistrer_delai(&mut conn, etablissement_id, &item_type, delai_mois, &scope)
}

/// Colonne du délai personnalisé d'un travailleur pour un item réglable ; `None` pour les
/// délais de rappel des appareils (lot H : un seul délai, celui de l'établissement).
pub(crate) fn colonne_delai_travailleur(item_type: &str) -> Result<Option<&'static str>, String> {
    Ok(match item_type {
        "formation_rp_travailleur" => Some("delai_alerte_formation_rp_trav"),
        "formation_rp_patient" => Some("delai_alerte_formation_rp_pat"),
        "visite_medicale" => Some("delai_alerte_visite_med"),
        "controle_qualite" | "vt_interne" | "vt_externe" => None,
        _ => return Err("Type d'item d'habilitation inconnu".into()),
    })
}

/// Lot E : la dosimétrie (passive ou opérationnelle) n'a pas d'échéance ; le travailleur est
/// inscrit (date d'inscription renseignée) ou non inscrit.
pub(crate) fn dosimetries_inscrites(passive: Option<&str>, operationnelle: Option<&str>) -> bool {
    let inscrit = |d: Option<&str>| d.is_some_and(|d| !d.trim().is_empty());
    inscrit(passive) && inscrit(operationnelle)
}

/// Inscription à une dosimétrie (décision E3 : définitive, aucun retour à « Non inscrit ») :
/// la date d'inscription est obligatoire (absente ou vide = erreur, rien n'est écrit). La date et
/// le numéro du travailleur (passive : n° chez le fournisseur des
/// dosimètres, `numero_porteur_dosimetrie_passive` ; opérationnelle : n° attribué par
/// l'application de dosimétrie) sont enregistrés ensemble. Numéro facultatif (vide = effacé),
/// libre comme le n° de porteur saisi sur la fiche du travailleur (espaces de bord retirés).
/// Les messages d'erreur ne reprennent jamais le numéro saisi (donnée personnelle).
pub(crate) fn enregistrer_dosimetrie(
    conn: &rusqlite::Connection,
    travailleur_id: i64,
    type_dosimetrie: &str,
    date_inscription: Option<String>,
    numero: Option<String>,
) -> Result<(), String> {
    let (col_date, col_numero, label) = match type_dosimetrie {
        "passive" => ("dosimetrie_passive_date", "numero_porteur_dosimetrie_passive", "Date d'inscription à la dosimétrie passive"),
        "operationnelle" => (
            "dosimetrie_operationnelle_date",
            "numero_dosimetrie_operationnelle",
            "Date d'inscription à la dosimétrie opérationnelle",
        ),
        _ => return Err("Type de dosimétrie inconnu.".to_string()),
    };
    // Pas de désinscription : une date absente ou vide est refusée.
    let date_inscription = crate::validators::required_date_field(label, date_inscription.as_deref().unwrap_or(""))?;
    // Numéro : absent (None) = inchangé ; présent = remplacé (vide = effacé).
    let numero: Option<Option<String>> = numero.map(|n| Some(n.trim().to_string()).filter(|n| !n.is_empty()));
    let erreur = crate::validators::db_err(
        "Impossible d'enregistrer la dosimétrie",
        "une habilitation existe déjà pour ce travailleur.",
        "le travailleur n'existe plus. Rechargez la page.",
    );
    let tx = conn.unchecked_transaction().map_err(&erreur)?;
    let existe: bool = tx
        .query_row("SELECT COUNT(*) > 0 FROM travailleur WHERE id = ?1", [travailleur_id], |r| r.get(0))
        .map_err(&erreur)?;
    if !existe {
        return Err("Impossible d'enregistrer la dosimétrie : le travailleur n'existe plus. Rechargez la page.".to_string());
    }
    // Une inscription ne peut pas être datée du futur (jour local, comme l'écran). Une date
    // déjà enregistrée (ancienne saisie ou import antérieur), renvoyée inchangée, reste
    // acceptée : le numéro peut toujours être complété sans réécrire l'inscription.
    if date_inscription.as_str() > crate::commands::controle_qualite::aujourd_hui().as_str() {
        let actuelle: Option<String> = tx
            .query_row(&format!("SELECT {col_date} FROM habilitation WHERE travailleur_id = ?1"), [travailleur_id], |r| r.get(0))
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
            .map_err(&erreur)?;
        let inchangee = crate::commands::controle_qualite::jour_saisi(actuelle.as_deref()).as_deref() == Some(date_inscription.as_str());
        if !inchangee {
            return Err(format!("{label} ne peut pas être dans le futur."));
        }
    }
    if let Some(Some(n)) = &numero {
        let actuel: Option<String> = tx
            .query_row(&format!("SELECT {col_numero} FROM travailleur WHERE id = ?1"), [travailleur_id], |r| r.get(0))
            .map_err(&erreur)?;
        crate::validators::numero_dosimetrie_valide(type_dosimetrie, n, actuel.as_deref())?;
    }
    tx.execute(
        &format!(
            "INSERT INTO habilitation (travailleur_id, {col_date}) VALUES (?1, ?2) \
             ON CONFLICT(travailleur_id) DO UPDATE SET {col_date} = excluded.{col_date}"
        ),
        rusqlite::params![travailleur_id, date_inscription],
    )
    .map_err(&erreur)?;
    crate::db::log_acces(&tx, "MODIFICATION", "habilitation", Some(travailleur_id), false);
    if let Some(numero) = numero {
        tx.execute(&format!("UPDATE travailleur SET {col_numero} = ?1 WHERE id = ?2"), rusqlite::params![numero, travailleur_id])
            .map_err(&erreur)?;
        crate::db::log_acces(&tx, "MODIFICATION", "travailleur", Some(travailleur_id), false);
    }
    tx.commit().map_err(&erreur)?;
    Ok(())
}

#[tauri::command]
pub async fn habilitation_dosimetrie_set(
    travailleur_id: i64,
    type_dosimetrie: String,
    date_inscription: Option<String>,
    numero: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    enregistrer_dosimetrie(&conn, travailleur_id, &type_dosimetrie, date_inscription, numero)
}

/// Contrôles de cohérence d'une habilitation (après normalisation des dates ISO) :
/// péremption de la visite ≥ date de visite, durée de visite et délais d'alerte entre 1 et 120 mois.
pub(crate) fn check_habilitation_bornes(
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
    fn colonne_delai_travailleur_par_item() {
        assert_eq!(colonne_delai_travailleur("visite_medicale").unwrap(), Some("delai_alerte_visite_med"));
        assert_eq!(colonne_delai_travailleur("formation_rp_patient").unwrap(), Some("delai_alerte_formation_rp_pat"));
        for item in ["controle_qualite", "vt_interne", "vt_externe"] {
            assert_eq!(colonne_delai_travailleur(item).unwrap(), None, "{item} : délai de l'établissement seulement");
        }
        assert!(colonne_delai_travailleur("dosimetrie_passive").is_err());
        assert!(colonne_delai_travailleur("x; DROP TABLE habilitation").is_err());
    }

    #[test]
    fn delais_de_rappel_des_appareils_par_defaut() {
        let conn = setup_db();
        let delai = |item: &str| -> i64 {
            conn.query_row("SELECT delai_alerte_mois FROM habilitation_config WHERE item_type = ?1", [item], |r| r.get(0)).unwrap()
        };
        assert_eq!((delai("controle_qualite"), delai("vt_interne"), delai("vt_externe")), (2, 1, 3));
    }

    #[test]
    fn statut_habilitation_competences_comprennent_l_evaluation() {
        let tout = HabilitationDetails {
            formation_rp_ok: true,
            formation_rp_patients_ok: true,
            dosimetries_ok: true,
            competences_ok: true,
            visite_med_ok: true,
            evaluation_ok: true,
            formations_ok: true,
        };
        assert_eq!(statut_habilitation(&tout), "validee");
        assert_eq!(statut_habilitation(&HabilitationDetails { competences_ok: false, evaluation_ok: false, ..tout.clone() }), "partielle");
        assert_eq!(statut_habilitation(&HabilitationDetails { competences_ok: false, formations_ok: false, ..tout.clone() }), "partielle");
        let rien = HabilitationDetails {
            formation_rp_ok: false,
            formation_rp_patients_ok: false,
            dosimetries_ok: false,
            competences_ok: false,
            visite_med_ok: false,
            evaluation_ok: false,
            formations_ok: false,
        };
        assert_eq!(statut_habilitation(&rien), "non_validee");
    }

    #[test]
    fn evaluation_exigee_seulement_avec_un_appareil() {
        let conn = setup_db();
        let (trav, _) = setup_travailleur_avec_appareil(&conn);
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'Sans', 'Appareil')", []).unwrap();
        let sans_appareil = conn.last_insert_rowid();
        let ok = |t: i64| crate::commands::evaluation::evaluation_ok(&conn, t).unwrap();
        assert!(ok(sans_appareil), "sans appareil : aucune exigence (C3)");
        assert!(!ok(trav), "affecté à un appareil, non évalué : à réaliser");
        let evaluer = |cotation_epi: &str, date: &str| {
            conn.execute("INSERT INTO evaluation (travailleur_id, date_evaluation, grille) VALUES (?1, ?2, 'g')", rusqlite::params![trav, date]).unwrap();
            let ev = conn.last_insert_rowid();
            for (k, i) in crate::commands::evaluation::ITEMS.iter().enumerate() {
                let cotation = if i.code == "epi" { cotation_epi } else { "A" };
                conn.execute(
                    "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![ev, i.code, i.section, i.libelle, k as i64 + 1, cotation],
                ).unwrap();
            }
        };
        evaluer("E", "2026-01-10");
        assert!(!ok(trav), "un item en cours : à compléter");
        evaluer("A", "2026-02-10");
        assert!(ok(trav), "dernière évaluation entièrement A");
        evaluer("NV", "2025-12-01");
        assert!(ok(trav), "une évaluation plus ancienne ne compte pas");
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

    const DELAIS_OK: [(&str, Option<i64>); 3] = [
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
        let err = check_habilitation_bornes(None, None, None, &[("formation RP travailleurs", Some(3)), ("visite médicale", Some(0))]).unwrap_err();
        assert_eq!(err, "Délai d'alerte « visite médicale » : doit être compris entre 1 et 120 mois (saisi : 0). Ex. 3.");
        let err = check_habilitation_bornes(None, None, None, &[("formation RP patients", Some(121))]).unwrap_err();
        assert!(err.contains("« formation RP patients »"), "{err}");
        assert!(err.contains("saisi : 121"), "{err}");
    }

    // ── Dosimétrie sans échéance (lot E) ────────────────────────────────────

    fn travailleur_avec_numero_passif(conn: &rusqlite::Connection, numero: Option<&str>) -> i64 {
        conn.execute("INSERT INTO etablissement (denomination) VALUES ('Etab')", []).unwrap();
        let etab = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO travailleur (etablissement_id, nom, prenom, numero_porteur_dosimetrie_passive) VALUES (?1, 'Dupont', 'Jean', ?2)",
            rusqlite::params![etab, numero],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn dates_dosimetrie(conn: &rusqlite::Connection, t: i64) -> (Option<String>, Option<String>) {
        conn.query_row(
            "SELECT dosimetrie_passive_date, dosimetrie_operationnelle_date FROM habilitation WHERE travailleur_id = ?1",
            [t],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    fn numeros(conn: &rusqlite::Connection, t: i64) -> (Option<String>, Option<String>) {
        conn.query_row(
            "SELECT numero_porteur_dosimetrie_passive, numero_dosimetrie_operationnelle FROM travailleur WHERE id = ?1",
            [t],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    fn nb_habilitations(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM habilitation", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn enregistrer_dosimetrie_passive_inscrit_enregistre_date_et_numero_fournisseur() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);

        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-02-10".into()), Some("  FOUR-1  ".into())).unwrap();

        assert_eq!(dates_dosimetrie(&conn, t), (Some("2025-02-10".to_string()), None));
        assert_eq!(numeros(&conn, t), (Some("FOUR-1".to_string()), None));
    }

    #[test]
    fn enregistrer_dosimetrie_operationnelle_inscrit_enregistre_numero_application_sans_toucher_le_reste() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, Some("P-9"));
        conn.execute(
            "INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date, formation_rp_travailleurs_date) VALUES (?1, '2020-01-01', '2024-05-01')",
            [t],
        )
        .unwrap();

        enregistrer_dosimetrie(&conn, t, "operationnelle", Some("2024-03-01".into()), Some("OP-7".into())).unwrap();

        assert_eq!(dates_dosimetrie(&conn, t), (Some("2020-01-01".to_string()), Some("2024-03-01".to_string())));
        let formation: Option<String> = conn
            .query_row("SELECT formation_rp_travailleurs_date FROM habilitation WHERE travailleur_id = ?1", [t], |r| r.get(0))
            .unwrap();
        assert_eq!(formation.as_deref(), Some("2024-05-01"));
        assert_eq!(numeros(&conn, t), (Some("P-9".to_string()), Some("OP-7".to_string())));
        assert_eq!(nb_habilitations(&conn), 1);
    }

    #[test]
    fn enregistrer_dosimetrie_numero_vide_stocke_null() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, Some("ANCIEN"));

        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-02-10".into()), Some("   ".into())).unwrap();

        assert_eq!(numeros(&conn, t).0, None);
    }

    #[test]
    fn enregistrer_dosimetrie_numero_absent_conserve_le_numero_existant() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, Some("P-9"));

        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-02-10".into()), None).unwrap();

        assert_eq!(numeros(&conn, t).0.as_deref(), Some("P-9"));
        assert_eq!(dates_dosimetrie(&conn, t).0.as_deref(), Some("2025-02-10"));
    }

    #[test]
    fn enregistrer_dosimetrie_inscription_et_modification_journalisees_sans_numero() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);

        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-02-10".into()), Some("SECRET-9".into())).unwrap();
        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-03-01".into()), None).unwrap();

        let habilitation: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE entite = 'habilitation' AND entite_id = ?1", [t], |r| r.get(0))
            .unwrap();
        assert_eq!(habilitation, 2, "inscription puis modification de la date journalisées");
        let fuite: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation LIKE '%SECRET%' OR entite LIKE '%SECRET%'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fuite, 0);
    }

    #[test]
    fn enregistrer_dosimetrie_date_absente_refusee_inscription_conservee() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        enregistrer_dosimetrie(&conn, t, "operationnelle", Some("2024-03-01".into()), Some("OP-7".into())).unwrap();

        let err = enregistrer_dosimetrie(&conn, t, "operationnelle", None, Some("OP-8".into())).unwrap_err();

        assert_eq!(err, "Date d'inscription à la dosimétrie opérationnelle est obligatoire. Ex. 15/03/2025.");
        assert_eq!(dates_dosimetrie(&conn, t).1.as_deref(), Some("2024-03-01"));
        assert_eq!(numeros(&conn, t).1.as_deref(), Some("OP-7"));
    }

    #[test]
    fn enregistrer_dosimetrie_date_vide_refusee_sans_ecriture() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, Some("P-9"));

        let err = enregistrer_dosimetrie(&conn, t, "passive", Some("   ".into()), Some("N-1".into())).unwrap_err();

        assert!(err.contains("est obligatoire"), "{err}");
        assert!(!err.contains("N-1"), "{err}");
        assert_eq!(nb_habilitations(&conn), 0);
        assert_eq!(numeros(&conn, t).0.as_deref(), Some("P-9"));
        let journal: i64 = conn.query_row("SELECT COUNT(*) FROM journal_acces", [], |r| r.get(0)).unwrap();
        assert_eq!(journal, 0);
    }

    #[test]
    fn enregistrer_dosimetrie_modification_date_et_numero_d_un_inscrit() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        enregistrer_dosimetrie(&conn, t, "passive", Some("2024-01-15".into()), Some("FOUR-1".into())).unwrap();

        enregistrer_dosimetrie(&conn, t, "passive", Some("2025-06-30".into()), Some("FOUR-2".into())).unwrap();

        assert_eq!(dates_dosimetrie(&conn, t).0.as_deref(), Some("2025-06-30"));
        assert_eq!(numeros(&conn, t).0.as_deref(), Some("FOUR-2"));
        assert_eq!(nb_habilitations(&conn), 1);
    }

    #[test]
    fn enregistrer_dosimetrie_type_inconnu_erreur_sans_ecriture() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);

        let err = enregistrer_dosimetrie(&conn, t, "xyz", Some("2025-02-10".into()), None).unwrap_err();

        assert_eq!(err, "Type de dosimétrie inconnu.");
        assert_eq!(nb_habilitations(&conn), 0);
    }

    #[test]
    fn enregistrer_dosimetrie_date_invalide_erreur_sans_ecriture() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);

        let err = enregistrer_dosimetrie(&conn, t, "passive", Some("31/02/2025".into()), Some("N-1".into())).unwrap_err();

        assert!(err.contains("Date d'inscription à la dosimétrie passive"), "{err}");
        assert_eq!(nb_habilitations(&conn), 0);
        assert_eq!(numeros(&conn, t).0, None);
    }

    #[test]
    fn enregistrer_dosimetrie_travailleur_inexistant_erreur_sans_donnee_personnelle() {
        let conn = setup_db();

        let err = enregistrer_dosimetrie(&conn, 999, "passive", Some("2025-02-10".into()), Some("SECRET-9".into())).unwrap_err();

        assert!(err.contains("le travailleur n'existe plus"), "{err}");
        assert!(!err.contains("SECRET-9"), "{err}");
        assert_eq!(nb_habilitations(&conn), 0);
    }

    #[test]
    fn dosimetries_inscrites_les_deux_dates_meme_anciennes_true() {
        assert!(dosimetries_inscrites(Some("2015-01-01"), Some("2016-06-30")));
    }

    #[test]
    fn dosimetries_inscrites_une_seule_date_false() {
        assert!(!dosimetries_inscrites(Some("2025-01-01"), None));
    }

    #[test]
    fn dosimetries_inscrites_date_blanche_false() {
        assert!(!dosimetries_inscrites(Some("2025-01-01"), Some("  ")));
    }

    // ── Data-integrity cycle 1 : date future et longueur du numéro ──

    #[test]
    fn enregistrer_dosimetrie_date_du_jour_acceptee() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        let aujourd_hui = crate::commands::controle_qualite::aujourd_hui();

        enregistrer_dosimetrie(&conn, t, "passive", Some(aujourd_hui.clone()), None).unwrap();

        assert_eq!(dates_dosimetrie(&conn, t).0, Some(aujourd_hui));
    }

    #[test]
    fn enregistrer_dosimetrie_date_future_refusee_sans_ecriture() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        let demain = (chrono::Local::now().date_naive() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string();

        let erreur = enregistrer_dosimetrie(&conn, t, "operationnelle", Some(demain), Some("OP-1".into())).unwrap_err();

        assert_eq!(erreur, "Date d'inscription à la dosimétrie opérationnelle ne peut pas être dans le futur.");
        assert_eq!(nb_habilitations(&conn), 0);
        assert_eq!(numeros(&conn, t), (None, None));
    }

    #[test]
    fn enregistrer_dosimetrie_numero_trop_long_refuse_sans_ecriture() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, Some("P-1"));

        let erreur = enregistrer_dosimetrie(&conn, t, "passive", Some("2025-02-10".into()), Some("X".repeat(51))).unwrap_err();

        assert_eq!(erreur, "Le numéro de dosimétrie passive ne doit pas dépasser 50 caractères.");
        assert_eq!(nb_habilitations(&conn), 0);
        assert_eq!(numeros(&conn, t).0.as_deref(), Some("P-1"));
    }

    // ── Data-integrity cycle 2 : date future déjà enregistrée ──

    fn dans_un_an() -> String {
        (chrono::Local::now().date_naive() + chrono::Duration::days(365)).format("%Y-%m-%d").to_string()
    }

    #[test]
    fn enregistrer_dosimetrie_date_future_deja_enregistree_inchangee_numero_ajoute() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        let future = dans_un_an();
        conn.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (?1, ?2)", rusqlite::params![t, future])
            .unwrap();

        enregistrer_dosimetrie(&conn, t, "passive", Some(future.clone()), Some("FOUR-3".into())).unwrap();

        assert_eq!(dates_dosimetrie(&conn, t).0, Some(future));
        assert_eq!(numeros(&conn, t).0.as_deref(), Some("FOUR-3"));
    }

    #[test]
    fn enregistrer_dosimetrie_date_future_differente_de_la_base_refusee() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        let future = dans_un_an();
        conn.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (?1, '2020-01-01')", [t]).unwrap();

        let erreur = enregistrer_dosimetrie(&conn, t, "passive", Some(future), Some("FOUR-3".into())).unwrap_err();

        assert_eq!(erreur, "Date d'inscription à la dosimétrie passive ne peut pas être dans le futur.");
        assert_eq!(dates_dosimetrie(&conn, t).0.as_deref(), Some("2020-01-01"));
        assert_eq!(numeros(&conn, t).0, None);
    }

    #[test]
    fn enregistrer_dosimetrie_date_future_de_l_autre_dosimetrie_ne_vaut_pas_pour_celle_ci() {
        let conn = setup_db();
        let t = travailleur_avec_numero_passif(&conn, None);
        let future = dans_un_an();
        conn.execute("INSERT INTO habilitation (travailleur_id, dosimetrie_passive_date) VALUES (?1, ?2)", rusqlite::params![t, future])
            .unwrap();

        let erreur = enregistrer_dosimetrie(&conn, t, "operationnelle", Some(future), None).unwrap_err();

        assert!(erreur.contains("ne peut pas être dans le futur"), "{erreur}");
        assert_eq!(dates_dosimetrie(&conn, t).1, None);
    }
}
