use crate::db::DbState;
use crate::models::Etablissement;
use crate::auth_totp;

/// Colonnes lues par `ligne_etablissement` (même ordre).
const COLONNES: &str = "id, denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, \
     site_internet, kbis_chemin, created_at, updated_at, numero_enregistrement, \
     enregistrement_date_echeance, irsn_date_envoi, irsn_date_echeance";

fn ligne_etablissement(row: &rusqlite::Row) -> rusqlite::Result<Etablissement> {
    Ok(Etablissement {
        id: row.get(0)?,
        // Revue sécurité du lot T, cycle 2 : affichée sans caractère interdit (dénomination
        // enregistrée avant `valider_denomination`).
        denomination: crate::validators::denomination_affichable(&row.get::<_, String>(1)?),
        statut_juridique: row.get(2)?,
        siret: row.get(3)?,
        adresse: row.get(4)?,
        code_postal: row.get(5)?,
        ville: row.get(6)?,
        telephone: row.get(7)?,
        email: row.get(8)?,
        site_internet: row.get(9)?,
        kbis_chemin: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        numero_enregistrement: row.get(13)?,
        enregistrement_date_echeance: row.get(14)?,
        irsn_date_envoi: row.get(15)?,
        irsn_date_echeance: row.get(16)?,
    })
}

#[tauri::command]
pub async fn etablissement_list(session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<Etablissement>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare(&format!("SELECT {COLONNES} FROM etablissement ORDER BY id"))
        .map_err(|e| e.to_string())?;

    let etabs = stmt
        .query_map([], ligne_etablissement)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(etabs)
}

#[tauri::command]
pub async fn etablissement_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Etablissement, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = ?1"), [id], ligne_etablissement)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn etablissement_create(
    denomination: String,
    statut_juridique: Option<String>,
    siret: Option<String>,
    adresse: Option<String>,
    code_postal: Option<String>,
    ville: Option<String>,
    telephone: Option<String>,
    email: Option<String>,
    site_internet: Option<String>,
    kbis_chemin: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let denomination = crate::validators::valider_denomination(&denomination)?;
    let siret = crate::validators::opt_siret(siret)?;
    let email = crate::validators::opt_email(email)?;
    crate::validators::valider_coordonnees_etablissement(
        statut_juridique.as_deref(),
        code_postal.as_deref(),
        telephone.as_deref(),
        site_internet.as_deref(),
    )?;
    let identite = IdentiteEtablissement {
        denomination,
        statut_juridique,
        siret,
        adresse,
        code_postal,
        ville,
        telephone,
        email,
        site_internet,
        kbis_chemin,
    };
    let mut conn = state.get()?;
    creer_etablissement(&mut conn, &identite)
}

/// Nombre maximal d'établissements sur un poste (borne de l'import, `MAX_ETABLISSEMENTS`).
pub const ETABLISSEMENTS_MAX: usize = crate::commands::export_import::MAX_ETABLISSEMENTS;

/// Refuse une dénomination déjà portée par un autre établissement (sans tenir compte de la
/// casse ni des espaces autour) : le sélecteur et la confirmation de suppression les
/// distinguent par leur nom.
fn verifier_denomination_libre(conn: &rusqlite::Connection, denomination: &str, sauf: Option<i64>) -> Result<(), String> {
    let prise: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM etablissement WHERE lower(trim(denomination)) = lower(trim(?1)) AND (?2 IS NULL OR id <> ?2))",
            rusqlite::params![denomination, sauf],
            |r| r.get(0),
        )
        .map_err(crate::validators::db_err("Impossible d'enregistrer l'établissement", "", ""))?;
    if prise {
        return Err(format!(
            "Un autre établissement s'appelle déjà « {} ». Choisissez une dénomination différente (ex. ajoutez la ville).",
            denomination.trim()
        ));
    }
    Ok(())
}

