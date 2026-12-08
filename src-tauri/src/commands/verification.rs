use crate::db::DbState;
use crate::models::VerificationTechnique;
use crate::auth_totp;

pub(crate) const COLONNES: &str = "id, appareil_id, type, date_realisation, realise_par, organisme, observations, created_at";

pub(crate) fn ligne_verification(row: &rusqlite::Row) -> rusqlite::Result<VerificationTechnique> {
    Ok(VerificationTechnique {
        id: row.get(0)?,
        appareil_id: row.get(1)?,
        type_: row.get(2)?,
        date_realisation: row.get(3)?,
        realise_par: row.get(4)?,
        organisme: row.get(5)?,
        observations: row.get(6)?,
        created_at: row.get(7)?,
    })
}

#[tauri::command]
pub async fn verification_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<VerificationTechnique>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_verifications(&conn, etablissement_id).map_err(|e| e.to_string())
}

/// Vérifications des appareils d'un établissement (lot T : jamais celles d'un autre).
pub(crate) fn lister_verifications(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<VerificationTechnique>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLONNES} FROM verification_technique \
         WHERE appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1) ORDER BY id"
    ))?;
    let lignes = stmt.query_map([etablissement_id], ligne_verification)?;
    lignes.collect()
}

#[tauri::command]
pub async fn verification_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<VerificationTechnique, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare(&format!("SELECT {COLONNES} FROM verification_technique WHERE id = ?1"))
        .map_err(|e| e.to_string())?;

    let verification = stmt
        .query_row([id], ligne_verification)
        .map_err(|e| e.to_string())?;

    Ok(verification)
}

/// Types de vérification technique : interne (1 an), externe (3 ans).
pub(crate) const TYPES_VERIFICATION: [&str; 2] = ["annuelle_interne", "triennale_externe"];

/// Saisie validée d'une vérification (saisie simple).
#[derive(Debug, PartialEq)]
pub(crate) struct SaisieVerification {
    pub date_realisation: String,
    pub realise_par: Option<String>,
    pub organisme: Option<String>,
    pub observations: Option<String>,
}

/// Contrôles de saisie d'une vérification : type connu, date de réalisation valide et jamais
/// dans le futur, textes bornés.
pub(crate) fn verifier_saisie(
    type_: &str,
    date_realisation: &str,
    realise_par: Option<&str>,
    organisme: Option<&str>,
    observations: Option<&str>,
    aujourd_hui: &str,
) -> Result<SaisieVerification, String> {
    if !TYPES_VERIFICATION.contains(&type_) {
        return Err("Type de vérification inconnu : choisissez « Vérification technique interne » ou « externe ».".to_string());
    }
    Ok(SaisieVerification {
        date_realisation: crate::validators::required_past_date("La date de réalisation", date_realisation, aujourd_hui)?,
        realise_par: crate::validators::texte_saisi("Réalisé par", realise_par, 200, false)?,
        organisme: crate::validators::texte_saisi("L'organisme", organisme, 200, false)?,
        observations: crate::validators::texte_saisi("Les observations", observations, 2000, false)?,
    })
}

pub(crate) const VT_INTERNE_MEME_JOUR: &str = "Une vérification technique interne est déjà enregistrée à cette date pour cet appareil. Modifiez-la, ou choisissez une autre date.";

/// Une seule vérification technique interne par appareil et par jour (`exclure` : la
/// vérification modifiée).
pub(crate) fn verifier_interne_unique(
    conn: &rusqlite::Connection,
    appareil_id: i64,
    type_: &str,
    date_realisation: &str,
    exclure: Option<i64>,
) -> Result<(), String> {
    if type_ != "annuelle_interne" {
        return Ok(());
    }
    let existe: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM verification_technique WHERE appareil_id = ?1 AND type = 'annuelle_interne' \
             AND substr(trim(date_realisation), 1, 10) = ?2 AND id <> ?3)",
            rusqlite::params![appareil_id, date_realisation, exclure.unwrap_or(-1)],
            |r| r.get(0),
        )
        .map_err(crate::validators::db_err("Impossible d'enregistrer la vérification", "", ""))?;
    if existe {
        return Err(VT_INTERNE_MEME_JOUR.to_string());
    }
    Ok(())
}

/// Vérification saisie avec une grille (lot H) : elle se modifie depuis sa grille.
pub(crate) fn a_une_grille(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM vt_interne_grille WHERE verification_id = ?1)", [id], |r| r.get(0))
}

