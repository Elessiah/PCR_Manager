//! Réinitialisation complète de PCR Manager depuis l'écran de connexion (lot L, décision du
//! 06/12/2026) : « Code perdu ? Réinitialiser l'application ».
//!
//! Efface TOUTES les données du poste (base SQLCipher et ses copies mises de côté, documents
//! joints stockés en clair, éléments du trousseau, clé Secure Enclave du mode Mac, fichiers
//! d'état) puis l'application revient à la première configuration, comme une installation neuve.
//! Seule une sauvegarde chiffrée faite auparavant permet de retrouver les données.
//!
//! Volontairement accessible SANS authentification (c'est le but : code perdu) ; la seule
//! protection est le mot de confirmation `EFFACER`, vérifié ici, qui évite une erreur de
//! manipulation. Accès physique au Mac = possibilité d'effacer, jamais de lire.
//!
//! Ordre (reprenable, jamais silencieux) :
//! 1. marqueur `reinitialisation_en_cours` (si impossible : rien n'est effacé) ; tant qu'il
//!    existe, aucune base n'est ouverte et le démarrage affiche « réinitialisation inachevée » ;
//! 2. base fermée, secrets effacés de la mémoire, session fermée (fait par la commande) ;
//! 3. documents joints (en clair : en premier) ;
//! 4. base `pcr.db` (+ `-wal`, `-shm`, `-journal`) et copies `pcr.db.illisible-*` ;
//! 5. éléments du trousseau (`secrets_v2`, anciens `db_encryption_key` et `totp_secret`) ;
//! 6. clé Secure Enclave du mode Mac ;
//! 7. fichiers d'état (marqueur TOTP, migration, clés enveloppées, appairages iPhone…) ;
//! 8. marqueur retiré seulement si TOUT a réussi. Sinon : message listant les étapes en échec,
//!    et la réinitialisation peut être relancée (chaque étape tolère un élément déjà absent).
//!
//! Aucune donnée n'est renvoyée ni journalisée : les messages ne citent que des étapes.

use crate::keychain::{Keychain, LEGACY_STALE_FILE, MIGRATION_PENDING_FILE, TOTP_MARKER_FILE};
use std::path::Path;
use tauri::Manager;

/// Mot à saisir pour confirmer la réinitialisation.
pub const MOT_CONFIRMATION: &str = "EFFACER";

/// Fichier non secret : une réinitialisation a commencé et n'est pas terminée.
pub const MARQUEUR_REINITIALISATION: &str = "reinitialisation_en_cours";

/// Fichiers d'état de l'application (hors base et documents), tous effacés.
/// `wrapped_db_key.bin` et `pairings_meta.json` viennent de l'ancien mode iPhone (retiré du
/// code) : effacés s'il en reste.
pub const FICHIERS_ETAT: &[&str] = &[
    TOTP_MARKER_FILE,
    MIGRATION_PENDING_FILE,
    LEGACY_STALE_FILE,
    "mac_wrapped_db_key.bin",
    "mac_wrapped_db_key.bin.tmp",
    "wrapped_db_key.bin",
    "wrapped_db_key.bin.tmp",
    "pairings_meta.json",
];

/// Message affiché au démarrage (et à toute ouverture de la base) tant que la réinitialisation
/// n'est pas terminée.
pub const MESSAGE_INACHEVEE: &str = "Une réinitialisation de PCR Manager a été commencée mais n'est pas terminée : certaines données peuvent encore se trouver sur ce Mac. Cliquez « Code perdu ? Réinitialiser l'application » ci-dessous et saisissez EFFACER pour la terminer.";

pub const MESSAGE_MOT_INCORRECT: &str =
    "Saisissez exactement le mot EFFACER pour confirmer la réinitialisation.";

const MESSAGE_DOSSIER_INACCESSIBLE: &str = "Réinitialisation impossible : le dossier de données de PCR Manager n'est pas accessible en écriture. Rien n'a été effacé.";

