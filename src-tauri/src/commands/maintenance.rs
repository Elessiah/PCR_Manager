//! Maintenances d'un appareil (lot H) : pannes et maintenances préventives. Sans échéance, sans
//! rappel, sans effet sur le statut de l'appareil. Rapport / bon d'intervention PDF facultatif
//! (table `document`, entités `panne` / `preventive`), supprimé avec la maintenance.
//! Chaque création, modification ou suppression est tracée dans `journal_acces` (identifiants
//! seulement).

use crate::auth_totp;
use crate::db::DbState;
use crate::models::{MaintenancePreventive, Panne};

/// Longueurs maximales des saisies.
pub(crate) const TYPE_PANNE_MAX: usize = 100;
pub(crate) const CONSTAT_MAX: usize = 2000;
pub(crate) const INTERVENANT_MAX: usize = 200;

fn err_ecriture(action: &'static str) -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(action, "conflit de données.", "l'appareil n'existe plus. Rechargez la page.")
}

// ── Pannes ──────────────────────────────────────────────────────────────────

/// Saisie validée d'une panne.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SaisiePanne {
    pub type_panne: String,
    pub date_panne: String,
    pub constat: String,
}

/// Type, date (jamais dans le futur) et constat obligatoires.
pub(crate) fn verifier_panne(type_panne: &str, date_panne: &str, constat: &str, aujourd_hui: &str) -> Result<SaisiePanne, String> {
    let type_panne = crate::validators::texte_saisi("Le type de panne", Some(type_panne), TYPE_PANNE_MAX, true)?.unwrap_or_default();
    if type_panne.contains(['\n', '\r', '\t']) {
        return Err("Le type de panne tient sur une ligne.".to_string());
    }
    Ok(SaisiePanne {
        type_panne,
        date_panne: crate::validators::required_past_date("La date de la réparation", date_panne, aujourd_hui)?,
        constat: crate::validators::texte_saisi("Le constat", Some(constat), CONSTAT_MAX, true)?.unwrap_or_default(),
    })
}

pub(crate) fn ligne_panne(r: &rusqlite::Row) -> rusqlite::Result<Panne> {
    Ok(Panne { id: r.get(0)?, appareil_id: r.get(1)?, type_panne: r.get(2)?, date_panne: r.get(3)?, constat: r.get(4)?, created_at: r.get(5)? })
}

/// Toutes les pannes (import), la plus récente d'abord.
pub(crate) fn lister_pannes(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<Panne>> {
    lister_pannes_portee(conn, None)
}

/// Pannes des appareils d'un établissement (lot T ; `None` : toutes), la plus récente d'abord.
/// Les suggestions de type de panne ne viennent donc que de l'établissement affiché.
pub(crate) fn lister_pannes_portee(conn: &rusqlite::Connection, etablissement_id: Option<i64>) -> rusqlite::Result<Vec<Panne>> {
    conn.prepare(
        "SELECT id, appareil_id, type_panne, date_panne, constat, created_at FROM panne \
         WHERE ?1 IS NULL OR appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1) \
         ORDER BY date_panne DESC, id DESC",
    )?
    .query_map([etablissement_id], ligne_panne)?
    .collect()
}

#[tauri::command]
pub async fn panne_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<Panne>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_pannes_portee(&conn, Some(etablissement_id)).map_err(crate::validators::db_err("Impossible de charger les pannes", "", ""))
}

/// Insère une panne validée et trace sa création (dans la transaction de l'appelant : saisie
/// ou import).
pub(crate) fn inserer_panne(conn: &rusqlite::Connection, appareil_id: i64, s: &SaisiePanne) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO panne (appareil_id, type_panne, date_panne, constat) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![appareil_id, s.type_panne, s.date_panne, s.constat],
    )?;
    let id = conn.last_insert_rowid();
    crate::db::journaliser(conn, "CREATION", "panne", Some(id), false)?;
    Ok(id)
}