#[tauri::command]
pub async fn verification_create(
    appareil_id: i64,
    type_: String,
    date_realisation: String,
    realise_par: Option<String>,
    organisme: Option<String>,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_saisie(
        &type_,
        &date_realisation,
        realise_par.as_deref(),
        organisme.as_deref(),
        observations.as_deref(),
        &crate::commands::controle_qualite::aujourd_hui(),
    )?;
    let mut conn = state.get()?;
    creer_verification(&mut conn, appareil_id, &type_, &saisie)
}

pub(crate) fn creer_verification(conn: &mut rusqlite::Connection, appareil_id: i64, type_: &str, saisie: &SaisieVerification) -> Result<i64, String> {
    let err = || crate::validators::db_err(
        "Impossible d'enregistrer la vérification",
        "cette vérification existe déjà.",
        "l'appareil sélectionné n'existe plus. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    verifier_interne_unique(&tx, appareil_id, type_, &saisie.date_realisation, None)?;
    tx.execute(
        "INSERT INTO verification_technique (appareil_id, type, date_realisation, realise_par, organisme, observations)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![appareil_id, type_, saisie.date_realisation, saisie.realise_par, saisie.organisme, saisie.observations],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    crate::db::journaliser(&tx, "CREATION", "verification_technique", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

#[tauri::command]
pub async fn verification_update(
    id: i64,
    appareil_id: i64,
    type_: String,
    date_realisation: String,
    realise_par: Option<String>,
    organisme: Option<String>,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let saisie = verifier_saisie(
        &type_,
        &date_realisation,
        realise_par.as_deref(),
        organisme.as_deref(),
        observations.as_deref(),
        &crate::commands::controle_qualite::aujourd_hui(),
    )?;
    let mut conn = state.get()?;
    modifier_verification(&mut conn, id, appareil_id, &type_, &saisie)
}

pub(crate) fn modifier_verification(
    conn: &mut rusqlite::Connection,
    id: i64,
    appareil_id: i64,
    type_: &str,
    saisie: &SaisieVerification,
) -> Result<(), String> {
    let err = || crate::validators::db_err(
        "Impossible d'enregistrer la vérification",
        "cette vérification existe déjà.",
        "l'appareil sélectionné n'existe plus. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    if a_une_grille(&tx, id).map_err(err())? {
        return Err("Cette vérification technique interne a été saisie avec la grille : modifiez-la depuis sa grille.".to_string());
    }
    verifier_interne_unique(&tx, appareil_id, type_, &saisie.date_realisation, Some(id))?;
    let n = tx
        .execute(
            "UPDATE verification_technique SET appareil_id = ?1, type = ?2, date_realisation = ?3, realise_par = ?4, organisme = ?5, observations = ?6 WHERE id = ?7",
            rusqlite::params![appareil_id, type_, saisie.date_realisation, saisie.realise_par, saisie.organisme, saisie.observations, id],
        )
        .map_err(err())?;
    if n != 1 {
        return Err("Impossible d'enregistrer la vérification : elle n'existe plus. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "MODIFICATION", "verification_technique", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn verification_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let fichiers = supprimer_verification(&mut conn, id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Supprime une vérification (sa grille et ses éléments en cascade) et son rapport, tracée
/// dans `journal_acces`. Renvoie les fichiers à supprimer après validation.
pub(crate) fn supprimer_verification(conn: &mut rusqlite::Connection, id: i64) -> Result<Vec<String>, String> {
    let err = || crate::validators::db_err(
        "Impossible de supprimer la vérification",
        "conflit de données.",
        "elle est encore liée à d'autres données.",
    );
    let tx = conn.transaction().map_err(err())?;
    if tx.execute("DELETE FROM verification_technique WHERE id = ?1", [id]).map_err(err())? != 1 {
        return Err("Impossible de supprimer la vérification : elle n'existe plus. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "SUPPRESSION", "verification_technique", Some(id), false).map_err(err())?;
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (10, 1, 'Arceau'), (11, 1, 'Mobile');",
        )
        .unwrap();
        conn
    }

    fn saisie(date: &str) -> SaisieVerification {
        SaisieVerification { date_realisation: date.into(), realise_par: None, organisme: None, observations: None }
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
    fn verifier_saisie_refuse_type_inconnu_date_future_et_texte_trop_long() {
        assert!(verifier_saisie("mensuelle", "2026-01-01", None, None, None, "2026-12-05").unwrap_err().contains("Type"));
        assert!(verifier_saisie("annuelle_interne", "2026-12-06", None, None, None, "2026-12-05").unwrap_err().contains("futur"));
        assert!(verifier_saisie("annuelle_interne", "", None, None, None, "2026-12-05").unwrap_err().contains("obligatoire"));
        let long = "x".repeat(201);
        assert!(verifier_saisie("triennale_externe", "2026-01-01", Some(&long), None, None, "2026-12-05").is_err());
        let ok = verifier_saisie("triennale_externe", " 2026-12-05 ", Some("  Dupont "), Some(" "), None, "2026-12-05").unwrap();
        assert_eq!(ok.date_realisation, "2026-12-05");
        assert_eq!(ok.realise_par.as_deref(), Some("Dupont"));
        assert_eq!(ok.organisme, None, "texte vide : NULL");
    }

    #[test]
    fn une_seule_vt_interne_par_appareil_et_par_jour() {
        let mut conn = db();
        let id = creer_verification(&mut conn, 10, "annuelle_interne", &saisie("2026-03-01")).unwrap();
        assert_eq!(creer_verification(&mut conn, 10, "annuelle_interne", &saisie("2026-03-01")).unwrap_err(), VT_INTERNE_MEME_JOUR);
        // Autre appareil, autre jour ou VT externe le même jour : acceptés.
        creer_verification(&mut conn, 11, "annuelle_interne", &saisie("2026-03-01")).unwrap();
        creer_verification(&mut conn, 10, "annuelle_interne", &saisie("2026-03-02")).unwrap();
        creer_verification(&mut conn, 10, "triennale_externe", &saisie("2026-03-01")).unwrap();
        // Modifier la vérification elle-même au même jour : accepté.
        modifier_verification(&mut conn, id, 10, "annuelle_interne", &saisie("2026-03-01")).unwrap();
        // La déplacer sur le jour d'une autre : refusé.
        assert_eq!(modifier_verification(&mut conn, id, 10, "annuelle_interne", &saisie("2026-03-02")).unwrap_err(), VT_INTERNE_MEME_JOUR);
    }

    #[test]
    fn creation_modification_suppression_tracees_sans_donnee() {
        let mut conn = db();
        let id = creer_verification(&mut conn, 10, "triennale_externe", &saisie("2026-03-01")).unwrap();
        modifier_verification(&mut conn, id, 10, "triennale_externe", &saisie("2026-03-02")).unwrap();
        supprimer_verification(&mut conn, id).unwrap();
        let ops: Vec<String> = conn
            .prepare("SELECT operation FROM journal_acces WHERE entite = 'verification_technique' AND entite_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([id], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(ops, ["CREATION", "MODIFICATION", "SUPPRESSION"]);
    }

    #[test]
    fn suppression_retire_le_rapport_et_renvoie_son_fichier() {
        let mut conn = db();
        let id = creer_verification(&mut conn, 10, "triennale_externe", &saisie("2026-03-01")).unwrap();
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('verification', ?1, 'rapport', 'r.pdf', 'documents/a.pdf')",
            [id],
        )
        .unwrap();
        // Document d'une autre entité : gardé.
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('appareil', 10, 'notice', 'n.pdf', 'documents/b.pdf')",
            [],
        )
        .unwrap();
        assert_eq!(supprimer_verification(&mut conn, id).unwrap(), vec!["documents/a.pdf".to_string()]);
        let restants: i64 = conn.query_row("SELECT COUNT(*) FROM document", [], |r| r.get(0)).unwrap();
        assert_eq!(restants, 1);
        assert!(supprimer_verification(&mut conn, id).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn modification_d_une_vt_avec_grille_refusee() {
        let mut conn = db();
        let id = creer_verification(&mut conn, 10, "annuelle_interne", &saisie("2026-03-01")).unwrap();
        conn.execute(
            "INSERT INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, detecteur_numero, \
             detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, dose_paravent, dose_poste_commande, dose_salle_reveil) \
             VALUES (?1, 'I', 'S', 'M', 'T', 'N', '2026-01-01', '1 m', 70, 5, 'scopie', 1, 0.5, 0.1, 0)",
            [id],
        )
        .unwrap();
        assert!(modifier_verification(&mut conn, id, 10, "annuelle_interne", &saisie("2026-03-01")).unwrap_err().contains("grille"));
    }
}