/// Vrai si le mot de confirmation est correct (espaces, tabulations et retours à la ligne autour
/// tolérés, majuscules exigées). Même règle que `src/modules/auth/reinitialisation.ts`.
pub fn confirmation_valide(mot: &str) -> bool {
    mot.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n')) == MOT_CONFIRMATION
}

/// Refuse une ouverture de base ou une authentification pendant une réinitialisation inachevée.
pub fn refuser_si_inachevee(app: &tauri::AppHandle) -> Result<(), String> {
    if inachevee(&crate::db::app_data_dir(app)) {
        return Err(MESSAGE_INACHEVEE.into());
    }
    Ok(())
}

/// Vrai si une réinitialisation est commencée et non terminée dans `dir`.
pub fn inachevee(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join(MARQUEUR_REINITIALISATION)).is_ok()
}

fn poser_marqueur(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(dir.join(MARQUEUR_REINITIALISATION), b"1"))
        .map_err(|_| MESSAGE_DOSSIER_INACCESSIBLE.to_string())
}

/// Supprime `path` quel qu'il soit (fichier, dossier, lien symbolique : le lien seul, jamais sa
/// cible). Absent = réussite.
fn supprimer(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    }
}

/// Fichiers de la base : `pcr.db`, ses fichiers annexes et les copies mises de côté
/// (`pcr.db.illisible-*` et leurs annexes) : tout nom commençant par `pcr.db`.
fn supprimer_base(dir: &Path) -> std::io::Result<()> {
    let entrees = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        r => r?,
    };
    let mut premiere_erreur = None;
    for entree in entrees {
        // Une entrée illisible n'arrête pas le nettoyage des autres.
        let entree = match entree {
            Ok(e) => e,
            Err(e) => {
                premiere_erreur.get_or_insert(e);
                continue;
            }
        };
        if est_fichier_de_base(&entree.file_name().to_string_lossy())
            && let Err(e) = supprimer(&entree.path())
        {
            premiere_erreur.get_or_insert(e);
        }
    }
    premiere_erreur.map_or(Ok(()), Err)
}

fn est_fichier_de_base(nom: &str) -> bool {
    nom.starts_with("pcr.db")
}

/// Vérification finale avant de retirer le marqueur : plus aucun document ni fichier de base
/// (une écriture tardive ne doit jamais laisser un document en clair sans le signaler).
fn reste_des_donnees(dir: &Path) -> (bool, bool) {
    let documents = std::fs::symlink_metadata(dir.join("documents")).is_ok();
    let base = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
        Ok(entrees) => entrees
            .map(|e| e.map(|e| est_fichier_de_base(&e.file_name().to_string_lossy())))
            .any(|r| r.unwrap_or(true)),
    };
    (documents, base)
}

