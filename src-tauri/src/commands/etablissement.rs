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
        denomination: row.get(1)?,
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
    if denomination.trim().is_empty() {
        return Err("La dénomination de l'établissement est obligatoire. Ex. Clinique du Parc.".to_string());
    }
    let siret = crate::validators::opt_siret(siret)?;
    let email = crate::validators::opt_email(email)?;
    let conn = state.get()?;
    conn.execute(
        "INSERT INTO etablissement (denomination, statut_juridique, siret, adresse, code_postal, ville, telephone, email, site_internet, kbis_chemin)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![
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
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible de créer l'établissement",
        "un établissement identique existe déjà.",
        "référence invalide.",
    ))?;

    Ok(conn.last_insert_rowid())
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
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    if denomination.trim().is_empty() {
        return Err("La dénomination de l'établissement est obligatoire. Ex. Clinique du Parc.".to_string());
    }
    let siret = crate::validators::opt_siret(siret)?;
    let email = crate::validators::opt_email(email)?;
    let conn = state.get()?;
    conn.execute(
        "UPDATE etablissement SET denomination = ?1, statut_juridique = ?2, siret = ?3, adresse = ?4, code_postal = ?5, ville = ?6, telephone = ?7, email = ?8, site_internet = ?9, kbis_chemin = ?10 WHERE id = ?11",
        rusqlite::params![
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
            id,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer l'établissement",
        "un établissement identique existe déjà.",
        "référence invalide.",
    ))?;

    Ok(())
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

#[tauri::command]
pub async fn etablissement_delete(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<(), String> {
    eprintln!("[AUDIT] etablissement_delete id={}", id);
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    conn.execute("DELETE FROM etablissement WHERE id = ?1", [id])
        .map_err(crate::validators::db_err(
            "Impossible de supprimer l'établissement",
            "conflit de données.",
            "des travailleurs ou appareils y sont encore rattachés. Supprimez-les ou déplacez-les d'abord.",
        ))?;
    Ok(())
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
}