/// Crée un établissement (lot T) avec ses délais d'alerte par défaut (copie du modèle), en une
/// transaction. Renvoie son id.
pub(crate) fn creer_etablissement(conn: &mut rusqlite::Connection, identite: &IdentiteEtablissement) -> Result<i64, String> {
    let err = || {
        crate::validators::db_err(
            "Impossible de créer l'établissement",
            "un établissement identique existe déjà.",
            "référence invalide.",
        )
    };
    let tx = conn.transaction().map_err(err())?;
    verifier_denomination_libre(&tx, &identite.denomination, None)?;
    let nombre: i64 = tx.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).map_err(err())?;
    if nombre as usize >= ETABLISSEMENTS_MAX {
        return Err(format!("Impossible de créer l'établissement : {ETABLISSEMENTS_MAX} établissements au plus sur ce poste."));
    }
    tx.execute(
        "INSERT INTO etablissement (denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![
            identite.denomination,
            identite.statut_juridique,
            identite.siret,
            identite.adresse,
            identite.code_postal,
            identite.ville,
            identite.telephone,
            identite.email,
            identite.site_internet,
            identite.kbis_chemin,
        ],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    crate::db::completer_delais_etablissements(&tx).map_err(err())?;
    crate::db::journaliser(&tx, "CREATION", "etablissement", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

/// Saisie brute du numéro d'enregistrement et de l'inventaire IRSN, transmise avec
/// `etablissement_update` pour un enregistrement atomique de toute la fiche.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EcheancesSaisie {
    pub numero_enregistrement: Option<String>,
    pub enregistrement_date_echeance: Option<String>,
    pub irsn_date_envoi: Option<String>,
    pub irsn_date_echeance: Option<String>,
}

/// Champs administratifs de la fiche (déjà validés).
pub struct IdentiteEtablissement {
    pub denomination: String,
    pub statut_juridique: Option<String>,
    pub siret: Option<String>,
    pub adresse: Option<String>,
    pub code_postal: Option<String>,
    pub ville: Option<String>,
    pub telephone: Option<String>,
    pub email: Option<String>,
    pub site_internet: Option<String>,
    pub kbis_chemin: Option<String>,
}

/// Écrit les champs administratifs puis, si fournies, les échéances, dans une seule
/// transaction : un échec sur les échéances n'enregistre rien (pas de fiche à moitié écrite).
pub fn enregistrer_etablissement(
    conn: &mut rusqlite::Connection,
    id: i64,
    identite: &IdentiteEtablissement,
    echeances: Option<&EcheancesEtablissement>,
) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| {
        eprintln!("[ERR] etablissement_update transaction: {}", e);
        "Impossible d'enregistrer l'établissement".to_string()
    })?;
    // Seulement si la dénomination change : deux établissements homonymes (créés par un import,
    // ou avant le lot T) restent modifiables ; c'est le renommage vers un nom pris qui est refusé.
    let inchangee: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM etablissement WHERE id = ?1 AND lower(trim(denomination)) = lower(trim(?2)))",
            rusqlite::params![id, identite.denomination],
            |r| r.get(0),
        )
        .map_err(crate::validators::db_err("Impossible d'enregistrer l'établissement", "", ""))?;
    if !inchangee {
        verifier_denomination_libre(&tx, &identite.denomination, Some(id))?;
    }
    tx.execute(
        "UPDATE etablissement SET denomination = ?1, statut_juridique = ?2, siret = ?3, adresse = ?4, code_postal = ?5, ville = ?6, telephone = ?7, email = ?8, site_internet = ?9, kbis_chemin = ?10 WHERE id = ?11",
        rusqlite::params![
            identite.denomination,
            identite.statut_juridique,
            identite.siret,
            identite.adresse,
            identite.code_postal,
            identite.ville,
            identite.telephone,
            identite.email,
            identite.site_internet,
            identite.kbis_chemin,
            id,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer l'établissement",
        "un établissement identique existe déjà.",
        "référence invalide.",
    ))?;
    if let Some(e) = echeances {
        enregistrer_echeances(&tx, id, e)?;
    }
    tx.commit().map_err(|e| {
        eprintln!("[ERR] etablissement_update commit: {}", e);
        "Impossible d'enregistrer l'établissement".to_string()
    })
}

