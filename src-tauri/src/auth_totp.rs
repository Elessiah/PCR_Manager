use crate::keychain::{Creation, Keychain, LoadError};
use data_encoding::BASE32;
use parking_lot::Mutex;
use rand::{RngCore, TryRngCore};
use std::time::{SystemTime, UNIX_EPOCH, Instant};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Manager;
use zeroize::Zeroizing;

pub(crate) use crate::keychain::KEYCHAIN_DENIED;

// ── Session (partagée avec auth_windows) ─────────────────────────────────────────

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
    /// Échecs du code TOTP comptés par le compteur monotone du TPM (décisions utilisateur du
    /// 15/12/2026) : gardés d'un lancement à l'autre, jamais remis à zéro en remettant un ancien
    /// fichier. `None` : dossier inconnu (tests, démarrage sans dossier) — mémoire seule.
    pub compteur_echecs: Mutex<Option<CompteurEchecs>>,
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
            compteur_echecs: Mutex::new(None),
        }
    }
}

// ── Commandes Tauri ───────────────────────────────────────────────────────────
// Toute lecture du magasin des secrets passe par `blocking` : hors du fil principal (une invite
// Windows Hello ne fige pas la fenêtre) et hors des fils du runtime asynchrone (une demande en
// attente ne bloque pas les autres commandes).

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
    // Vérification impossible (tâche interrompue) : on considère le mode protégé, la base est
    // fermée et la mémoire vidée (jamais une déconnexion qui laisse la base ouverte).
    let protected = app.state::<Keychain>().hello_actif()
        || blocking(&app, has_totp).await.unwrap_or(true);
    if protected {
        *db.conn.lock() = None;
        app.state::<Keychain>().forget();
    }
    Ok(())
}

/// Vrai si le mode TOTP est activé. Sans lecture du magasin des secrets quand le marqueur est
/// présent.
#[tauri::command]
pub async fn totp_available(app: tauri::AppHandle) -> Result<bool, String> {
    blocking(&app, totp_disponible).await?
}

/// Réponse de `totp_available` : comme `has_totp` (un refus du trousseau laisse le code exigé),
/// sauf un dossier de données invérifiable, rendu en erreur (« Rien n'a été effacé »).
pub fn totp_disponible(kc: &Keychain) -> Result<bool, String> {
    match has_totp_checked(kc) {
        Err(e @ (LoadError::EtatInverifiable | LoadError::DossierMac)) => Err(e.message()),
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
    let already_protected = app.state::<Keychain>().hello_actif()
        || blocking(&app, has_totp).await?;
    if already_protected && !*session.authenticated.lock() {
        return Err("Un mode de protection est déjà configuré : authentification requise pour réinitialiser".to_string());
    }
    // Compteur d'échecs du TPM utilisable (créé avec la confirmation de Windows, attributs
    // vérifiés) : sinon aucun code ne pourrait être vérifié. Vérifié avant de consommer la
    // confirmation (un refus ne la fait pas perdre).
    let m = app.state::<Arc<crate::protection_cle::MagasinProtege>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || compteur_pret(m.protecteur()))
        .await
        .map_err(|e| e.to_string())??;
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
/// entre-temps (Windows Hello, par exemple) sans connexion.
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
    let already_protected = blocking(&app, has_totp).await? || app.state::<Keychain>().hello_actif();
    if setup_refused(already_protected, *session.authenticated.lock()) {
        *session.pending_totp.lock() = None;
        return Err("Un mode de protection est déjà configuré : authentification requise pour réinitialiser".to_string());
    }
    // Lot W2 : configuration autorisée par une confirmation prise à `totp_setup_start`.
    if already_protected && !config_totp_autorisee(&session) {
        return Err(crate::auth_windows::MESSAGE_CONFIRMATION.into());
    }
    let pending = session
        .pending_totp
        .lock()
        .clone()
        .ok_or_else(|| "Aucune configuration TOTP en cours : recommencez la configuration".to_string())?;
    engager_tentative_hors_fil(&app).await?;
    if !verify_code(&pending, &code)? {
        return Err("Code TOTP invalide".into());
    }
    blocking(&app, move |kc| enable_totp(kc, &pending, Creation::CreateIfMissing)).await??;
    reset_failures_hors_fil(&app).await;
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

    engager_tentative_hors_fil(&app).await?;
    if !blocking(&app, move |kc| check_code(kc, &code)).await?? {
        if session.locked_until.lock().is_some() {
            // Trop d'échecs : les secrets lus pour vérifier le code ne restent pas en mémoire
            // pendant le blocage (la lecture suivante relira le trousseau).
            app.state::<Keychain>().forget();
        }
        return Err("Code TOTP invalide".into());
    }

    reset_failures_hors_fil(&app).await;

    if db.conn.lock().is_none() {
        let conn = crate::db::open_and_migrate(&app).map_err(|e| e.to_string())?;
        *db.conn.lock() = Some(conn);
    }
    *session.authenticated.lock() = true;
    crate::auth_windows::finir_migration(&app).await;
    Ok(())
}

/// Supprime le secret TOTP du magasin des secrets (désactivation du mode TOTP).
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
            return Err(MESSAGE_ATTENTE.into());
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

pub(crate) const MESSAGE_ATTENTE: &str = "Trop de tentatives. Veuillez patienter avant de réessayer.";

pub(crate) const MESSAGE_ECHECS_NON_ENREGISTRES: &str =
    "Impossible d'enregistrer la tentative de code : vérification refusée. Vérifiez l'espace disque et les droits du dossier de PCR Manager, puis réessayez.";

pub(crate) const MESSAGE_COMPTEUR_INDISPONIBLE: &str =
    "Le compteur de tentatives de la puce de sécurité (TPM) est indisponible : vérification du code refusée. Redémarrez le poste puis réessayez ; si le problème continue, connectez-vous avec Windows Hello ou contactez le service informatique.";
/// Compteur pas encore créé (installation du lot W1, ou confirmation de Windows refusée) :
/// redémarrer n'y change rien ; il est créé avec la confirmation de Windows (invite UAC,
/// décision utilisateur du 16/12/2026).
pub(crate) const MESSAGE_COMPTEUR_BLOQUE: &str =
    "Le compteur de tentatives de la puce de sécurité (TPM) n'est pas encore créé sur ce poste : le code TOTP ne peut pas être vérifié. Cliquez sur « Créer le compteur » et acceptez la demande de confirmation de Windows (droits d'administrateur), ou connectez-vous avec Windows Hello.";
/// Un autre index occupe l'emplacement du compteur : jamais réutilisé.
pub(crate) const MESSAGE_COMPTEUR_NON_CONFORME: &str =
    "La puce de sécurité (TPM) contient déjà, à l'emplacement réservé à PCR Manager, un compteur qui n'a pas les réglages attendus : il n'est pas utilisé et le code TOTP ne peut pas être configuré sur ce poste. Utilisez Windows Hello ou contactez le service informatique.";
