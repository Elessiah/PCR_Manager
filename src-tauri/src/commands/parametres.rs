//! Page « Paramètres » (lot W2) : rappel de sauvegarde ; captures d'écran (lot W5).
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
    // Date et jours en heure locale (horodatage enregistré en UTC) : « aujourd'hui » et le seuil
    // de 30 jours changent à minuit en France, pas à 1 h ou 2 h.
    let (date, jours, modifications) = conn
        .query_row(
            "SELECT date(derniere_sauvegarde, 'localtime'), \
                    CAST(julianday(date('now', 'localtime')) - julianday(date(derniere_sauvegarde, 'localtime')) AS INTEGER), \
                    MAX(modifications - modifications_sauvegardees, 0) FROM sauvegarde_suivi WHERE id = 1",
            [],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, i64>(2)?)),
        )
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok((None, None, 0)),
            e => Err(e),
        })?;
    Ok(EtatSauvegarde { rappel: rappel_necessaire(jours, modifications), derniere_sauvegarde: date, jours, modifications })
}

/// État de la base au moment où une sauvegarde est préparée : horodatage (UTC) et compteur
/// d'écritures. Une sauvegarde ne contient que les écritures faites jusque-là.
#[derive(Debug, Clone, PartialEq)]
pub struct Instantane {
    horodatage: String,
    modifications: i64,
    /// Base dont vient l'instantané (`GENERATION_BASE`) : jamais noté dans une autre base.
    generation: u64,
}