#[tauri::command]
pub async fn etablissement_update(
    id: i64,
    denomination: String,
    statut_juridique: Option<String>,
    siret: Option<String>,
    adresse: Option<String>,
    code_postal: Option<String>,
    ville: Option<String>,
    telephone: Option<String>,
    email: Option<String>,
    site_internet: Option<String>,
    kbis_chemin: Option<String>,
    echeances: Option<EcheancesSaisie>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    // Revue sécurité du lot T : enregistrée sans espaces autour, longueur bornée, sans
    // caractère de contrôle ni de mise en forme bidirectionnelle.
    let denomination = crate::validators::valider_denomination(&denomination)?;
    let siret = crate::validators::opt_siret(siret)?;
    let email = crate::validators::opt_email(email)?;
    crate::validators::valider_coordonnees_etablissement(
        statut_juridique.as_deref(),
        code_postal.as_deref(),
        telephone.as_deref(),
        site_internet.as_deref(),
    )?;
    // Toute la saisie est validée avant la moindre écriture.
    let echeances = echeances
        .map(|e| {
            valider_echeances(
                e.numero_enregistrement,
                e.enregistrement_date_echeance,
                e.irsn_date_envoi,
                e.irsn_date_echeance,
            )
        })
        .transpose()?;
    let identite = IdentiteEtablissement {
        denomination,
        statut_juridique,
        siret,
        adresse,
        code_postal,
        ville,
        telephone,
        email,
        site_internet,
        kbis_chemin,
    };
    let mut conn = state.get()?;
    enregistrer_etablissement(&mut conn, id, &identite, echeances.as_ref())
}

/// Durée de validité par défaut d'un inventaire IRSN : échéance = date d'envoi + 12 mois.
pub const IRSN_VALIDITE_MOIS: u32 = 12;

/// Numéro d'enregistrement et inventaire IRSN validés, prêts à être enregistrés.
#[derive(Debug, PartialEq, Eq)]
pub struct EcheancesEtablissement {
    pub numero_enregistrement: Option<String>,
    pub enregistrement_date_echeance: Option<String>,
    pub irsn_date_envoi: Option<String>,
    pub irsn_date_echeance: Option<String>,
}

/// Échéance IRSN proposée par défaut : date d'envoi + 12 mois (29/02 → 28/02, comme addMonthsIso).
/// `None` si la date est invalide ou si l'échéance dépasserait `ANNEE_MAX` : elle serait
/// ensuite refusée par `validate_date_field` (ré-enregistrement de la fiche, import).
pub fn irsn_echeance_par_defaut(date_envoi: &str) -> Option<String> {
    use chrono::Datelike;
    chrono::NaiveDate::parse_from_str(date_envoi, "%Y-%m-%d")
        .ok()?
        .checked_add_months(chrono::Months::new(IRSN_VALIDITE_MOIS))
        .filter(|d| d.year() <= crate::validators::ANNEE_MAX)
        .map(|d| d.format("%Y-%m-%d").to_string())
}

/// Valide et normalise la saisie : champs vides → None, dates ISO réelles,
/// échéance IRSN absente → date d'envoi + 12 mois, échéance IRSN postérieure à l'envoi.
pub fn valider_echeances(
    numero_enregistrement: Option<String>,
    enregistrement_date_echeance: Option<String>,
    irsn_date_envoi: Option<String>,
    irsn_date_echeance: Option<String>,
) -> Result<EcheancesEtablissement, String> {
    use crate::validators::opt_date_field;
    let numero_enregistrement = numero_enregistrement
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if numero_enregistrement.as_ref().is_some_and(|n| n.chars().count() > NUMERO_ENREGISTREMENT_MAX) {
        return Err(format!(
            "Le numéro d'enregistrement est trop long ({NUMERO_ENREGISTREMENT_MAX} caractères maximum). Ex. CODEP-LYO-2024-012345."
        ));
    }
    let enregistrement_date_echeance =
        opt_date_field("Date d'échéance du numéro d'enregistrement", enregistrement_date_echeance)?;
    let irsn_date_envoi = opt_date_field("Date d'envoi de l'inventaire IRSN", irsn_date_envoi)?;
    let mut irsn_date_echeance = opt_date_field("Date d'échéance de l'inventaire IRSN", irsn_date_echeance)?;
    if let (Some(envoi), None) = (&irsn_date_envoi, &irsn_date_echeance) {
        irsn_date_echeance = irsn_echeance_par_defaut(envoi);
    }
    if let (Some(envoi), Some(echeance)) = (&irsn_date_envoi, &irsn_date_echeance)
        && echeance <= envoi
    {
        return Err(format!(
            "La date d'échéance de l'inventaire IRSN ({}) doit être postérieure à sa date d'envoi ({}). Par défaut : date d'envoi + 1 an.",
            fr(echeance),
            fr(envoi)
        ));
    }
    Ok(EcheancesEtablissement {
        numero_enregistrement,
        enregistrement_date_echeance,
        irsn_date_envoi,
        irsn_date_echeance,
    })
}

/// Longueur maximale du numéro d'enregistrement (caractères).
pub const NUMERO_ENREGISTREMENT_MAX: usize = 100;

