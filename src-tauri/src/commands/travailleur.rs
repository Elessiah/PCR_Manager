use crate::db::{DbState, log_acces};
use crate::models::Travailleur;
use crate::auth_totp;

/// Colonnes lues par `ligne_travailleur` (même ordre).
const COLONNES_TRAVAILLEUR: &str = "id, etablissement_id, nom, prenom, sexe, date_naissance, lieu_naissance, pays_naissance, fonction, date_debut_activite, categorie_reglementaire, numero_adeli_rpps, email, telephone, numero_securite_sociale, numero_porteur_dosimetrie_passive, numero_suivi_medical, created_at, updated_at, numero_dosimetrie_operationnelle";

fn ligne_travailleur(row: &rusqlite::Row) -> rusqlite::Result<Travailleur> {
    Ok(Travailleur {
        id: row.get(0)?,
        etablissement_id: row.get(1)?,
        nom: row.get(2)?,
        prenom: row.get(3)?,
        sexe: row.get(4)?,
        date_naissance: row.get(5)?,
        lieu_naissance: row.get(6)?,
        pays_naissance: row.get(7)?,
        fonction: row.get(8)?,
        date_debut_activite: row.get(9)?,
        categorie_reglementaire: row.get(10)?,
        numero_adeli_rpps: row.get(11)?,
        email: row.get(12)?,
        telephone: row.get(13)?,
        numero_securite_sociale: row.get(14)?,
        numero_porteur_dosimetrie_passive: row.get(15)?,
        numero_suivi_medical: row.get(16)?,
        numero_dosimetrie_operationnelle: row.get(19)?,
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
    })
}

/// Travailleurs d'un établissement (lot T : jamais ceux d'un autre établissement).
pub(crate) fn lister_travailleurs(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<Travailleur>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLONNES_TRAVAILLEUR} FROM travailleur WHERE etablissement_id = ?1 ORDER BY id"
    ))?;
    let lignes = stmt.query_map([etablissement_id], ligne_travailleur)?;
    lignes.collect()
}

#[tauri::command]
pub async fn travailleur_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<Travailleur>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    log_acces(&conn, "LECTURE", "travailleur", None, true);
    lister_travailleurs(&conn, etablissement_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn travailleur_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Travailleur, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    log_acces(&conn, "LECTURE", "travailleur", Some(id), true);
    let mut stmt = conn
        .prepare("SELECT id, etablissement_id, nom, prenom, sexe, date_naissance, lieu_naissance, pays_naissance, fonction, date_debut_activite, categorie_reglementaire, numero_adeli_rpps, email, telephone, numero_securite_sociale, numero_porteur_dosimetrie_passive, numero_suivi_medical, created_at, updated_at, numero_dosimetrie_operationnelle FROM travailleur WHERE id = ?1")
        .map_err(|e| e.to_string())?;

    let travailleur = stmt
        .query_row([id], |row| {
            Ok(Travailleur {
                id: row.get(0)?,
                etablissement_id: row.get(1)?,
                nom: row.get(2)?,
                prenom: row.get(3)?,
                sexe: row.get(4)?,
                date_naissance: row.get(5)?,
                lieu_naissance: row.get(6)?,
                pays_naissance: row.get(7)?,
                fonction: row.get(8)?,
                date_debut_activite: row.get(9)?,
                categorie_reglementaire: row.get(10)?,
                numero_adeli_rpps: row.get(11)?,
                email: row.get(12)?,
                telephone: row.get(13)?,
                numero_securite_sociale: row.get(14)?,
                numero_porteur_dosimetrie_passive: row.get(15)?,
                numero_suivi_medical: row.get(16)?,
                numero_dosimetrie_operationnelle: row.get(19)?,
                created_at: row.get(17)?,
                updated_at: row.get(18)?,
            })
        })
        .map_err(|e| e.to_string())?;

    Ok(travailleur)
}