/// Confirmation de Windows refusée ou annulée : rien n'a été créé ni écrit.
pub(crate) const MESSAGE_UAC_REFUSE: &str =
    "La demande de confirmation de Windows a été refusée ou annulée : le compteur n'a pas été créé et le code TOTP n'est pas configuré. Recommencez et acceptez la demande ; sur un compte sans droits d'administrateur, saisissez les identifiants d'un administrateur, ou utilisez Windows Hello.";
/// Création du compteur impossible pour une autre raison (TPM, assistant).
pub(crate) const MESSAGE_CREATION_COMPTEUR_ECHEC: &str =
    "Windows n'a pas pu créer le compteur de tentatives dans la puce de sécurité (TPM) : le code TOTP n'est pas configuré. Redémarrez le poste puis réessayez, ou utilisez Windows Hello.";
/// Exécutable hors de Program Files (lot W5) : la confirmation de Windows n'est pas demandée.
pub(crate) const MESSAGE_EMPLACEMENT_NON_PROTEGE: &str =
    "La demande de confirmation de Windows n'est proposée que si PCR Manager est installé dans le dossier « Program Files » (protégé) : le compteur de tentatives de la puce de sécurité (TPM) n'a pas été créé et le code TOTP n'est pas configuré. Réinstallez PCR Manager avec son installeur, dans le dossier proposé, ou utilisez Windows Hello.";
/// Une demande de confirmation de Windows est déjà affichée.
pub(crate) const MESSAGE_CREATION_EN_COURS: &str =
    "Une demande de confirmation de Windows est déjà en cours : répondez-y d'abord.";
/// Demande refusée ou échouée il y a moins de 10 s (`auth_windows::PAUSE_APRES_ECHEC_CREATION`).
pub(crate) const MESSAGE_CREATION_EN_PAUSE: &str =
    "Patientez quelques secondes avant de redemander la confirmation de Windows.";

// ── Échecs du code TOTP (décisions utilisateur du 15/12/2026) ────────────────
// Chaque tentative augmente d'abord le compteur monotone du TPM (`compteur_tpm.rs`), AVANT la
// vérification ; si le compteur ne peut pas être augmenté, la vérification est refusée (jamais
// de tentative non comptée). Échecs = valeur du compteur − référence, la référence étant la
// valeur au dernier succès, rangée dans `echecs_totp.bin` (dossier privé, authentifié par une
// clé TPM : `protection_cle::envelopper_echecs`). Le compteur ne recule jamais : remettre une
// ancienne copie de la référence ne donne qu'une référence plus basse (plus d'échecs). Une
// référence absente alors que le code est configuré, illisible ou plus haute que le compteur
// compte comme `ECHECS_SI_INCONNU` échecs (attente la plus longue) : la supprimer ne raccourcit
// jamais l'attente. Seule la réinitialisation « EFFACER » remet les échecs à zéro (référence
// et sa clé TPM effacées ; l'index du TPM est gardé, il ne recule jamais, et la configuration
// suivante du code repart de sa valeur actuelle).
// L'index est créé une seule fois, par l'assistant élevé (`assistant_compteur.rs`) après la
// confirmation de Windows (invite UAC) : `preparer_compteur`. L'application ne le crée jamais
// elle-même et ne se sert que d'un index aux attributs exactement attendus.
// Aucune donnée personnelle : deux nombres.

pub const FICHIER_ECHECS_TOTP: &str = "echecs_totp.bin";
pub const FICHIER_ECHECS_TOTP_TMP: &str = "echecs_totp.bin.tmp";
/// Échecs retenus quand la référence manque ou ne peut pas être lue : l'attente la plus longue
/// (supprimer ou abîmer la référence ne fait jamais gagner de temps).
const ECHECS_SI_INCONNU: u32 = 9;

/// Compteur d'échecs du code TOTP d'une installation (dossier de données + TPM).
pub struct CompteurEchecs {
    dir: PathBuf,
    protecteur: Arc<dyn crate::protection_cle::ProtecteurCle>,
    /// Référence lue (et vérifiée) une fois, puis tenue à jour à chaque succès.
    base: Option<u64>,
    /// Valeur rendue par la dernière augmentation (référence du prochain succès).
    dernier: Option<u64>,
    /// Attente due aux échecs d'avant ce lancement appliquée (une fois, à la 1re tentative).
    redemarrage_verifie: bool,
}

impl CompteurEchecs {
    pub fn new(dir: PathBuf, protecteur: Arc<dyn crate::protection_cle::ProtecteurCle>) -> Self {
        Self { dir, protecteur, base: None, dernier: None, redemarrage_verifie: false }
    }

    /// Réinitialisation : la référence est relue à la tentative suivante.
    fn oublier(&mut self) {
        self.base = None;
        self.dernier = None;
        self.redemarrage_verifie = false;
    }

    /// Référence vérifiée (lue au premier besoin ; recréée si elle manque ou est illisible).
    fn base(&mut self) -> Result<u64, String> {
        if let Some(b) = self.base {
            return Ok(b);
        }
        let p = self.protecteur.as_ref();
        let actuel = match p.compteur_lire() {
            Ok(Some(v)) => v,
            // Compteur jamais créé : créé maintenant (sa valeur de départ est celle du TPM).
            Ok(None) => p.compteur_augmenter().map_err(compteur_indisponible)?,
            Err(e) => return Err(compteur_indisponible(e)),
        };
        let base = match lire_base(&self.dir, p) {
            Some(b) if b <= actuel => b,
            // Code configuré : référence supprimée, abîmée ou fabriquée → attente la plus longue.
            _ if code_configure(&self.dir) => {
                // Compteur encore bas (TPM neuf) : augmenté jusqu'à pouvoir compter les 9 échecs.
                let actuel = monter_jusqu_aux_echecs_inconnus(p, actuel)?;
                let b = actuel - u64::from(ECHECS_SI_INCONNU);
                ecrire_base(&self.dir, p, b).map_err(|_| MESSAGE_ECHECS_NON_ENREGISTRES.to_string())?;
                b
            }
            // Aucun code configuré (premier code, ou après « EFFACER ») : aucun échec.
            _ => {
                ecrire_base(&self.dir, p, actuel).map_err(|_| MESSAGE_ECHECS_NON_ENREGISTRES.to_string())?;
                actuel
            }
        };
        self.base = Some(base);
        Ok(base)
    }
}

/// Augmente un compteur encore bas (TPM neuf) jusqu'à `ECHECS_SI_INCONNU`. Au plus
/// `ECHECS_SI_INCONNU` augmentations, chacune devant faire monter la valeur : un TPM qui rend
/// une valeur qui ne monte pas est indisponible (fermé par défaut, jamais une boucle sans fin
/// qui bloquerait toute connexion).
fn monter_jusqu_aux_echecs_inconnus(p: &dyn crate::protection_cle::ProtecteurCle, depart: u64) -> Result<u64, String> {
    let cible = u64::from(ECHECS_SI_INCONNU);
    let mut actuel = depart;
    for _ in 0..ECHECS_SI_INCONNU {
        if actuel >= cible {
            return Ok(actuel);
        }
        let suivant = p.compteur_augmenter().map_err(compteur_indisponible)?;
        if suivant <= actuel {
            eprintln!("[totp] compteur du TPM : valeur qui ne monte pas");
            return Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string());
        }
        actuel = suivant;
    }
    if actuel >= cible { Ok(actuel) } else { Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()) }
}