/// ISO AAAA-MM-JJ (déjà validée) → JJ/MM/AAAA pour les messages.
fn fr(iso: &str) -> String {
    format!("{}/{}/{}", &iso[8..10], &iso[5..7], &iso[0..4])
}

/// Écrit le numéro d'enregistrement et l'inventaire IRSN (sans toucher aux autres champs).
pub fn enregistrer_echeances(conn: &rusqlite::Connection, id: i64, e: &EcheancesEtablissement) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE etablissement SET numero_enregistrement = ?1, enregistrement_date_echeance = ?2, \
             irsn_date_envoi = ?3, irsn_date_echeance = ?4 WHERE id = ?5",
            rusqlite::params![
                e.numero_enregistrement,
                e.enregistrement_date_echeance,
                e.irsn_date_envoi,
                e.irsn_date_echeance,
                id,
            ],
        )
        .map_err(crate::validators::db_err(
            "Impossible d'enregistrer le numéro d'enregistrement et l'inventaire IRSN",
            "conflit de données.",
            "référence invalide.",
        ))?;
    if n == 0 {
        return Err("Établissement introuvable : rechargez la page puis réessayez.".to_string());
    }
    Ok(())
}

#[tauri::command]
pub async fn etablissement_update_echeances(
    id: i64,
    numero_enregistrement: Option<String>,
    enregistrement_date_echeance: Option<String>,
    irsn_date_envoi: Option<String>,
    irsn_date_echeance: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let echeances = valider_echeances(
        numero_enregistrement,
        enregistrement_date_echeance,
        irsn_date_envoi,
        irsn_date_echeance,
    )?;
    let conn = state.get()?;
    enregistrer_echeances(&conn, id, &echeances)
}

/// Supprime un établissement et TOUTES ses données (décision utilisateur du 08/12/2026, lot T).
/// `confirmation` : la dénomination tapée par l'utilisateur, vérifiée ici.
#[tauri::command]
pub async fn etablissement_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    confirmation: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    eprintln!("[AUDIT] etablissement_delete id={}", id);
    let mut conn = state.get()?;
    let fichiers = supprimer_etablissement(&mut conn, id, &confirmation)?;
    drop(conn);
    // Fichiers supprimés seulement après la validation ; un arrêt avant leur suppression est
    // rattrapé à l'ouverture suivante (`noter_suppressions`).
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Mot à taper pour confirmer la suppression d'un établissement : sa dénomination, ou
/// « SUPPRIMER » s'il n'en a pas encore.
pub(crate) fn confirmation_attendue(denomination: &str) -> String {
    // Telle qu'affichée (`denomination_affichable`) : celle que l'utilisateur peut taper.
    let d = crate::validators::denomination_affichable(denomination);
    let d = d.trim();
    if d.is_empty() { "SUPPRIMER".to_string() } else { d.to_string() }
}