/// Numéro de la base courante, changé quand la base est remplacée (réinitialisation, base
/// illisible mise de côté) : un instantané de l'ancienne base n'est jamais noté dans la nouvelle.
static GENERATION_BASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn generation_courante() -> u64 {
    GENERATION_BASE.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn instantane(conn: &Connection) -> rusqlite::Result<Instantane> {
    let generation = generation_courante();
    conn.query_row(
        "SELECT datetime('now'), COALESCE((SELECT modifications FROM sauvegarde_suivi WHERE id = 1), 0)",
        [],
        |r| Ok(Instantane { horodatage: r.get(0)?, modifications: r.get(1)?, generation }),
    )
}

/// Sauvegardes préparées (jeton → instantané), en mémoire : enregistrer un fichier préparé plus
/// tôt ne compte que ce qu'il contient. Bornée (les plus anciennes sont oubliées).
static PREPARATIONS: std::sync::LazyLock<parking_lot::Mutex<Vec<(String, Instantane)>>> =
    std::sync::LazyLock::new(|| parking_lot::Mutex::new(Vec::new()));
const PREPARATIONS_MAX: usize = 16;

pub fn noter_preparation(jeton: &str, inst: Instantane) {
    let mut p = PREPARATIONS.lock();
    p.retain(|(j, _)| j != jeton);
    if p.len() >= PREPARATIONS_MAX {
        p.remove(0);
    }
    p.push((jeton.to_string(), inst));
}

fn preparation(jeton: &str) -> Option<Instantane> {
    PREPARATIONS.lock().iter().find(|(j, _)| j == jeton).map(|(_, i)| i.clone())
}

/// Sauvegarde préparée `jeton` enregistrée : la date et le compteur deviennent ceux de sa
/// préparation, seulement si elle est plus récente que la dernière sauvegarde notée (un ancien
/// fichier enregistré de nouveau ne fait pas disparaître le rappel).
pub fn noter_sauvegarde(conn: &Connection, jeton: &str) -> rusqlite::Result<()> {
    let Some(inst) = preparation(jeton) else { return Ok(()) };
    noter_instantane(conn, &inst)
}

/// Sauvegardes enregistrées pendant que la base était fermée (verrouillage entre la préparation
/// et l'enregistrement) : notées à la connexion suivante (`noter_en_attente`).
/// Seule la plus récente est gardée (`noter_instantane` ne garde que la plus récente).
static A_NOTER: parking_lot::Mutex<Option<Instantane>> = parking_lot::Mutex::new(None);

/// Base fermée au moment de l'enregistrement : la sauvegarde `jeton` sera notée à la connexion.
pub fn noter_plus_tard(jeton: &str) {
    if let Some(inst) = preparation(jeton) {
        // Instantané d'une base remplacée : jamais noté, il ne remplace pas celui de la base
        // courante en attente.
        if inst.generation != generation_courante() {
            return;
        }
        let mut a = A_NOTER.lock();
        let garder = match a.as_ref() {
            Some(prec) => prec.generation != inst.generation || prec.horodatage <= inst.horodatage,
            None => true,
        };
        if garder {
            *a = Some(inst);
        }
    }
}

/// Connexion réussie : note la sauvegarde enregistrée base fermée. Une erreur la garde.
pub fn noter_en_attente(conn: &Connection) {
    let mut a = A_NOTER.lock();
    if a.as_ref().is_some_and(|inst| noter_instantane(conn, inst).is_ok()) {
        *a = None;
    }
}

/// Base remplacée (réinitialisation, base illisible mise de côté) : rien de l'ancienne base
/// n'est noté dans la nouvelle, même une sauvegarde qui se termine plus tard.
pub fn oublier_en_attente() {
    GENERATION_BASE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    *A_NOTER.lock() = None;
}

fn noter_instantane(conn: &Connection, inst: &Instantane) -> rusqlite::Result<()> {
    if inst.generation != generation_courante() {
        return Ok(());
    }
    conn.execute(
        "UPDATE sauvegarde_suivi SET derniere_sauvegarde = ?1, modifications_sauvegardees = ?2 \
         WHERE id = 1 AND (derniere_sauvegarde IS NULL OR derniere_sauvegarde < ?1)",
        rusqlite::params![inst.horodatage, inst.modifications],
    )
    .map(|_| ())
}

/// Sauvegarde importée (restauration) : ses lignes ne comptent pas comme des écritures à
/// sauvegarder ; compteur remis à 0 et date de dernière sauvegarde = date du fichier importé
/// (décision utilisateur du 15/12/2026, 16 h 30). Date illisible ou dans le futur : maintenant.
/// À appeler dans la transaction d'import, après l'import.
pub fn noter_import(conn: &Connection, exported_at: &str) -> rusqlite::Result<()> {
    let maintenant = chrono::Utc::now();
    let date = chrono::DateTime::parse_from_rfc3339(exported_at.trim())
        .map(|d| d.with_timezone(&chrono::Utc))
        .ok()
        .filter(|d| *d <= maintenant)
        .unwrap_or(maintenant);
    conn.execute(
        "UPDATE sauvegarde_suivi SET derniere_sauvegarde = ?1, modifications_sauvegardees = modifications WHERE id = 1",
        [date.format("%Y-%m-%d %H:%M:%S").to_string()],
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

pub const MESSAGE_CAPTURES_NON_ENREGISTRE: &str =
    "Le réglage des captures d'écran n'a pas pu être enregistré : il reste tel qu'il était.";

/// Lot W5 : vrai si la fenêtre est exclue des captures d'écran (réglage par défaut). État relu
/// sur la fenêtre (Windows) ; si elle ne correspond pas au réglage, il est appliqué de nouveau,
/// sinon erreur (jamais « exclue » affiché pour une fenêtre qui ne l'est pas).
#[tauri::command]
pub async fn captures_ecran_etat(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
) -> Result<bool, String> {
    let _garde = verrou_captures_authentifie(&session).await?;
    crate::durcissement::etat_exclusion_captures(&app).await
}

/// Verrou du réglage des captures, pris seulement pour une session ouverte, vérifiée avant ET
/// après l'attente : une réinitialisation (qui ferme la session puis prend ce verrou) a pu
/// passer pendant l'attente ; rien n'est alors lu, écrit ni appliqué.
async fn verrou_captures_authentifie(
    session: &SessionState,
) -> Result<impl Sized + 'static, String> {
    ensure_authenticated(session)?;
    let garde = crate::durcissement::VERROU_CAPTURES.lock().await;
    ensure_authenticated(session)?;
    Ok(garde)
}

/// Lot W5 : exclut (`exclure`) ou autorise les captures d'écran de la fenêtre. Appliqué à la
/// fenêtre et vérifié, puis enregistré pour les lancements suivants ; si l'enregistrement
/// échoue, la fenêtre revient à l'état précédent. Rend l'état final (vrai : exclue).
#[tauri::command]
pub async fn captures_ecran_definir(
    exclure: bool,
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
) -> Result<bool, String> {
    use tauri::Manager;
    let _garde = verrou_captures_authentifie(&session).await?;
    let dossier = app.path().app_local_data_dir().map_err(|_| MESSAGE_CAPTURES_NON_ENREGISTRE.to_string())?;
    let avant = crate::durcissement::exclusion_captures_demandee(Some(&dossier));
    if let Err(e) = crate::durcissement::appliquer_exclusion_captures(&app, exclure).await {
        // Délai dépassé ou relecture différente : la fenêtre a pu changer (ou changera quand
        // la closure en file s'exécutera). L'état enregistré redevient l'état voulu, que toute
        // closure en file appliquera.
        let _ = crate::durcissement::appliquer_exclusion_captures(&app, avant).await;
        return Err(e);
    }
    let d = dossier.clone();
    let enregistre = tauri::async_runtime::spawn_blocking(move || crate::durcissement::enregistrer_exclusion_captures(&d, exclure))
        .await
        .map_err(|_| MESSAGE_CAPTURES_NON_ENREGISTRE.to_string())
        .and_then(|r| r.map_err(|_| MESSAGE_CAPTURES_NON_ENREGISTRE.to_string()));
    if let Err(e) = enregistre {
        // Fenêtre remise comme le fichier l'indique (jamais moins protégée que le réglage enregistré).
        let _ = crate::durcissement::appliquer_exclusion_captures(&app, avant).await;
        return Err(e);
    }
    Ok(exclure)
}

#[cfg(test)]
mod tests {
    /// Les tests partagent l'état global (préparations, base courante) : un à la fois.
    static VERROU_TESTS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    use super::*;

    fn base() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut c).unwrap();
        c
    }

    #[test]
    fn verrou_captures_refuse_une_session_fermee_pendant_l_attente() {
        let _g = VERROU_TESTS.lock();
        let session = SessionState::new();
        tauri::async_runtime::block_on(async {
            // Session fermée : refus immédiat.
            assert!(verrou_captures_authentifie(&session).await.is_err());
            *session.authenticated.lock() = true;
            // Session ouverte : verrou pris puis rendu.
            drop(verrou_captures_authentifie(&session).await.unwrap());
            // Une réinitialisation tient le verrou et ferme la session : la commande en attente
            // est refusée une fois le verrou rendu.
            let reinit = crate::durcissement::VERROU_CAPTURES.lock().await;
            let session = std::sync::Arc::new(session);
            let s2 = session.clone();
            let attente = tauri::async_runtime::spawn(async move { verrou_captures_authentifie(&s2).await.map(drop) });
            // Laisse la commande passer le premier contrôle et attendre le verrou.
            tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(100))).await.unwrap();
            *session.authenticated.lock() = false;
            drop(reinit);
            assert!(attente.await.unwrap().is_err());
        });
    }

    #[test]
    fn seuils_du_rappel() {
        let _g = VERROU_TESTS.lock();
        assert!(rappel_necessaire(None, 0), "jamais sauvegardé");
        assert!(!rappel_necessaire(Some(0), 0));
        assert!(!rappel_necessaire(Some(30), 49));
        assert!(rappel_necessaire(Some(31), 0), "plus de 30 jours");
        assert!(rappel_necessaire(Some(1), 50), "50 modifications");
    }

    #[test]
    fn migration_cree_le_suivi_sans_sauvegarde() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert!(v >= 12);
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.derniere_sauvegarde, None);
        assert!(e.rappel);
    }

    /// Une écriture réelle dans une table de données (établissement n°1 du jeu de démonstration).
    fn ecrire(c: &Connection) {
        c.execute("UPDATE etablissement SET denomination = denomination || 'x' WHERE id = 1", []).unwrap();
    }

    fn modifications(c: &Connection) -> i64 {
        c.query_row("SELECT modifications FROM sauvegarde_suivi WHERE id = 1", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn modification_comptee_une_fois_malgre_le_declencheur_updated_at() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let avant = modifications(&c);
        ecrire(&c);
        assert_eq!(modifications(&c), avant + 1);
    }

    #[test]
    fn journal_d_acces_ne_compte_pas() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let avant = modifications(&c);
        crate::db::journaliser(&c, "MODIFICATION", "travailleur", Some(1), false).unwrap();
        crate::db::journaliser(&c, "LECTURE", "travailleur", Some(1), true).unwrap();
        assert_eq!(modifications(&c), avant);
    }

    #[test]
    fn affectation_non_journalisee_comptee_a_la_creation_et_a_la_suppression() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let (t, a): (i64, i64) = c
            .query_row(
                "SELECT t.id, a.id FROM travailleur t, appareil a \
                 WHERE NOT EXISTS (SELECT 1 FROM travailleur_appareil x WHERE x.travailleur_id = t.id AND x.appareil_id = a.id) LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let avant = modifications(&c);
        c.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)", [t, a]).unwrap();
        c.execute("DELETE FROM travailleur_appareil WHERE travailleur_id = ?1 AND appareil_id = ?2", [t, a]).unwrap();
        assert_eq!(modifications(&c), avant + 2);
    }

    #[test]
    fn mise_a_jour_sans_changement_ne_compte_pas() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let avant = modifications(&c);
        c.execute("UPDATE etablissement SET denomination = denomination WHERE id = 1", []).unwrap();
        assert_eq!(modifications(&c), avant);
    }

    #[test]
    fn ancien_declencheur_du_journal_retire() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name = 'trg_sauvegarde_suivi_modification'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn sauvegarde_remet_le_compteur_a_zero() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        for _ in 0..60 {
            ecrire(&c);
        }
        noter_preparation("jeton-zero", instantane(&c).unwrap());
        noter_sauvegarde(&c, "jeton-zero").unwrap();
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.modifications, 0);
        assert_eq!(e.jours, Some(0));
        assert!(!e.rappel);
        assert_eq!(e.derniere_sauvegarde.unwrap().len(), 10, "AAAA-MM-JJ");
        for _ in 0..50 {
            ecrire(&c);
        }
        assert!(lire_etat(&c).unwrap().rappel);
    }

    #[test]
    fn import_ne_compte_pas_et_prend_la_date_du_fichier() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        for _ in 0..60 {
            ecrire(&c);
        }
        noter_import(&c, "2026-03-10T23:30:00+01:00").unwrap();
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.modifications, 0);
        let brut: String = c.query_row("SELECT derniere_sauvegarde FROM sauvegarde_suivi", [], |r| r.get(0)).unwrap();
        assert_eq!(brut, "2026-03-10 22:30:00", "UTC, comme une sauvegarde");
        ecrire(&c);
        assert_eq!(lire_etat(&c).unwrap().modifications, 1, "écritures suivantes comptées");
    }

    #[test]
    fn import_date_illisible_ou_future_vaut_maintenant() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        for date in ["pas une date", "", "2999-01-01T00:00:00Z"] {
            c.execute("UPDATE sauvegarde_suivi SET derniere_sauvegarde = NULL", []).unwrap();
            noter_import(&c, date).unwrap();
            let e = lire_etat(&c).unwrap();
            assert_eq!(e.jours, Some(0), "{date}");
            assert_eq!(e.modifications, 0);
        }
    }

    #[test]
    fn instantane_d_une_base_remplacee_ne_chasse_pas_celui_de_la_base_courante() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        oublier_en_attente();
        let ancienne = Instantane { horodatage: "2999-01-01 00:00:00".into(), modifications: 0, generation: generation_courante() };
        noter_preparation("jeton-ancienne-base", ancienne);
        oublier_en_attente(); // base remplacée
        noter_preparation("jeton-base-courante", instantane(&c).unwrap());
        noter_plus_tard("jeton-base-courante");
        noter_plus_tard("jeton-ancienne-base"); // enregistrement lent terminé après
        noter_en_attente(&c);
        assert!(lire_etat(&c).unwrap().derniere_sauvegarde.is_some(), "sauvegarde de la base courante notée");
    }

    #[test]
    fn plus_de_30_jours_rappel() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        c.execute("UPDATE sauvegarde_suivi SET derniere_sauvegarde = datetime('now', '-31 days'), modifications_sauvegardees = modifications", []).unwrap();
        let e = lire_etat(&c).unwrap();
        assert_eq!(e.jours, Some(31));
        assert!(e.rappel);
        c.execute("UPDATE sauvegarde_suivi SET derniere_sauvegarde = datetime('now', '-30 days')", []).unwrap();
        assert!(!lire_etat(&c).unwrap().rappel);
    }

    #[test]
    fn ecritures_apres_la_preparation_restent_a_sauvegarder() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        ecrire(&c);
        noter_preparation("jeton-tardif", instantane(&c).unwrap());
        for _ in 0..40 {
            ecrire(&c);
        }
        noter_sauvegarde(&c, "jeton-tardif").unwrap();
        assert_eq!(lire_etat(&c).unwrap().modifications, 40);
    }

    #[test]
    fn ancienne_preparation_enregistree_apres_une_plus_recente_ignoree() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        let generation = generation_courante();
        let ancienne = Instantane { horodatage: "2026-01-01 10:00:00".into(), modifications: 0, generation };
        let recente = Instantane { horodatage: "2026-02-01 10:00:00".into(), modifications: 5, generation };
        noter_instantane(&c, &recente).unwrap();
        noter_instantane(&c, &ancienne).unwrap();
        let (date, sauvees): (String, i64) = c
            .query_row("SELECT derniere_sauvegarde, modifications_sauvegardees FROM sauvegarde_suivi", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(date, "2026-02-01 10:00:00");
        assert_eq!(sauvees, 5);
    }

    #[test]
    fn sauvegarde_enregistree_base_fermee_notee_a_la_connexion_suivante() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        oublier_en_attente();
        noter_preparation("jeton-ferme", instantane(&c).unwrap());
        noter_plus_tard("jeton-ferme");
        assert_eq!(lire_etat(&c).unwrap().derniere_sauvegarde, None);
        noter_en_attente(&c);
        assert!(lire_etat(&c).unwrap().derniere_sauvegarde.is_some());
        assert!(A_NOTER.lock().is_none());
    }

    #[test]
    fn sauvegarde_de_l_ancienne_base_jamais_notee_dans_la_nouvelle() {
        let _g = VERROU_TESTS.lock();
        let ancienne = base();
        noter_preparation("jeton-ancienne", instantane(&ancienne).unwrap());
        // Réinitialisation pendant l'enregistrement, qui se termine base fermée ensuite.
        oublier_en_attente();
        noter_plus_tard("jeton-ancienne");
        let nouvelle = base();
        noter_en_attente(&nouvelle);
        assert_eq!(lire_etat(&nouvelle).unwrap().derniere_sauvegarde, None);
        // Instantané déjà en attente au moment du changement de base : ignoré aussi.
        let inst = instantane(&nouvelle).unwrap();
        noter_preparation("jeton-x", inst);
        noter_plus_tard("jeton-x");
        oublier_en_attente();
        noter_en_attente(&nouvelle);
        assert_eq!(lire_etat(&nouvelle).unwrap().derniere_sauvegarde, None);
    }

    #[test]
    fn jeton_inconnu_ne_change_rien() {
        let _g = VERROU_TESTS.lock();
        let c = base();
        noter_sauvegarde(&c, "jeton-jamais-prepare").unwrap();
        assert_eq!(lire_etat(&c).unwrap().derniere_sauvegarde, None);
    }
}