/// Compteur du TPM indisponible : message clair ; le code d'erreur du TPM (jamais une donnée)
/// est journalisé pour le diagnostic.
fn compteur_indisponible(e: crate::protection_cle::ErreurProtection) -> String {
    eprintln!("[totp] compteur du TPM indisponible : {}", e.0);
    if crate::compteur_tpm::bloque_par_windows(&e) || e.0 == crate::compteur_tpm::ERREUR_INDEX_ABSENT {
        return MESSAGE_COMPTEUR_BLOQUE.to_string();
    }
    if e.0 == crate::compteur_tpm::ERREUR_INDEX_NON_CONFORME {
        return MESSAGE_COMPTEUR_NON_CONFORME.to_string();
    }
    MESSAGE_COMPTEUR_INDISPONIBLE.to_string()
}

/// État du compteur pour l'interface (aucune donnée) : « pret », « a_creer » (confirmation de
/// Windows nécessaire), « non_conforme » ou « indisponible ».
pub(crate) fn etat_compteur_ui(p: &dyn crate::protection_cle::ProtecteurCle) -> &'static str {
    use crate::compteur_tpm::EtatIndex;
    if !p.tpm_disponible() {
        return "indisponible";
    }
    match p.compteur_etat() {
        Ok(EtatIndex::Conforme) => "pret",
        Ok(EtatIndex::Absent) => "a_creer",
        Ok(EtatIndex::NonConforme) => "non_conforme",
        Err(_) => "indisponible",
    }
}

/// Compteur utilisable avant de commencer une configuration du code (sinon le QR code serait
/// scanné pour rien : la confirmation échouerait). Message clair sinon.
pub(crate) fn compteur_pret(p: &dyn crate::protection_cle::ProtecteurCle) -> Result<(), String> {
    use crate::compteur_tpm::EtatIndex;
    match p.compteur_etat().map_err(compteur_indisponible)? {
        EtatIndex::Conforme => Ok(()),
        EtatIndex::Absent => Err(MESSAGE_COMPTEUR_BLOQUE.into()),
        EtatIndex::NonConforme => Err(MESSAGE_COMPTEUR_NON_CONFORME.into()),
    }
}

/// Échec de la création par l'assistant élevé : message clair, code journalisé sans donnée.
fn creation_echouee(e: crate::protection_cle::ErreurProtection) -> String {
    eprintln!("[totp] création du compteur du TPM : {}", e.0);
    if e.0 == crate::assistant_compteur::ERREUR_UAC_REFUSEE {
        return MESSAGE_UAC_REFUSE.into();
    }
    if e.0 == crate::assistant_compteur::ERREUR_EMPLACEMENT_NON_PROTEGE {
        return MESSAGE_EMPLACEMENT_NON_PROTEGE.into();
    }
    MESSAGE_CREATION_COMPTEUR_ECHEC.into()
}

/// Rend le compteur utilisable (décision utilisateur du 16/12/2026) : index conforme déjà là
/// (après « EFFACER », par exemple) → réutilisé tel quel ; autre index à l'emplacement → refusé,
/// jamais réutilisé ; absent → créé par l'assistant élevé (confirmation de Windows), puis ses
/// attributs sont RELUS avant de lui faire confiance (même si l'assistant a rendu une erreur :
/// l'index a pu être créé avant une attente dépassée). Rend vrai si l'index est neuf : créé
/// par cet appel, ou conforme mais jamais augmenté (aucune tentative n'a encore été comptée).
/// Aucun fichier écrit ici : un refus ne laisse rien à moitié fait.
pub(crate) fn preparer_compteur(p: &dyn crate::protection_cle::ProtecteurCle, fenetre: isize) -> Result<bool, String> {
    use crate::compteur_tpm::EtatIndex;
    match p.compteur_etat().map_err(compteur_indisponible)? {
        EtatIndex::Conforme => return Ok(matches!(p.compteur_lire(), Ok(None))),
        EtatIndex::NonConforme => return Err(MESSAGE_COMPTEUR_NON_CONFORME.into()),
        EtatIndex::Absent => {}
    }
    let creation = p.compteur_creer(fenetre);
    match p.compteur_etat() {
        Ok(EtatIndex::Conforme) => {
            if let Err(e) = creation {
                eprintln!("[totp] création du compteur du TPM : {} (index présent et conforme)", e.0);
            }
            Ok(true)
        }
        Ok(EtatIndex::NonConforme) => Err(MESSAGE_COMPTEUR_NON_CONFORME.into()),
        _ if creation.is_err() => Err(creation_echouee(creation.unwrap_err())),
        Ok(EtatIndex::Absent) => Err(MESSAGE_CREATION_COMPTEUR_ECHEC.into()),
        Err(e) => Err(compteur_indisponible(e)),
    }
}

/// Après la création d'un index NEUF : une installation dont le code est déjà configuré sans
/// référence (migration du lot W1, qui n'a pas pu la poser sans compteur) reçoit sa référence à
/// la valeur actuelle (aucun échec). Aucun code configuré (premier code, ou réinitialisation
/// faite pendant la demande de Windows) : rien n'est écrit, la première tentative pose la
/// référence. Un index absent vient d'un TPM neuf ou effacé, ou d'un administrateur qui l'a
/// supprimé : avec la référence supprimée aussi, il remet les échecs à zéro. Un administrateur
/// est hors du modèle de menace (docs/security.md) ; un programme non élevé ne peut ni
/// supprimer l'index ni en créer un.
pub(crate) fn apres_creation_compteur(dir: Option<&std::path::Path>, p: &dyn crate::protection_cle::ProtecteurCle) {
    if let Some(d) = dir
        && code_configure(d)
    {
        poser_reference_si_absente(d, p);
    }
}

/// Code TOTP configuré (fichier enveloppé ou marqueur d'une installation pas encore migrée).
fn code_configure(dir: &std::path::Path) -> bool {
    dir.join(crate::protection_cle::FICHIER_TOTP).exists() || dir.join(crate::keychain::TOTP_MARKER_FILE).exists()
}

/// Référence enregistrée, `None` si absente ou illisible (contenu, clé TPM, autre fichier).
pub(crate) fn lire_base(dir: &std::path::Path, p: &dyn crate::protection_cle::ProtecteurCle) -> Option<u64> {
    let chemin = dir.join(FICHIER_ECHECS_TOTP);
    if !std::fs::symlink_metadata(&chemin).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    let octets = crate::fichiers_prives::ouvrir_sans_lien(&mut options, &chemin)
        .and_then(|mut f| {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 4096), &mut v).map(|_| v)
        })
        .ok()?;
    crate::protection_cle::desenvelopper_echecs(p, &octets).ok()
}

