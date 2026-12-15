//! Page « Paramètres » (lot W2) : rappel de sauvegarde.
//!
//! « Dernière sauvegarde : il y a N jours » et avertissement non bloquant au-delà de
//! `JOURS_RAPPEL` jours, ou de `MODIFICATIONS_RAPPEL` créations / modifications / suppressions
//! depuis la dernière sauvegarde chiffrée (décision W2-Q10). Données : table `sauvegarde_suivi`.

use crate::auth_totp::{ensure_authenticated, SessionState};
use crate::db::DbState;
use rusqlite::Connection;

pub const JOURS_RAPPEL: i64 = 30;
pub const MODIFICATIONS_RAPPEL: i64 = 50;

#[derive(Debug, serde::Serialize, PartialEq)]
pub struct EtatSauvegarde {
    /// Date (ISO AAAA-MM-JJ) de la dernière sauvegarde, `None` si aucune.
    pub derniere_sauvegarde: Option<String>,
    /// Jours écoulés depuis la dernière sauvegarde.
    pub jours: Option<i64>,
    pub modifications: i64,
    /// Avertissement à afficher (non bloquant).
    pub rappel: bool,
}

/// Seuils du rappel : aucune sauvegarde, plus de 30 jours, ou au moins 50 modifications.
pub fn rappel_necessaire(jours: Option<i64>, modifications: i64) -> bool {
    match jours {
        None => true,
        Some(j) => j > JOURS_RAPPEL || modifications >= MODIFICATIONS_RAPPEL,
    }
}

pub fn lire_etat(conn: &Connection) -> rusqlite::Result<EtatSauvegarde> {
    let (date, jours, modifications) = conn
        .query_row(
            "SELECT date(derniere_sauvegarde), \
                    CAST(julianday('now') - julianday(derniere_sauvegarde) AS INTEGER), \
                    modifications FROM sauvegarde_suivi WHERE id = 1",
            [],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, i64>(2)?)),
        )
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok((None, None, 0)),
            e => Err(e),
        })?;
    Ok(EtatSauvegarde { rappel: rappel_necessaire(jours, modifications), derniere_sauvegarde: date, jours, modifications })
}

/// Sauvegarde chiffrée enregistrée : date du jour, compteur remis à zéro.
pub fn noter_sauvegarde(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO sauvegarde_suivi (id, derniere_sauvegarde, modifications) VALUES (1, datetime('now'), 0) \
         ON CONFLICT(id) DO UPDATE SET derniere_sauvegarde = excluded.derniere_sauvegarde, modifications = 0",
        [],
    )
    .map(|_| ())
}

#[tauri::command]
pub async fn sauvegarde_etat(
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, SessionState>,
) -> Result<EtatSauvegarde, String> {
    ensure_authenticated(&session)?;
    let conn = state.get()?;
    lire_etat(&conn).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut c).unwrap();
        c
    }

    #[test]
    fn seuils_du_rappel() {
        assert!(rappel_necessaire(None, 0), "jamais sauvegardé");
        assert!(!rappel_necessaire(Some(0), 0));
        assert!(!rappel_necessaire(Some(30), 49));
        assert!(rappel_necessaire(Some(31), 0), "plus de 30 jours");
        assert!(rappel_necessaire(Some(1), 50), "50 modifications");
    }

    #[test]
    fn migration_cree_le_suivi_sans_sauvegarde() {
        let c = base();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert!(v >= 12);
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.derniere_sauvegarde, None);
        assert!(e.rappel);
    }

    #[test]
    fn ecritures_du_journal_comptees_lectures_non() {
        let c = base();
        let avant = lire_etat(&c).unwrap().modifications;
        crate::db::journaliser(&c, "CREATION", "travailleur", Some(1), false).unwrap();
        crate::db::journaliser(&c, "MODIFICATION", "travailleur", Some(1), false).unwrap();
        crate::db::journaliser(&c, "SUPPRESSION", "travailleur", Some(1), false).unwrap();
        crate::db::journaliser(&c, "LECTURE", "travailleur", Some(1), true).unwrap();
        assert_eq!(lire_etat(&c).unwrap().modifications, avant + 3);
    }

    #[test]
    fn sauvegarde_remet_le_compteur_a_zero() {
        let c = base();
        for _ in 0..60 {
            crate::db::journaliser(&c, "MODIFICATION", "appareil", Some(1), false).unwrap();
        }
        noter_sauvegarde(&c).unwrap();
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.modifications, 0);
        assert_eq!(e.jours, Some(0));
        assert!(!e.rappel);
        assert_eq!(e.derniere_sauvegarde.unwrap().len(), 10, "AAAA-MM-JJ");
        for _ in 0..50 {
            crate::db::journaliser(&c, "CREATION", "appareil", Some(1), false).unwrap();
        }
        assert!(lire_etat(&c).unwrap().rappel);
    }

    #[test]
    fn plus_de_30_jours_rappel() {
        let c = base();
        c.execute("UPDATE sauvegarde_suivi SET derniere_sauvegarde = datetime('now', '-31 days'), modifications = 0", []).unwrap();
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.jours, Some(31));
        assert!(e.rappel);
        c.execute("UPDATE sauvegarde_suivi SET derniere_sauvegarde = datetime('now', '-30 days')", []).unwrap();
        assert!(!lire_etat(&c).unwrap().rappel);
    }
}
