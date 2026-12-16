//! Connexion sous Windows (lot W2) : Windows Hello, gestion des méthodes (page « Paramètres »)
//! et verrouillage immédiat à la mise en veille et au verrouillage de la session Windows.
//!
//! Les fichiers enveloppés et les appels Hello / TPM sont dans `protection_cle.rs` ; le code TOTP
//! garde ses commandes (`auth_totp.rs`). Ajouter, retirer ou reconfigurer une méthode quand une
//! protection existe exige une confirmation récente par une méthode active
//! (`connexion_confirmer`, valable `DUREE_CONFIRMATION`, consommée par l'opération).

use crate::auth_totp::{blocking, ensure_authenticated, SessionState};
use crate::keychain::{Creation, Keychain};
use crate::protection_cle::{MagasinProtege, Methodes};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

/// Durée de validité d'une confirmation par une méthode active.
pub const DUREE_CONFIRMATION: Duration = Duration::from_secs(120);

/// Événement envoyé au frontend quand la session est verrouillée par le système (veille, Win+L).
pub const EVENEMENT_VERROUILLAGE: &str = "session-verrouillee";

#[derive(serde::Serialize)]
pub struct EtatConnexion {
    pub hello: bool,
    pub totp: bool,
    pub hello_disponible: bool,
    pub tpm_disponible: bool,
    /// Fichier du code TOTP illisible (connexion faite par Hello) : à reconfigurer.
    pub totp_illisible: bool,
    /// Compteur d'échecs du code TOTP dans le TPM : « pret », « a_creer » (confirmation de
    /// Windows nécessaire), « non_conforme » ou « indisponible » (`auth_totp::etat_compteur_ui`).
    pub compteur_totp: &'static str,
}

fn magasin(app: &tauri::AppHandle) -> Arc<MagasinProtege> {
    app.state::<Arc<MagasinProtege>>().inner().clone()
}