/// Efface tout ce que PCR Manager a stocké pour ce poste. `supprimer_cle_se` efface la clé
/// Secure Enclave du mode Mac (remplaçable en test). La base doit être fermée par l'appelant.
/// Erreur : marqueur impossible à poser (rien n'a été effacé), ou liste des étapes en échec
/// (le marqueur reste, la réinitialisation est à relancer). Chaque étape est tentée même si
/// une précédente a échoué.
pub fn effacer_tout(
    dir: &Path,
    kc: &Keychain,
    supprimer_cle_se: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    poser_marqueur(dir)?;

    const ECHEC_DOCUMENTS: &str = "documents joints (dossier « documents », stockés en clair)";
    const ECHEC_BASE: &str = "base de données (fichiers « pcr.db »)";
    let mut echecs: Vec<&str> = Vec::new();
    if supprimer(&dir.join("documents")).is_err() {
        echecs.push(ECHEC_DOCUMENTS);
    }
    if supprimer_base(dir).is_err() {
        echecs.push(ECHEC_BASE);
    }
    if kc.effacer_elements().is_err() {
        echecs.push("éléments « PCRManager » du trousseau macOS");
    }
    if supprimer_cle_se().is_err() {
        echecs.push("clé de déverrouillage Mac (Secure Enclave)");
    }
    // Tous les fichiers sont tentés (pas d'arrêt au premier échec).
    let etat_echecs = FICHIERS_ETAT
        .iter()
        .filter(|f| supprimer(&dir.join(f)).is_err())
        .count();
    if etat_echecs > 0 {
        echecs.push("fichiers d'état de l'application");
    }

    let (documents_restants, base_restante) = reste_des_donnees(dir);
    if documents_restants && !echecs.contains(&ECHEC_DOCUMENTS) {
        echecs.push(ECHEC_DOCUMENTS);
    }
    if base_restante && !echecs.contains(&ECHEC_BASE) {
        echecs.push(ECHEC_BASE);
    }

    if echecs.is_empty() {
        // Dernière étape : sans marqueur, l'application repart en première configuration.
        if supprimer(&dir.join(MARQUEUR_REINITIALISATION)).is_ok() {
            return Ok(());
        }
        echecs.push("marqueur de réinitialisation");
    }
    Err(format!(
        "La réinitialisation n'est pas terminée. Non effacé : {}. Fermez les autres programmes qui utilisent ces fichiers ; pour le trousseau, cliquez « Autoriser » quand macOS le demande (ou supprimez les éléments « PCRManager » dans l'app Trousseau d'accès). Puis relancez la réinitialisation : les éléments déjà effacés sont ignorés.",
        echecs.join(" ; ")
    ))
}

