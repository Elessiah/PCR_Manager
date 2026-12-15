use crate::keychain::{Creation, Keychain, LoadError};
use data_encoding::BASE32;
use parking_lot::Mutex;
use rand::{RngCore, TryRngCore};
use std::time::{SystemTime, UNIX_EPOCH, Instant};
use tauri::Manager;
use zeroize::Zeroizing;

pub(crate) use crate::keychain::KEYCHAIN_DENIED;

// ── Session (partagée avec auth_mac) ─────────────────────────────────────────

pub struct SessionState {
    pub authenticated: Mutex<bool>,
    pub failed_totp: Mutex<u32>,
    pub locked_until: Mutex<Option<Instant>>,
    /// Secret TOTP généré par `totp_setup_start`, en attente de confirmation (jamais sur disque).
    pub pending_totp: Mutex<Option<Zeroizing<String>>>,
    /// Confirmation récente par une méthode active (lot W2, Paramètres) : jusqu'à cet instant.
    pub confirme_jusqu_a: Mutex<Option<Instant>>,
    /// Configuration du code TOTP autorisée par une confirmation prise à `totp_setup_start`
    /// (lot W2) : jusqu'à cet instant (`DUREE_CONFIG_TOTP`, le temps de scanner le QR code).
    pub totp_config_autorisee: Mutex<Option<Instant>>,
    /// Une seule vérification de code TOTP à la fois (connexion, confirmation, configuration) :
    /// des appels simultanés ne passent jamais tous le contrôle d'attente avant le premier échec.
    pub verification_totp: tauri::async_runtime::Mutex<()>,
    /// Fichier des échecs de code TOTP (`echecs_totp.json`, dossier privé de l'application) :
    /// compteur et attente gardés d'un lancement à l'autre (décision utilisateur du 15/12/2026).
    /// `None` : dossier inconnu (tests, démarrage sans dossier) — mémoire seule.
    pub fichier_echecs: Mutex<Option<std::path::PathBuf>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            authenticated: Mutex::new(false),
            failed_totp: Mutex::new(0),
            locked_until: Mutex::new(None),
            pending_totp: Mutex::new(None),
            confirme_jusqu_a: Mutex::new(None),
            totp_config_autorisee: Mutex::new(None),
            verification_totp: tauri::async_runtime::Mutex::new(()),
            fichier_echecs: Mutex::new(None),
        }
    }
}

// ── Commandes Tauri ───────────────────────────────────────────────────────────
// Toute lecture du Trousseau passe par `blocking` : hors du fil principal (une demande d'accès
// macOS ne fige pas la fenêtre) et hors des fils du runtime asynchrone (une demande en attente
// ne bloque pas les autres commandes).

#[tauri::command]
pub fn session_check(session: tauri::State<'_, SessionState>) -> serde_json::Value {
    serde_json::json!({ "authenticated": *session.authenticated.lock() })
}

/// Exécute `f` sur le trousseau de l'application dans un fil dédié aux opérations bloquantes.
pub(crate) async fn blocking<R: Send + 'static>(
    app: &tauri::AppHandle,
    f: impl FnOnce(&Keychain) -> R + Send + 'static,
) -> Result<R, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<Keychain>()))
        .await
        .map_err(|e| e.to_string())
}

/// Déconnexion : ferme la DB et efface les secrets de la mémoire si un mode d'auth protégé est
/// actif (la connexion suivante relira le trousseau une fois). En mode legacy la DB reste
/// ouverte : les secrets restent en mémoire, aucune nouvelle demande d'accès.
#[tauri::command]
pub async fn logout(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
) -> Result<(), String> {
    *session.authenticated.lock() = false;
    *session.pending_totp.lock() = None;
    *session.confirme_jusqu_a.lock() = None;
    *session.totp_config_autorisee.lock() = None;
    // Analyse d'un import Excel non confirmée (lot V) : effacée avec la session.
    crate::commands::import_travailleurs_excel::oublier_analyse(&app);
    let mac = crate::db::has_mac_wrapped_key(&app);
    // Vérification impossible (tâche interrompue) : on considère le mode protégé, la base est
    // fermée et la mémoire vidée (jamais une déconnexion qui laisse la base ouverte).
    let protected = mac
        || app.state::<Keychain>().hello_actif()
        || blocking(&app, has_totp).await.unwrap_or(true);
    if protected {
        *db.conn.lock() = None;
        app.state::<Keychain>().forget();
    }
    Ok(())
}

/// Vrai si le mode TOTP est activé. Sans lecture du trousseau quand le marqueur est présent.
/// En mode Mac Keychain, aucune lecture du trousseau : seul le marqueur répond. Contrairement à la
/// 1.5.0 (qui lisait le trousseau), un TOTP configuré en 1.5.0 n'est signalé que si le marqueur a
/// été posé (la 1.5.0 ne le posait pas ; la migration du trousseau le pose quand elle a eu lieu
/// avant le passage au mode Mac). Sans effet sur la connexion : la page de
/// connexion choisit le déverrouillage Mac dès que `mac_auth_available` (même condition) est vrai.
#[tauri::command]
pub async fn totp_available(app: tauri::AppHandle) -> Result<bool, String> {
    if crate::db::has_mac_wrapped_key(&app) {
        return Ok(app.state::<Keychain>().totp_marker());
    }
    blocking(&app, totp_disponible).await?
}

/// Réponse de `totp_available` : comme `has_totp` (un refus du trousseau laisse le code exigé),
/// sauf un dossier de données invérifiable, rendu en erreur (« Rien n'a été effacé »).
pub fn totp_disponible(kc: &Keychain) -> Result<bool, String> {
    match has_totp_checked(kc) {
        Err(LoadError::EtatInverifiable) => Err(LoadError::EtatInverifiable.message()),
        r => Ok(r.unwrap_or(true)),
    }
}