/// Méthodes actives et disponibles (aucune donnée, aucune lecture de secret) : écran de
/// connexion, première configuration, Paramètres.
#[tauri::command]
pub async fn methodes_connexion(app: tauri::AppHandle) -> Result<EtatConnexion, String> {
    let m = magasin(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let Methodes { hello, totp } = m.methodes_effectives();
        EtatConnexion {
            hello,
            totp,
            hello_disponible: m.protecteur().hello_disponible(),
            tpm_disponible: m.protecteur().tpm_disponible(),
            totp_illisible: totp && m.totp_illisible(),
            compteur_totp: crate::auth_totp::etat_compteur_ui(m.protecteur()),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Création du compteur d'échecs du TPM autorisée sans session seulement quand elle sert à la
/// première configuration (aucune protection) ou à la connexion par code (code configuré, lot
/// W1 sans compteur). Avec une session : toujours (ajout du code dans les Paramètres). Jamais
/// pour une installation protégée par Windows Hello seul sans session.
pub(crate) fn creation_compteur_autorisee(protege: bool, totp: bool, authentifie: bool) -> bool {
    authentifie || !protege || totp
}

/// Une seule demande de confirmation de Windows à la fois.
static CREATION_COMPTEUR_EN_COURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct CreationEnCours;

impl CreationEnCours {
    fn prendre() -> Option<Self> {
        use std::sync::atomic::Ordering;
        CREATION_COMPTEUR_EN_COURS
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for CreationEnCours {
    fn drop(&mut self) {
        CREATION_COMPTEUR_EN_COURS.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Pause après une demande refusée ou échouée : un appel répété (boucle, clic bloqué) ne peut
/// pas enchaîner les invites UAC (habituer à cliquer « Oui » sans lire).
pub(crate) const PAUSE_APRES_ECHEC_CREATION: std::time::Duration = std::time::Duration::from_secs(10);
static DERNIER_ECHEC_CREATION: parking_lot::Mutex<Option<std::time::Instant>> = parking_lot::Mutex::new(None);

/// Un échec de création met la demande en pause, sauf l'exécutable hors de Program Files
/// (lot W5) : aucune invite n'a été affichée et réessayer n'y change rien ; sans pause, le
/// conseil de réinstallation reste affiché à chaque essai.
pub(crate) fn echec_met_en_pause(message: &str) -> bool {
    message != crate::auth_totp::MESSAGE_EMPLACEMENT_NON_PROTEGE
}

/// Vrai si la dernière demande refusée ou échouée date de moins de `PAUSE_APRES_ECHEC_CREATION`.
pub(crate) fn creation_en_pause(dernier_echec: Option<std::time::Instant>, maintenant: std::time::Instant) -> bool {
    dernier_echec.is_some_and(|d| maintenant.saturating_duration_since(d) < PAUSE_APRES_ECHEC_CREATION)
}

/// Vrai si une réinitialisation a commencé depuis `generation_avant` (même terminée), ou si
/// une réinitialisation est inachevée : rien ne doit alors être écrit après la demande de
/// Windows (ni référence ni clé TPM recréées dans une installation effacée).
pub(crate) fn ecriture_apres_demande_refusee(generation_avant: u64, generation_apres: u64, etat: Result<(), String>) -> bool {
    generation_avant != generation_apres || etat.is_err()
}

/// Crée le compteur d'échecs du code TOTP dans le TPM (décision utilisateur du 16/12/2026) :
/// Windows demande une confirmation (invite UAC) et l'assistant élevé crée l'index, puis ses
/// attributs sont relus (`auth_totp::preparer_compteur`). Aucune donnée transmise ni rendue.
/// Sans session (`creation_compteur_autorisee`) : seulement pour la première configuration ou
/// une installation avec code TOTP. Le verrou de démarrage n'est pas tenu pendant la demande
/// de Windows (qui peut rester affichée) : il l'est pour la vérification et la référence.
#[tauri::command]
pub async fn compteur_totp_creer(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    let Some(_en_cours) = CreationEnCours::prendre() else {
        return Err(crate::auth_totp::MESSAGE_CREATION_EN_COURS.into());
    };
    if creation_en_pause(*DERNIER_ECHEC_CREATION.lock(), std::time::Instant::now()) {
        return Err(crate::auth_totp::MESSAGE_CREATION_EN_PAUSE.into());
    }
    let m = magasin(&app);
    let generation;
    {
        let _guard = lock.0.lock().await;
        crate::reinitialisation::refuser_si_inachevee(&app)?;
        generation = crate::reinitialisation::generation();
        let m2 = m.clone();
        let Methodes { hello, totp } = tauri::async_runtime::spawn_blocking(move || m2.methodes_effectives())
            .await
            .map_err(|e| e.to_string())?;
        let protege = hello || totp;
        if !creation_compteur_autorisee(protege, totp, *session.authenticated.lock()) {
            return Err("Authentification requise".into());
        }
    }
    let fenetre = fenetre_principale(&app);
    let m2 = m.clone();
    let resultat = tauri::async_runtime::spawn_blocking(move || crate::auth_totp::preparer_compteur(m2.protecteur(), fenetre))
        .await
        .map_err(|e| e.to_string())?;
    let cree = match resultat {
        Ok(c) => c,
        Err(e) => {
            if echec_met_en_pause(&e) {
                *DERNIER_ECHEC_CREATION.lock() = Some(std::time::Instant::now());
            }
            return Err(e);
        }
    };
    if cree {
        let _guard = lock.0.lock().await;
        // Réinitialisation commencée pendant la demande (terminée ou non) : rien n'est écrit.
        let etat = crate::reinitialisation::refuser_si_inachevee(&app);
        if !ecriture_apres_demande_refusee(generation, crate::reinitialisation::generation(), etat) {
            let dir = app.path().app_local_data_dir().ok();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::auth_totp::apres_creation_compteur(dir.as_deref(), m.protecteur())
            })
            .await;
        }
    }
    Ok(())
}

/// Fenêtre principale (parente de la demande de Windows, pour qu'elle passe au premier plan).
#[cfg(target_os = "windows")]
fn fenetre_principale(app: &tauri::AppHandle) -> isize {
    app.get_webview_window("main")
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as isize)
}

#[cfg(not(target_os = "windows"))]
fn fenetre_principale(_: &tauri::AppHandle) -> isize {
    0
}

/// Connexion par Windows Hello : signature (demande Hello), déchiffrement, ouverture de la base.
#[tauri::command]
pub async fn hello_login(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    db: tauri::State<'_, crate::db::DbState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    let _guard = lock.0.lock().await;
    crate::reinitialisation::refuser_si_inachevee(&app)?;
    let m = magasin(&app);
    blocking(&app, move |kc| deverrouiller_par_hello(kc, &m)).await??;
    if db.conn.lock().is_none() {
        let conn = crate::db::open_and_migrate(&app).map_err(|e| e.to_string())?;
        *db.conn.lock() = Some(conn);
    }
    *session.authenticated.lock() = true;
    finir_migration(&app).await;
    Ok(())
}

/// Après une connexion réussie : note les sauvegardes enregistrées base fermée, puis retire
/// l'ancien élément DPAPI s'il est resté (voir `MagasinProtege::finir_migration`). Tout échec
/// est sans effet (l'élément reste).
pub(crate) async fn finir_migration(app: &tauri::AppHandle) {
    // Sauvegardes enregistrées pendant que la base était fermée : notées maintenant.
    if let Ok(conn) = app.state::<crate::db::DbState>().get() {
        crate::commands::parametres::noter_en_attente(&conn);
    }
    let m = magasin(app);
    let _ = blocking(app, move |kc| {
        if let Ok(json) = kc.json_actuel(Creation::MustExist) {
            m.finir_migration(&json);
        }
    })
    .await;
}

/// Lit les secrets par Windows Hello et les garde en mémoire (`Keychain`).
pub(crate) fn deverrouiller_par_hello(kc: &Keychain, m: &MagasinProtege) -> Result<(), String> {
    if !m.methodes().hello {
        return Err("Windows Hello n'est pas activé sur ce poste.".into());
    }
    // Mémoire vidée d'abord : la lecture suivante rend le contenu déchiffré par Hello.
    kc.forget();
    m.deverrouiller_hello().map_err(|e| e.0)?;
    kc.with_secrets(Creation::MustExist, |_| ()).map_err(|e| e.message())
}

/// Confirmation par une méthode active (Paramètres) : `methode` = "hello" ou "totp" (avec
/// `code`). Valable `DUREE_CONFIRMATION` pour une seule opération.
#[tauri::command]
pub async fn connexion_confirmer(
    methode: String,
    code: Option<String>,
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    ensure_authenticated(&session)?;
    crate::auth_totp::check_lockout(&session)?;
    let m = magasin(&app);
    let actives = m.methodes();
    match methode.as_str() {
        "hello" if actives.hello => {
            // Signature et déchiffrement d'essai : les secrets de la session ne sont pas touchés.
            let m2 = m.clone();
            tauri::async_runtime::spawn_blocking(move || m2.verifier_hello().map_err(|e| e.0))
                .await
                .map_err(|e| e.to_string())??;
        }
        "totp" if actives.totp => {
            let code = code.unwrap_or_default();
            // Une vérification à la fois ; tentative enregistrée avant la vérification.
            let _verification = session.verification_totp.lock().await;
            crate::auth_totp::check_lockout(&session)?;
            // Jamais en même temps qu'une réinitialisation (même ordre de verrous que
            // `totp_login`) : la référence des échecs et sa clé TPM ne sont pas recréées après
            // leur effacement.
            let _guard = lock.0.lock().await;
            crate::reinitialisation::refuser_si_inachevee(&app)?;
            crate::auth_totp::engager_tentative_hors_fil(&app).await?;
            if !blocking(&app, move |kc| crate::auth_totp::check_code(kc, &code)).await?? {
                return Err("Code TOTP invalide".into());
            }
            crate::auth_totp::reset_failures_hors_fil(&app).await;
        }
        _ => return Err("Méthode de confirmation non active".into()),
    }
    *session.confirme_jusqu_a.lock() = Some(Instant::now() + DUREE_CONFIRMATION);
    Ok(())
}

/// Vrai (et consommée) si une confirmation récente existe.
pub(crate) fn consommer_confirmation(session: &SessionState) -> bool {
    let mut c = session.confirme_jusqu_a.lock();
    let valide = c.is_some_and(|t| Instant::now() < t);
    *c = None;
    valide
}

/// Vrai si une confirmation récente existe (sans la consommer).
pub(crate) fn confirmation_valide(session: &SessionState) -> bool {
    session.confirme_jusqu_a.lock().is_some_and(|t| Instant::now() < t)
}

pub(crate) const MESSAGE_CONFIRMATION: &str =
    "Confirmez d'abord votre identité avec une méthode de connexion active.";

/// Activation de Windows Hello sans session : permise seulement au premier lancement (aucune
/// méthode active, aucun ancien code TOTP du lot W1 ; un doute compte comme protégé). Sinon
/// session ouverte et confirmation récente exigées (audit des commandes sans session, W7).
pub(crate) fn activation_exige_session(actives: Methodes, ancien_totp: bool) -> bool {
    actives.hello || actives.totp || ancien_totp
}

/// Activation refusée faute de session : rien ne reste en mémoire des secrets lus pour savoir
/// si l'installation était protégée.
pub(crate) fn refuser_sans_session<T>(session: Result<(), String>, kc: &Keychain) -> Result<T, String> {
    kc.forget();
    Err(session.err().unwrap_or_else(|| "session requise".into()))
}

/// Active Windows Hello. Première configuration (aucune méthode active) : sans session ; sinon
/// session ouverte et confirmation récente exigées. Rend vrai si l'attestation de la clé Hello
/// n'a pas pu être vérifiée (avertissement).
#[tauri::command]
pub async fn hello_activer(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<bool, String> {
    let _guard = lock.0.lock().await;
    crate::reinitialisation::refuser_si_inachevee(&app)?;
    let m = magasin(&app);
    let actives = m.methodes_effectives();
    // Ancien élément DPAPI (lot W1) avec un code TOTP sans marqueur ni fichier enveloppé :
    // protégé aussi (jamais d'activation sans connexion ; un doute compte comme protégé).
    let ancien_totp = if actives.hello || actives.totp {
        true
    } else {
        blocking(&app, crate::auth_totp::has_totp).await.unwrap_or(true)
    };
    let protege = activation_exige_session(actives, ancien_totp);
    if protege {
        let session_ok = ensure_authenticated(&session);
        if session_ok.is_err() {
            // `has_totp` a pu lire les secrets (ancien élément DPAPI) : effacés de la mémoire.
            return blocking(&app, move |kc| refuser_sans_session(session_ok, kc)).await?;
        }
        if !confirmation_valide(&session) {
            return Err(MESSAGE_CONFIRMATION.into());
        }
    }
    let m2 = m.clone();
    let avertir = blocking(&app, move |kc| -> Result<bool, String> {
        let json = kc.json_actuel(Creation::CreateIfMissing).map_err(|e| e.message())?;
        m2.activer_hello(&json).map_err(|e| e.0)
    })
    .await??;
    if protege {
        // Consommée seulement après le succès (une annulation de Hello ne la fait pas perdre).
        consommer_confirmation(&session);
    }
    *session.authenticated.lock() = true;
    Ok(avertir)
}

/// Retire Windows Hello (le code TOTP doit rester actif). Confirmation récente exigée.
#[tauri::command]
pub async fn hello_retirer(
    app: tauri::AppHandle,
    session: tauri::State<'_, SessionState>,
    lock: tauri::State<'_, crate::db::StartupLock>,
) -> Result<(), String> {
    let _guard = lock.0.lock().await;
    crate::reinitialisation::refuser_si_inachevee(&app)?;
    ensure_authenticated(&session)?;
    if !confirmation_valide(&session) {
        return Err(MESSAGE_CONFIRMATION.into());
    }
    let m = magasin(&app);
    tauri::async_runtime::spawn_blocking(move || m.retirer_hello().map_err(|e| e.0))
        .await
        .map_err(|e| e.to_string())??;
    consommer_confirmation(&session);
    Ok(())
}

/// Verrouille la session : base fermée, secrets effacés de la mémoire, frontend prévenu. Sans
/// méthode active (premier lancement), rien à verrouiller.
pub fn verrouiller(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let protege = {
            let m = magasin(&app);
            let a = m.methodes_effectives();
            a.hello || a.totp
        };
        if !protege {
            return;
        }
        let session = app.state::<SessionState>();
        *session.authenticated.lock() = false;
        *session.pending_totp.lock() = None;
        *session.confirme_jusqu_a.lock() = None;
        *session.totp_config_autorisee.lock() = None;
        crate::commands::import_travailleurs_excel::oublier_analyse(&app);
        *app.state::<crate::db::DbState>().conn.lock() = None;
        app.state::<Keychain>().forget();
        let _ = app.emit(EVENEMENT_VERROUILLAGE, ());
    });
}

/// Surveille le verrouillage de la session Windows (Win+L) et la mise en veille : fenêtre
/// cachée (jamais affichée) dans un fil dédié, qui reçoit `WM_WTSSESSION_CHANGE` et
/// `WM_POWERBROADCAST`.
#[cfg(target_os = "windows")]
pub fn surveiller_verrouillage(app: tauri::AppHandle) {
    use std::sync::OnceLock;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage,
        MSG, PBT_APMSUSPEND, WINDOW_EX_STYLE, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW,
        WS_OVERLAPPED, WTS_SESSION_LOCK,
    };

    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
    if APP.set(app).is_err() {
        return;
    }

    unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let verrou = (msg == WM_WTSSESSION_CHANGE && w.0 as u32 == WTS_SESSION_LOCK)
            || (msg == WM_POWERBROADCAST && w.0 as u32 == PBT_APMSUSPEND);
        if verrou && let Some(app) = APP.get() {
            verrouiller(app);
        }
        unsafe { DefWindowProcW(h, msg, w, l) }
    }

    std::thread::spawn(|| unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(i) => i,
            Err(_) => return,
        };
        let classe = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("PCRManagerVerrouillage"),
            ..Default::default()
        };
        if RegisterClassW(&classe) == 0 {
            eprintln!("PCR Manager : surveillance du verrouillage indisponible");
            return;
        }
        let Ok(fenetre) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("PCRManagerVerrouillage"),
            w!(""),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            eprintln!("PCR Manager : surveillance du verrouillage indisponible");
            return;
        };
        if WTSRegisterSessionNotification(fenetre, NOTIFY_FOR_THIS_SESSION).is_err() {
            eprintln!("PCR Manager : notification de verrouillage de session indisponible");
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn surveiller_verrouillage(_app: tauri::AppHandle) {}

#[cfg(test)]
mod tests {
    use super::*;

    // Audit des commandes sans session (lot W7) : Hello activé sans session au premier
    // lancement seulement.
    #[test]
    fn activation_exige_session_premier_lancement_sans_session() {
        assert!(!activation_exige_session(Methodes { hello: false, totp: false }, false));
    }

    #[test]
    fn activation_exige_session_hello_actif_exige_session() {
        assert!(activation_exige_session(Methodes { hello: true, totp: false }, false));
    }

    #[test]
    fn activation_exige_session_totp_actif_exige_session() {
        assert!(activation_exige_session(Methodes { hello: false, totp: true }, false));
    }

    #[test]
    fn activation_exige_session_ancien_totp_w1_exige_session() {
        assert!(activation_exige_session(Methodes { hello: false, totp: false }, true));
    }

    #[test]
    fn confirmation_consommee_une_seule_fois() {
        let s = SessionState::new();
        assert!(!consommer_confirmation(&s));
        *s.confirme_jusqu_a.lock() = Some(Instant::now() + DUREE_CONFIRMATION);
        assert!(confirmation_valide(&s));
        assert!(consommer_confirmation(&s));
        assert!(!consommer_confirmation(&s), "une confirmation ne sert qu'une fois");
    }

    #[test]
    fn confirmation_expiree_refusee() {
        let s = SessionState::new();
        *s.confirme_jusqu_a.lock() = Some(Instant::now() - Duration::from_secs(1));
        assert!(!confirmation_valide(&s));
        assert!(!consommer_confirmation(&s));
    }

    #[test]
    fn creation_compteur_autorisee_table() {
        // (protégé, code configuré, authentifié) → autorisé
        assert!(creation_compteur_autorisee(false, false, false), "première configuration");
        assert!(creation_compteur_autorisee(true, true, false), "connexion par code (lot W1)");
        assert!(creation_compteur_autorisee(true, false, true), "ajout du code dans les Paramètres");
        assert!(creation_compteur_autorisee(true, true, true));
        assert!(!creation_compteur_autorisee(true, false, false), "Windows Hello seul, sans session");
    }

    #[test]
    fn creation_en_cours_une_seule_a_la_fois() {
        let a = CreationEnCours::prendre().expect("libre");
        assert!(CreationEnCours::prendre().is_none());
        drop(a);
        assert!(CreationEnCours::prendre().is_some());
    }

    // ── Revue de sécurité, cycle 3 ──

    #[test]
    fn echec_met_en_pause_sauf_hors_program_files() {
        assert!(echec_met_en_pause(crate::auth_totp::MESSAGE_UAC_REFUSE));
        assert!(echec_met_en_pause(crate::auth_totp::MESSAGE_CREATION_COMPTEUR_ECHEC));
        assert!(!echec_met_en_pause(crate::auth_totp::MESSAGE_EMPLACEMENT_NON_PROTEGE));
    }

    #[test]
    fn creation_en_pause_aucun_echec_faux() {
        assert!(!creation_en_pause(None, std::time::Instant::now()));
    }

    #[test]
    fn creation_en_pause_echec_recent_vrai_puis_faux_a_10_s() {
        let echec = std::time::Instant::now();

        assert!(creation_en_pause(Some(echec), echec + std::time::Duration::from_secs(9)));
        assert!(!creation_en_pause(Some(echec), echec + PAUSE_APRES_ECHEC_CREATION));
    }

    #[test]
    fn ecriture_apres_demande_refusee_generation_inchangee_etat_ok_faux() {
        assert!(!ecriture_apres_demande_refusee(3, 3, Ok(())));
    }

    #[test]
    fn ecriture_apres_demande_refusee_reinitialisation_terminee_pendant_la_demande_vrai() {
        assert!(ecriture_apres_demande_refusee(3, 4, Ok(())));
    }

    #[test]
    fn ecriture_apres_demande_refusee_reinitialisation_inachevee_vrai() {
        assert!(ecriture_apres_demande_refusee(3, 3, Err("inachevée".into())));
    }
}
