use crate::db::DbState;
use crate::auth_totp;

/// Vrai si le travailleur et l'appareil existent et appartiennent au même établissement (lot T :
/// jamais d'affectation ni de formation entre deux établissements).
pub(crate) fn meme_etablissement(conn: &rusqlite::Connection, travailleur_id: i64, appareil_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM travailleur t JOIN appareil a ON a.etablissement_id = t.etablissement_id \
         WHERE t.id = ?1 AND a.id = ?2)",
        rusqlite::params![travailleur_id, appareil_id],
        |r| r.get(0),
    )
}

/// Condition SQL « le travailleur `t` et l'appareil `a` sont du même établissement » (lot T) :
/// une ancienne affectation ou formation entre deux établissements (d'avant le lot T) est gardée
/// en base mais n'apparaît nulle part et ne compte dans aucun statut (décision utilisateur du
/// 08/12/2026).
pub(crate) fn sql_meme_etablissement(t: &str, a: &str) -> String {
    format!(
        "EXISTS(SELECT 1 FROM travailleur mt JOIN appareil ma ON ma.etablissement_id = mt.etablissement_id \
         WHERE mt.id = {t} AND ma.id = {a})"
    )
}

/// Affecte un appareil à un travailleur du même établissement.
pub(crate) fn affecter(conn: &rusqlite::Connection, travailleur_id: i64, appareil_id: i64) -> Result<(), String> {
    let err = || {
        crate::validators::db_err(
            "Impossible d'affecter l'appareil au travailleur",
            "il est déjà affecté.",
            "le travailleur ou l'appareil n'existe plus. Rechargez la page.",
        )
    };
    if !meme_etablissement(conn, travailleur_id, appareil_id).map_err(err())? {
        return Err("Impossible d'affecter l'appareil au travailleur : le travailleur ou l'appareil n'existe plus, ou ils appartiennent à deux établissements différents. Rechargez la page.".to_string());
    }
    conn.execute(
        "INSERT OR IGNORE INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)",
        rusqlite::params![travailleur_id, appareil_id],
    )
    .map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn travailleur_appareil_list(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<i64>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    appareils_affectes(&conn, travailleur_id).map_err(|e| e.to_string())
}

/// Appareils affectés à un travailleur, de son établissement seulement (lot T).
pub(crate) fn appareils_affectes(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT appareil_id FROM travailleur_appareil ta WHERE travailleur_id = ?1 AND {} ORDER BY appareil_id",
        sql_meme_etablissement("ta.travailleur_id", "ta.appareil_id")
    ))?;
    let ids = stmt.query_map([travailleur_id], |row| row.get::<_, i64>(0))?;
    ids.collect()
}

#[tauri::command]
pub async fn travailleur_appareil_add(
    travailleur_id: i64,
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    affecter(&conn, travailleur_id, appareil_id)
}

#[tauri::command]
pub async fn travailleur_appareil_remove(
    travailleur_id: i64,
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.execute(
        "DELETE FROM travailleur_appareil WHERE travailleur_id = ?1 AND appareil_id = ?2",
        rusqlite::params![travailleur_id, appareil_id],
    )
    .map_err(crate::validators::db_err(
        "Impossible de retirer l'appareil du travailleur",
        "conflit de données.",
        "le travailleur ou l'appareil n'existe plus. Rechargez la page.",
    ))?;
    Ok(())
}