/// Génère un nouveau secret TOTP et retourne l'URI otpauth. Le secret reste en mémoire : il
/// n'est enregistré (trousseau + marqueur) qu'à la confirmation d'un code valide, pour qu'une
/// configuration abandonnée n'exige jamais un code que l'utilisateur ne peut pas produire.
#[tauri::command]
pub async fn totp_setup_start(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<String, String> {
    // Jamais en même temps qu'une réinitialisation : sinon un secret généré avant pourrait être
    // gardé en mémoire (`pending_totp`) après qu'elle l'a vidé, puis confirmé sur l'installation
    // neuve.
    let _guard = lock.0.lock().await;
    // Réinitialisation inachevée ou dossier invérifiable : message explicite plutôt que
    // « mode de protection déjà configuré ».
    crate::reinitialisation::refuser_si_inachevee(&app)?;
    let already_protected = crate::db::has_mac_wrapped_key(&app)
        || app.state::<Keychain>().hello_actif()
        || blocking(&app, has_totp).await?;
    if already_protected && !*session.authenticated.lock() {
        return Err("Un mode de protection est déjà configuré : authentification requise pour réinitialiser".to_string());
    }
    // Lot W2 : ajouter ou reconfigurer le code quand une protection existe exige une
    // confirmation récente par une méthode active, prise ici (avant le QR code) et valable
    // jusqu'à la confirmation du code ou la déconnexion.
    if already_protected && !config_totp_autorisee(&session) {
        if !crate::auth_windows::consommer_confirmation(&session) {
            return Err(crate::auth_windows::MESSAGE_CONFIRMATION.into());
        }
        *session.totp_config_autorisee.lock() = Some(Instant::now() + DUREE_CONFIG_TOTP);
    }
    // Un secret déjà en attente est réutilisé : deux appels rapprochés (double effet React en
    // développement, page rouverte) affichent le même QR code que celui qui sera confirmé.
    let mut pending = session.pending_totp.lock();
    let secret = pending.get_or_insert_with(generate_secret);
    Ok(totp_uri(secret))
}

/// Vérifie que le code saisi correspond au secret en cours de configuration, puis l'enregistre.
/// Si valide, marque la session comme authentifiée (le premier scan ouvre immédiatement l'app).
/// Mêmes limites de tentatives que la connexion. La protection est revérifiée ici : un secret en
/// attente ne permet jamais d'authentifier une session si un mode de protection a été activé
/// entre-temps (déverrouillage Mac, par exemple) sans connexion.
#[tauri::command]
pub async fn totp_setup_confirm(
    code: String,
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    let _verification = session.verification_totp.lock().await;
    check_lockout(&session)?;
    // Jamais en même temps qu'une réinitialisation, ni pendant une réinitialisation inachevée.
    let _guard = lock.0.lock().await;
    crate::reinitialisation::refuser_si_inachevee(&app)?;
    let mac = crate::db::has_mac_wrapped_key(&app);
    let already_protected = mac || blocking(&app, has_totp).await?;
    let already_protected = already_protected || app.state::<Keychain>().hello_actif();
    if setup_refused(already_protected, *session.authenticated.lock()) {
        *session.pending_totp.lock() = None;
        return Err("Un mode de protection est déjà configuré : authentification requise pour réinitialiser".to_string());
    }
    // Lot W2 : configuration autorisée par une confirmation prise à `totp_setup_start`.
    if already_protected && !config_totp_autorisee(&session) {
        return Err(crate::auth_windows::MESSAGE_CONFIRMATION.into());
    }
    // Mode Mac : la clé de la base est protégée par le Secure Enclave, jamais une nouvelle clé
    // générée dans le trousseau (elle n'ouvrirait pas la base).
    let creation = if mac { Creation::MustExist } else { Creation::CreateIfMissing };
    let pending = session
        .pending_totp
        .lock()
        .clone()
        .ok_or_else(|| "Aucune configuration TOTP en cours : recommencez la configuration".to_string())?;
    engager_tentative(&session)?;
    if !verify_code(&pending, &code)? {
        return Err("Code TOTP invalide".into());
    }
    blocking(&app, move |kc| enable_totp(kc, &pending, creation)).await??;
    reset_failures(&session);
    *session.pending_totp.lock() = None;
    *session.totp_config_autorisee.lock() = None;
    *session.authenticated.lock() = true;
    Ok(())
}

/// Authentification TOTP au démarrage : vérifie le code puis ouvre la DB.
/// Une seule lecture du trousseau : le secret TOTP et la clé de la base viennent du même élément.
#[tauri::command]
pub async fn totp_login(
    code: String,
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    let _verification = session.verification_totp.lock().await;
    check_lockout(&session)?;
    // Jamais en même temps qu'une réinitialisation (elle ferme la base et la session) : sinon une
    // connexion commencée avant pourrait rouvrir la base et authentifier la session après.
    let _guard = lock.0.lock().await;
    crate::reinitialisation::refuser_si_inachevee(&app)?;

    engager_tentative(&session)?;
    if !blocking(&app, move |kc| check_code(kc, &code)).await?? {
        if session.locked_until.lock().is_some() {
            // Trop d'échecs : les secrets lus pour vérifier le code ne restent pas en mémoire
            // pendant le blocage (la lecture suivante relira le trousseau).
            app.state::<Keychain>().forget();
        }
        return Err("Code TOTP invalide".into());
    }

    reset_failures(&session);

    if db.conn.lock().is_none() {
        let conn = crate::db::open_and_migrate(&app, None).map_err(|e| e.to_string())?;
        *db.conn.lock() = Some(conn);
    }
    *session.authenticated.lock() = true;
    crate::auth_windows::finir_migration(&app).await;
    Ok(())
}

/// Supprime le secret TOTP du Keychain (désactivation du mode TOTP).
#[tauri::command]
pub async fn totp_revoke(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    // Jamais en même temps qu'une réinitialisation (l'élément du trousseau serait réécrit).
    let _guard = lock.0.lock().await;
    if !*session.authenticated.lock() {
        return Err("Authentification requise pour révoquer le TOTP".to_string());
    }
    // Lot W2 : confirmation récente exigée ; le code n'est retiré que si Windows Hello reste
    // actif (au moins une méthode, vérifié aussi par le magasin protégé).
    if !app.state::<Keychain>().hello_actif() {
        return Err(crate::protection_cle::MESSAGE_DERNIERE_METHODE.into());
    }
    if !crate::auth_windows::confirmation_valide(&session) {
        return Err(crate::auth_windows::MESSAGE_CONFIRMATION.into());
    }
    // Confirmation consommée seulement si le retrait a réussi (un échec ne la fait pas perdre).
    blocking(&app, revoke).await??;
    crate::auth_windows::consommer_confirmation(&session);
    Ok(())
}

// ── Fonctions internes ────────────────────────────────────────────────────────

pub(crate) fn check_lockout(session: &SessionState) -> Result<(), String> {
    let mut locked = session.locked_until.lock();
    if let Some(locked_time) = *locked {
        if Instant::now() < locked_time {
            return Err("Trop de tentatives. Veuillez patienter avant de réessayer.".into());
        }
        *locked = None;
    }
    Ok(())
}

/// Durée pendant laquelle une confirmation prise à `totp_setup_start` autorise la configuration
/// du code TOTP (scan du QR code compris).
pub const DUREE_CONFIG_TOTP: std::time::Duration = std::time::Duration::from_secs(600);

/// Vrai si la configuration du code TOTP est encore autorisée ; expirée, l'autorisation et le
/// secret en attente sont effacés (une configuration abandonnée ne sert plus plus tard).
pub(crate) fn config_totp_autorisee(session: &SessionState) -> bool {
    let mut a = session.totp_config_autorisee.lock();
    match *a {
        Some(t) if Instant::now() < t => true,
        Some(_) => {
            *a = None;
            *session.pending_totp.lock() = None;
            false
        }
        None => false,
    }
}

pub(crate) const MESSAGE_ECHECS_NON_ENREGISTRES: &str =
    "Impossible d'enregistrer la tentative de code : vérification refusée. Vérifiez l'espace disque et les droits du dossier de PCR Manager, puis réessayez.";

/// Avant chaque vérification de code (appelée sous `verification_totp`, après `check_lockout`) :
/// la tentative compte d'abord comme un échec, ENREGISTRÉ avant la vérification. Si
/// l'enregistrement échoue, la vérification est refusée (jamais de tentative non comptée :
/// rendre le fichier impossible à écrire ou fermer l'application pendant la vérification ne
/// remet pas le compteur à zéro). Un code juste remet ensuite le compteur à zéro
/// (`reset_failures`).
pub(crate) fn engager_tentative(session: &SessionState) -> Result<(), String> {
    let mut failed = session.failed_totp.lock();
    let echecs = failed.saturating_add(1);
    let fin = (echecs >= 5).then(|| Instant::now() + std::time::Duration::from_secs(attente_secs(echecs)));
    if let Some(dir) = session.fichier_echecs.lock().clone() {
        let fin_unix = fin.map(|i| maintenant_unix() + i.saturating_duration_since(Instant::now()).as_secs());
        if !dir.is_dir() || ecrire_echecs(&dir, echecs, fin_unix).is_err() {
            return Err(MESSAGE_ECHECS_NON_ENREGISTRES.into());
        }
    }
    *failed = echecs;
    if fin.is_some() {
        *session.locked_until.lock() = fin;
    }
    Ok(())
}

/// Code invalide : à partir de 5 échecs, attente exponentielle min(30 s × 2^(échecs-5), 300 s).
/// Compteur et fin d'attente enregistrés (`echecs_totp.json`) : un redémarrage ne les remet pas
/// à zéro. Les commandes passent par `engager_tentative` (enregistrement avant vérification).
#[cfg(test)]
pub(crate) fn record_failure(session: &SessionState) {
    let mut failed = session.failed_totp.lock();
    *failed = failed.saturating_add(1);
    if *failed >= 5 {
        *session.locked_until.lock() =
            Some(Instant::now() + std::time::Duration::from_secs(attente_secs(*failed)));
    }
    let echecs = *failed;
    drop(failed);
    enregistrer_echecs(session, echecs);
}

/// Attente après `echecs` (≥ 5) échecs consécutifs : 30 s, 60 s, 120 s, 240 s, puis 300 s.
fn attente_secs(echecs: u32) -> u64 {
    let attempts_over_5 = echecs.saturating_sub(5).min(4);
    (30u64 * (1u64 << attempts_over_5)).min(ATTENTE_MAX_SECS)
}

const ATTENTE_MAX_SECS: u64 = 300;

// ── Échecs persistants (décision utilisateur du 15/12/2026) ──────────────────
// `echecs_totp.json` dans le dossier de l'application (DACL privée du lot W1, écrit par
// `ecrire_fichier_prive` puis renommage durable). Aucune donnée personnelle : version, nombre
// d'échecs, fin d'attente (secondes Unix). Toujours présent une fois un code configuré (remis
// à zéro, pas supprimé, après une connexion réussie) : un fichier absent alors que le code
// TOTP est configuré, illisible ou corrompu compte comme 5 échecs (attente de 30 s, puis
// doublée) — supprimer le fichier ne remet jamais le compteur à zéro. Effacé par « EFFACER ».

pub const FICHIER_ECHECS_TOTP: &str = "echecs_totp.json";
pub const FICHIER_ECHECS_TOTP_TMP: &str = "echecs_totp.json.tmp";
const VERSION_ECHECS: u32 = 1;
/// Échecs retenus quand l'état enregistré manque ou ne peut pas être lu (jamais zéro).
const ECHECS_SI_INCONNU: u32 = 5;

#[derive(serde::Serialize, serde::Deserialize)]
struct EchecsEnregistres {
    v: u32,
    echecs: u32,
    /// Fin de l'attente en secondes Unix, `None` sans attente.
    bloque_jusqu_a: Option<u64>,
}

fn maintenant_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Lit l'état enregistré : `(échecs, attente restante en secondes)`. Fichier absent sans code
/// configuré : aucun échec. Absent avec un code configuré, illisible, corrompu ou d'une autre
/// version : `ECHECS_SI_INCONNU` et l'attente correspondante. L'attente restante est bornée à
/// 300 s (horloge reculée : jamais un blocage plus long que la règle).
pub(crate) fn lire_echecs(dir: &std::path::Path, code_configure: bool, maintenant: u64) -> (u32, u64) {
    let inconnu = (ECHECS_SI_INCONNU, attente_secs(ECHECS_SI_INCONNU));
    let chemin = dir.join(FICHIER_ECHECS_TOTP);
    let octets = match std::fs::symlink_metadata(&chemin) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return if code_configure { inconnu } else { (0, 0) };
        }
        Err(_) => return inconnu,
        Ok(m) if !m.is_file() => return inconnu,
        Ok(_) => {
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            match crate::fichiers_prives::ouvrir_sans_lien(&mut options, &chemin).and_then(|mut f| {
                let mut v = Vec::new();
                std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 4096), &mut v).map(|_| v)
            }) {
                Ok(v) => v,
                Err(_) => return inconnu,
            }
        }
    };
    match serde_json::from_slice::<EchecsEnregistres>(&octets) {
        Ok(e) if e.v == VERSION_ECHECS => {
            let restant = e
                .bloque_jusqu_a
                .map(|fin| fin.saturating_sub(maintenant).min(ATTENTE_MAX_SECS))
                .unwrap_or(0);
            (e.echecs, restant)
        }
        _ => inconnu,
    }
}

