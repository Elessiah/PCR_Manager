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
//! 3. documents joints (en clair : en premier), puis sauvegardes en cours de préparation ou de
//!    transmission (`sauvegardes-en-cours`, chiffrées : effacées au mieux, sans échec signalé) ;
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
    // Lot W2 : fichiers enveloppés des méthodes de connexion (aussi supprimés par le magasin).
    "cle_totp.bin",
    "cle_hello.bin",
    "cle_totp.bin.tmp",
    "cle_hello.bin.tmp",
    "base_sans_methode",
    // Échecs de code TOTP gardés entre deux lancements (décision utilisateur du 15/12/2026).
    crate::auth_totp::FICHIER_ECHECS_TOTP,
    crate::auth_totp::FICHIER_ECHECS_TOTP_TMP,
    // Lot W5 : captures d'écran autorisées par l'utilisateur (retour à l'exclusion par défaut).
    crate::durcissement::FICHIER_CAPTURES_AUTORISEES,
];

/// Message affiché au démarrage (et à toute ouverture de la base) tant que la réinitialisation
/// n'est pas terminée.
pub const MESSAGE_INACHEVEE: &str = "Une réinitialisation de PCR Manager a été commencée mais n'est pas terminée : certaines données peuvent encore se trouver sur ce Mac. Cliquez « Code perdu ? Réinitialiser l'application » ci-dessous et saisissez EFFACER pour la terminer.";

/// Message quand l'état ne peut pas être vérifié (dossier de données introuvable ou illisible) :
/// aucune base n'est ouverte, mais rien n'indique une réinitialisation commencée. Jamais le
/// message « inachevée », qui pousserait à tout effacer pour un simple problème d'accès.
pub const MESSAGE_ETAT_INVERIFIABLE: &str = "Le dossier de données de PCR Manager n'est pas accessible pour le moment : l'application ne peut pas vérifier son état et n'ouvre aucune base. Rien n'a été effacé. Cliquez « Réessayer » ou relancez PCR Manager.";

pub const MESSAGE_MOT_INCORRECT: &str =
    "Saisissez exactement le mot EFFACER pour confirmer la réinitialisation.";

const MESSAGE_DOSSIER_INACCESSIBLE: &str = "Réinitialisation impossible : le dossier de données de PCR Manager n'est pas accessible en écriture. Rien n'a été effacé.";

/// Vrai si le mot de confirmation est correct (espaces, tabulations et retours à la ligne autour
/// tolérés, majuscules exigées). Même règle que `src/modules/auth/reinitialisation.ts`.
pub fn confirmation_valide(mot: &str) -> bool {
    mot.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n')) == MOT_CONFIRMATION
}

/// Nombre de réinitialisations commencées pendant ce lancement : une opération qui relâche le
/// verrou de démarrage (demande de confirmation de Windows) le relit pour savoir si une
/// réinitialisation, même terminée, a eu lieu entre-temps.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Début d'une réinitialisation : marqueur posé (rien n'est modifié s'il ne peut pas l'être),
/// puis génération augmentée.
fn commencer(dir: &Path) -> Result<(), String> {
    poser_marqueur(dir)?;
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Refuse une ouverture de base ou une authentification pendant une réinitialisation inachevée
/// (ou quand l'état ne peut pas être vérifié).
pub fn refuser_si_inachevee(app: &tauri::AppHandle) -> Result<(), String> {
    verifier_app(app).map_err(String::from)
}

/// Contrôle de `verifier_etat` sur le dossier de données de l'application. Dossier introuvable :
/// jamais le dossier courant par défaut (refus, état invérifiable).
pub fn verifier_app(app: &tauri::AppHandle) -> Result<(), &'static str> {
    verifier_etat(app.path().app_local_data_dir().ok().as_deref())
}

/// `Ok` si aucune réinitialisation n'est en cours dans `dir`. Marqueur présent (de n'importe quel
/// type : fichier, dossier, lien) : `MESSAGE_INACHEVEE`. Fermé par défaut : dossier inconnu ou
/// erreur autre que « absent » (dossier illisible…) = refus avec `MESSAGE_ETAT_INVERIFIABLE`,
/// jamais présenté comme une réinitialisation commencée.
pub fn verifier_etat(dir: Option<&Path>) -> Result<(), &'static str> {
    let Some(dir) = dir else {
        return Err(MESSAGE_ETAT_INVERIFIABLE);
    };
    match std::fs::symlink_metadata(dir.join(MARQUEUR_REINITIALISATION)) {
        Ok(_) => Err(MESSAGE_INACHEVEE),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(MESSAGE_ETAT_INVERIFIABLE),
    }
}