/// Réinitialise l'application. Sans authentification (code perdu) : seul le mot `EFFACER`,
/// vérifié ici, est exigé. Ne renvoie aucune donnée.
///
/// Exception explicite à la règle « toute commande de données commence par
/// `ensure_authenticated` » (CLAUDE.md) : décision de l'utilisateur du 06/12/2026 (TODO.md,
/// lot L), confirmée sans autre protection. La commande ne lit et ne renvoie aucune donnée :
/// elle ne peut qu'effacer. Les commandes d'ouverture et d'authentification prennent le même
/// verrou (`StartupLock`) : aucune connexion ne peut se terminer pendant l'effacement.
#[tauri::command]
pub async fn reinitialiser_application(
    confirmation: String,
    app: tauri::AppHandle,
    session: tauri::State<'_, crate::auth_totp::SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    if !confirmation_valide(&confirmation) {
        return Err(MESSAGE_MOT_INCORRECT.into());
    }
    // Jamais le dossier courant par défaut : sans dossier de données connu, rien n'est effacé.
    let dir = app.path().app_local_data_dir().map_err(|_| {
        "Réinitialisation impossible : dossier de données de PCR Manager introuvable. Rien n'a été effacé.".to_string()
    })?;
    // Aucune ouverture de base ni authentification pendant la réinitialisation.
    let _guard = lock.0.lock().await;

    // Marqueur posé d'abord : s'il ne peut pas l'être, rien n'est modifié (session comprise).
    // Posé AVANT la fermeture de la base : une commande en cours garde la base jusqu'à sa fin,
    // mais plus aucune ne peut la rouvrir ensuite (`db::open_and_migrate`).
    poser_marqueur(&dir)?;

    // Session fermée et secret TOTP en attente effacé.
    *session.authenticated.lock() = false;
    *session.pending_totp.lock() = None;
    *session.failed_totp.lock() = 0;
    *session.locked_until.lock() = None;
    *db.conn.lock() = None;
    // Secrets effacés de la mémoire (zeroize) avant de toucher au trousseau.
    app.state::<Keychain>().forget();

    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let kc = handle.state::<Keychain>();
        effacer_tout(&dir, &kc, crate::auth_mac::supprimer_cle_secure_enclave)
    })
    .await
    .map_err(|_| "La réinitialisation a été interrompue : relancez-la.".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain::tests::{json, keychain, make_db, FakeStore};
    use crate::keychain::{Creation, ACCOUNT_SECRETS, LEGACY_ACCOUNT_DB_KEY, LEGACY_ACCOUNT_TOTP};

    /// Dossier de données complet : base, copies mises de côté, documents, fichiers d'état.
    fn installation_complete(dir: &Path) {
        make_db(dir, "k");
        for f in [
            "pcr.db-wal",
            "pcr.db-shm",
            "pcr.db-journal",
            "pcr.db.illisible-20260101-101010",
            "pcr.db.illisible-20260101-101010-wal",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        std::fs::create_dir_all(dir.join("documents")).unwrap();
        std::fs::write(dir.join("documents/rapport.pdf"), b"%PDF- en clair").unwrap();
        std::fs::write(dir.join("documents/.ecritures-en-cours-1"), b"documents/a.pdf").unwrap();
        for f in FICHIERS_ETAT {
            std::fs::write(dir.join(f), b"1").unwrap();
        }
    }

    fn store_complet() -> std::sync::Arc<FakeStore> {
        FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("k", Some("S"))),
            (LEGACY_ACCOUNT_DB_KEY, "k"),
            (LEGACY_ACCOUNT_TOTP, "S"),
        ])
    }

    fn contenu(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn mot_de_confirmation() {
        assert!(confirmation_valide("EFFACER"));
        assert!(confirmation_valide("  EFFACER \n"));
        assert!(!confirmation_valide("effacer"));
        assert!(!confirmation_valide("EFFACE"));
        assert!(!confirmation_valide(""));
        assert!(!confirmation_valide("EFFACER!"));
        assert!(!confirmation_valide("\u{feff}EFFACER"), "même règle que le frontend");
        assert!(confirmation_valide("\tEFFACER\r\n"));
    }

    #[test]
    fn efface_tout_et_revient_a_une_installation_neuve() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        std::fs::write(dir.path().join("autre-fichier"), b"garde").unwrap();
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        kc.with_secrets(Creation::MustExist, |_| ()).unwrap();
        let mut se_appelee = false;

        effacer_tout(dir.path(), &kc, || {
            se_appelee = true;
            Ok(())
        })
        .unwrap();

        assert!(se_appelee);
        assert_eq!(contenu(dir.path()), vec!["autre-fichier".to_string()], "seuls les fichiers inconnus restent");
        assert!(store.items.lock().is_empty(), "trousseau vidé");
        assert!(!kc.is_loaded(), "secrets effacés de la mémoire");
        assert!(!inachevee(dir.path()));

        // Première configuration : nouvelle clé, nouvelle base vide, aucun TOTP.
        let kc2 = keychain(&store, dir.path());
        assert!(!crate::auth_totp::has_totp(&kc2));
        let cle = kc2.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        assert_ne!(cle, "k");
        assert_eq!(store.combined().unwrap().totp_secret, None);
    }

    #[test]
    fn dossier_absent_et_rien_a_effacer_reussit() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("absent");
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, &dir);
        effacer_tout(&dir, &kc, || Ok(())).unwrap();
        assert!(!inachevee(&dir));
    }

    #[test]
    fn relance_apres_reussite_ne_fait_rien_de_plus() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(contenu(dir.path()).is_empty());
    }

    #[test]
    fn trousseau_refuse_garde_le_marqueur_puis_relance_termine() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.deny_delete.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());

        let err = effacer_tout(dir.path(), &kc, || Ok(())).unwrap_err();
        assert!(err.contains("trousseau"), "{err}");
        assert!(!err.contains("documents joints"), "{err}");
        assert!(inachevee(dir.path()), "réinitialisation signalée comme inachevée");
        // Les autres étapes sont faites malgré le refus : plus rien en clair.
        assert!(!dir.path().join("documents").exists());
        assert!(!dir.path().join("pcr.db").exists());
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY) && !store.has(LEGACY_ACCOUNT_TOTP));
        assert!(store.has(ACCOUNT_SECRETS));
        assert!(!dir.path().join(TOTP_MARKER_FILE).exists());

        store.deny_delete.lock().clear();
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(store.items.lock().is_empty());
        assert!(contenu(dir.path()).is_empty());
    }

    #[test]
    fn cle_secure_enclave_refusee_est_signalee_et_reprenable() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        let err = effacer_tout(dir.path(), &kc, || Err("détail interne".into())).unwrap_err();
        assert!(err.contains("Secure Enclave"), "{err}");
        assert!(!err.contains("détail interne"), "aucun détail technique brut");
        assert!(inachevee(dir.path()));
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(!inachevee(dir.path()));
    }

    #[cfg(unix)]
    #[test]
    fn documents_impossibles_a_effacer_sont_signales_jamais_en_silence() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let docs = dir.path().join("documents");
        std::fs::set_permissions(&docs, std::fs::Permissions::from_mode(0o500)).unwrap();
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        let res = effacer_tout(dir.path(), &kc, || Ok(()));
        std::fs::set_permissions(&docs, std::fs::Permissions::from_mode(0o700)).unwrap();
        // En root (certains conteneurs), les droits ne bloquent pas : rien à vérifier alors.
        if docs.join("rapport.pdf").exists() {
            let err = res.unwrap_err();
            assert!(err.contains("documents joints"), "{err}");
            assert!(inachevee(dir.path()));
            // Les autres étapes sont faites.
            assert!(!dir.path().join("pcr.db").exists());
            assert!(store.items.lock().is_empty());
            effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
            assert!(!docs.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn lien_documents_supprime_sans_toucher_sa_cible() {
        let dir = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        std::fs::write(ailleurs.path().join("a.pdf"), b"%PDF-").unwrap();
        std::os::unix::fs::symlink(ailleurs.path(), dir.path().join("documents")).unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(std::fs::symlink_metadata(dir.path().join("documents")).is_err());
        assert!(ailleurs.path().join("a.pdf").exists());
    }

    #[test]
    fn marqueur_impossible_rien_n_est_efface() {
        let parent = tempfile::tempdir().unwrap();
        // Un fichier à la place du dossier de données : le marqueur ne peut pas être posé.
        let dir = parent.path().join("donnees");
        std::fs::write(&dir, b"pas un dossier").unwrap();
        let store = store_complet();
        let kc = keychain(&store, &dir);
        let mut se_appelee = false;
        let err = effacer_tout(&dir, &kc, || {
            se_appelee = true;
            Ok(())
        })
        .unwrap_err();
        assert!(err.contains("Rien n'a été effacé"), "{err}");
        assert!(!se_appelee);
        assert_eq!(store.items.lock().len(), 3, "trousseau intact");
    }

    #[test]
    fn verification_finale_detecte_documents_et_base_restants() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(reste_des_donnees(dir.path()), (false, false));
        std::fs::create_dir_all(dir.path().join("documents")).unwrap();
        assert_eq!(reste_des_donnees(dir.path()), (true, false));
        std::fs::write(dir.path().join("pcr.db.illisible-1"), b"x").unwrap();
        assert_eq!(reste_des_donnees(dir.path()), (true, true));
        std::fs::write(dir.path().join("autre"), b"x").unwrap();
        std::fs::remove_dir(dir.path().join("documents")).unwrap();
        std::fs::remove_file(dir.path().join("pcr.db.illisible-1")).unwrap();
        assert_eq!(reste_des_donnees(dir.path()), (false, false));
        assert_eq!(reste_des_donnees(&dir.path().join("absent")), (false, false));
    }

    #[test]
    fn marqueur_signale_une_reinitialisation_inachevee() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!inachevee(dir.path()));
        std::fs::write(dir.path().join(MARQUEUR_REINITIALISATION), b"1").unwrap();
        assert!(inachevee(dir.path()));
    }
}