/// Écrit l'état dans `dir` : fichier temporaire privé rendu durable, puis renommage durable.
pub(crate) fn ecrire_echecs(dir: &std::path::Path, echecs: u32, bloque_jusqu_a: Option<u64>) -> std::io::Result<()> {
    let octets = serde_json::to_vec(&EchecsEnregistres { v: VERSION_ECHECS, echecs, bloque_jusqu_a })
        .map_err(std::io::Error::other)?;
    let tmp = dir.join(FICHIER_ECHECS_TOTP_TMP);
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    crate::fichiers_prives::ecrire_fichier_prive(&tmp, &octets)?;
    let r = crate::fichiers_prives::renommer_durable(&tmp, &dir.join(FICHIER_ECHECS_TOTP));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Démarrage : retient le dossier et recharge compteur et attente (lot W2).
pub fn charger_echecs(session: &SessionState, dir: Option<&std::path::Path>) {
    let Some(dir) = dir else { return };
    let code_configure = dir.join(crate::protection_cle::FICHIER_TOTP).exists()
        || dir.join(crate::keychain::TOTP_MARKER_FILE).exists();
    let (echecs, restant) = lire_echecs(dir, code_configure, maintenant_unix());
    *session.failed_totp.lock() = echecs;
    *session.locked_until.lock() =
        (restant > 0).then(|| Instant::now() + std::time::Duration::from_secs(restant));
    *session.fichier_echecs.lock() = Some(dir.to_path_buf());
}

/// Enregistre l'état courant ; un échec d'écriture est journalisé sans chemin ni donnée (le
/// compteur en mémoire s'applique toujours).
fn enregistrer_echecs(session: &SessionState, echecs: u32) {
    let Some(dir) = session.fichier_echecs.lock().clone() else { return };
    let fin = session.locked_until.lock().map(|i| {
        maintenant_unix() + i.saturating_duration_since(Instant::now()).as_secs()
    });
    if !dir.is_dir() {
        return;
    }
    if let Err(e) = ecrire_echecs(&dir, echecs, fin) {
        eprintln!("[totp] enregistrement des échecs impossible : {:?}", e.kind());
    }
}

/// Configuration TOTP refusée quand une protection existe et que la session n'est pas ouverte.
fn setup_refused(already_protected: bool, authenticated: bool) -> bool {
    already_protected && !authenticated
}

/// Connexion réussie : compteur remis à zéro, en mémoire et dans `echecs_totp.json`.
pub(crate) fn reset_failures(session: &SessionState) {
    *session.failed_totp.lock() = 0;
    *session.locked_until.lock() = None;
    enregistrer_echecs(session, 0);
}

/// Enregistre le secret confirmé : trousseau d'abord, marqueur ensuite. Si le marqueur ne peut
/// pas être écrit, le secret précédent est remis (jamais de TOTP enregistré sans confirmation
/// de bout en bout).
fn enable_totp(kc: &Keychain, secret: &str, creation: Creation) -> Result<(), String> {
    let previous = kc
        .with_secrets(creation, |s| s.totp_secret.clone().map(Zeroizing::new))
        .map_err(|e| e.message())?;
    kc.update_with(creation, |s| s.totp_secret = Some(secret.to_string()))?;
    if let Err(e) = kc.set_totp_marker(true) {
        let _ = kc.update_with(creation, |s| s.totp_secret = previous.as_ref().map(|p| p.to_string()));
        return Err(format!("Enregistrement du mode TOTP impossible : {e}"));
    }
    Ok(())
}

/// Marqueur retiré AVANT l'élément : un arrêt entre les deux laisse un TOTP sans marqueur,
/// retrouvé à la lecture suivante (révocation non faite, jamais de code sauté par erreur).
fn revoke(kc: &Keychain) -> Result<(), String> {
    kc.set_totp_marker(false)
        .map_err(|e| format!("Désactivation du mode TOTP impossible : {e}"))?;
    if let Err(e) = kc.update(|s| s.totp_secret = None) {
        let _ = kc.set_totp_marker(true);
        return Err(e);
    }
    Ok(())
}

/// Vrai si le mode TOTP est configuré.
/// Marqueur présent → vrai sans lire le trousseau. Sinon l'élément du trousseau fait foi (lu au
/// plus une fois, puis gardé en mémoire) et le marqueur est reposé s'il manquait.
pub fn has_totp(kc: &Keychain) -> bool {
    has_totp_checked(kc).unwrap_or(true)
}

/// Comme `has_totp`, mais rend l'erreur du trousseau (refus, contenu illisible) au lieu de
/// supposer le TOTP actif : au démarrage, l'utilisateur voit l'explication et « Réessayer »
/// plutôt qu'un écran de code qu'il n'a peut-être jamais configuré. La base reste fermée.
pub fn has_totp_checked(kc: &Keychain) -> Result<bool, LoadError> {
    // Réinitialisation inachevée : aucune lecture du trousseau (jamais de migration qui
    // réécrirait `secrets_v2` ou un fichier d'état depuis un ancien élément pas encore effacé).
    // Mode considéré protégé : aucune nouvelle configuration n'est proposée tant qu'elle n'est
    // pas terminée. Dossier inconnu ou illisible (aucune réinitialisation commencée) : erreur
    // « Rien n'a été effacé » + « Réessayer », jamais un mode TOTP qui n'existe pas.
    match kc.etat_reinitialisation() {
        Ok(()) => {}
        Err(m) if m == crate::reinitialisation::MESSAGE_INACHEVEE => return Ok(true),
        Err(_) => return Err(LoadError::EtatInverifiable),
    }
    if kc.totp_marker() || kc.fichier_present(crate::protection_cle::FICHIER_TOTP) {
        return Ok(true);
    }
    // Lot W2 : Windows Hello seul (aucun fichier TOTP) : pas de code, et aucune lecture (elle
    // exigerait Windows Hello).
    if kc.hello_actif() {
        return Ok(false);
    }
    // Marqueur reposé SOUS le verrou des secrets : une réinitialisation (qui prend ce verrou pour
    // vider le trousseau, puis efface les fichiers d'état) ne peut pas être suivie d'une
    // réécriture tardive du marqueur qui ferait croire à un TOTP sur l'installation neuve.
    match kc.with_secrets(Creation::MustExist, |s| {
        let actif = s.totp_secret.is_some();
        if actif {
            let _ = kc.set_totp_marker(true);
        }
        actif
    }) {
        Ok(true) => Ok(true),
        Ok(false) | Err(LoadError::NotFound) => Ok(false),
        // Réinitialisation commencée pendant l'attente du verrou : mode protégé (comme ci-dessus).
        Err(LoadError::ReinitialisationInachevee) => Ok(true),
        Err(e) => Err(e),
    }
}

/// Vérifie un code avec le secret du trousseau (lu au plus une fois par connexion).
/// Secret absent alors que le marqueur l'annonçait : marqueur retiré (le trousseau fait foi).
pub(crate) fn check_code(kc: &Keychain, code: &str) -> Result<bool, String> {
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Ok(false);
    }
    let secret = match kc.with_secrets(Creation::MustExist, |s| s.totp_secret.clone().map(Zeroizing::new)) {
        Ok(Some(s)) => s,
        Ok(None) | Err(LoadError::NotFound) => {
            let _ = kc.set_totp_marker(false);
            return Err("Secret TOTP non trouvé".to_string());
        }
        Err(LoadError::Denied(_)) => return Err(KEYCHAIN_DENIED.to_string()),
        Err(e) => return Err(e.message()),
    };
    verify_code(&secret, code)
}