#[tauri::command]
pub async fn travailleur_create(
    etablissement_id: i64,
    nom: String,
    prenom: String,
    sexe: Option<String>,
    date_naissance: Option<String>,
    lieu_naissance: Option<String>,
    pays_naissance: Option<String>,
    fonction: Option<String>,
    date_debut_activite: Option<String>,
    categorie_reglementaire: Option<String>,
    numero_adeli_rpps: Option<String>,
    email: Option<String>,
    telephone: Option<String>,
    numero_securite_sociale: Option<String>,
    numero_porteur_dosimetrie_passive: Option<String>,
    numero_suivi_medical: Option<String>,
    numero_dosimetrie_operationnelle: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    if nom.trim().is_empty() {
        return Err("Le nom est obligatoire. Ex. Dupont.".to_string());
    }
    if prenom.trim().is_empty() {
        return Err("Le prénom est obligatoire. Ex. Marie.".to_string());
    }
    let numero_securite_sociale = crate::validators::opt_nss(numero_securite_sociale)?;
    let email = crate::validators::opt_email(email)?;
    let date_naissance = crate::validators::opt_date_field("Date de naissance", date_naissance)?;
    let date_debut_activite = crate::validators::opt_date_field("Date de début d'activité", date_debut_activite)?;
    numeros_dosimetrie_valides(numero_porteur_dosimetrie_passive.as_deref(), numero_dosimetrie_operationnelle.as_deref(), (None, None))?;
    let numero_porteur_dosimetrie_passive = crate::validators::numero_dosimetrie_nettoye(numero_porteur_dosimetrie_passive);
    let numero_dosimetrie_operationnelle = crate::validators::numero_dosimetrie_nettoye(numero_dosimetrie_operationnelle);
    let conn = state.get()?;
    conn.execute(
        "INSERT INTO travailleur (etablissement_id, nom, prenom, sexe, date_naissance, lieu_naissance, pays_naissance, fonction, date_debut_activite, categorie_reglementaire, numero_adeli_rpps, email, telephone, numero_securite_sociale, numero_porteur_dosimetrie_passive, numero_suivi_medical, numero_dosimetrie_operationnelle)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        rusqlite::params![
            etablissement_id,
            nom,
            prenom,
            sexe,
            date_naissance,
            lieu_naissance,
            pays_naissance,
            fonction,
            date_debut_activite,
            categorie_reglementaire,
            numero_adeli_rpps,
            email,
            telephone,
            numero_securite_sociale,
            numero_porteur_dosimetrie_passive,
            numero_suivi_medical,
            numero_dosimetrie_operationnelle,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible de créer le travailleur",
        "un travailleur identique existe déjà.",
        "l'établissement sélectionné n'existe plus. Rechargez la page.",
    ))?;

    let new_id = conn.last_insert_rowid();
    log_acces(&conn, "CREATION", "travailleur", Some(new_id), numero_securite_sociale.is_some());
    Ok(new_id)
}