/// Écrit la référence : fichier temporaire privé rendu durable, puis renommage durable.
pub(crate) fn ecrire_base(dir: &std::path::Path, p: &dyn crate::protection_cle::ProtecteurCle, base: u64) -> Result<(), ()> {
    if !dir.is_dir() {
        return Err(());
    }
    let octets = crate::protection_cle::envelopper_echecs(p, base).map_err(|_| ())?;
    let tmp = dir.join(FICHIER_ECHECS_TOTP_TMP);
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(()),
        _ => {}
    }
    crate::fichiers_prives::ecrire_fichier_prive(&tmp, &octets).map_err(|_| ())?;
    let r = crate::fichiers_prives::renommer_durable(&tmp, &dir.join(FICHIER_ECHECS_TOTP)).map_err(|_| ());
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Migration du code TOTP du lot W1 (`protection_cle::migrer_au_demarrage`) : référence posée
/// à la valeur actuelle du compteur si elle n'existe pas encore (aucun échec). Sans effet si
/// le compteur est indisponible (la première tentative le signalera).
pub(crate) fn poser_reference_si_absente(dir: &std::path::Path, p: &dyn crate::protection_cle::ProtecteurCle) {
    if std::fs::symlink_metadata(dir.join(FICHIER_ECHECS_TOTP)).is_ok() {
        return;
    }
    let actuel = match p.compteur_lire() {
        Ok(Some(v)) => Ok(v),
        Ok(None) => p.compteur_augmenter(),
        Err(e) => Err(e),
    };
    match actuel {
        Ok(v) => {
            if ecrire_base(dir, p, v).is_err() {
                eprintln!("[totp] référence des échecs non enregistrée");
            }
        }
        Err(e) => eprintln!("[totp] compteur du TPM indisponible : {}", e.0),
    }
}

/// Démarrage : retient le dossier et le TPM. Aucune lecture ici (fil principal) : la référence
/// et le compteur sont lus à la première tentative.
pub fn charger_echecs(
    session: &SessionState,
    dir: Option<&std::path::Path>,
    protecteur: Arc<dyn crate::protection_cle::ProtecteurCle>,
) {
    *session.compteur_echecs.lock() = dir.map(|d| CompteurEchecs::new(d.to_path_buf(), protecteur));
}

/// Réinitialisation « EFFACER » : échecs oubliés en mémoire (la référence est effacée sur disque).
pub(crate) fn oublier_echecs(session: &SessionState) {
    *session.failed_totp.lock() = 0;
    *session.locked_until.lock() = None;
    if let Some(c) = session.compteur_echecs.lock().as_mut() {
        c.oublier();
    }
}

/// Échecs entre la référence et une valeur du compteur (compteur plus bas que la référence,
/// impossible sauf TPM effacé : attente la plus longue).
fn echecs_entre(base: u64, valeur: u64) -> u32 {
    valeur.checked_sub(base).map_or(ECHECS_SI_INCONNU, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn poser_attente(session: &SessionState, echecs: u32) {
    if echecs >= 5 {
        *session.locked_until.lock() = Some(Instant::now() + std::time::Duration::from_secs(attente_secs(echecs)));
    }
}

/// Avant chaque vérification de code (appelée sous `verification_totp`, après `check_lockout`) :
/// la tentative compte d'abord comme un échec, ENREGISTRÉ dans le compteur du TPM avant la
/// vérification. Si le compteur est indisponible, la vérification est refusée. Un code juste
/// remet ensuite les échecs à zéro (`reset_failures`). À la première tentative d'un lancement,
/// les échecs d'avant le lancement (5 ou plus) imposent d'abord l'attente correspondante.
pub(crate) fn engager_tentative(session: &SessionState) -> Result<(), String> {
    let mut failed = session.failed_totp.lock();
    let mut compteur = session.compteur_echecs.lock();
    let Some(c) = compteur.as_mut() else {
        // Mémoire seule (dossier de données inconnu).
        *failed = failed.saturating_add(1);
        poser_attente(session, *failed);
        return Ok(());
    };
    let base = c.base()?;
    if !c.redemarrage_verifie {
        let actuel = c.protecteur.compteur_lire().map_err(compteur_indisponible)?;
        c.redemarrage_verifie = true;
        let avant = echecs_entre(base, actuel.unwrap_or(base));
        *failed = avant;
        if avant >= 5 {
            poser_attente(session, avant);
            return Err(MESSAGE_ATTENTE.into());
        }
    }
    let valeur = c.protecteur.compteur_augmenter().map_err(compteur_indisponible)?;
    c.dernier = Some(valeur);
    *failed = echecs_entre(base, valeur);
    poser_attente(session, *failed);
    Ok(())
}

/// `engager_tentative` hors des fils du runtime asynchrone (appels au TPM).
pub(crate) async fn engager_tentative_hors_fil(app: &tauri::AppHandle) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || engager_tentative(&app.state::<SessionState>()))
        .await
        .map_err(|e| e.to_string())?
}

/// Code juste : échecs remis à zéro, en mémoire et dans la référence (valeur du compteur de
/// cette tentative). Une référence impossible à écrire est journalisée sans donnée : les échecs
/// restent alors comptés au lancement suivant (jamais l'inverse).
pub(crate) fn reset_failures(session: &SessionState) {
    *session.failed_totp.lock() = 0;
    *session.locked_until.lock() = None;
    let mut compteur = session.compteur_echecs.lock();
    let Some(c) = compteur.as_mut() else { return };
    let Some(v) = c.dernier else { return };
    c.base = Some(v);
    if ecrire_base(&c.dir, c.protecteur.as_ref(), v).is_err() {
        eprintln!("[totp] référence des échecs non enregistrée");
    }
}

/// `reset_failures` hors des fils du runtime asynchrone (chiffrement TPM de la référence).
pub(crate) async fn reset_failures_hors_fil(app: &tauri::AppHandle) {
    let app = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || reset_failures(&app.state::<SessionState>())).await;
}

/// Attente après `echecs` (≥ 5) échecs consécutifs : 30 s, 60 s, 120 s, 240 s, puis 300 s.
fn attente_secs(echecs: u32) -> u64 {
    let attempts_over_5 = echecs.saturating_sub(5).min(4);
    (30u64 * (1u64 << attempts_over_5)).min(ATTENTE_MAX_SECS)
}

const ATTENTE_MAX_SECS: u64 = 300;