fn generate_secret() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 20]);
    rand::rngs::OsRng.unwrap_err().fill_bytes(bytes.as_mut());
    Zeroizing::new(BASE32.encode(bytes.as_ref()))
}

fn totp_uri(secret: &str) -> String {
    format!(
        "otpauth://totp/PCR%20Manager?secret={}&issuer=PCR%20Manager&digits=6&period=30&algorithm=SHA1",
        secret
    )
}

/// Vérifie un code TOTP RFC 6238 (SHA-1, 6 chiffres, fenêtre de 30 s, drift ±1 step).
fn verify_code(secret_b32: &str, code: &str) -> Result<bool, String> {
    let step = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 30;
    verify_code_at(secret_b32, code, step)
}

fn verify_code_at(secret_b32: &str, code: &str, step: u64) -> Result<bool, String> {
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Ok(false);
    }
    let upper = Zeroizing::new(secret_b32.to_uppercase());
    let secret = Zeroizing::new(
        BASE32
            .decode(upper.as_bytes())
            .map_err(|_| "Secret TOTP invalide".to_string())?,
    );
    // Comparaison en temps constant, sans copie du code attendu dans une `String` : les trois
    // pas sont toujours calculés et comparés.
    let saisi = code.as_bytes();
    let mut juste = 0u8;
    for drift in [0i64, -1, 1] {
        let counter = (step as i64 + drift) as u64;
        let attendu = Zeroizing::new(chiffres_hotp(hotp(&secret, counter)));
        let mut diff = 0u8;
        for (a, b) in attendu.iter().zip(saisi) {
            diff |= a ^ b;
        }
        juste |= u8::from(diff == 0);
    }
    Ok(juste != 0)
}