#[tauri::command]
pub async fn travailleur_update(
    id: i64,
    etablissement_id: i64,
    nom: String,
    prenom: String,
    sexe: Option<String>,
    date_naissance: Option<String>,
    lieu_naissance: Option<String>,
    pays_naissance: Option<String>,
    fonction: Option<String>,
    date_debut_activite: Option<String>,
    categorie_reglementaire: Option<String>,
    numero_adeli_rpps: Option<String>,
    email: Option<String>,
    telephone: Option<String>,
    numero_securite_sociale: Option<String>,
    numero_porteur_dosimetrie_passive: Option<String>,
    numero_suivi_medical: Option<String>,
    numero_dosimetrie_operationnelle: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    if nom.trim().is_empty() {
        return Err("Le nom est obligatoire. Ex. Dupont.".to_string());
    }
    if prenom.trim().is_empty() {
        return Err("Le prénom est obligatoire. Ex. Marie.".to_string());
    }
    let numero_securite_sociale = crate::validators::opt_nss(numero_securite_sociale)?;
    let email = crate::validators::opt_email(email)?;
    let date_naissance = crate::validators::opt_date_field("Date de naissance", date_naissance)?;
    let date_debut_activite = crate::validators::opt_date_field("Date de début d'activité", date_debut_activite)?;
    let conn = state.get()?;
    // Numéros déjà en base : une ancienne valeur plus longue que la limite reste enregistrable.
    let actuels: (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT numero_porteur_dosimetrie_passive, numero_dosimetrie_operationnelle FROM travailleur WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok((None, None)) } else { Err(e) })
        .map_err(crate::validators::db_err(
            "Impossible d'enregistrer le travailleur",
            "conflit de données.",
            "conflit de données.",
        ))?;
    numeros_dosimetrie_valides(
        numero_porteur_dosimetrie_passive.as_deref(),
        numero_dosimetrie_operationnelle.as_deref(),
        (actuels.0.as_deref(), actuels.1.as_deref()),
    )?;
    let numero_porteur_dosimetrie_passive = crate::validators::numero_dosimetrie_nettoye(numero_porteur_dosimetrie_passive);
    let numero_dosimetrie_operationnelle = crate::validators::numero_dosimetrie_nettoye(numero_dosimetrie_operationnelle);
    // Remplacement complet de la fiche (toutes les colonnes) : l'écran envoie toujours chaque
    // champ, numéros de dosimétrie compris (absent = effacé, comme les autres champs).
    // Lot T : un travailleur appartient à un seul établissement, jamais déplacé (`etablissement_id`
    // doit être le sien ; sinon rien n'est écrit).
    let n = conn.execute(
        "UPDATE travailleur SET etablissement_id = ?1, nom = ?2, prenom = ?3, sexe = ?4, date_naissance = ?5, lieu_naissance = ?6, pays_naissance = ?7, fonction = ?8, date_debut_activite = ?9, categorie_reglementaire = ?10, numero_adeli_rpps = ?11, email = ?12, telephone = ?13, numero_securite_sociale = ?14, numero_porteur_dosimetrie_passive = ?15, numero_suivi_medical = ?16, numero_dosimetrie_operationnelle = ?17 WHERE id = ?18 AND etablissement_id = ?1",
        rusqlite::params![
            etablissement_id,
            nom,
            prenom,
            sexe,
            date_naissance,
            lieu_naissance,
            pays_naissance,
            fonction,
            date_debut_activite,
            categorie_reglementaire,
            numero_adeli_rpps,
            email,
            telephone,
            numero_securite_sociale,
            numero_porteur_dosimetrie_passive,
            numero_suivi_medical,
            numero_dosimetrie_operationnelle,
            id,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer le travailleur",
        "un travailleur identique existe déjà.",
        "l'établissement sélectionné n'existe plus. Rechargez la page.",
    ))?;
    if n == 0 {
        return Err("Impossible d'enregistrer le travailleur : il n'existe plus ou appartient à un autre établissement. Rechargez la page.".to_string());
    }
    // Journal seulement pour une modification réellement écrite (revue lot T).
    log_acces(&conn, "MODIFICATION", "travailleur", Some(id), numero_securite_sociale.is_some());

    Ok(())
}