/// Supprime un établissement et toutes ses données en une transaction : travailleurs (avec
/// habilitations, évaluations, formations, affectations), appareils (avec contrôles,
/// vérifications et grilles, pannes, maintenances), délais d'alerte, logo et documents joints
/// (lignes supprimées, chemins des fichiers renvoyés pour suppression APRÈS validation : un
/// établissement importé plus tard sous le même id n'en hérite jamais). Refusée pour le seul
/// établissement du poste (la réinitialisation sert à tout effacer) et si `confirmation` n'est
/// pas la dénomination. Journal : identifiants seulement.
pub(crate) fn supprimer_etablissement(conn: &mut rusqlite::Connection, id: i64, confirmation: &str) -> Result<Vec<String>, String> {
    use rusqlite::OptionalExtension;
    let err = || {
        crate::validators::db_err(
            "Impossible de supprimer l'établissement",
            "conflit de données.",
            "des données y sont encore rattachées. Rechargez la page puis réessayez.",
        )
    };
    // Les données liées partent par ON DELETE CASCADE : jamais sans les clés étrangères.
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).map_err(err())?;
    if fk != 1 {
        return Err("Impossible de supprimer l'établissement : contrôle d'intégrité de la base inactif. Redémarrez l'application.".to_string());
    }
    let tx = conn.transaction().map_err(err())?;
    let denomination: Option<String> = tx
        .query_row("SELECT denomination FROM etablissement WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(err())?;
    let Some(denomination) = denomination else {
        return Err("Impossible de supprimer l'établissement : il n'existe plus. Rechargez la page.".to_string());
    };
    let nombre: i64 = tx.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).map_err(err())?;
    if nombre <= 1 {
        return Err("C'est le seul établissement de ce poste : il ne peut pas être supprimé. Pour tout effacer, utilisez « Réinitialiser l'application » depuis l'écran de connexion.".to_string());
    }
    if confirmation.trim() != confirmation_attendue(&denomination) {
        return Err(format!(
            "Suppression annulée : tapez exactement « {} » pour confirmer.",
            confirmation_attendue(&denomination)
        ));
    }
    crate::db::journaliser(&tx, "SUPPRESSION", "etablissement", Some(id), false).map_err(err())?;
    let ids = |sql: &str| -> rusqlite::Result<Vec<i64>> {
        tx.prepare(sql)?.query_map([id], |r| r.get::<_, i64>(0))?.collect()
    };
    for t in ids("SELECT id FROM travailleur WHERE etablissement_id = ?1 ORDER BY id").map_err(err())? {
        crate::db::journaliser(&tx, "SUPPRESSION", "travailleur", Some(t), false).map_err(err())?;
        crate::commands::formation::journaliser_cascade(&tx, crate::commands::formation::Cascade::Travailleur, t).map_err(err())?;
    }
    for a in ids("SELECT id FROM appareil WHERE etablissement_id = ?1 ORDER BY id").map_err(err())? {
        crate::db::journaliser(&tx, "SUPPRESSION", "appareil", Some(a), false).map_err(err())?;
    }
    tx.execute("DELETE FROM etablissement WHERE id = ?1", [id]).map_err(err())?;
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    // ── valider_echeances ────────────────────────────────────────────────────

    #[test]
    fn test_valider_echeances_tout_vide() {
        let e = valider_echeances(None, s(""), s("  "), None).unwrap();
        assert_eq!(
            e,
            EcheancesEtablissement {
                numero_enregistrement: None,
                enregistrement_date_echeance: None,
                irsn_date_envoi: None,
                irsn_date_echeance: None,
            }
        );
    }

    #[test]
    fn test_valider_echeances_nominal_et_trim() {
        let e = valider_echeances(s("  CODEP-LYO-2024-012345 "), s("2029-03-31"), s("2026-01-15"), s("2027-02-01")).unwrap();
        assert_eq!(e.numero_enregistrement, s("CODEP-LYO-2024-012345"));
        assert_eq!(e.enregistrement_date_echeance, s("2029-03-31"));
        assert_eq!(e.irsn_date_envoi, s("2026-01-15"));
        assert_eq!(e.irsn_date_echeance, s("2027-02-01"), "échéance saisie conservée (modifiable)");
    }

    #[test]
    fn test_valider_echeances_irsn_echeance_par_defaut_plus_un_an() {
        let e = valider_echeances(None, None, s("2026-01-15"), None).unwrap();
        assert_eq!(e.irsn_date_echeance, s("2027-01-15"));
        let e = valider_echeances(None, None, s("2024-02-29"), s("")).unwrap();
        assert_eq!(e.irsn_date_echeance, s("2025-02-28"), "29/02 + 1 an → 28/02");
    }

    #[test]
    fn test_valider_echeances_irsn_echeance_sans_envoi_acceptee() {
        let e = valider_echeances(None, None, None, s("2027-01-15")).unwrap();
        assert_eq!((e.irsn_date_envoi, e.irsn_date_echeance), (None, s("2027-01-15")));
    }

    #[test]
    fn test_valider_echeances_irsn_echeance_avant_ou_egale_envoi_refusee() {
        let err = valider_echeances(None, None, s("2026-05-10"), s("2026-05-01")).unwrap_err();
        assert!(err.contains("01/05/2026") && err.contains("10/05/2026"), "{err}");
        assert!(valider_echeances(None, None, s("2026-05-10"), s("2026-05-10")).is_err());
    }

    #[test]
    fn test_valider_echeances_dates_invalides_avec_libelle() {
        let err = valider_echeances(None, s("2029-02-30"), None, None).unwrap_err();
        assert!(err.contains("numéro d'enregistrement"), "{err}");
        let err = valider_echeances(None, None, s("15/01/2026"), None).unwrap_err();
        assert!(err.contains("Date d'envoi de l'inventaire IRSN"), "{err}");
        let err = valider_echeances(None, None, None, s("2027-13-01")).unwrap_err();
        assert!(err.contains("Date d'échéance de l'inventaire IRSN"), "{err}");
    }

    #[test]
    fn test_valider_echeances_numero_trop_long() {
        let long = "A".repeat(NUMERO_ENREGISTREMENT_MAX + 1);
        assert!(valider_echeances(Some(long), None, None, None).is_err());
        let max = "É".repeat(NUMERO_ENREGISTREMENT_MAX);
        assert!(valider_echeances(Some(max), None, None, None).is_ok(), "limite en caractères, pas en octets");
    }

    #[test]
    fn test_irsn_echeance_par_defaut_date_invalide() {
        assert_eq!(irsn_echeance_par_defaut("pas une date"), None);
        assert_eq!(irsn_echeance_par_defaut("2026-12-31"), s("2027-12-31"));
    }

    #[test]
    fn test_irsn_echeance_par_defaut_respecte_annee_max() {
        // Envoi en 2200 : l'échéance par défaut (2201) serait refusée au ré-enregistrement.
        assert_eq!(irsn_echeance_par_defaut("2199-12-31"), s("2200-12-31"));
        assert_eq!(irsn_echeance_par_defaut("2200-06-01"), None);
        let e = valider_echeances(None, None, s("2200-06-01"), None).unwrap();
        assert_eq!(e.irsn_date_envoi, s("2200-06-01"));
        assert_eq!(e.irsn_date_echeance, None, "pas d'échéance hors bornes enregistrée");
    }

    // ── enregistrer_echeances ────────────────────────────────────────────────

    #[test]
    fn test_enregistrer_echeances_ne_touche_pas_aux_autres_champs() {
        let conn = init_test_db();
        conn.execute("INSERT INTO etablissement (id, denomination, siret) VALUES (1, 'Clinique', '73282932000074')", []).unwrap();
        let e = valider_echeances(s("N-1"), s("2029-03-31"), s("2026-01-15"), None).unwrap();
        enregistrer_echeances(&conn, 1, &e).unwrap();
        let etab = conn
            .query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = 1"), [], ligne_etablissement)
            .unwrap();
        assert_eq!(etab.denomination, "Clinique");
        assert_eq!(etab.siret, s("73282932000074"));
        assert_eq!(etab.numero_enregistrement, s("N-1"));
        assert_eq!(etab.enregistrement_date_echeance, s("2029-03-31"));
        assert_eq!(etab.irsn_date_envoi, s("2026-01-15"));
        assert_eq!(etab.irsn_date_echeance, s("2027-01-15"));

        // Effacement : tout vide → NULL.
        let vide = valider_echeances(None, None, None, None).unwrap();
        enregistrer_echeances(&conn, 1, &vide).unwrap();
        let etab = conn
            .query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = 1"), [], ligne_etablissement)
            .unwrap();
        assert_eq!(etab.numero_enregistrement, None);
        assert_eq!(etab.irsn_date_echeance, None);
    }

    #[test]
    fn test_enregistrer_echeances_etablissement_introuvable() {
        let conn = init_test_db();
        let e = valider_echeances(s("N-1"), None, None, None).unwrap();
        assert!(enregistrer_echeances(&conn, 42, &e).unwrap_err().contains("introuvable"));
    }

    // ── enregistrer_etablissement (fiche + échéances, atomique) ─────────────

    fn identite(denomination: &str) -> IdentiteEtablissement {
        IdentiteEtablissement {
            denomination: denomination.to_string(),
            statut_juridique: None,
            siret: s("73282932000074"),
            adresse: None,
            code_postal: None,
            ville: s("Lyon"),
            telephone: None,
            email: None,
            site_internet: None,
            kbis_chemin: None,
        }
    }

    #[test]
    fn test_enregistrer_etablissement_avec_echeances_ecrit_tout() {
        let mut conn = init_test_db();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Ancien')", []).unwrap();
        let e = valider_echeances(s("N-1"), s("2029-03-31"), s("2026-01-15"), None).unwrap();
        enregistrer_etablissement(&mut conn, 1, &identite("Clinique"), Some(&e)).unwrap();
        let etab = conn
            .query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = 1"), [], ligne_etablissement)
            .unwrap();
        assert_eq!(etab.denomination, "Clinique");
        assert_eq!(etab.ville, s("Lyon"));
        assert_eq!(etab.numero_enregistrement, s("N-1"));
        assert_eq!(etab.irsn_date_echeance, s("2027-01-15"));
    }

    #[test]
    fn test_enregistrer_etablissement_sans_echeances_conserve_les_echeances() {
        let mut conn = init_test_db();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, numero_enregistrement, irsn_date_envoi) VALUES (1, 'Ancien', 'N-9', '2026-02-01')",
            [],
        )
        .unwrap();
        enregistrer_etablissement(&mut conn, 1, &identite("Clinique"), None).unwrap();
        let etab = conn
            .query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = 1"), [], ligne_etablissement)
            .unwrap();
        assert_eq!(etab.denomination, "Clinique");
        assert_eq!(etab.numero_enregistrement, s("N-9"));
        assert_eq!(etab.irsn_date_envoi, s("2026-02-01"));
    }

    #[test]
    fn test_enregistrer_etablissement_echec_echeances_annule_tout() {
        let mut conn = init_test_db();
        let e = valider_echeances(s("N-1"), None, None, None).unwrap();
        // Établissement absent : l'écriture des échéances échoue.
        let err = enregistrer_etablissement(&mut conn, 42, &identite("Clinique"), Some(&e)).unwrap_err();
        assert!(err.contains("introuvable"));
        // Échec des échéances sur une fiche existante : la dénomination n'est pas modifiée.
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Ancien')", []).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER bloque_echeances BEFORE UPDATE OF numero_enregistrement ON etablissement \
             WHEN NEW.numero_enregistrement IS NOT NULL BEGIN SELECT RAISE(ABORT, 'refus'); END;",
        )
        .unwrap();
        assert!(enregistrer_etablissement(&mut conn, 1, &identite("Nouveau"), Some(&e)).is_err());
        let denomination: String = conn
            .query_row("SELECT denomination FROM etablissement WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(denomination, "Ancien", "la fiche n'est pas enregistrée à moitié");
    }

    #[test]
    fn test_echeances_saisie_deserialise_camel_case() {
        let v: EcheancesSaisie = serde_json::from_str(
            r#"{"numeroEnregistrement":"N-1","enregistrementDateEcheance":null,"irsnDateEnvoi":"2026-01-15","irsnDateEcheance":null}"#,
        )
        .unwrap();
        assert_eq!(v.numero_enregistrement, s("N-1"));
        assert_eq!(v.irsn_date_envoi, s("2026-01-15"));
        assert_eq!(v.irsn_date_echeance, None);
    }

    fn init_test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory DB");
        conn.execute_batch(include_str!("../schema.sql"))
            .expect("Failed to execute schema");
        conn
    }

    #[test]
    fn test_insert_and_list_etablissement() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                "Test Corp",
                Some("SARL"),
                Some("12345678901234"),
                Some("123 Rue Test"),
                Some("75001"),
                Some("Paris"),
                Some("0123456789"),
                Some("test@corp.fr"),
                Some("https://test.fr"),
                Some("kbis.pdf"),
            ],
        )
        .expect("Failed to insert");

        let mut stmt = conn
            .prepare("SELECT id, denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin FROM etablissement ORDER BY id")
            .expect("Failed to prepare");

        let count: i64 = stmt
            .query_row([], |row| {
                let id: i64 = row.get(0)?;
                let denom: String = row.get(1)?;
                assert_eq!(denom, "Test Corp");
                assert_eq!(row.get::<_, Option<String>>(2)?, Some("SARL".to_string()));
                Ok(id)
            })
            .expect("Failed to query");

        assert_eq!(count, 1);
    }

    #[test]
    fn test_update_etablissement() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                "Old Name",
                Some("SARL"),
                Some("12345678901234"),
                Some("123 Rue Test"),
                Some("75001"),
                Some("Paris"),
                Some("0123456789"),
                Some("test@corp.fr"),
                Some("https://test.fr"),
                Some("kbis.pdf"),
            ],
        )
        .expect("Failed to insert");

        conn.execute(
            "UPDATE etablissement SET denomination = ?1, statut_juridique = ?2 WHERE id = ?3",
            rusqlite::params!["New Name", Some("SAS"), 1i64],
        )
        .expect("Failed to update");

        let mut stmt = conn
            .prepare("SELECT denomination, statut_juridique FROM etablissement WHERE id = ?1")
            .expect("Failed to prepare");

        let (denom, status): (String, Option<String>) = stmt
            .query_row([1i64], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("Failed to query");

        assert_eq!(denom, "New Name");
        assert_eq!(status, Some("SAS".to_string()));
    }

    #[test]
    fn supprimer_etablissement_purge_ses_documents() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet');
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Clinique');
             INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('etablissement', 2, 'kbis', 'k.pdf', 'documents/k.pdf');",
        )
        .unwrap();

        let fichiers = supprimer_etablissement(&mut conn, 2, " Clinique ").unwrap();

        assert_eq!(fichiers, vec!["documents/k.pdf".to_string()]);
        let restants: i64 = conn.query_row("SELECT COUNT(*) FROM document", [], |r| r.get(0)).unwrap();
        assert_eq!(restants, 0);
    }

    #[test]
    fn supprimer_etablissement_refuse_une_confirmation_fausse_sans_rien_effacer() {
        let mut conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet');
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Clinique');
             INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (2, 'Durand', 'Léa');",
        )
        .unwrap();
        for faux in ["", "clinique", "Cabinet", "Clinique du Parc"] {
            let e = supprimer_etablissement(&mut conn, 2, faux).unwrap_err();
            assert!(e.contains("« Clinique »"), "{faux:?} : {e}");
        }
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM travailleur WHERE etablissement_id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "rien n'est effacé");
    }

    #[test]
    fn etablissement_enregistre_avec_caractere_interdit_affiche_et_supprime_sans() {
        let mut conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet');
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Clinique' || char(8238) || 'kraP' || char(10));",
        )
        .unwrap();
        let affiche = conn
            .query_row(&format!("SELECT {COLONNES} FROM etablissement WHERE id = 2"), [], ligne_etablissement)
            .unwrap()
            .denomination;
        assert_eq!(affiche, "CliniquekraP ");
        assert_eq!(confirmation_attendue("Clinique\u{202E}kraP\n"), "CliniquekraP");
        // Le nom affiché se tape pour confirmer ; le nom brut (invisible) n'est jamais demandé.
        supprimer_etablissement(&mut conn, 2, "CliniquekraP").unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn supprimer_etablissement_refuse_le_seul_etablissement() {
        let mut conn = init_test_db();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet')", []).unwrap();
        let e = supprimer_etablissement(&mut conn, 1, "Cabinet").unwrap_err();
        assert!(e.contains("seul établissement") && e.contains("Réinitialiser"), "{e}");
        assert!(supprimer_etablissement(&mut conn, 9, "X").unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn supprimer_etablissement_sans_denomination_demande_supprimer() {
        let mut conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet');
             INSERT INTO etablissement (id, denomination) VALUES (2, '  ');",
        )
        .unwrap();
        assert!(supprimer_etablissement(&mut conn, 2, "").is_err());
        supprimer_etablissement(&mut conn, 2, "SUPPRIMER").unwrap();
    }

    #[test]
    fn supprimer_etablissement_journalise_sans_donnee_personnelle() {
        let mut conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Cabinet');
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Clinique');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (7, 2, 'Durand', 'Léa');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (8, 2, 'Arceau');",
        )
        .unwrap();
        supprimer_etablissement(&mut conn, 2, "Clinique").unwrap();
        let lignes: Vec<(String, String, Option<i64>)> = conn
            .prepare("SELECT operation, entite, entite_id FROM journal_acces ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(lignes.contains(&("SUPPRESSION".into(), "etablissement".into(), Some(2))));
        assert!(lignes.contains(&("SUPPRESSION".into(), "travailleur".into(), Some(7))));
        assert!(lignes.contains(&("SUPPRESSION".into(), "appareil".into(), Some(8))));
    }

    #[test]
    fn creer_etablissement_copie_les_delais_du_modele_et_refuse_un_doublon() {
        let mut conn = init_test_db();
        conn.execute("UPDATE habilitation_config SET delai_alerte_mois = 5 WHERE item_type = 'visite_medicale'", []).unwrap();
        let id = creer_etablissement(&mut conn, &identite("Clinique")).unwrap();
        let delai: i64 = conn
            .query_row(
                "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = ?1 AND item_type = 'visite_medicale'",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(delai, 5);
        let e = creer_etablissement(&mut conn, &identite(" clinique ")).unwrap_err();
        assert!(e.contains("déjà"), "{e}");
        // Renommer un autre établissement avec le même nom est refusé aussi.
        let autre = creer_etablissement(&mut conn, &identite("Cabinet")).unwrap();
        assert!(enregistrer_etablissement(&mut conn, autre, &identite("CLINIQUE"), None).unwrap_err().contains("déjà"));
        enregistrer_etablissement(&mut conn, id, &identite("Clinique"), None).unwrap();
    }
}