/// Les 6 chiffres ASCII d'un code HOTP (zéros en tête compris).
fn chiffres_hotp(mut code: u32) -> [u8; 6] {
    let mut c = [b'0'; 6];
    for i in (0..6).rev() {
        c[i] = b'0' + (code % 10) as u8;
        code /= 10;
    }
    c
}

/// HOTP RFC 4226 avec SHA-1.
fn hotp(secret: &[u8], counter: u64) -> u32 {
    use hmac::{Hmac, Mac};
    use sha1::Sha1;
    type HmacSha1 = Hmac<Sha1>;

    let mut mac = HmacSha1::new_from_slice(secret).expect("HMAC accepte n'importe quelle taille");
    mac.update(&counter.to_be_bytes());
    let result = mac.finalize().into_bytes();
    let offset = (result[19] & 0xf) as usize;
    let code = ((result[offset] & 0x7f) as u32) << 24
        | (result[offset + 1] as u32) << 16
        | (result[offset + 2] as u32) << 8
        | result[offset + 3] as u32;
    code % 1_000_000
}

pub fn ensure_authenticated(session: &SessionState) -> Result<(), String> {
    if !*session.authenticated.lock() {
        return Err("Non authentifié".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::keychain::tests::{json, keychain, FakeStore};
    use crate::keychain::{ACCOUNT_SECRETS, TOTP_MARKER_FILE};

    fn code_now(secret_b32: &str) -> String {
        let secret = BASE32.decode(secret_b32.as_bytes()).unwrap();
        let step = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30;
        format!("{:06}", hotp(&secret, step))
    }

    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn verify_code_vecteur_rfc6238() {
        // RFC 6238, SHA-1, T = 59 s → 94287082 (6 derniers chiffres).
        assert_eq!(verify_code_at(SECRET, "287082", 1), Ok(true));
        assert_eq!(verify_code_at(SECRET, "287082", 2), Ok(true), "dérive -1 tolérée");
        assert_eq!(verify_code_at(SECRET, "287082", 0), Ok(true), "dérive +1 tolérée");
        assert_eq!(verify_code_at(SECRET, "287082", 4), Ok(false));
        assert_eq!(verify_code_at(SECRET, "28708", 1), Ok(false));
        assert_eq!(verify_code_at(SECRET, "28708a", 1), Ok(false));
        assert!(verify_code_at("!!", "287082", 1).is_err());
    }

    #[test]
    fn mode_totp_avec_marqueur_zero_lecture_avant_le_code_puis_une_seule() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();

        assert!(has_totp(&kc));
        assert!(has_totp(&kc));
        assert_eq!(store.reads(), 0, "ouverture de l'app : aucune demande");

        assert!(check_code(&kc, "000000").is_ok());
        assert_eq!(check_code(&kc, &code_now(SECRET)), Ok(true));
        let key = kc.with_secrets(Creation::MustExist, |s| s.db_key.clone()).unwrap();
        assert_eq!(key, "k");
        assert_eq!(store.reads(), 1, "une seule lecture pour le code et la clé de la base");
    }

    #[test]
    fn code_mal_forme_ne_lit_pas_le_trousseau() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = keychain(&store, dir.path());
        assert_eq!(check_code(&kc, "12"), Ok(false));
        assert_eq!(store.reads(), 0);
    }

    #[test]
    fn marqueur_absent_le_trousseau_fait_foi_et_le_marqueur_est_repose() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = keychain(&store, dir.path());
        assert!(has_totp(&kc), "supprimer le marqueur ne fait pas sauter le code");
        assert!(dir.path().join(TOTP_MARKER_FILE).exists());
        assert_eq!(check_code(&kc, &code_now(SECRET)), Ok(true));
        assert_eq!(store.reads(), 1);
    }

    #[test]
    fn mode_legacy_une_seule_lecture() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        assert!(!has_totp(&kc));
        assert!(!has_totp(&kc));
        kc.with_secrets(Creation::CreateIfMissing, |s| assert_eq!(s.db_key, "k")).unwrap();
        assert_eq!(store.reads(), 1);
        assert!(!dir.path().join(TOTP_MARKER_FILE).exists());
    }

    #[test]
    fn premiere_installation_pas_de_totp() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        assert!(!has_totp(&kc));
        assert!(store.items.lock().is_empty(), "has_totp ne crée rien");
    }

    #[test]
    fn refus_du_trousseau_le_code_reste_exige() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        store.deny_get.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        assert!(has_totp(&kc));
        assert_eq!(check_code(&kc, &code_now(SECRET)), Err(KEYCHAIN_DENIED.to_string()));
    }

    #[test]
    fn element_illisible_le_code_reste_exige() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "{corrompu")]);
        let kc = keychain(&store, dir.path());
        assert!(has_totp(&kc));
        assert!(check_code(&kc, "123456").is_err());
    }

    #[test]
    fn marqueur_sans_secret_erreur_et_marqueur_retire() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        assert_eq!(check_code(&kc, "123456"), Err("Secret TOTP non trouvé".to_string()));
        assert!(!kc.totp_marker());
    }

    #[test]
    fn revocation_retire_secret_et_marqueur_cle_conservee() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        revoke(&kc).unwrap();
        assert!(!kc.totp_marker());
        let c = store.combined().unwrap();
        assert_eq!(c.totp_secret, None);
        assert_eq!(c.db_key, "k");
        assert!(!has_totp(&kc));
    }

    #[test]
    fn revocation_echouee_garde_le_totp_et_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        store.deny_set.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        assert!(revoke(&kc).is_err());
        assert!(kc.totp_marker());
        assert!(has_totp(&kc));
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some(SECRET));
    }

    #[test]
    fn has_totp_checked_refus_rend_l_erreur_au_demarrage() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        store.deny_get.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        assert!(matches!(has_totp_checked(&kc), Err(LoadError::Denied(_))));
        assert!(has_totp(&kc), "ailleurs, un refus laisse le code exigé");
    }

    #[test]
    fn has_totp_checked_marqueur_sans_lecture() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        assert_eq!(has_totp_checked(&kc), Ok(true));
        assert_eq!(store.reads(), 0);
    }

    #[test]
    fn enable_totp_enregistre_secret_et_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        enable_totp(&kc, SECRET, Creation::CreateIfMissing).unwrap();
        assert!(kc.totp_marker());
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some(SECRET));
        assert_eq!(store.combined().unwrap().db_key, "k");
    }

    #[test]
    fn enable_totp_marqueur_impossible_remet_l_ancien_secret() {
        // Marqueur impossible à écrire (un dossier à sa place) dans un dossier de données lisible
        // (un dossier illisible est refusé dès la lecture : `EtatInverifiable`).
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(TOTP_MARKER_FILE)).unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        assert!(enable_totp(&kc, SECRET, Creation::CreateIfMissing).is_err());
        assert_eq!(store.combined().unwrap().totp_secret, None);
        assert!(!has_totp(&kc), "jamais de code exigé pour un secret non confirmé");
    }

    #[test]
    fn enable_totp_mode_mac_ne_genere_jamais_de_cle_de_base() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        assert!(enable_totp(&kc, SECRET, Creation::MustExist).is_err());
        assert!(store.items.lock().is_empty(), "aucune clé aléatoire écrite");
        assert!(!kc.totp_marker());
    }

    #[test]
    fn setup_refuse_si_protege_et_session_fermee() {
        assert!(setup_refused(true, false));
        assert!(!setup_refused(true, true));
        assert!(!setup_refused(false, false));
        assert!(!setup_refused(false, true));
    }

    #[test]
    fn record_failure_verrouille_apres_cinq_echecs_et_reset_libere() {
        let session = SessionState::new();
        for _ in 0..4 {
            record_failure(&session);
        }
        assert!(check_lockout(&session).is_ok());
        record_failure(&session);
        assert!(check_lockout(&session).is_err());
        reset_failures(&session);
        assert!(check_lockout(&session).is_ok());
        assert_eq!(*session.failed_totp.lock(), 0);
    }

    // ── Échecs persistants (décision utilisateur du 15/12/2026) ──

    #[test]
    fn lire_echecs_fichier_absent_sans_code_aucun_echec() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(lire_echecs(dir.path(), false, 1_000), (0, 0));
    }

    #[test]
    fn lire_echecs_fichier_absent_avec_code_cinq_echecs_et_attente() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(lire_echecs(dir.path(), true, 1_000), (5, 30));
    }

    #[test]
    fn lire_echecs_fichier_corrompu_cinq_echecs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FICHIER_ECHECS_TOTP), b"{pas du json").unwrap();
        assert_eq!(lire_echecs(dir.path(), false, 1_000), (5, 30));
    }

    #[test]
    fn lire_echecs_version_inconnue_cinq_echecs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FICHIER_ECHECS_TOTP), br#"{"v":2,"echecs":0,"bloque_jusqu_a":null}"#).unwrap();
        assert_eq!(lire_echecs(dir.path(), false, 1_000), (5, 30));
    }

    #[test]
    fn lire_echecs_dossier_a_la_place_du_fichier_cinq_echecs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(FICHIER_ECHECS_TOTP)).unwrap();
        assert_eq!(lire_echecs(dir.path(), false, 1_000), (5, 30));
    }

    #[test]
    fn lire_echecs_attente_lointaine_bornee_a_300_secondes() {
        let dir = tempfile::tempdir().unwrap();
        ecrire_echecs(dir.path(), 9, Some(1_000_000)).unwrap();
        assert_eq!(lire_echecs(dir.path(), true, 1_000), (9, 300));
    }

    #[test]
    fn lire_echecs_attente_expiree_garde_le_compteur_sans_attente() {
        let dir = tempfile::tempdir().unwrap();
        ecrire_echecs(dir.path(), 6, Some(900)).unwrap();
        assert_eq!(lire_echecs(dir.path(), true, 1_000), (6, 0));
    }

    #[test]
    fn ecrire_echecs_aller_retour_sans_fichier_temporaire_restant() {
        let dir = tempfile::tempdir().unwrap();
        ecrire_echecs(dir.path(), 3, None).unwrap();
        ecrire_echecs(dir.path(), 5, Some(1_030)).unwrap();
        assert_eq!(lire_echecs(dir.path(), true, 1_000), (5, 30));
        assert!(!dir.path().join(FICHIER_ECHECS_TOTP_TMP).exists());
    }

    #[test]
    fn record_failure_persiste_et_bloque_encore_apres_redemarrage() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionState::new();
        charger_echecs(&session, Some(dir.path()));
        for _ in 0..5 {
            record_failure(&session);
        }
        let apres_redemarrage = SessionState::new();
        charger_echecs(&apres_redemarrage, Some(dir.path()));
        assert_eq!(*apres_redemarrage.failed_totp.lock(), 5);
        assert!(check_lockout(&apres_redemarrage).is_err());
    }

    #[test]
    fn record_failure_sous_le_seuil_persiste_le_compteur_sans_attente() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionState::new();
        charger_echecs(&session, Some(dir.path()));
        record_failure(&session);
        record_failure(&session);
        assert_eq!(lire_echecs(dir.path(), true, maintenant_unix()), (2, 0));
    }

    #[test]
    fn reset_failures_ecrit_zero_et_garde_le_fichier() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionState::new();
        charger_echecs(&session, Some(dir.path()));
        for _ in 0..6 {
            record_failure(&session);
        }
        reset_failures(&session);
        assert!(dir.path().join(FICHIER_ECHECS_TOTP).is_file());
        assert_eq!(lire_echecs(dir.path(), true, maintenant_unix()), (0, 0));
    }

    #[test]
    fn charger_echecs_fichier_supprime_avec_code_configure_bloque() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(crate::protection_cle::FICHIER_TOTP), b"x").unwrap();
        let session = SessionState::new();
        charger_echecs(&session, Some(dir.path()));
        assert_eq!(*session.failed_totp.lock(), 5);
        assert!(check_lockout(&session).is_err());
    }

    #[test]
    fn charger_echecs_sans_dossier_memoire_seule() {
        let session = SessionState::new();
        charger_echecs(&session, None);
        record_failure(&session);
        assert!(session.fichier_echecs.lock().is_none());
        assert_eq!(*session.failed_totp.lock(), 1);
    }

    // ── Tentative enregistrée avant la vérification (revue sécurité, cycle 1) ──

    fn session_avec_echecs(dir: &std::path::Path, echecs: u32) -> SessionState {
        ecrire_echecs(dir, echecs, None).unwrap();
        let session = SessionState::new();
        charger_echecs(&session, Some(dir));
        session
    }

    #[test]
    fn engager_tentative_fichier_ecrivable_compte_et_enregistre_avant_verification() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_avec_echecs(dir.path(), 2);

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 3);
        assert!(session.locked_until.lock().is_none());
        assert_eq!(lire_echecs(dir.path(), true, maintenant_unix()), (3, 0));
    }

    #[test]
    fn engager_tentative_cinquieme_tentative_pose_attente_enregistree() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_avec_echecs(dir.path(), 4);

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 5);
        assert!(check_lockout(&session).is_err());
        let (echecs, attente) = lire_echecs(dir.path(), true, maintenant_unix());
        assert_eq!(echecs, 5);
        assert!((29..=30).contains(&attente));
    }

    #[test]
    fn engager_tentative_fichier_non_ecrivable_refuse_sans_compter() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("donnees");
        std::fs::create_dir(&dir).unwrap();
        let session = session_avec_echecs(&dir, 1);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, b"plus un dossier").unwrap();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_ECHECS_NON_ENREGISTRES.to_string()));
        assert_eq!(*session.failed_totp.lock(), 1);
    }

    #[test]
    fn engager_tentative_temp_occupe_par_un_dossier_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_avec_echecs(dir.path(), 0);
        std::fs::create_dir(dir.path().join(FICHIER_ECHECS_TOTP_TMP)).unwrap();

        assert!(engager_tentative(&session).is_err());
        assert_eq!(*session.failed_totp.lock(), 0);
    }

    #[test]
    fn engager_tentative_puis_redemarrage_sans_succes_tentative_comptee() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_avec_echecs(dir.path(), 0);

        engager_tentative(&session).unwrap();
        let apres_redemarrage = SessionState::new();
        charger_echecs(&apres_redemarrage, Some(dir.path()));

        assert_eq!(*apres_redemarrage.failed_totp.lock(), 1);
    }

    #[test]
    fn engager_tentative_puis_reset_compteur_a_zero() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_avec_echecs(dir.path(), 3);

        engager_tentative(&session).unwrap();
        reset_failures(&session);

        assert_eq!(lire_echecs(dir.path(), true, maintenant_unix()), (0, 0));
    }

    #[test]
    fn config_totp_autorisee_dans_le_delai_vrai() {
        let session = SessionState::new();
        *session.totp_config_autorisee.lock() = Some(Instant::now() + DUREE_CONFIG_TOTP);
        assert!(config_totp_autorisee(&session));
    }

    #[test]
    fn config_totp_autorisee_expiree_faux_et_secret_en_attente_efface() {
        let session = SessionState::new();
        *session.pending_totp.lock() = Some(generate_secret());
        *session.totp_config_autorisee.lock() = Some(Instant::now() - std::time::Duration::from_secs(1));

        assert!(!config_totp_autorisee(&session));
        assert!(session.pending_totp.lock().is_none());
        assert!(session.totp_config_autorisee.lock().is_none());
    }

    #[test]
    fn config_totp_autorisee_aucune_faux() {
        assert!(!config_totp_autorisee(&SessionState::new()));
    }

    #[test]
    fn chiffres_hotp_zeros_en_tete_six_chiffres() {
        assert_eq!(&chiffres_hotp(42), b"000042");
        assert_eq!(&chiffres_hotp(999_999), b"999999");
    }

    #[test]
    fn verify_code_at_code_du_pas_precedent_accepte() {
        let secret = BASE32.decode(SECRET.as_bytes()).unwrap();
        let code = format!("{:06}", hotp(&secret, 99));
        assert_eq!(verify_code_at(SECRET, &code, 100), Ok(true));
    }

    #[test]
    fn verify_code_at_code_hors_fenetre_refuse() {
        let secret = BASE32.decode(SECRET.as_bytes()).unwrap();
        let code = format!("{:06}", hotp(&secret, 97));
        assert_eq!(verify_code_at(SECRET, &code, 100), Ok(false));
    }

    #[test]
    fn generate_secret_base32_20_octets() {
        let s = generate_secret();
        assert_eq!(BASE32.decode(s.as_bytes()).unwrap().len(), 20);
        assert_ne!(*s, *generate_secret());
    }

    #[test]
    fn test_ensure_authenticated_unauthenticated() {
        let session = SessionState::new();
        assert!(ensure_authenticated(&session).is_err());
    }

    #[test]
    fn test_ensure_authenticated_authenticated() {
        let session = SessionState::new();
        *session.authenticated.lock() = true;
        assert!(ensure_authenticated(&session).is_ok());
    }

    #[test]
    fn test_failed_totp_lockout() {
        let session = SessionState::new();

        // Simulate 5 failed attempts
        for _ in 0..5 {
            *session.failed_totp.lock() += 1;
        }

        let failed_count = *session.failed_totp.lock();
        assert_eq!(failed_count, 5);

        // Set lockout as totp_login would
        let attempts_over_5 = (failed_count - 5).min(4);
        let backoff_secs = 30u64 * (1u64 << attempts_over_5);
        let backoff_secs = backoff_secs.min(300);

        let mut locked = session.locked_until.lock();
        *locked = Some(Instant::now() + std::time::Duration::from_secs(backoff_secs));

        // Verify lockout is set and will reject login attempts
        assert!(locked.is_some());
        if let Some(locked_time) = *locked {
            assert!(Instant::now() < locked_time);
        }
    }

    #[test]
    fn test_reset_counters_on_success() {
        let session = SessionState::new();

        // Simulate failed attempt state
        *session.failed_totp.lock() = 3;
        *session.locked_until.lock() = Some(Instant::now() + std::time::Duration::from_secs(60));

        // Reset as totp_login would on successful code
        *session.failed_totp.lock() = 0;
        *session.locked_until.lock() = None;

        // Verify counters are reset
        assert_eq!(*session.failed_totp.lock(), 0);
        assert!(session.locked_until.lock().is_none());
    }

    #[test]
    fn dossier_de_donnees_inconnu_ni_lecture_ni_ecriture_ni_mode_totp_invente() {
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = Keychain::pour_dossier(
            Box::new(store.clone()),
            None,
            Box::new(|_, _| crate::keychain::Probe::Unknown),
        );
        assert_eq!(has_totp_checked(&kc), Err(LoadError::EtatInverifiable));
        let message = totp_disponible(&kc).unwrap_err();
        assert!(message.contains("Rien n'a été effacé"), "jamais un écran de code inventé");
        assert!(has_totp(&kc), "ailleurs, fermé par défaut (déconnexion : base fermée)");
        assert!(matches!(kc.with_secrets(Creation::CreateIfMissing, |_| ()), Err(LoadError::EtatInverifiable)));
        assert!(kc.update(|s| s.totp_secret = None).is_err());
        assert!(kc.set_totp_marker(true).is_err(), "aucun fichier dans le dossier courant");
        assert!(!kc.totp_marker());
        assert_eq!(store.reads(), 0, "trousseau jamais lu");
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some(SECRET), "rien modifié");
    }

    #[test]
    fn totp_disponible_inchange_hors_dossier_inverifiable() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        assert_eq!(totp_disponible(&kc), Ok(false));
        store.deny_get.lock().insert(ACCOUNT_SECRETS.into());
        kc.forget();
        assert_eq!(totp_disponible(&kc), Ok(true), "un refus du trousseau laisse le code exigé");
        std::fs::write(dir.path().join(crate::reinitialisation::MARQUEUR_REINITIALISATION), b"").unwrap();
        assert_eq!(totp_disponible(&kc), Ok(true), "réinitialisation inachevée : mode protégé");
    }

    #[cfg(unix)]
    #[test]
    fn dossier_illisible_n_invente_pas_de_mode_totp() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("donnees");
        std::fs::write(&dir, b"pas un dossier").unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, &dir);
        assert_eq!(has_totp_checked(&kc), Err(LoadError::EtatInverifiable));
        assert!(totp_disponible(&kc).is_err());
        assert_eq!(store.reads(), 0);
    }
}