/// Vrai si une base ne doit pas être ouverte : réinitialisation commencée et non terminée dans
/// `dir`, ou état invérifiable (fermé par défaut).
#[cfg(test)]
pub fn inachevee(dir: &Path) -> bool {
    verifier_etat(Some(dir)).is_err()
}

/// Pose le marqueur. Déjà présent (quel que soit son type) : rien n'est écrit. Création
/// exclusive (`create_new`, sans suivre de lien) : jamais d'écriture hors du dossier de données.
fn poser_marqueur(dir: &Path) -> Result<(), String> {
    let marqueur = dir.join(MARQUEUR_REINITIALISATION);
    if std::fs::symlink_metadata(&marqueur).is_ok() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)
        .and_then(|_| {
            use std::io::Write;
            std::fs::OpenOptions::new().write(true).create_new(true).open(&marqueur)?.write_all(b"1")
        })
        .map_err(|_| MESSAGE_DOSSIER_INACCESSIBLE.to_string())
}

/// Supprime `path` quel qu'il soit (fichier, dossier, lien symbolique : le lien seul, jamais sa
/// cible). Absent = réussite.
fn supprimer(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        // Sous Windows, un lien vers un dossier ou une jonction (attribut dossier) s'efface comme
        // un dossier vide (`remove_dir` retire le lien seul, sans suivre sa cible) ; un lien vers
        // un fichier par `remove_file`, dont l'erreur est rendue telle quelle.
        #[cfg(target_os = "windows")]
        Ok(m) if m.is_symlink() && std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x10 != 0 => {
            std::fs::remove_dir(path)
        }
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

/// Fichiers d'état conservés tant qu'un élément du trousseau n'a pas pu être supprimé : le
/// marqueur TOTP et le fichier des anciens éléments périmés (lot I) empêchent de reconstruire
/// l'élément combiné sans code ou depuis des anciens éléments ; la migration inachevée garde son
/// suivi. Ils sont effacés à la relance qui supprime enfin le trousseau.
const FICHIERS_ETAT_LIES_AU_TROUSSEAU: &[&str] =
    &[TOTP_MARKER_FILE, LEGACY_STALE_FILE, MIGRATION_PENDING_FILE];

/// Vrai si l'un des fichiers `noms` existe encore dans `dir` (ou ne peut pas être vérifié).
fn un_fichier_reste(dir: &Path, noms: &[&str]) -> bool {
    noms.iter().any(|f| {
        !matches!(std::fs::symlink_metadata(dir.join(f)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    })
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
    // Protection des dossiers du démarrage terminée (dossier tenu ouvert sans partage de
    // suppression pendant celle-ci), et aucune autre pendant l'effacement.
    let _protection = crate::fichiers_prives::sans_protection_en_cours();

    const ECHEC_DOCUMENTS: &str = "documents joints (dossier « documents », stockés en clair)";
    const ECHEC_BASE: &str = "base de données (fichiers « pcr.db »)";
    let mut echecs: Vec<&str> = Vec::new();
    if supprimer(&dir.join("documents")).is_err() {
        echecs.push(ECHEC_DOCUMENTS);
    }
    // Sauvegardes chiffrées en cours (lot S) : jamais lisibles sans leur code ; aussi purgées au
    // démarrage suivant de l'application.
    let _ = supprimer(&dir.join(crate::commands::sauvegarde_flux::DOSSIER_EN_COURS));
    if supprimer_base(dir).is_err() {
        echecs.push(ECHEC_BASE);
    }
    let trousseau_efface = kc.effacer_elements().is_ok();
    if !trousseau_efface {
        echecs.push("éléments « PCRManager » du trousseau macOS");
    }
    if supprimer_cle_se().is_err() {
        echecs.push("clé de déverrouillage Mac (Secure Enclave)");
    }
    // Tous les fichiers sont tentés (pas d'arrêt au premier échec), sauf ceux qui protègent un
    // élément du trousseau encore présent.
    let a_effacer: Vec<&str> = FICHIERS_ETAT
        .iter()
        .copied()
        .filter(|f| trousseau_efface || !FICHIERS_ETAT_LIES_AU_TROUSSEAU.contains(f))
        .collect();
    let etat_echecs = a_effacer.iter().filter(|f| supprimer(&dir.join(f)).is_err()).count();
    // Vérification finale : un fichier d'état réécrit entre-temps est signalé (jamais une
    // installation « neuve » qui garde l'état de la précédente).
    if etat_echecs > 0 || un_fichier_reste(dir, &a_effacer) {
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
    commencer(&dir)?;

    // Session fermée et secret TOTP en attente effacé.
    *session.authenticated.lock() = false;
    *session.pending_totp.lock() = None;
    // Échecs du code TOTP oubliés en mémoire (la référence est effacée avec les fichiers d'état).
    crate::auth_totp::oublier_echecs(&session);
    *db.conn.lock() = None;
    // Analyse d'un import Excel non confirmée (lot V) : effacée.
    crate::commands::import_travailleurs_excel::oublier_analyse(&app);
    // Sauvegardes à noter de l'ancienne base : oubliées (lot W2).
    crate::commands::parametres::oublier_en_attente();
    // Secrets effacés de la mémoire (zeroize) avant de toucher au trousseau.
    app.state::<Keychain>().forget();

    // Aucun changement du réglage des captures pendant l'effacement (lot W5).
    let _captures = crate::durcissement::VERROU_CAPTURES.lock().await;
    let handle = app.clone();
    let resultat = tauri::async_runtime::spawn_blocking(move || {
        let kc = handle.state::<Keychain>();
        effacer_tout(&dir, &kc, crate::auth_mac::supprimer_cle_secure_enclave)
    })
    .await
    .map_err(|_| "La réinitialisation a été interrompue : relancez-la.".to_string())?;
    // Lot W5 : fenêtre de nouveau exclue des captures (réglage par défaut), sans attendre le
    // redémarrage, même si l'effacement est incomplet (le marqueur a pu être effacé : l'état
    // relu est alors « exclue ») ; un échec ne change pas le résultat de l'effacement.
    let _ = crate::durcissement::appliquer_exclusion_captures(&app, true).await;
    resultat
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
        std::fs::create_dir_all(dir.join("sauvegardes-en-cours")).unwrap();
        std::fs::write(dir.join("sauvegardes-en-cours/export-0123456789abcdef0123456789abcdef.pcrexp"), b"PCREXP03").unwrap();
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
    fn fichiers_etat_comprennent_les_echecs_totp() {
        assert!(FICHIERS_ETAT.contains(&crate::auth_totp::FICHIER_ECHECS_TOTP));
        assert!(FICHIERS_ETAT.contains(&crate::auth_totp::FICHIER_ECHECS_TOTP_TMP));
        assert!(FICHIERS_ETAT.contains(&crate::durcissement::FICHIER_CAPTURES_AUTORISEES));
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
        // Élément du trousseau restant : les fichiers d'état du lot I qui le protègent restent.
        for f in FICHIERS_ETAT_LIES_AU_TROUSSEAU {
            assert!(dir.path().join(f).exists(), "{f} conservé");
        }
        assert!(!dir.path().join("mac_wrapped_db_key.bin").exists());
        assert!(!dir.path().join("pairings_meta.json").exists());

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

    #[test]
    fn lien_documents_supprime_sans_toucher_sa_cible() {
        let dir = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        std::fs::write(ailleurs.path().join("a.pdf"), b"%PDF-").unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&dir.path().join("documents"), ailleurs.path());
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(std::fs::symlink_metadata(dir.path().join("documents")).is_err());
        assert!(ailleurs.path().join("a.pdf").exists());
    }

    /// Lien symbolique de fichier à la place de `pcr.db` : le lien seul est supprimé (sa cible
    /// reste) ; sous Windows, sans repli sur `remove_dir` (réservé aux liens de dossier).
    #[test]
    fn lien_de_fichier_supprime_sans_toucher_sa_cible() {
        let dir = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        let cible = ailleurs.path().join("autre.db");
        std::fs::write(&cible, b"garde").unwrap();
        #[cfg(unix)]
        let cree = std::os::unix::fs::symlink(&cible, dir.path().join("pcr.db")).is_ok();
        #[cfg(target_os = "windows")]
        let cree = std::os::windows::fs::symlink_file(&cible, dir.path().join("pcr.db")).is_ok();
        if !cree {
            return; // Windows sans mode développeur : liens de fichier non autorisés.
        }
        supprimer(&dir.path().join("pcr.db")).unwrap();
        assert!(std::fs::symlink_metadata(dir.path().join("pcr.db")).is_err());
        assert_eq!(std::fs::read(&cible).unwrap(), b"garde");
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
    fn ancienne_cle_refusee_garde_l_ancien_totp_et_le_marqueur_totp() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());

        let err = effacer_tout(dir.path(), &kc, || Ok(())).unwrap_err();
        assert!(err.contains("trousseau"), "{err}");
        assert!(inachevee(dir.path()));
        // Jamais d'ancienne clé de base sans son ancien secret TOTP ni sans marqueur TOTP.
        assert!(!store.has(ACCOUNT_SECRETS));
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
        assert!(dir.path().join(TOTP_MARKER_FILE).exists());
        assert!(dir.path().join(LEGACY_STALE_FILE).exists());
        // Les données sont effacées malgré tout.
        assert!(!dir.path().join("documents").exists());
        assert!(!dir.path().join("pcr.db").exists());

        store.deny_delete.lock().clear();
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(store.items.lock().is_empty());
        assert!(contenu(dir.path()).is_empty());
    }

    #[test]
    fn ancien_totp_refuse_apres_ancienne_cle_effacee_est_signale() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let kc = keychain(&store, dir.path());
        assert!(effacer_tout(dir.path(), &kc, || Ok(())).is_err());
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(store.has(LEGACY_ACCOUNT_TOTP));
        assert!(dir.path().join(TOTP_MARKER_FILE).exists());
        assert!(inachevee(dir.path()));
    }

    #[test]
    fn marqueur_deja_present_sous_forme_de_dossier_n_empeche_pas_la_reinitialisation() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        std::fs::create_dir_all(dir.path().join(MARQUEUR_REINITIALISATION).join("x")).unwrap();
        assert!(inachevee(dir.path()));
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(!inachevee(dir.path()));
        assert!(contenu(dir.path()).is_empty());
    }

    #[test]
    fn marqueur_deja_present_n_est_pas_reecrit() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(MARQUEUR_REINITIALISATION), b"ancien").unwrap();
        poser_marqueur(dir.path()).unwrap();
        assert_eq!(std::fs::read(dir.path().join(MARQUEUR_REINITIALISATION)).unwrap(), b"ancien");
        let neuf = tempfile::tempdir().unwrap();
        poser_marqueur(neuf.path()).unwrap();
        assert_eq!(std::fs::read(neuf.path().join(MARQUEUR_REINITIALISATION)).unwrap(), b"1");
    }

    #[cfg(unix)]
    #[test]
    fn marqueur_lien_symbolique_ne_modifie_jamais_sa_cible() {
        let dir = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        let cible = ailleurs.path().join("rapport.docx");
        std::fs::write(&cible, b"contenu hors application").unwrap();
        std::os::unix::fs::symlink(&cible, dir.path().join(MARQUEUR_REINITIALISATION)).unwrap();
        // Lien cassé aussi : jamais créé à travers le lien.
        let absent = ailleurs.path().join("absent");
        let dir2 = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(&absent, dir2.path().join(MARQUEUR_REINITIALISATION)).unwrap();

        let store = FakeStore::with(&[]);
        effacer_tout(dir.path(), &keychain(&store, dir.path()), || Ok(())).unwrap();
        effacer_tout(dir2.path(), &keychain(&store, dir2.path()), || Ok(())).unwrap();
        assert_eq!(std::fs::read(&cible).unwrap(), b"contenu hors application");
        assert!(!absent.exists());
        assert!(!inachevee(dir.path()) && !inachevee(dir2.path()));
    }

    #[cfg(unix)]
    #[test]
    fn dossier_illisible_compte_comme_reinitialisation_inachevee() {
        use std::os::unix::fs::PermissionsExt;
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("donnees");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let lisible = std::fs::read_dir(&dir).is_ok(); // root : les droits ne bloquent pas
        let resultat = inachevee(&dir);
        let etat = verifier_etat(Some(&dir));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !lisible {
            assert!(resultat, "fermé par défaut");
            assert_eq!(etat, Err(MESSAGE_ETAT_INVERIFIABLE), "jamais présenté comme une réinitialisation commencée");
        }
        assert!(!inachevee(&dir));
        assert!(!inachevee(&parent.path().join("absent")));
    }

    #[test]
    fn totp_lu_avant_la_reinitialisation_ne_repose_pas_son_marqueur_apres() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        std::fs::remove_file(dir.path().join(TOTP_MARKER_FILE)).unwrap();
        let store = store_complet();
        let kc = keychain(&store, dir.path());
        // Lecture concurrente juste avant l'effacement : le marqueur est reposé sous le verrou.
        assert_eq!(crate::auth_totp::has_totp_checked(&kc), Ok(true));
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        // Après l'effacement : plus de secret en mémoire ni au trousseau, aucun marqueur réécrit.
        assert_eq!(crate::auth_totp::has_totp_checked(&kc), Ok(false));
        assert!(!dir.path().join(TOTP_MARKER_FILE).exists());
    }

    #[test]
    fn verification_finale_des_fichiers_d_etat() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!un_fichier_reste(dir.path(), FICHIERS_ETAT));
        assert!(!un_fichier_reste(&dir.path().join("absent"), FICHIERS_ETAT));
        std::fs::write(dir.path().join(TOTP_MARKER_FILE), b"1").unwrap();
        assert!(un_fichier_reste(dir.path(), FICHIERS_ETAT));
        assert!(!un_fichier_reste(dir.path(), &["pairings_meta.json"]));
    }

    #[test]
    fn message_inachevee_reconnu_par_le_frontend() {
        // `estReinitialisationInachevee` (src/modules/auth/reinitialisation.ts) teste ce début :
        // il est lu dans le source TS, toute divergence de texte fait échouer ce test.
        let ts = include_str!("../../src/modules/auth/reinitialisation.ts");
        let decl = "const DEBUT_MESSAGE_INACHEVEE = '";
        let debut = &ts[ts.find(decl).expect("constante TS présente") + decl.len()..];
        let debut = &debut[..debut.find('\'').unwrap()];
        assert!(debut.len() > 20);
        assert!(MESSAGE_INACHEVEE.starts_with(debut));
        assert!(!MESSAGE_ETAT_INVERIFIABLE.starts_with(debut));
        // Le test Vitest utilise une copie exacte du message invérifiable.
        let test_ts = include_str!("../../src/modules/auth/__tests__/reinitialisation.test.tsx");
        assert!(test_ts.contains(MESSAGE_ETAT_INVERIFIABLE), "copie du message à jour dans le test Vitest");
    }

    #[test]
    fn marqueur_signale_une_reinitialisation_inachevee() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!inachevee(dir.path()));
        std::fs::write(dir.path().join(MARQUEUR_REINITIALISATION), b"1").unwrap();
        assert!(inachevee(dir.path()));
    }

    #[test]
    fn etat_inverifiable_distinct_d_une_reinitialisation_commencee() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(verifier_etat(Some(dir.path())), Ok(()));
        assert_eq!(verifier_etat(None), Err(MESSAGE_ETAT_INVERIFIABLE), "dossier inconnu : jamais le dossier courant");
        std::fs::write(dir.path().join(MARQUEUR_REINITIALISATION), b"1").unwrap();
        assert_eq!(verifier_etat(Some(dir.path())), Err(MESSAGE_INACHEVEE));
        // Le frontend n'affiche l'invitation à terminer la réinitialisation que pour ce message.
        assert!(!MESSAGE_ETAT_INVERIFIABLE.starts_with("Une réinitialisation de PCR Manager a été commencée"));
        assert!(MESSAGE_ETAT_INVERIFIABLE.contains("Rien n'a été effacé"));
    }

    #[cfg(unix)]
    #[test]
    fn dossier_de_donnees_remplace_par_un_fichier_n_est_pas_une_reinitialisation() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("donnees");
        std::fs::write(&dir, b"pas un dossier").unwrap();
        assert_eq!(verifier_etat(Some(&dir)), Err(MESSAGE_ETAT_INVERIFIABLE));
        assert!(inachevee(&dir), "aucune base ouverte pour autant");
    }

    #[test]
    fn doublon_du_trousseau_jamais_annonce_comme_efface() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.doublons.lock().insert(ACCOUNT_SECRETS.into(), 1);
        let kc = keychain(&store, dir.path());

        let err = effacer_tout(dir.path(), &kc, || Ok(())).unwrap_err();
        assert!(err.contains("trousseau"), "{err}");
        assert!(inachevee(dir.path()));
        assert!(store.has(ACCOUNT_SECRETS), "le doublon est toujours là");
        for f in FICHIERS_ETAT_LIES_AU_TROUSSEAU {
            assert!(dir.path().join(f).exists(), "{f} conservé");
        }

        // Relance : le doublon suivant est supprimé, la réinitialisation se termine.
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(store.items.lock().is_empty());
        assert!(contenu(dir.path()).is_empty());
    }

    #[test]
    fn doublon_de_l_ancienne_cle_garde_l_ancien_totp() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.doublons.lock().insert(LEGACY_ACCOUNT_DB_KEY.into(), 1);
        let kc = keychain(&store, dir.path());
        assert!(effacer_tout(dir.path(), &kc, || Ok(())).is_err());
        // Invariant du lot I : jamais d'ancienne clé de base sans son ancien secret TOTP.
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
        assert!(dir.path().join(TOTP_MARKER_FILE).exists());
    }

    #[test]
    fn reinitialisation_inachevee_aucune_lecture_ni_reecriture_du_trousseau() {
        let dir = tempfile::tempdir().unwrap();
        installation_complete(dir.path());
        let store = store_complet();
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());
        assert!(effacer_tout(dir.path(), &kc, || Ok(())).is_err());
        assert!(!store.has(ACCOUNT_SECRETS) && store.has(LEGACY_ACCOUNT_DB_KEY));
        // Même sans les fichiers d'état qui protègent l'ancienne clé, aucune migration ne
        // reconstruit `secrets_v2` tant que la réinitialisation n'est pas terminée.
        for f in FICHIERS_ETAT {
            let _ = std::fs::remove_file(dir.path().join(f));
        }
        let lectures = store.reads();
        assert_eq!(crate::auth_totp::has_totp_checked(&kc), Ok(true), "mode protégé : aucune configuration proposée");
        assert!(crate::auth_totp::has_totp(&kc));
        assert_eq!(store.reads(), lectures, "aucune lecture du trousseau");
        assert!(!store.has(ACCOUNT_SECRETS), "secrets_v2 jamais réécrit");
        assert!(!un_fichier_reste(dir.path(), FICHIERS_ETAT), "aucun fichier d'état recréé");

        store.deny_delete.lock().clear();
        effacer_tout(dir.path(), &kc, || Ok(())).unwrap();
        assert!(store.items.lock().is_empty());
        assert_eq!(crate::auth_totp::has_totp_checked(&kc), Ok(false), "installation neuve ensuite");
    }

    /// Garde de source : chaque commande qui authentifie, ouvre la base ou garde un secret en
    /// mémoire attend le verrou que la réinitialisation tient pendant tout l'effacement, puis
    /// contrôle le marqueur. Sinon un appel commencé avant pourrait ranimer une session, une base
    /// ou un secret TOTP en attente après l'effacement.
    #[test]
    fn commandes_d_authentification_attendent_le_verrou_de_reinitialisation() {
        let totp = include_str!("auth_totp.rs");
        let mac = include_str!("auth_mac.rs");
        let commandes = [
            (totp, "totp_setup_start"),
            (totp, "totp_setup_confirm"),
            (totp, "totp_login"),
            (mac, "mac_auth_start"),
            (mac, "mac_se_activate"),
        ];
        for (source, nom) in commandes {
            let debut = source.find(&format!("pub async fn {nom}(")).expect(nom);
            let reste = &source[debut..];
            let fin = reste[1..].find("#[tauri::command]").map_or(reste.len(), |i| i + 1);
            let corps = &reste[..fin];
            let verrou = corps.find("lock.0.lock().await").unwrap_or_else(|| panic!("{nom} : verrou"));
            let controle = corps
                .find("refuser_si_inachevee(&app)")
                .unwrap_or_else(|| panic!("{nom} : contrôle du marqueur"));
            assert!(verrou < controle, "{nom} : marqueur contrôlé sous le verrou");
        }
    }

    #[test]
    fn commencer_marqueur_pose_generation_augmente_marqueur_impossible_generation_inchangee() {
        let dir = tempfile::tempdir().unwrap();
        let avant = generation();
        commencer(dir.path()).unwrap();
        assert!(generation() > avant);
        assert!(inachevee(dir.path()));

        let parent = tempfile::tempdir().unwrap();
        let fichier = parent.path().join("donnees");
        std::fs::write(&fichier, b"pas un dossier").unwrap();
        let apres = generation();
        assert!(commencer(&fichier).is_err());
        assert_eq!(generation(), apres);
    }
}
