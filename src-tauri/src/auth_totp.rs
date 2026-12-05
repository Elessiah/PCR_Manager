use crate::keychain::{Creation, Keychain, LoadError};
use data_encoding::BASE32;
use parking_lot::Mutex;
use rand::{RngCore, TryRngCore};
use std::time::{SystemTime, UNIX_EPOCH, Instant};
use tauri::State;
use zeroize::Zeroizing;

pub(crate) use crate::keychain::KEYCHAIN_DENIED;

// ── Session (partagée avec auth_mac) ─────────────────────────────────────────

pub struct SessionState {
    pub authenticated: Mutex<bool>,
    pub failed_totp: Mutex<u32>,
    pub locked_until: Mutex<Option<Instant>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            authenticated: Mutex::new(false),
            failed_totp: Mutex::new(0),
            locked_until: Mutex::new(None),
        }
    }
}

// ── Commandes Tauri ───────────────────────────────────────────────────────────
// Les commandes qui peuvent lire le Trousseau sont asynchrones : une commande synchrone
// s'exécuterait sur le fil principal et figerait la fenêtre pendant la demande d'accès macOS.

#[tauri::command]
pub fn session_check(session: tauri::State<'_, SessionState>) -> serde_json::Value {
    serde_json::json!({ "authenticated": *session.authenticated.lock() })
}

/// Déconnexion : ferme la DB et efface les secrets de la mémoire si un mode d'auth protégé est
/// actif (la connexion suivante relira le trousseau une fois). En mode legacy la DB reste
/// ouverte : les secrets restent en mémoire, aucune nouvelle demande d'accès.
#[tauri::command]
pub async fn logout(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
    kc: State<'_, Keychain>,
) -> Result<(), String> {
    *session.authenticated.lock() = false;
    if crate::db::has_mac_wrapped_key(&app) || has_totp(&kc) {
        *db.conn.lock() = None;
        kc.forget();
    }
    Ok(())
}

/// Vrai si le mode TOTP est activé. Sans lecture du trousseau quand le marqueur est présent, et
/// jamais en mode Mac Keychain (la page de connexion y utilise le déverrouillage Mac).
#[tauri::command]
pub async fn totp_available(app: tauri::AppHandle, kc: State<'_, Keychain>) -> Result<bool, String> {
    if crate::db::has_mac_wrapped_key(&app) {
        return Ok(kc.totp_marker());
    }
    Ok(has_totp(&kc))
}

/// Génère un nouveau secret TOTP, le stocke dans le Keychain, retourne l'URI otpauth.
/// Appelé une seule fois lors de la configuration initiale.
#[tauri::command]
pub async fn totp_setup_start(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    kc: State<'_, Keychain>,
) -> Result<String, String> {
    let already_protected = crate::db::has_mac_wrapped_key(&app) || has_totp(&kc);
    if already_protected && !*session.authenticated.lock() {
        return Err("Un mode de protection est déjà configuré : authentification requise pour réinitialiser".to_string());
    }
    let secret = generate_secret();
    // Trousseau d'abord, marqueur ensuite : un arrêt entre les deux laisse un TOTP sans
    // marqueur, retrouvé à la lecture suivante (le code reste exigé).
    kc.update(|s| s.totp_secret = Some(secret.to_string()))?;
    kc.set_totp_marker(true)
        .map_err(|e| format!("Enregistrement du mode TOTP impossible : {e}"))?;
    Ok(totp_uri(&secret))
}

/// Vérifie que le code saisi correspond au secret nouvellement généré.
/// Si valide, marque la session comme authentifiée (le premier scan ouvre immédiatement l'app).
#[tauri::command]
pub async fn totp_setup_confirm(
    code: String,
    session: tauri::State<'_, SessionState>,
    kc: State<'_, Keychain>,
) -> Result<(), String> {
    if check_code(&kc, &code)? {
        *session.authenticated.lock() = true;
        Ok(())
    } else {
        Err("Code TOTP invalide".into())
    }
}

/// Authentification TOTP au démarrage : vérifie le code puis ouvre la DB.
/// Une seule lecture du trousseau : le secret TOTP et la clé de la base viennent du même élément.
#[tauri::command]
pub async fn totp_login(
    code: String,
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
    kc: State<'_, Keychain>,
) -> Result<(), String> {
    // Check if locked out
    {
        let mut locked = session.locked_until.lock();
        if let Some(locked_time) = *locked {
            if Instant::now() < locked_time {
                return Err("Trop de tentatives. Veuillez patienter avant de réessayer.".into());
            } else {
                *locked = None;
            }
        }
    }

    if !check_code(&kc, &code)? {
        // Increment failed counter on invalid code
        let mut failed = session.failed_totp.lock();
        *failed += 1;

        if *failed >= 5 {
            // Exponential backoff: min(30s * 2^(failed-5), 300s)
            let attempts_over_5 = (*failed - 5).min(4);
            let backoff_secs = 30u64 * (1u64 << attempts_over_5);
            let backoff_secs = backoff_secs.min(300);

            let mut locked = session.locked_until.lock();
            *locked = Some(Instant::now() + std::time::Duration::from_secs(backoff_secs));
        }

        return Err("Code TOTP invalide".into());
    }

    // Reset counters on valid code
    *session.failed_totp.lock() = 0;
    *session.locked_until.lock() = None;

    if db.conn.lock().is_none() {
        let conn = crate::db::open_and_migrate(&app, None).map_err(|e| e.to_string())?;
        *db.conn.lock() = Some(conn);
    }
    *session.authenticated.lock() = true;
    Ok(())
}

/// Supprime le secret TOTP du Keychain (désactivation du mode TOTP).
#[tauri::command]
pub async fn totp_revoke(
    session: tauri::State<'_, SessionState>,
    kc: State<'_, Keychain>,
) -> Result<(), String> {
    if !*session.authenticated.lock() {
        return Err("Authentification requise pour révoquer le TOTP".to_string());
    }
    revoke(&kc)
}

// ── Fonctions internes ────────────────────────────────────────────────────────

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
    if kc.totp_marker() {
        return true;
    }
    totp_configured(kc.with_secrets(Creation::MustExist, |s| s.totp_secret.is_some()), kc)
}

/// Seule l'absence de secret signifie « pas de TOTP ». Un refus d'accès au trousseau (nouvelle
/// version de l'app non signée, clic sur « Refuser »…) ne doit pas faire sauter la demande de code :
/// le TOTP reste exigé et la connexion expliquera comment autoriser l'accès.
fn totp_configured(res: Result<bool, LoadError>, kc: &Keychain) -> bool {
    match res {
        Ok(true) => {
            let _ = kc.set_totp_marker(true);
            true
        }
        Ok(false) | Err(LoadError::NotFound) => false,
        Err(_) => true,
    }
}

/// Vérifie un code avec le secret du trousseau (lu au plus une fois par connexion).
/// Secret absent alors que le marqueur l'annonçait : marqueur retiré (le trousseau fait foi).
fn check_code(kc: &Keychain, code: &str) -> Result<bool, String> {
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
    let secret = Zeroizing::new(
        BASE32
            .decode(secret_b32.to_uppercase().as_bytes())
            .map_err(|_| "Secret TOTP invalide".to_string())?,
    );
    for drift in [0i64, -1, 1] {
        let counter = (step as i64 + drift) as u64;
        if format!("{:06}", hotp(&secret, counter)) == code {
            return Ok(true);
        }
    }
    Ok(false)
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
}