#[tauri::command]
pub async fn travailleur_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let fichiers = supprimer_travailleur(&mut conn, id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Supprime un travailleur en une transaction, tracé dans `journal_acces` avec chacune de ses
/// formations aux appareils (`ON DELETE CASCADE`) et ses documents joints (lignes supprimées,
/// chemins des fichiers renvoyés pour suppression après validation : un travailleur importé
/// plus tard sous le même id n'en hérite jamais).
pub(crate) fn supprimer_travailleur(conn: &mut rusqlite::Connection, id: i64) -> Result<Vec<String>, String> {
    let err = || {
        crate::validators::db_err(
            "Impossible de supprimer le travailleur",
            "conflit de données.",
            "il est encore lié à d'autres données (habilitation, formations, affectations).",
        )
    };
    let tx = conn.transaction().map_err(err())?;
    crate::db::journaliser(&tx, "SUPPRESSION", "travailleur", Some(id), false).map_err(err())?;
    crate::commands::formation::journaliser_cascade(&tx, crate::commands::formation::Cascade::Travailleur, id).map_err(err())?;
    // Travailleur déjà supprimé (autre fenêtre, page périmée) : refusé, rien n'est tracé.
    if tx.execute("DELETE FROM travailleur WHERE id = ?1", [id]).map_err(err())? != 1 {
        return Err("Impossible de supprimer le travailleur : il n'existe plus. Rechargez la page.".to_string());
    }
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

/// Numéros de dosimétrie passive et opérationnelle (au plus 50 caractères, sauf valeur
/// inchangée par rapport à `actuels`).
fn numeros_dosimetrie_valides(passive: Option<&str>, operationnelle: Option<&str>, actuels: (Option<&str>, Option<&str>)) -> Result<(), String> {
    if let Some(n) = passive {
        crate::validators::numero_dosimetrie_valide("passive", n, actuels.0)?;
    }
    if let Some(n) = operationnelle {
        crate::validators::numero_dosimetrie_valide("operationnelle", n, actuels.1)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    
    use rusqlite::Connection;

    fn init_test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory DB");
        conn.execute_batch(include_str!("../schema.sql"))
            .expect("Failed to execute schema");
        conn
    }

    #[test]
    fn test_insert_and_list_travailleur() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination) VALUES (?1)",
            rusqlite::params!["Test Etab"],
        )
        .expect("Failed to insert etablissement");

        conn.execute(
            "INSERT INTO travailleur (etablissement_id, nom, prenom, sexe, date_naissance, lieu_naissance, pays_naissance, fonction, date_debut_activite, categorie_reglementaire, numero_adeli_rpps, email, telephone, numero_securite_sociale, numero_porteur_dosimetrie_passive, numero_suivi_medical)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            rusqlite::params![
                1i64,
                "Dupont",
                "Jean",
                Some("M"),
                Some("1980-01-15"),
                Some("Paris"),
                Some("France"),
                Some("Cardiologue"),
                Some("2020-06-01"),
                Some("A"),
                Some("12345678"),
                Some("jean@test.fr"),
                Some("0612345678"),
                Some("1234567890123"),
                Some("DP123456"),
                Some("SM123456"),
            ],
        )
        .expect("Failed to insert travailleur");

        let mut stmt = conn
            .prepare("SELECT id, etablissement_id, nom, prenom FROM travailleur WHERE id = ?1")
            .expect("Failed to prepare");

        let (id, etab_id, nom, prenom): (i64, i64, String, String) = stmt
            .query_row([1i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .expect("Failed to query");

        assert_eq!(id, 1);
        assert_eq!(etab_id, 1);
        assert_eq!(nom, "Dupont");
        assert_eq!(prenom, "Jean");
    }

    #[test]
    fn test_remove_travailleur() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination) VALUES (?1)",
            rusqlite::params!["Test Etab"],
        )
        .expect("Failed to insert etablissement");

        conn.execute(
            "INSERT INTO travailleur (etablissement_id, nom, prenom)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![1i64, "Test", "Worker"],
        )
        .expect("Failed to insert travailleur");

        conn.execute("DELETE FROM travailleur WHERE id = ?1", [1i64])
            .expect("Failed to delete");

        let mut stmt = conn
            .prepare("SELECT COUNT(*) FROM travailleur")
            .expect("Failed to prepare");

        let count: i64 = stmt
            .query_row([], |row| row.get(0))
            .expect("Failed to query");

        assert_eq!(count, 0);
    }

    // ── Numéros de dosimétrie (lot E) ──

    #[test]
    fn numeros_dosimetrie_valides_operationnel_trop_long_refuse() {
        let erreur = super::numeros_dosimetrie_valides(Some("P-1"), Some(&"O".repeat(51)), (None, None)).unwrap_err();

        assert_eq!(erreur, "Le numéro de dosimétrie opérationnelle ne doit pas dépasser 50 caractères.");
    }

    #[test]
    fn numeros_dosimetrie_valides_ancien_numero_long_inchange_accepte() {
        let ancien = "P".repeat(60);

        assert_eq!(super::numeros_dosimetrie_valides(Some(&ancien), None, (Some(&ancien), None)), Ok(()));
    }
}
