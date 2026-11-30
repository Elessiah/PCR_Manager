use crate::db::DbState;
use crate::models::ControleQualite;
use crate::auth_totp;

#[tauri::command]
pub async fn controle_qualite_list(session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<ControleQualite>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations, created_at FROM controle_qualite ORDER BY id")
        .map_err(|e| e.to_string())?;

    let controles = stmt
        .query_map([], |row| {
            Ok(ControleQualite {
                id: row.get(0)?,
                appareil_id: row.get(1)?,
                type_: row.get(2)?,
                date_realisation: row.get(3)?,
                date_echeance: row.get(4)?,
                controle_externe_id: row.get(5)?,
                organisme: row.get(6)?,
                realise_par: row.get(7)?,
                statut: row.get(8)?,
                observations: row.get(9)?,
                created_at: row.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(controles)
}

#[tauri::command]
pub async fn controle_qualite_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<ControleQualite, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations, created_at FROM controle_qualite WHERE id = ?1")
        .map_err(|e| e.to_string())?;

    let controle = stmt
        .query_row([id], |row| {
            Ok(ControleQualite {
                id: row.get(0)?,
                appareil_id: row.get(1)?,
                type_: row.get(2)?,
                date_realisation: row.get(3)?,
                date_echeance: row.get(4)?,
                controle_externe_id: row.get(5)?,
                organisme: row.get(6)?,
                realise_par: row.get(7)?,
                statut: row.get(8)?,
                observations: row.get(9)?,
                created_at: row.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?;

    Ok(controle)
}

const TYPES: [&str; 3] = ["externe", "partiel_interne", "complet_interne"];
const STATUTS: [&str; 3] = ["planifie", "realise", "en_retard"];

fn est_interne(type_: &str) -> bool {
    type_ == "partiel_interne" || type_ == "complet_interne"
}

/// Règles communes à la création et à la modification d'un contrôle qualité :
/// type et statut connus, « Réalisé » ⇔ date de réalisation, réalisation jamais dans le futur.
/// `date_realisation` doit déjà être validée (format ISO).
pub fn verifier_controle(type_: &str, statut: &str, date_realisation: Option<&str>, aujourd_hui: &str) -> Result<(), String> {
    if !TYPES.contains(&type_) {
        return Err("Type de contrôle qualité inconnu : choisissez externe, partiel interne ou complet interne.".into());
    }
    if !STATUTS.contains(&statut) {
        return Err("Statut de contrôle qualité inconnu : choisissez « Planifié », « Réalisé » ou « En retard ».".into());
    }
    match (statut, date_realisation) {
        ("realise", None) => Err("Un contrôle « Réalisé » doit avoir une date de réalisation (ex. 15/03/2025).".into()),
        (s, Some(_)) if s != "realise" => Err(
            "Une date de réalisation est saisie : le contrôle doit avoir le statut « Réalisé », ou effacez la date.".into(),
        ),
        (_, Some(d)) if d > aujourd_hui => Err("La date de réalisation ne peut pas être dans le futur.".into()),
        _ => Ok(()),
    }
}

/// Seul un CQ externe se crée à la main : ses 3 contrôles internes (partiel +3 mois,
/// complet +6 mois, partiel +9 mois) sont générés par le trigger `trg_generer_cq_internes`.
pub fn verifier_creation(type_: &str, controle_externe_id: Option<i64>) -> Result<(), String> {
    if est_interne(type_) || controle_externe_id.is_some() {
        return Err("Les contrôles qualité internes sont planifiés automatiquement après le contrôle externe (partiel à 3 mois, complet à 6 mois, partiel à 9 mois) : saisissez leur réalisation depuis la fiche de l'appareil.".into());
    }
    Ok(())
}

/// Une modification ne change ni le type, ni l'appareil, ni le rattachement d'un contrôle
/// (sinon un cycle n'aurait plus exactement ses 3 contrôles internes).
pub fn verifier_modification(
    conn: &rusqlite::Connection,
    id: i64,
    appareil_id: i64,
    type_: &str,
    controle_externe_id: Option<i64>,
    date_echeance: &str,
) -> Result<(), String> {
    let actuel: Option<(i64, String, Option<i64>, String)> = conn
        .query_row(
            "SELECT appareil_id, type, controle_externe_id, date_echeance FROM controle_qualite WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map(Some)
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
        .map_err(crate::validators::db_err(
            "Impossible d'enregistrer le contrôle qualité",
            "conflit de données.",
            "données liées introuvables. Rechargez la page.",
        ))?;
    let Some((app_actuel, type_actuel, externe_actuel, echeance_actuelle)) = actuel else {
        return Err("Ce contrôle qualité n'existe plus. Rechargez la page.".into());
    };
    if app_actuel != appareil_id || type_actuel != type_ || externe_actuel != controle_externe_id {
        return Err("Le type, l'appareil et le rattachement d'un contrôle qualité ne se modifient pas : supprimez le contrôle externe et saisissez-le à nouveau si besoin.".into());
    }
    // Échéances des internes = jalons du cycle (+3 / +6 / +9 mois), fixées par le trigger.
    if est_interne(type_) && echeance_actuelle != date_echeance {
        return Err("L'échéance d'un contrôle qualité interne est fixée par le cycle (3, 6 ou 9 mois après le contrôle externe) et ne se modifie pas.".into());
    }
    Ok(())
}

fn aujourd_hui() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[tauri::command]
pub async fn controle_qualite_create(
    appareil_id: i64,
    type_: String,
    date_realisation: Option<String>,
    date_echeance: String,
    controle_externe_id: Option<i64>,
    organisme: Option<String>,
    realise_par: Option<String>,
    statut: String,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let date_echeance = crate::validators::required_date_field("La date d'échéance", &date_echeance)?;
    let date_realisation = crate::validators::opt_date_field("Date de réalisation", date_realisation)?;
    verifier_creation(&type_, controle_externe_id)?;
    verifier_controle(&type_, &statut, date_realisation.as_deref(), &aujourd_hui())?;
    let conn = state.get()?;
    conn.execute(
        "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            appareil_id,
            type_,
            date_realisation,
            date_echeance,
            controle_externe_id,
            organisme,
            realise_par,
            statut,
            observations,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer le contrôle qualité",
        "ce contrôle existe déjà.",
        "l'appareil ou le contrôle externe de rattachement n'existe plus. Rechargez la page.",
    ))?;

    Ok(conn.last_insert_rowid())
}

#[tauri::command]
pub async fn controle_qualite_update(
    id: i64,
    appareil_id: i64,
    type_: String,
    date_realisation: Option<String>,
    date_echeance: String,
    controle_externe_id: Option<i64>,
    organisme: Option<String>,
    realise_par: Option<String>,
    statut: String,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let date_echeance = crate::validators::required_date_field("La date d'échéance", &date_echeance)?;
    let date_realisation = crate::validators::opt_date_field("Date de réalisation", date_realisation)?;
    verifier_controle(&type_, &statut, date_realisation.as_deref(), &aujourd_hui())?;
    let conn = state.get()?;
    verifier_modification(&conn, id, appareil_id, &type_, controle_externe_id, &date_echeance)?;
    conn.execute(
        "UPDATE controle_qualite SET appareil_id = ?1, type = ?2, date_realisation = ?3, date_echeance = ?4, controle_externe_id = ?5, organisme = ?6, realise_par = ?7, statut = ?8, observations = ?9 WHERE id = ?10",
        rusqlite::params![
            appareil_id,
            type_,
            date_realisation,
            date_echeance,
            controle_externe_id,
            organisme,
            realise_par,
            statut,
            observations,
            id,
        ],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer le contrôle qualité",
        "ce contrôle existe déjà.",
        "l'appareil ou le contrôle externe de rattachement n'existe plus. Rechargez la page.",
    ))?;

    Ok(())
}

#[tauri::command]
pub async fn controle_qualite_delete(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let err = || crate::validators::db_err(
        "Impossible de supprimer le contrôle qualité",
        "conflit de données.",
        "des données liées empêchent la suppression. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    supprimer_controle_qualite(&tx, id).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

/// Condition SQL « contrôle non réalisé » pour la table (ou l'alias) donné.
macro_rules! non_realise {
    ($t:literal) => {
        concat!("(", $t, ".statut <> 'realise' AND (", $t, ".date_realisation IS NULL OR ", $t, ".date_realisation = ''))")
    };
}

/// Supprime un contrôle qualité. Pour un CQ externe, les internes rattachés non
/// réalisés sont supprimés et les internes réalisés sont détachés
/// (`controle_externe_id = NULL`) pour conserver l'historique.
/// À appeler dans une transaction.
pub fn supprimer_controle_qualite(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute(
        concat!("DELETE FROM controle_qualite WHERE controle_externe_id = ?1 AND ", non_realise!("controle_qualite")),
        [id],
    )?;
    conn.execute(
        "UPDATE controle_qualite SET controle_externe_id = NULL WHERE controle_externe_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [id])?;
    Ok(())
}

/// Supprime les contrôles internes en double, sans jamais toucher un contrôle réalisé.
/// Idempotent. Retourne le nombre de lignes supprimées.
///
/// Règle A — partiels créés par l'ancien formulaire (mai–nov. 2026) en plus du trigger :
/// `partiel_interne` non réalisé, rattaché à un externe ayant plus de 3 internes, échéance
/// à +90/+180/+270 jours (±1 j) de l'échéance de l'externe, et différente des dates
/// générées par le trigger (+3 / +9 mois, avec ou sans bornage au dernier jour du mois).
///
/// Règle B — doublons exacts : entre deux internes non réalisés de même type, même
/// externe et même échéance, on garde le plus ancien (id le plus petit).
pub fn nettoyer_cq_internes_doublons(conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
    const REGLE_A: &str = concat!(
        "SELECT i.id FROM controle_qualite i \
         JOIN controle_qualite e ON e.id = i.controle_externe_id AND e.type = 'externe' \
         WHERE i.type = 'partiel_interne' AND ", non_realise!("i"), " \
           AND (SELECT COUNT(*) FROM controle_qualite x WHERE x.controle_externe_id = e.id) > 3 \
           AND i.date_echeance NOT IN ( \
                 date(e.date_echeance, '+3 months'), \
                 date(e.date_echeance, '+9 months'), \
                 date(e.date_echeance, 'start of month', '+4 months', '-1 day'), \
                 date(e.date_echeance, 'start of month', '+10 months', '-1 day')) \
           AND (abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 90) <= 1 \
             OR abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 180) <= 1 \
             OR abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 270) <= 1)"
    );
    const REGLE_B: &str = concat!(
        "SELECT i.id FROM controle_qualite i \
         WHERE i.controle_externe_id IS NOT NULL \
           AND i.type IN ('partiel_interne', 'complet_interne') AND ", non_realise!("i"), " \
           AND EXISTS (SELECT 1 FROM controle_qualite k \
                       WHERE k.controle_externe_id = i.controle_externe_id \
                         AND k.type = i.type AND k.date_echeance = i.date_echeance \
                         AND k.id < i.id AND ", non_realise!("k"), ")"
    );

    let mut total = 0;
    for regle in [REGLE_A, REGLE_B] {
        // Candidats calculés avant toute suppression (la règle A dépend du nombre d'internes).
        let ids: Vec<i64> = conn
            .prepare(regle)?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            total += conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [id])?;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn init_test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory DB");
        conn.execute_batch(include_str!("../schema.sql"))
            .expect("Failed to execute schema");
        conn
    }

    #[test]
    fn test_trg_generer_cq_internes() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination) VALUES (?1)",
            rusqlite::params!["Test Etab"],
        )
        .expect("Failed to insert etablissement");

        conn.execute(
            "INSERT INTO appareil (etablissement_id, designation, utilisation_partagee) VALUES (?1, ?2, ?3)",
            rusqlite::params![1i64, "Test Device", 0i64],
        )
        .expect("Failed to insert appareil");

        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                1i64,
                "externe",
                "2026-01-15",
                "planifie",
            ],
        )
        .expect("Failed to insert CQ externe");

        let mut stmt = conn
            .prepare("SELECT COUNT(*) FROM controle_qualite WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')")
            .expect("Failed to prepare count");

        let count: i64 = stmt
            .query_row([1i64], |row| row.get(0))
            .expect("Failed to count");

        assert_eq!(count, 3, "Should have 3 internal CQ generated by trigger");

        let mut stmt = conn
            .prepare(
                "SELECT type, date_echeance FROM controle_qualite
                 WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')
                 ORDER BY date_echeance"
            )
            .expect("Failed to prepare fetch");

        let internal_cqs: Vec<(String, String)> = stmt
            .query_map([1i64], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("Failed to query")
            .filter_map(|r| r.ok())
            .collect();

        assert_eq!(internal_cqs.len(), 3);

        assert_eq!(internal_cqs[0].0, "partiel_interne");
        assert_eq!(internal_cqs[0].1, "2026-04-15");

        assert_eq!(internal_cqs[1].0, "complet_interne");
        assert_eq!(internal_cqs[1].1, "2026-07-15");

        assert_eq!(internal_cqs[2].0, "partiel_interne");
        assert_eq!(internal_cqs[2].1, "2026-10-15");

        let mut stmt = conn
            .prepare("SELECT controle_externe_id FROM controle_qualite WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')")
            .expect("Failed to prepare external ref");

        let external_refs: Vec<i64> = stmt
            .query_map([1i64], |row| row.get(0))
            .expect("Failed to query")
            .filter_map(|r| r.ok())
            .collect();

        for external_ref in external_refs {
            assert_eq!(external_ref, 1, "All internal CQ should reference external CQ id=1");
        }
    }

    // ── Helpers ──────────────────────────────────────────────────────────────

    fn db_avec_appareil() -> Connection {
        let conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (1, 1, 'App', 0);",
        ).unwrap();
        conn
    }

    fn inserer_externe(conn: &Connection, date: &str) -> i64 {
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 'externe', ?1, ?1, 'realise')",
            [date],
        ).unwrap();
        conn.last_insert_rowid()
    }

    /// Reproduit l'ancien formulaire : 3 partiels à +90/+180/+270 jours.
    fn inserer_partiels_formulaire(conn: &Connection, externe_id: i64) {
        for jours in [90, 180, 270] {
            conn.execute(
                "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 SELECT 1, 'partiel_interne', date(date_echeance, ?1), id, 'planifie'
                 FROM controle_qualite WHERE id = ?2",
                rusqlite::params![format!("+{} days", jours), externe_id],
            ).unwrap();
        }
    }

    fn internes(conn: &Connection, externe_id: i64) -> Vec<(String, String)> {
        conn.prepare(
            "SELECT type, date_echeance FROM controle_qualite
             WHERE controle_externe_id = ?1 ORDER BY date_echeance, type",
        ).unwrap()
        .query_map([externe_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        .collect::<Result<_, _>>().unwrap()
    }

    fn trigger_attendu(conn: &Connection, externe_id: i64) -> Vec<(String, String)> {
        conn.query_row(
            "SELECT min(date(date_echeance, '+3 months'), date(date_echeance, 'start of month', '+4 months', '-1 day')),
                    min(date(date_echeance, '+6 months'), date(date_echeance, 'start of month', '+7 months', '-1 day')),
                    min(date(date_echeance, '+9 months'), date(date_echeance, 'start of month', '+10 months', '-1 day'))
             FROM controle_qualite WHERE id = ?1",
            [externe_id],
            |r| Ok(vec![
                ("partiel_interne".to_string(), r.get(0)?),
                ("complet_interne".to_string(), r.get(1)?),
                ("partiel_interne".to_string(), r.get(2)?),
            ]),
        ).unwrap()
    }

    #[test]
    fn test_trigger_borne_au_dernier_jour_du_mois() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2025-05-31");
        assert_eq!(internes(&conn, e), vec![
            ("partiel_interne".to_string(), "2025-08-31".to_string()),
            ("complet_interne".to_string(), "2025-11-30".to_string()),
            ("partiel_interne".to_string(), "2026-02-28".to_string()),
        ]);
        let e = inserer_externe(&conn, "2027-05-31"); // 2028 bissextile
        assert_eq!(internes(&conn, e)[2].1, "2028-02-29");
    }

    // ── Trigger suspendu ─────────────────────────────────────────────────────

    #[test]
    fn test_trigger_suspendu_ne_genere_rien() {
        let conn = db_avec_appareil();
        conn.execute("INSERT INTO cq_generation_suspendue (id) VALUES (1)", []).unwrap();
        let e = inserer_externe(&conn, "2026-01-15");
        assert!(internes(&conn, e).is_empty());

        conn.execute("DELETE FROM cq_generation_suspendue", []).unwrap();
        let e2 = inserer_externe(&conn, "2026-02-15");
        assert_eq!(internes(&conn, e2).len(), 3, "le trigger reprend une fois le drapeau retiré");
    }

    // ── Nettoyage ────────────────────────────────────────────────────────────

    #[test]
    fn test_nettoyage_supprime_les_partiels_du_formulaire() {
        let conn = db_avec_appareil();
        let mut externes = vec![];
        // Dates couvrant les cas limites : +3 mois = 89, 91 ou 92 jours.
        for date in ["2026-05-10", "2026-04-15", "2026-02-01", "2026-08-31"] {
            let e = inserer_externe(&conn, date);
            inserer_partiels_formulaire(&conn, e);
            assert_eq!(internes(&conn, e).len(), 6);
            externes.push(e);
        }

        let n = nettoyer_cq_internes_doublons(&conn).unwrap();
        assert_eq!(n, 12);
        for e in &externes {
            let mut attendu = trigger_attendu(&conn, *e);
            attendu.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            assert_eq!(internes(&conn, *e), attendu, "seuls les 3 internes du trigger restent (externe {})", e);
        }

        // Idempotent
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 0);
    }

    #[test]
    fn test_nettoyage_tolere_un_jour_de_decalage() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-06-01");
        for jours in [89, 181, 270] {
            conn.execute(
                "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (1, 'partiel_interne', date('2026-06-01', ?1), ?2, 'planifie')",
                rusqlite::params![format!("+{} days", jours), e],
            ).unwrap();
        }
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 3);
        assert_eq!(internes(&conn, e).len(), 3);
    }

    #[test]
    fn test_nettoyage_ne_touche_jamais_un_controle_realise() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-05-10");
        inserer_partiels_formulaire(&conn, e);
        // L'utilisateur a réalisé le partiel +90 j créé par le formulaire.
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-08-08'
             WHERE controle_externe_id = ?1 AND date_echeance = date('2026-05-10', '+90 days')",
            [e],
        ).unwrap();
        // Un autre a une date de réalisation sans statut à jour : considéré réalisé.
        conn.execute(
            "UPDATE controle_qualite SET date_realisation = '2026-11-01'
             WHERE controle_externe_id = ?1 AND date_echeance = date('2026-05-10', '+180 days')",
            [e],
        ).unwrap();

        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 1, "seul le +270 j non réalisé part");
        assert_eq!(internes(&conn, e).len(), 5);
    }

    #[test]
    fn test_nettoyage_sans_doublon_ne_supprime_rien() {
        let conn = db_avec_appareil();
        // +3 mois = 89 j (01/02) ou 91 j (15/04) : la ligne du trigger tombe dans la
        // fenêtre +90 j ±1, mais l'externe n'a que 3 internes et la date est celle du trigger.
        for date in ["2026-02-01", "2026-04-15"] {
            let e = inserer_externe(&conn, date);
            assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 0);
            assert_eq!(internes(&conn, e).len(), 3);
        }
    }

    #[test]
    fn test_nettoyage_doublons_exacts_garde_le_plus_ancien() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let ids = |conn: &Connection| -> Vec<i64> {
            conn.prepare("SELECT id FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id").unwrap()
                .query_map([e], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let ids_trigger = ids(&conn);
        // Copie exacte des 3 internes (ex. ancien import).
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             SELECT appareil_id, type, date_echeance, controle_externe_id, statut
             FROM controle_qualite WHERE controle_externe_id = ?1",
            [e],
        ).unwrap();
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 3);
        assert_eq!(ids(&conn), ids_trigger);
    }

    // ── Suppression d'un CQ externe ──────────────────────────────────────────

    #[test]
    fn test_suppression_externe_cascade_et_detache_les_realises() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-14'
             WHERE controle_externe_id = ?1 AND date_echeance = '2026-04-15'",
            [e],
        ).unwrap();
        let realise_id: i64 = conn.query_row(
            "SELECT id FROM controle_qualite WHERE date_echeance = '2026-04-15'", [], |r| r.get(0),
        ).unwrap();

        // Sans le correctif, la clé étrangère fait échouer la suppression.
        assert!(conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [e]).is_err());

        supprimer_controle_qualite(&conn, e).unwrap();

        let restants: Vec<(i64, Option<i64>)> = conn
            .prepare("SELECT id, controle_externe_id FROM controle_qualite ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<Result<_, _>>().unwrap();
        assert_eq!(restants, vec![(realise_id, None)], "seul l'interne réalisé reste, détaché");
    }

    #[test]
    fn test_suppression_interne_simple() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let interne: i64 = conn.query_row(
            "SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1", [e], |r| r.get(0),
        ).unwrap();
        supprimer_controle_qualite(&conn, interne).unwrap();
        assert_eq!(internes(&conn, e).len(), 2);
    }
    // ── Règles de saisie (création / modification) ───────────────────────────

    #[test]
    fn test_verifier_controle() {
        let j = "2026-11-30";
        assert!(verifier_controle("partiel_interne", "realise", Some("2026-11-30"), j).is_ok());
        assert!(verifier_controle("complet_interne", "planifie", None, j).is_ok());
        assert!(verifier_controle("externe", "en_retard", None, j).is_ok());
        assert!(verifier_controle("partiel_interne", "realise", None, j).unwrap_err().contains("date de réalisation"));
        assert!(verifier_controle("partiel_interne", "planifie", Some("2026-11-01"), j).unwrap_err().contains("« Réalisé »"));
        assert!(verifier_controle("partiel_interne", "realise", Some("2026-12-01"), j).unwrap_err().contains("futur"));
        assert!(verifier_controle("autre", "realise", Some("2026-11-01"), j).is_err());
        assert!(verifier_controle("externe", "effectue", None, j).is_err());
    }

    #[test]
    fn test_creation_manuelle_d_un_interne_refusee() {
        assert!(verifier_creation("externe", None).is_ok());
        for t in ["partiel_interne", "complet_interne"] {
            assert!(verifier_creation(t, None).unwrap_err().contains("planifiés automatiquement"));
        }
        assert!(verifier_creation("externe", Some(1)).is_err());
    }

    #[test]
    fn test_modification_garde_type_appareil_et_rattachement() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let interne: i64 = conn.query_row(
            "SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1", [e], |r| r.get(0),
        ).unwrap();
        let ech: String = conn.query_row("SELECT date_echeance FROM controle_qualite WHERE id = ?1", [interne], |r| r.get(0)).unwrap();
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech).is_ok());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15").is_ok());
        assert!(verifier_modification(&conn, interne, 1, "complet_interne", Some(e), &ech).is_err());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", None, &ech).is_err());
        assert!(verifier_modification(&conn, interne, 2, "partiel_interne", Some(e), &ech).is_err());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), "2026-12-31").unwrap_err().contains("fixée par le cycle"));
        assert!(verifier_modification(&conn, 9999, 1, "externe", None, "2026-01-15").unwrap_err().contains("n'existe plus"));
        // Toujours exactement 3 internes rattachés.
        assert_eq!(internes(&conn, e).len(), 3);
    }
}