/// Configuration TOTP refusée quand une protection existe et que la session n'est pas ouverte.
fn setup_refused(already_protected: bool, authenticated: bool) -> bool {
    already_protected && !authenticated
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
/// Toute erreur (`DossierMac`, `EtatInverifiable`, refus…) compte comme « TOTP actif » : ses
/// appelants (déconnexion, `totp_setup_*`, `hello_activer`) l'utilisent comme garde « déjà
/// protégé », donc un doute ferme la base et refuse toute configuration sans session (revue de
/// sécurité W7, cycle 3). Pour afficher la raison d'un refus : `has_totp_checked` /
/// `totp_disponible`.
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
        // Dossier copié depuis l'ancienne version macOS : aucune lecture, aucun marqueur réécrit.
        Err(m) if m == crate::db::MESSAGE_DOSSIER_MAC => return Err(LoadError::DossierMac),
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
    fn enable_totp_cle_exigee_ne_genere_jamais_de_cle_de_base() {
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

    // ── Échecs du code TOTP (compteur monotone du TPM) ──

    use crate::protection_cle::faux::FauxProtecteur;
    use crate::protection_cle::ProtecteurCle;
    use std::sync::atomic::Ordering;

    /// Poste simulé : dossier de données + TPM (compteur et clés) qui survivent aux redémarrages.
    struct Poste {
        dir: tempfile::TempDir,
        p: Arc<FauxProtecteur>,
    }

    impl Poste {
        fn new(code_configure: bool) -> Self {
            let dir = tempfile::tempdir().unwrap();
            if code_configure {
                std::fs::write(dir.path().join(crate::protection_cle::FICHIER_TOTP), b"x").unwrap();
            }
            Self { dir, p: FauxProtecteur::new(true, false) }
        }
        /// Lancement de l'application (session neuve).
        fn lancer(&self) -> SessionState {
            let s = SessionState::new();
            charger_echecs(&s, Some(self.dir.path()), self.p.clone());
            s
        }
        fn compteur(&self) -> u64 {
            self.p.compteur_lire().unwrap().unwrap()
        }
        /// Référence écrite à `compteur − echecs` (échecs d'un lancement précédent).
        fn avec_echecs(&self, echecs: u64) {
            for _ in 0..20 {
                self.p.compteur_augmenter().unwrap();
            }
            ecrire_base(self.dir.path(), self.p.as_ref(), self.compteur() - echecs).unwrap();
        }
        fn reference(&self) -> std::path::PathBuf {
            self.dir.path().join(FICHIER_ECHECS_TOTP)
        }
    }

    #[test]
    fn engager_tentative_premier_code_sans_reference_un_echec_et_reference_ecrite() {
        let poste = Poste::new(false);
        let session = poste.lancer();

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 1);
        assert!(session.locked_until.lock().is_none());
        assert_eq!(lire_base(poste.dir.path(), poste.p.as_ref()), Some(poste.compteur() - 1));
    }

    #[test]
    fn engager_tentative_reference_valide_compte_depuis_la_reference() {
        let poste = Poste::new(true);
        poste.avec_echecs(2);
        let session = poste.lancer();

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 3);
        assert!(check_lockout(&session).is_ok());
    }

    #[test]
    fn engager_tentative_cinquieme_echec_pose_attente() {
        let poste = Poste::new(true);
        poste.avec_echecs(4);
        let session = poste.lancer();

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 5);
        assert_eq!(check_lockout(&session), Err(MESSAGE_ATTENTE.to_string()));
    }

    #[test]
    fn engager_tentative_reference_supprimee_code_configure_attente_maximale() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        std::fs::remove_file(poste.reference()).unwrap();
        let session = poste.lancer();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_ATTENTE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 9);
        let restant = session.locked_until.lock().unwrap().saturating_duration_since(Instant::now());
        assert!(restant.as_secs() >= 299, "attente la plus longue");
    }

    #[test]
    fn engager_tentative_reference_supprimee_compteur_neuf_attente_maximale() {
        // TPM neuf : compteur encore sous 9 quand la référence disparaît.
        let poste = Poste::new(true);
        poste.p.compteur_augmenter().unwrap();
        poste.p.compteur_augmenter().unwrap();
        let session = poste.lancer();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_ATTENTE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 9);
        let restant = session.locked_until.lock().unwrap().saturating_duration_since(Instant::now());
        assert!(restant.as_secs() >= 299, "attente la plus longue");
    }

    #[test]
    fn poser_reference_si_absente_absente_aucun_echec_a_la_premiere_connexion() {
        let poste = Poste::new(true);
        poste.p.compteur_augmenter().unwrap();

        poser_reference_si_absente(poste.dir.path(), poste.p.as_ref());

        let session = poste.lancer();
        engager_tentative(&session).unwrap();
        assert_eq!(*session.failed_totp.lock(), 1);
    }

    #[test]
    fn poser_reference_si_absente_compteur_jamais_augmente_l_augmente() {
        let poste = Poste::new(true);

        poser_reference_si_absente(poste.dir.path(), poste.p.as_ref());

        assert_eq!(lire_base(poste.dir.path(), poste.p.as_ref()), Some(poste.compteur()));
    }

    #[test]
    fn poser_reference_si_absente_presente_ne_la_remplace_pas() {
        let poste = Poste::new(true);
        poste.avec_echecs(3);
        let avant = std::fs::read(poste.reference()).unwrap();

        poser_reference_si_absente(poste.dir.path(), poste.p.as_ref());

        assert_eq!(std::fs::read(poste.reference()).unwrap(), avant);
    }

    #[test]
    fn poser_reference_si_absente_compteur_indisponible_aucun_fichier() {
        let poste = Poste::new(true);
        poste.p.refuser_compteur.store(true, std::sync::atomic::Ordering::SeqCst);

        poser_reference_si_absente(poste.dir.path(), poste.p.as_ref());

        assert!(!poste.reference().exists());
    }

    #[test]
    fn engager_tentative_reference_abimee_code_configure_attente_maximale() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        let mut octets = std::fs::read(poste.reference()).unwrap();
        let dernier = octets.len() - 1;
        octets[dernier] ^= 1;
        std::fs::write(poste.reference(), &octets).unwrap();
        let session = poste.lancer();

        assert_eq!(engager_tentative(&session), Err(MESSAGE_ATTENTE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 9);
    }

    #[test]
    fn engager_tentative_reference_plus_haute_que_le_compteur_attente_maximale() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        ecrire_base(poste.dir.path(), poste.p.as_ref(), poste.compteur() + 100).unwrap();
        let session = poste.lancer();

        assert_eq!(engager_tentative(&session), Err(MESSAGE_ATTENTE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 9);
    }

    #[test]
    fn engager_tentative_ancienne_copie_de_la_reference_ne_fait_pas_reculer_les_echecs() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        let copie = std::fs::read(poste.reference()).unwrap();
        let session = poste.lancer();
        for _ in 0..3 {
            engager_tentative(&session).unwrap();
        }
        std::fs::write(poste.reference(), &copie).unwrap();
        let apres_redemarrage = poste.lancer();

        engager_tentative(&apres_redemarrage).unwrap();

        assert_eq!(*apres_redemarrage.failed_totp.lock(), 4, "jamais remis à zéro");
    }

    #[test]
    fn engager_tentative_redemarrage_sans_succes_echecs_gardes() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        let session = poste.lancer();
        for _ in 0..2 {
            engager_tentative(&session).unwrap();
        }
        let apres_redemarrage = poste.lancer();

        engager_tentative(&apres_redemarrage).unwrap();

        assert_eq!(*apres_redemarrage.failed_totp.lock(), 3);
    }

    #[test]
    fn engager_tentative_redemarrage_avec_cinq_echecs_attente_imposee_sans_augmenter() {
        let poste = Poste::new(true);
        poste.avec_echecs(5);
        let avant = poste.compteur();
        let session = poste.lancer();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_ATTENTE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 5);
        assert_eq!(poste.compteur(), avant);
        assert!(check_lockout(&session).is_err());
    }

    #[test]
    fn engager_tentative_apres_attente_du_redemarrage_tentative_comptee() {
        let poste = Poste::new(true);
        poste.avec_echecs(5);
        let session = poste.lancer();
        let _ = engager_tentative(&session);
        *session.locked_until.lock() = None; // attente écoulée

        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 6);
        assert!(check_lockout(&session).is_err(), "attente suivante (60 s)");
    }

    #[test]
    fn engager_tentative_compteur_indisponible_refuse_sans_compter() {
        let poste = Poste::new(true);
        poste.avec_echecs(1);
        poste.p.refuser_compteur.store(true, Ordering::SeqCst);
        let session = poste.lancer();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 0);
    }

    #[test]
    fn compteur_indisponible_bloque_par_windows_message_sans_redemarrage() {
        let e = crate::protection_cle::ErreurProtection("création du compteur (code TPM 0x80280400)".into());

        assert_eq!(compteur_indisponible(e), MESSAGE_COMPTEUR_BLOQUE);
    }

    #[test]
    fn engager_tentative_compteur_refuse_apres_chargement_refuse() {
        let poste = Poste::new(true);
        poste.avec_echecs(1);
        let session = poste.lancer();
        engager_tentative(&session).unwrap();
        poste.p.refuser_compteur.store(true, Ordering::SeqCst);

        assert_eq!(engager_tentative(&session), Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()));
        assert_eq!(*session.failed_totp.lock(), 2);
    }

    #[test]
    fn engager_tentative_reference_impossible_a_ecrire_refuse() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("donnees");
        std::fs::write(&dir, b"pas un dossier").unwrap();
        let p = FauxProtecteur::new(true, false);
        let session = SessionState::new();
        charger_echecs(&session, Some(&dir), p);

        assert_eq!(engager_tentative(&session), Err(MESSAGE_ECHECS_NON_ENREGISTRES.to_string()));
    }

    #[test]
    fn engager_tentative_temporaire_occupe_par_un_dossier_refuse() {
        let poste = Poste::new(false);
        std::fs::create_dir(poste.dir.path().join(FICHIER_ECHECS_TOTP_TMP)).unwrap();
        let session = poste.lancer();

        assert_eq!(engager_tentative(&session), Err(MESSAGE_ECHECS_NON_ENREGISTRES.to_string()));
    }

    #[test]
    fn engager_tentative_compteur_jamais_augmente_l_augmente() {
        let poste = Poste::new(false);
        let session = poste.lancer();
        assert_eq!(poste.p.compteur_lire(), Ok(None));

        engager_tentative(&session).unwrap();

        assert!(poste.p.compteur_lire().unwrap().is_some());
        assert_eq!(*session.failed_totp.lock(), 1);
    }

    #[test]
    fn engager_tentative_sans_dossier_memoire_seule() {
        let session = SessionState::new();
        charger_echecs(&session, None, FauxProtecteur::new(true, false));
        for _ in 0..5 {
            engager_tentative(&session).unwrap();
        }
        assert!(session.compteur_echecs.lock().is_none());
        assert_eq!(*session.failed_totp.lock(), 5);
        assert!(check_lockout(&session).is_err());
    }

    #[test]
    fn reset_failures_apres_tentative_aucun_echec_au_redemarrage() {
        let poste = Poste::new(true);
        poste.avec_echecs(3);
        let session = poste.lancer();
        engager_tentative(&session).unwrap();

        reset_failures(&session);

        assert_eq!(*session.failed_totp.lock(), 0);
        assert_eq!(lire_base(poste.dir.path(), poste.p.as_ref()), Some(poste.compteur()));
        let apres_redemarrage = poste.lancer();
        engager_tentative(&apres_redemarrage).unwrap();
        assert_eq!(*apres_redemarrage.failed_totp.lock(), 1);
    }

    #[test]
    fn reset_failures_sans_tentative_reference_inchangee() {
        let poste = Poste::new(true);
        poste.avec_echecs(3);
        let avant = std::fs::read(poste.reference()).unwrap();
        let session = poste.lancer();

        reset_failures(&session);

        assert_eq!(std::fs::read(poste.reference()).unwrap(), avant);
    }

    #[test]
    fn oublier_echecs_apres_effacement_recommence_a_zero() {
        let poste = Poste::new(true);
        poste.avec_echecs(7);
        let session = poste.lancer();
        let _ = engager_tentative(&session);
        // « EFFACER » : fichiers d'état (référence, fichier TOTP) effacés, mémoire oubliée.
        std::fs::remove_file(poste.reference()).unwrap();
        std::fs::remove_file(poste.dir.path().join(crate::protection_cle::FICHIER_TOTP)).unwrap();

        oublier_echecs(&session);
        engager_tentative(&session).unwrap();

        assert_eq!(*session.failed_totp.lock(), 1);
        assert!(check_lockout(&session).is_ok());
    }

    #[test]
    fn echecs_entre_compteur_plus_bas_que_la_reference_attente_maximale() {
        assert_eq!(echecs_entre(10, 9), ECHECS_SI_INCONNU);
        assert_eq!(echecs_entre(10, 10), 0);
        assert_eq!(echecs_entre(0, u64::MAX), u32::MAX);
    }

    #[test]
    fn lire_base_dossier_a_la_place_du_fichier_none() {
        let poste = Poste::new(true);
        std::fs::create_dir(poste.reference()).unwrap();
        assert_eq!(lire_base(poste.dir.path(), poste.p.as_ref()), None);
    }

    #[test]
    fn lire_base_autre_tpm_none() {
        let poste = Poste::new(true);
        ecrire_base(poste.dir.path(), poste.p.as_ref(), 3).unwrap();
        let autre = FauxProtecteur::new(true, false);
        assert_eq!(lire_base(poste.dir.path(), autre.as_ref()), None);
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

    // Revue de sécurité W7, cycle 2 : dossier copié depuis l'ancienne version macOS.
    #[test]
    fn has_totp_checked_dossier_mac_erreur_sans_lecture_ni_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(crate::db::ANCIEN_FICHIER_MAC), [4u8; 97]).unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some(SECRET)))]);
        let kc = keychain(&store, dir.path());

        assert_eq!(has_totp_checked(&kc), Err(LoadError::DossierMac));
        assert_eq!(totp_disponible(&kc), Err(crate::db::MESSAGE_DOSSIER_MAC.to_string()));
        assert_eq!(store.reads(), 0);
        assert!(!kc.totp_marker());
    }

    #[test]
    fn has_totp_dossier_mac_considere_protege_sans_lecture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(crate::db::ANCIEN_FICHIER_MAC), [4u8; 97]).unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());

        assert!(has_totp(&kc), "garde « déjà protégé » : aucune configuration sans session");
        assert_eq!(store.reads(), 0);
    }

    #[test]
    fn with_secrets_dossier_mac_refuse_sans_lecture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(crate::db::ANCIEN_FICHIER_MAC), [4u8; 97]).unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());

        let resultat = kc.with_secrets(Creation::CreateIfMissing, |_| ());

        assert!(matches!(resultat, Err(LoadError::DossierMac)));
        assert_eq!(store.reads(), 0);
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

    // ── Création du compteur avec la confirmation de Windows (décision du 16/12/2026) ──

    use crate::compteur_tpm::{EtatIndex, ATTRIBUTS, INDEX_NV};
    use crate::protection_cle::faux::FauxUac;

    impl Poste {
        /// TPM sans index (jamais créé : TPM neuf ou installation du lot W1).
        fn sans_index(self) -> Self {
            self.p.tpm_nv.index.lock().clear();
            self
        }
        fn assistants(&self) -> usize {
            self.p.assistants.load(Ordering::SeqCst)
        }
        fn fichiers(&self) -> usize {
            std::fs::read_dir(self.dir.path()).unwrap().count()
        }
    }

    #[test]
    fn preparer_compteur_index_conforme_reutilise_sans_elevation() {
        let poste = Poste::new(false);
        poste.p.compteur_augmenter().unwrap();
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(false));
        assert_eq!(poste.assistants(), 0);
    }

    #[test]
    fn preparer_compteur_index_conforme_jamais_augmente_neuf_sans_elevation() {
        let poste = Poste::new(false);
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));
        assert_eq!(poste.assistants(), 0);
    }

    #[test]
    fn preparer_compteur_assistant_en_erreur_mais_index_cree_accepte() {
        // Attente dépassée après la création : l'index est relu, il est neuf.
        let poste = Poste::new(false).sans_index();
        *poste.p.uac.lock() = FauxUac::CreePuisErreur;
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));
    }

    #[test]
    fn installation_w1_assistant_sans_reponse_puis_second_clic_sans_attente() {
        let poste = Poste::new(true).sans_index();
        *poste.p.uac.lock() = FauxUac::CreeMaisEtatIllisible;
        assert!(preparer_compteur(poste.p.as_ref(), 0).is_err());
        poste.p.refuser_compteur.store(false, Ordering::SeqCst);
        // Second clic : index conforme jamais augmenté → neuf, la référence est posée.
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));
        apres_creation_compteur(Some(poste.dir.path()), poste.p.as_ref());
        let session = poste.lancer();
        engager_tentative(&session).unwrap();
        assert_eq!(*session.failed_totp.lock(), 1);
    }

    #[test]
    fn preparer_compteur_absent_confirmation_acceptee_cree_et_verifie() {
        let poste = Poste::new(false).sans_index();
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));
        assert_eq!(poste.assistants(), 1);
        assert_eq!(poste.p.compteur_etat(), Ok(EtatIndex::Conforme));
        assert_eq!(poste.p.tpm_nv.index.lock()[&INDEX_NV].0, ATTRIBUTS);
    }

    #[test]
    fn preparer_compteur_confirmation_refusee_rien_cree_ni_ecrit_hello_intact() {
        let poste = Poste::new(false).sans_index();
        poste.p.hello_creer().unwrap();
        let hello = *poste.p.cle_hello.lock();
        *poste.p.uac.lock() = FauxUac::Refusee;

        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_UAC_REFUSE.to_string()));

        assert_eq!(poste.p.compteur_etat(), Ok(EtatIndex::Absent));
        assert_eq!(poste.fichiers(), 0, "rien d'écrit");
        assert_eq!(*poste.p.cle_hello.lock(), hello, "Windows Hello intact");
        // La configuration du code reste impossible (message clair).
        assert_eq!(compteur_pret(poste.p.as_ref()), Err(MESSAGE_COMPTEUR_BLOQUE.to_string()));
    }

    #[test]
    fn preparer_compteur_hors_program_files_message_clair_rien_cree_ni_ecrit() {
        let poste = Poste::new(false).sans_index();
        *poste.p.uac.lock() = FauxUac::HorsProgramFiles;
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_EMPLACEMENT_NON_PROTEGE.to_string()));
        assert_eq!(poste.p.compteur_etat(), Ok(EtatIndex::Absent));
        assert_eq!(poste.fichiers(), 0, "rien d'écrit");
        // Passe le filtre de l'interface (message Rust affiché tel quel).
        assert!(MESSAGE_EMPLACEMENT_NON_PROTEGE.contains("puce de sécurité (TPM)"));
    }

    #[test]
    fn preparer_compteur_assistant_en_erreur_message_d_echec() {
        let poste = Poste::new(false).sans_index();
        *poste.p.uac.lock() = FauxUac::Code(crate::assistant_compteur::CODE_ERREUR_TPM as u32);
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_CREATION_COMPTEUR_ECHEC.to_string()));
    }

    #[test]
    fn preparer_compteur_assistant_dit_cree_mais_index_absent_refuse() {
        // Le code de sortie ne suffit jamais : l'index est relu.
        let poste = Poste::new(false).sans_index();
        *poste.p.uac.lock() = FauxUac::Code(crate::assistant_compteur::CODE_CREE as u32);
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_CREATION_COMPTEUR_ECHEC.to_string()));
    }

    #[test]
    fn preparer_compteur_index_existant_mauvais_attributs_refuse_sans_elevation() {
        let poste = Poste::new(false).sans_index();
        poste.p.tpm_nv.index.lock().insert(INDEX_NV, (ATTRIBUTS & !(0xF << 4), Some(0)));
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_COMPTEUR_NON_CONFORME.to_string()));
        assert_eq!(poste.assistants(), 0);
        assert_eq!(compteur_pret(poste.p.as_ref()), Err(MESSAGE_COMPTEUR_NON_CONFORME.to_string()));
        // Jamais utilisé pour compter.
        let session = poste.lancer();
        assert_eq!(engager_tentative(&session), Err(MESSAGE_COMPTEUR_NON_CONFORME.to_string()));
    }

    #[test]
    fn preparer_compteur_index_mauvais_apres_assistant_refuse() {
        // Un autre programme place un index non conforme pendant la demande (l'assistant rend
        // « déjà défini ») : refusé.
        let poste = Poste::new(false).sans_index();
        *poste.p.uac.lock() = FauxUac::Code(crate::assistant_compteur::CODE_DEJA_DEFINI as u32);
        poste.p.tpm_nv.forcer.lock().push((crate::compteur_tpm::CC_NV_READ_PUBLIC, 0x18B));
        poste.p.tpm_nv.index.lock().insert(INDEX_NV, (ATTRIBUTS | (1 << 30), None));
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_COMPTEUR_NON_CONFORME.to_string()));
    }

    #[test]
    fn preparer_compteur_tpm_indisponible_message() {
        let poste = Poste::new(false);
        poste.p.refuser_compteur.store(true, Ordering::SeqCst);
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()));
        assert_eq!(poste.assistants(), 0);
    }

    #[test]
    fn effacer_puis_nouvelle_configuration_reutilise_l_index_sans_echec() {
        let poste = Poste::new(true);
        poste.avec_echecs(4);
        let avant = poste.compteur();
        // « EFFACER » : fichier du code, référence et clé TPM de la référence effacés, index gardé.
        std::fs::remove_file(poste.dir.path().join(crate::protection_cle::FICHIER_TOTP)).unwrap();
        std::fs::remove_file(poste.reference()).unwrap();
        poste.p.tpm_supprimer(crate::protection_cle::CLE_TPM_ECHECS).unwrap();

        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(false), "index déjà augmenté : réutilisé");
        assert_eq!(compteur_pret(poste.p.as_ref()), Ok(()));
        let session = poste.lancer();
        engager_tentative(&session).unwrap();

        assert_eq!(poste.assistants(), 0, "aucune élévation");
        assert_eq!(*session.failed_totp.lock(), 1, "référence reposée sur la valeur actuelle");
        assert_eq!(poste.compteur(), avant + 1, "le compteur n'a jamais reculé");
    }

    #[test]
    fn installation_w1_sans_index_bloquee_puis_creee_sans_attente() {
        // Code configuré (lot W1), pas d'index, donc pas de référence.
        let poste = Poste::new(true).sans_index();
        poser_reference_si_absente(poste.dir.path(), poste.p.as_ref());
        assert!(!poste.reference().exists());
        let session = poste.lancer();
        assert_eq!(engager_tentative(&session), Err(MESSAGE_COMPTEUR_BLOQUE.to_string()));
        assert_eq!(poste.p.compteur_etat(), Ok(EtatIndex::Absent), "jamais créé sans confirmation");

        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));
        apres_creation_compteur(Some(poste.dir.path()), poste.p.as_ref());

        let session = poste.lancer();
        engager_tentative(&session).unwrap();
        assert_eq!(*session.failed_totp.lock(), 1, "pas d'attente de 9 échecs");
        assert!(session.locked_until.lock().is_none());
    }

    #[test]
    fn apres_creation_compteur_reference_presente_gardee() {
        let poste = Poste::new(true);
        poste.avec_echecs(6);
        let avant = std::fs::read(poste.reference()).unwrap();
        apres_creation_compteur(Some(poste.dir.path()), poste.p.as_ref());
        assert_eq!(std::fs::read(poste.reference()).unwrap(), avant);
    }

    #[test]
    fn index_conforme_reutilise_reference_absente_code_configure_attente_maximale() {
        // Seul un index NEUF pose la référence : un index réutilisé ne remet jamais les échecs
        // à zéro quand la référence d'un code configuré a disparu.
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        std::fs::remove_file(poste.reference()).unwrap();
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(false));
        let session = poste.lancer();
        assert_eq!(engager_tentative(&session), Err(MESSAGE_ATTENTE.to_string()));
    }

    #[test]
    fn etat_compteur_ui_tous_les_etats() {
        let poste = Poste::new(false);
        assert_eq!(etat_compteur_ui(poste.p.as_ref()), "pret");
        poste.p.tpm_nv.index.lock().clear();
        assert_eq!(etat_compteur_ui(poste.p.as_ref()), "a_creer");
        poste.p.tpm_nv.index.lock().insert(INDEX_NV, (ATTRIBUTS | (1 << 1), None));
        assert_eq!(etat_compteur_ui(poste.p.as_ref()), "non_conforme");
        poste.p.refuser_compteur.store(true, Ordering::SeqCst);
        assert_eq!(etat_compteur_ui(poste.p.as_ref()), "indisponible");
        assert_eq!(etat_compteur_ui(FauxProtecteur::new(false, false).as_ref()), "indisponible");
    }

    #[test]
    fn compteur_indisponible_index_absent_ou_non_conforme_messages() {
        use crate::protection_cle::ErreurProtection;
        assert_eq!(
            compteur_indisponible(ErreurProtection(crate::compteur_tpm::ERREUR_INDEX_ABSENT.into())),
            MESSAGE_COMPTEUR_BLOQUE
        );
        assert_eq!(
            compteur_indisponible(ErreurProtection(crate::compteur_tpm::ERREUR_INDEX_NON_CONFORME.into())),
            MESSAGE_COMPTEUR_NON_CONFORME
        );
        assert_eq!(compteur_indisponible(ErreurProtection("autre".into())), MESSAGE_COMPTEUR_INDISPONIBLE);
    }

    // ── Revue de sécurité, cycle 3 ──

    #[test]
    fn monter_jusqu_aux_echecs_inconnus_compteur_bas_monte_jusqu_a_9() {
        let poste = Poste::new(true);

        let valeur = monter_jusqu_aux_echecs_inconnus(poste.p.as_ref(), 0);

        assert_eq!(valeur, Ok(9));
        assert_eq!(poste.compteur(), 9);
    }

    #[test]
    fn monter_jusqu_aux_echecs_inconnus_deja_a_9_aucune_augmentation() {
        let poste = Poste::new(true);
        poste.avec_echecs(0);
        let avant = poste.compteur();

        let valeur = monter_jusqu_aux_echecs_inconnus(poste.p.as_ref(), avant);

        assert_eq!(valeur, Ok(avant));
        assert_eq!(poste.compteur(), avant);
    }

    #[test]
    fn monter_jusqu_aux_echecs_inconnus_compteur_fige_indisponible_sans_boucle() {
        let poste = Poste::new(true);
        poste.p.compteur_augmenter().unwrap();
        poste.p.compteur_fige.store(true, Ordering::SeqCst);

        let valeur = monter_jusqu_aux_echecs_inconnus(poste.p.as_ref(), 1);

        assert_eq!(valeur, Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()));
    }

    #[test]
    fn engager_tentative_reference_absente_compteur_fige_refuse_sans_bloquer() {
        let poste = Poste::new(true);
        poste.p.compteur_augmenter().unwrap();
        poste.p.compteur_fige.store(true, Ordering::SeqCst);
        let session = poste.lancer();

        let r = engager_tentative(&session);

        assert_eq!(r, Err(MESSAGE_COMPTEUR_INDISPONIBLE.to_string()));
        assert!(!poste.reference().exists());
    }

    #[test]
    fn apres_creation_compteur_sans_code_configure_rien_ecrit() {
        let poste = Poste::new(false).sans_index();
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));

        apres_creation_compteur(Some(poste.dir.path()), poste.p.as_ref());

        assert!(!poste.reference().exists(), "installation sans code (ou effacée pendant la demande)");
    }

    #[test]
    fn apres_creation_compteur_code_configure_reference_posee_sans_echec() {
        let poste = Poste::new(true).sans_index();
        assert_eq!(preparer_compteur(poste.p.as_ref(), 0), Ok(true));

        apres_creation_compteur(Some(poste.dir.path()), poste.p.as_ref());

        assert_eq!(lire_base(poste.dir.path(), poste.p.as_ref()), Some(poste.compteur()));
    }
}