pub(crate) fn creer_panne(conn: &mut rusqlite::Connection, appareil_id: i64, s: &SaisiePanne) -> Result<i64, String> {
    let err = || err_ecriture("Impossible d'enregistrer la panne");
    let tx = conn.transaction().map_err(err())?;
    let id = inserer_panne(&tx, appareil_id, s).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

pub(crate) fn modifier_panne(conn: &mut rusqlite::Connection, id: i64, s: &SaisiePanne) -> Result<(), String> {
    let err = || err_ecriture("Impossible d'enregistrer la panne");
    let tx = conn.transaction().map_err(err())?;
    let n = tx
        .execute(
            "UPDATE panne SET type_panne = ?2, date_panne = ?3, constat = ?4 WHERE id = ?1",
            rusqlite::params![id, s.type_panne, s.date_panne, s.constat],
        )
        .map_err(err())?;
    if n != 1 {
        return Err("Impossible d'enregistrer la panne : elle n'existe plus. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "MODIFICATION", "panne", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn panne_create(
    appareil_id: i64,
    type_panne: String,
    date_panne: String,
    constat: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_panne(&type_panne, &date_panne, &constat, &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    creer_panne(&mut conn, appareil_id, &saisie)
}

#[tauri::command]
pub async fn panne_update(
    id: i64,
    type_panne: String,
    date_panne: String,
    constat: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_panne(&type_panne, &date_panne, &constat, &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    modifier_panne(&mut conn, id, &saisie)
}

#[tauri::command]
pub async fn panne_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let fichiers = supprimer(&mut conn, "panne", id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

// ── Maintenances préventives ────────────────────────────────────────────────

/// Saisie validée d'une maintenance préventive : date obligatoire, le reste facultatif.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SaisiePreventive {
    pub date_maintenance: String,
    pub constat: Option<String>,
    pub intervenant: Option<String>,
}

pub(crate) fn verifier_preventive(
    date_maintenance: &str,
    constat: Option<&str>,
    intervenant: Option<&str>,
    aujourd_hui: &str,
) -> Result<SaisiePreventive, String> {
    Ok(SaisiePreventive {
        date_maintenance: crate::validators::required_past_date("La date de la maintenance", date_maintenance, aujourd_hui)?,
        constat: crate::validators::texte_saisi("Le constat", constat, CONSTAT_MAX, false)?,
        intervenant: crate::validators::texte_saisi("L'intervenant / société", intervenant, INTERVENANT_MAX, false)?,
    })
}

pub(crate) fn ligne_preventive(r: &rusqlite::Row) -> rusqlite::Result<MaintenancePreventive> {
    Ok(MaintenancePreventive {
        id: r.get(0)?,
        appareil_id: r.get(1)?,
        date_maintenance: r.get(2)?,
        constat: r.get(3)?,
        intervenant: r.get(4)?,
        created_at: r.get(5)?,
    })
}

pub(crate) fn lister_preventives(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<MaintenancePreventive>> {
    lister_preventives_portee(conn, None)
}

/// Maintenances préventives des appareils d'un établissement (lot T ; `None` : toutes).
pub(crate) fn lister_preventives_portee(
    conn: &rusqlite::Connection,
    etablissement_id: Option<i64>,
) -> rusqlite::Result<Vec<MaintenancePreventive>> {
    conn.prepare(
        "SELECT id, appareil_id, date_maintenance, constat, intervenant, created_at FROM maintenance_preventive \
         WHERE ?1 IS NULL OR appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1) \
         ORDER BY date_maintenance DESC, id DESC",
    )?
    .query_map([etablissement_id], ligne_preventive)?
    .collect()
}

#[tauri::command]
pub async fn preventive_list(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<MaintenancePreventive>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_preventives_portee(&conn, Some(etablissement_id)).map_err(crate::validators::db_err("Impossible de charger les maintenances préventives", "", ""))
}

/// Insère une maintenance préventive validée et trace sa création (transaction de l'appelant).
pub(crate) fn inserer_preventive(conn: &rusqlite::Connection, appareil_id: i64, s: &SaisiePreventive) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO maintenance_preventive (appareil_id, date_maintenance, constat, intervenant) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![appareil_id, s.date_maintenance, s.constat, s.intervenant],
    )?;
    let id = conn.last_insert_rowid();
    crate::db::journaliser(conn, "CREATION", "maintenance_preventive", Some(id), false)?;
    Ok(id)
}

pub(crate) fn creer_preventive(conn: &mut rusqlite::Connection, appareil_id: i64, s: &SaisiePreventive) -> Result<i64, String> {
    let err = || err_ecriture("Impossible d'enregistrer la maintenance préventive");
    let tx = conn.transaction().map_err(err())?;
    let id = inserer_preventive(&tx, appareil_id, s).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

pub(crate) fn modifier_preventive(conn: &mut rusqlite::Connection, id: i64, s: &SaisiePreventive) -> Result<(), String> {
    let err = || err_ecriture("Impossible d'enregistrer la maintenance préventive");
    let tx = conn.transaction().map_err(err())?;
    let n = tx
        .execute(
            "UPDATE maintenance_preventive SET date_maintenance = ?2, constat = ?3, intervenant = ?4 WHERE id = ?1",
            rusqlite::params![id, s.date_maintenance, s.constat, s.intervenant],
        )
        .map_err(err())?;
    if n != 1 {
        return Err("Impossible d'enregistrer la maintenance préventive : elle n'existe plus. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "MODIFICATION", "maintenance_preventive", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn preventive_create(
    appareil_id: i64,
    date_maintenance: String,
    constat: Option<String>,
    intervenant: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_preventive(&date_maintenance, constat.as_deref(), intervenant.as_deref(), &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    creer_preventive(&mut conn, appareil_id, &saisie)
}

#[tauri::command]
pub async fn preventive_update(
    id: i64,
    date_maintenance: String,
    constat: Option<String>,
    intervenant: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_preventive(&date_maintenance, constat.as_deref(), intervenant.as_deref(), &crate::commands::controle_qualite::aujourd_hui())?;
    let mut conn = state.get()?;
    modifier_preventive(&mut conn, id, &saisie)
}

#[tauri::command]
pub async fn preventive_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let fichiers = supprimer(&mut conn, "preventive", id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Supprime une panne (`entite` = « panne ») ou une maintenance préventive (« preventive ») et
/// son document, tracée dans `journal_acces`. Renvoie les fichiers à supprimer après validation.
pub(crate) fn supprimer(conn: &mut rusqlite::Connection, entite: &str, id: i64) -> Result<Vec<String>, String> {
    let (sql, journal, action, absente) = match entite {
        "panne" => (
            "DELETE FROM panne WHERE id = ?1",
            "panne",
            "Impossible de supprimer la panne",
            "Impossible de supprimer la panne : elle n'existe plus. Rechargez la page.",
        ),
        _ => (
            "DELETE FROM maintenance_preventive WHERE id = ?1",
            "maintenance_preventive",
            "Impossible de supprimer la maintenance préventive",
            "Impossible de supprimer la maintenance préventive : elle n'existe plus. Rechargez la page.",
        ),
    };
    let err = || crate::validators::db_err(action, "conflit de données.", "des données liées empêchent la suppression.");
    let tx = conn.transaction().map_err(err())?;
    if tx.execute(sql, [id]).map_err(err())? != 1 {
        return Err(absente.to_string());
    }
    crate::db::journaliser(&tx, "SUPPRESSION", journal, Some(id), false).map_err(err())?;
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOUR: &str = "2026-12-05";

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (10, 1, 'Arceau');",
        )
        .unwrap();
        conn
    }

    fn journal(conn: &rusqlite::Connection, entite: &str) -> Vec<String> {
        conn.prepare("SELECT operation FROM journal_acces WHERE entite = ?1 ORDER BY id")
            .unwrap()
            .query_map([entite], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn verifier_panne_champs_obligatoires_et_date_passee() {
        let ok = verifier_panne("  Tube RX ", "2026-11-02", " Plus d'émission ", JOUR).unwrap();
        assert_eq!(ok, SaisiePanne { type_panne: "Tube RX".into(), date_panne: "2026-11-02".into(), constat: "Plus d'émission".into() });
        assert!(verifier_panne(" ", "2026-11-02", "c", JOUR).unwrap_err().contains("type de panne"));
        assert!(verifier_panne("T", "", "c", JOUR).unwrap_err().contains("obligatoire"));
        assert!(verifier_panne("T", "2026-12-06", "c", JOUR).unwrap_err().contains("futur"));
        assert!(verifier_panne("T", "2026-11-02", "   ", JOUR).unwrap_err().contains("constat"));
        assert!(verifier_panne("a\nb", "2026-11-02", "c", JOUR).unwrap_err().contains("une ligne"));
        assert!(verifier_panne(&"x".repeat(TYPE_PANNE_MAX + 1), "2026-11-02", "c", JOUR).is_err());
    }

    #[test]
    fn verifier_preventive_seule_la_date_est_obligatoire() {
        let ok = verifier_preventive("2026-01-10", None, Some("  "), JOUR).unwrap();
        assert_eq!(ok, SaisiePreventive { date_maintenance: "2026-01-10".into(), constat: None, intervenant: None });
        assert!(verifier_preventive("", None, None, JOUR).is_err());
        assert!(verifier_preventive("2027-01-10", None, None, JOUR).unwrap_err().contains("futur"));
    }

    #[test]
    fn panne_cycle_de_vie_trace_et_plusieurs_le_meme_jour() {
        let mut conn = db();
        let s = verifier_panne("Tube", "2026-11-02", "constat", JOUR).unwrap();
        let a = creer_panne(&mut conn, 10, &s).unwrap();
        let b = creer_panne(&mut conn, 10, &s).unwrap();
        assert_ne!(a, b, "plusieurs pannes le même jour acceptées");
        modifier_panne(&mut conn, a, &verifier_panne("Générateur", "2026-11-03", "autre", JOUR).unwrap()).unwrap();
        let pannes = lister_pannes(&conn).unwrap();
        assert_eq!(pannes[0].id, a, "la plus récente d'abord");
        assert_eq!(pannes[0].type_panne, "Générateur");
        supprimer(&mut conn, "panne", a).unwrap();
        assert_eq!(journal(&conn, "panne"), ["CREATION", "CREATION", "MODIFICATION", "SUPPRESSION"]);
        assert!(modifier_panne(&mut conn, a, &s).unwrap_err().contains("n'existe plus"));
        assert!(supprimer(&mut conn, "panne", a).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn panne_appareil_inexistant_refusee() {
        let mut conn = db();
        let s = verifier_panne("Tube", "2026-11-02", "constat", JOUR).unwrap();
        assert!(creer_panne(&mut conn, 99, &s).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn suppression_d_une_preventive_retire_son_rapport() {
        let mut conn = db();
        let id = creer_preventive(&mut conn, 10, &verifier_preventive("2026-01-10", Some("RAS"), Some("Société X"), JOUR).unwrap()).unwrap();
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('preventive', ?1, 'rapport', 'r.pdf', 'documents/p.pdf')",
            [id],
        )
        .unwrap();
        assert_eq!(supprimer(&mut conn, "preventive", id).unwrap(), vec!["documents/p.pdf".to_string()]);
        assert_eq!(journal(&conn, "maintenance_preventive"), ["CREATION", "SUPPRESSION"]);
        assert_eq!(journal(&conn, "document"), ["SUPPRESSION"]);
    }

    #[test]
    fn suppression_d_un_appareil_retire_tous_ses_documents() {
        let mut conn = db();
        let panne = creer_panne(&mut conn, 10, &verifier_panne("Tube", "2026-11-02", "c", JOUR).unwrap()).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES
               ('panne', {panne}, 'bon_intervention', 'b.pdf', 'documents/b.pdf'),
               ('appareil', 10, 'notice', 'n.pdf', 'documents/n.pdf'),
               ('etablissement', 1, 'kbis', 'k.pdf', 'documents/k.pdf');"
        ))
        .unwrap();
        let mut fichiers = crate::commands::appareil::supprimer_appareil(&mut conn, 10).unwrap();
        fichiers.sort();
        assert_eq!(fichiers, ["documents/b.pdf", "documents/n.pdf"]);
        let restants: Vec<String> = conn
            .prepare("SELECT chemin_relatif FROM document")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(restants, ["documents/k.pdf"], "le K-bis de l'établissement est gardé");
    }

    #[test]
    fn fichier_partage_par_un_autre_document_garde() {
        let mut conn = db();
        let id = creer_preventive(&mut conn, 10, &verifier_preventive("2026-01-10", None, None, JOUR).unwrap()).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES
               ('preventive', {id}, 'rapport', 'r.pdf', 'documents/x.pdf'),
               ('appareil', 10, 'notice', 'n.pdf', 'documents/x.pdf');"
        ))
        .unwrap();
        assert!(supprimer(&mut conn, "preventive", id).unwrap().is_empty());
    }
}
