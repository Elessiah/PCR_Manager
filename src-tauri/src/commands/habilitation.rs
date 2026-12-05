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
                    evaluation_ok: crate::commands::evaluation::evaluation_ok(&conn, travailleur_id).map_err(|e| e.to_string())?,
                    competences_appareils_ok: verify_competences_ok(&conn, travailleur_id).map_err(|e| e.to_string())?,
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
    let evaluation_ok = crate::commands::evaluation::evaluation_ok(&conn, travailleur_id).map_err(|e| e.to_string())?;
    // competences_ok : compétences des appareils ET évaluation des compétences.
    let competences_appareils_ok = verify_competences_ok(&conn, travailleur_id).map_err(|e| e.to_string())?;
    let competences_ok = evaluation_ok && competences_appareils_ok;

    let details = HabilitationDetails {
        formation_rp_ok,
        formation_rp_patients_ok,
        dosimetries_ok,
        competences_ok,
        visite_med_ok,
        evaluation_ok,
        competences_appareils_ok,
    };

    let statut = statut_habilitation(&details).to_string();

    Ok(HabilitationStatus { statut, details })
}

/// Statut global : « validee » si tout est valide (`competences_ok` comprend l'évaluation des
/// compétences) ; « partielle » si au moins un item est valide ; sinon « non_validee ».
fn statut_habilitation(d: &HabilitationDetails) -> &'static str {
    if d.formation_rp_ok && d.formation_rp_patients_ok && d.dosimetries_ok && d.competences_ok && d.visite_med_ok {
        "validee"
    } else if (d.formation_rp_ok as i32) + (d.formation_rp_patients_ok as i32) + (d.dosimetries_ok as i32) + (d.competences_ok as i32) + (d.visite_med_ok as i32) > 0 {
        "partielle"
    } else {
        "non_validee"
    }
}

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
        "INSERT INTO habilitation (travailleur_id, formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption, delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(travailleur_id) DO UPDATE SET formation_rp_travailleurs_date = excluded.formation_rp_travailleurs_date, formation_rp_patients_date = excluded.formation_rp_patients_date, visite_medicale_date = excluded.visite_medicale_date, visite_medicale_duree_mois = excluded.visite_medicale_duree_mois, visite_medicale_date_peremption = excluded.visite_medicale_date_peremption, delai_alerte_formation_rp_trav = excluded.delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat = excluded.delai_alerte_formation_rp_pat, delai_alerte_visite_med = excluded.delai_alerte_visite_med",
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

    // Les compétences générales sont supprimées (lot F) : remplacées par l'évaluation des
    // compétences (`evaluation::evaluation_ok`).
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
    fn statut_habilitation_competences_comprennent_l_evaluation() {
        let tout = HabilitationDetails {
            formation_rp_ok: true,
            formation_rp_patients_ok: true,
            dosimetries_ok: true,
            competences_ok: true,
            visite_med_ok: true,
            evaluation_ok: true,
            competences_appareils_ok: true,
        };
        assert_eq!(statut_habilitation(&tout), "validee");
        assert_eq!(statut_habilitation(&HabilitationDetails { competences_ok: false, evaluation_ok: false, ..tout.clone() }), "partielle");
        let rien = HabilitationDetails {
            formation_rp_ok: false,
            formation_rp_patients_ok: false,
            dosimetries_ok: false,
            competences_ok: false,
            visite_med_ok: false,
            evaluation_ok: false,
            competences_appareils_ok: false,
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
        desactiver_competences_perimees_au(&conn, "2026-11-30").unwrap();
        let v = |table: &str, comp: i64| -> i64 {
            conn.query_row(&format!("SELECT validated FROM {table} WHERE competence_ref_id = ?1"), [comp], |r| r.get(0)).unwrap()
        };
        assert_eq!(v("competence_travailleur", 1), 0, "péremption aujourd'hui : expirée");
        assert_eq!(v("competence_travailleur", 2), 1, "péremption demain : encore valide");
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
        assert!(verify_competences_ok_au(&conn, trav, "2026-11-30").unwrap(), "péremption demain : encore valide");
        assert!(!verify_competences_ok_au(&conn, trav, "2026-12-01").unwrap(), "péremption atteinte : non valide");
        conn.execute("UPDATE competence_travailleur SET date_peremption = NULL", []).unwrap();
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
        // Compétence 1 rendue générale ; le lien hérité vers l'appareil est conservé.
        conn.execute("UPDATE competence_ref SET propre_appareil = 0 WHERE id = 1", []).unwrap();
        conn.execute("INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (?1, 1)", [app]).unwrap();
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
