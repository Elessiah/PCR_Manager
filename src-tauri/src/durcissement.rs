//! Durcissement propre à Windows (lot W5, décisions utilisateur du 15/12/2026).
//!
//! - **Rapports d'erreurs Windows (WER)** : l'application est exclue des rapports
//!   (`WerAddExcludedApplication`, utilisateur courant) et un éventuel vidage ne contient pas le
//!   tas (`WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP)`). L'installeur pose en plus
//!   `LocalDumps\pcr-manager.exe\DumpCount = 0` (`src-tauri/windows/hooks.nsh`).
//! - **Vidages de WebView2** (`EBWebView\Crashpad\reports`) : la fenêtre principale est créée
//!   ici (`create: false` dans `tauri.conf.json`) avec un environnement WebView2 en « rapports
//!   de plantage personnalisés » (`IsCustomCrashReportingEnabled`) : aucun rapport n'est envoyé
//!   à Microsoft, les vidages restent dans le profil. Ceux d'une exécution précédente sont
//!   supprimés au démarrage (Windows).
//! - **Saisie automatique de WebView2** : remplissage automatique, enregistrement des mots de
//!   passe et contrôle de réputation SmartScreen (appel réseau) désactivés sur la vue.
//! - **Captures d'écran** : fenêtre exclue des captures (`WDA_EXCLUDEFROMCAPTURE`), activée par
//!   défaut ; l'utilisateur peut l'autoriser dans les Paramètres (fichier marqueur sans donnée
//!   personnelle ; absent ou illisible : exclusion active). L'état affiché est relu sur la
//!   fenêtre. Un programme du même compte peut créer le marqueur : limite acceptée
//!   (`docs/security.md`), un tel programme peut aussi s'injecter dans le processus.
//! - **Indexation Windows Search** : `FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` sur le dossier de
//!   l'application et tout son contenu (dont `documents/`), sans jamais suivre de lien ni de
//!   jonction ; vérifié par relecture.
//!
//! Aucun chemin ni aucune donnée n'est journalisé : seulement la nature de l'erreur. Un échec
//! ne bloque jamais l'application, sauf : le réglage des captures (signalé à l'utilisateur),
//! l'environnement WebView2 et les réglages de saisie automatique (arrêt de l'application).

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Un seul changement du réglage des captures à la fois (commande des Paramètres et
/// réinitialisation) : fenêtre puis fichier.
pub static VERROU_CAPTURES: std::sync::LazyLock<tauri::async_runtime::Mutex<()>> =
    std::sync::LazyLock::new(|| tauri::async_runtime::Mutex::new(()));

/// État voulu de la fenêtre (vrai : exclue des captures), lu par la closure **au moment où**
/// elle s'exécute sur le fil de la fenêtre. Une closure restée en file après un délai dépassé
/// applique donc le dernier état voulu (celui d'une annulation comprise), jamais un état
/// abandonné.
static EXCLUSION_VOULUE: AtomicBool = AtomicBool::new(true);

/// Note l'état voulu de la fenêtre (avant de demander son application).
pub fn noter_exclusion_voulue(exclure: bool) {
    EXCLUSION_VOULUE.store(exclure, Ordering::SeqCst);
}

/// Dernier état voulu de la fenêtre.
pub fn exclusion_voulue() -> bool {
    EXCLUSION_VOULUE.load(Ordering::SeqCst)
}

/// Marqueur (fichier vide, sans donnée personnelle) : l'utilisateur autorise les captures
/// d'écran de la fenêtre. Absent, illisible, lien ou dossier : captures exclues (par défaut).
pub const FICHIER_CAPTURES_AUTORISEES: &str = "captures_ecran_autorisees";

/// Vrai si la fenêtre doit être exclue des captures d'écran : toujours, sauf si le marqueur
/// existe et est un fichier ordinaire (jamais à travers un lien). Dossier inconnu : exclue.
pub fn exclusion_captures_demandee(dossier: Option<&Path>) -> bool {
    let Some(dossier) = dossier else { return true };
    !std::fs::symlink_metadata(dossier.join(FICHIER_CAPTURES_AUTORISEES))
        .is_ok_and(|m| m.file_type().is_file() && !est_point_analyse(&m))
}

/// Enregistre le choix de l'utilisateur. `exclure` : marqueur supprimé ; sinon marqueur créé
/// (fichier privé neuf et vide). Rend une erreur si l'état relu ne correspond pas au choix.
pub fn enregistrer_exclusion_captures(dossier: &Path, exclure: bool) -> io::Result<()> {
    let chemin = dossier.join(FICHIER_CAPTURES_AUTORISEES);
    if exclure {
        if exclusion_captures_demandee(Some(dossier)) {
            // Rien à supprimer : absent, ou un dossier / lien qui n'autorise rien.
            return Ok(());
        }
        match std::fs::remove_file(&chemin) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    } else {
        // Jamais de création du dossier de l'application ici (il perdrait la DACL privée du
        // lot W1, par exemple juste après une réinitialisation) : absent, erreur.
        if !std::fs::symlink_metadata(dossier).is_ok_and(|m| m.is_dir() && !est_point_analyse(&m)) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "dossier de l'application absent"));
        }
        match crate::fichiers_prives::ecrire_fichier_prive(&chemin, b"") {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && !exclusion_captures_demandee(Some(dossier)) => {}
            Err(e) => return Err(e),
        }
    }
    if exclusion_captures_demandee(Some(dossier)) == exclure {
        Ok(())
    } else {
        Err(io::Error::other("réglage des captures non enregistré"))
    }
}

/// Valeur de `SetWindowDisplayAffinity` pour le choix (`WDA_EXCLUDEFROMCAPTURE` = 0x11,
/// `WDA_NONE` = 0).
pub const fn affinite_attendue(exclure: bool) -> u32 {
    if exclure { 0x11 } else { 0 }
}

/// Message rendu à l'utilisateur quand le réglage des captures ne peut pas être appliqué.
pub const MESSAGE_CAPTURES_ECHEC: &str =
    "Le réglage des captures d'écran n'a pas pu être appliqué à la fenêtre. Réessayez ou relancez PCR Manager.";

/// Applique le choix à la fenêtre principale et le vérifie par relecture (Windows). Ailleurs :
/// protection du contenu de Tauri, sans relecture possible. Le choix devient l'état voulu
/// (`noter_exclusion_voulue`) ; en cas d'erreur, l'appelant redemande l'état à garder.
pub async fn appliquer_exclusion_captures(app: &tauri::AppHandle, exclure: bool) -> Result<(), String> {
    use tauri::Manager;
    noter_exclusion_voulue(exclure);
    let fenetre = app.get_webview_window(FENETRE_PRINCIPALE).ok_or_else(|| MESSAGE_CAPTURES_ECHEC.to_string())?;
    #[cfg(target_os = "windows")]
    {
        let hwnd = fenetre.hwnd().map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?.0 as isize;
        let (tx, rx) = std::sync::mpsc::channel();
        fenetre
            .run_on_main_thread(move || {
                let _ = tx.send(windows_impl::appliquer_affinite_voulue(hwnd, exclure));
            })
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?;
        let resultat = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(5)))
            .await
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?;
        match resultat {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                eprintln!("[w5] réglage des captures non appliqué : {e}");
                Err(MESSAGE_CAPTURES_ECHEC.to_string())
            }
            Err(_) => Err(MESSAGE_CAPTURES_ECHEC.to_string()),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        fenetre.set_content_protected(exclusion_voulue()).map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())
    }
}

/// État réel de la fenêtre principale (vrai : exclue des captures), relu sur la fenêtre
/// (Windows). Si la fenêtre ne correspond pas au dernier état voulu (échec au démarrage, par
/// exemple), l'état voulu est appliqué de nouveau ; s'il ne peut toujours pas l'être : erreur.
/// Ailleurs : l'état voulu (aucune relecture possible).
pub async fn etat_exclusion_captures(app: &tauri::AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use tauri::Manager;
        let fenetre = app.get_webview_window(FENETRE_PRINCIPALE).ok_or_else(|| MESSAGE_CAPTURES_ECHEC.to_string())?;
        let hwnd = fenetre.hwnd().map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?.0 as isize;
        let (tx, rx) = std::sync::mpsc::channel();
        fenetre
            .run_on_main_thread(move || {
                let _ = tx.send(windows_impl::affinite_lue(hwnd));
            })
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?;
        let lue = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(5)))
            .await
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?
            .map_err(|_| MESSAGE_CAPTURES_ECHEC.to_string())?;
        let voulue = exclusion_voulue();
        if lue == affinite_attendue(voulue) {
            return Ok(voulue);
        }
        eprintln!("[w5] fenêtre différente du réglage des captures : réglage appliqué de nouveau");
        appliquer_exclusion_captures(app, voulue).await?;
        Ok(voulue)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(exclusion_voulue())
    }
}

/// Démarrage (fil principal, dans `setup`) : la fenêtre est créée exclue des captures
/// (`contentProtected` de `tauri.conf.json`) ; le choix enregistré est appliqué et vérifié.
pub fn appliquer_exclusion_au_demarrage(app: &tauri::App) {
    use tauri::Manager;
    let exclure = exclusion_captures_demandee(app.path().app_local_data_dir().ok().as_deref());
    noter_exclusion_voulue(exclure);
    let Some(fenetre) = app.get_webview_window(FENETRE_PRINCIPALE) else {
        eprintln!("[w5] fenêtre principale introuvable : captures non réglées");
        return;
    };
    #[cfg(target_os = "windows")]
    {
        match fenetre.hwnd() {
            Ok(hwnd) => {
                if let Err(e) = windows_impl::appliquer_affinite(hwnd.0 as isize, exclure) {
                    eprintln!("[w5] réglage des captures non appliqué : {e}");
                }
            }
            Err(_) => eprintln!("[w5] fenêtre sans HWND : captures non réglées"),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = fenetre.set_content_protected(exclure);
    }
}

/// Étiquette de la fenêtre principale (`tauri.conf.json`).
pub const FENETRE_PRINCIPALE: &str = "main";

/// Démarrage (fil principal, dans `setup`, avant tout autre réglage de la fenêtre) : crée la
/// fenêtre principale décrite dans `tauri.conf.json` (`create: false`). Windows : avec un
/// environnement WebView2 sans envoi de rapports de plantage à Microsoft
/// (`environnement_webview2`). Échec : erreur (l'application ne démarre pas sans cet
/// environnement, jamais de repli vers celui de wry, qui enverrait les rapports).
pub fn creer_fenetre_principale(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::Manager;
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == FENETRE_PRINCIPALE)
        .ok_or("fenêtre principale absente de tauri.conf.json")?
        .clone();
    let constructeur = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    #[cfg(target_os = "windows")]
    let constructeur = {
        // Même dossier de profil que celui que Tauri impose sous Windows (dossier local de
        // l'application), créé comme Tauri le fait avant la vue.
        // Échec : boîte de message fixe (aucun chemin) avant l'arrêt, comme plus bas.
        let dossier = app
            .path()
            .app_local_data_dir()
            .map_err(|e| Box::<dyn std::error::Error>::from(e.to_string()))
            .and_then(|d| std::fs::create_dir_all(&d).map(|()| d).map_err(Into::into))
            .inspect_err(|_| windows_impl::message_erreur(MESSAGE_DOSSIER_ECHEC))?;
        let environnement = windows_impl::environnement_webview2(&dossier).inspect_err(|e| {
            // Échec fermé, mais visible : sans cette boîte, l'application se fermerait sans rien
            // afficher (panique de `setup`). Le message ne porte qu'un code d'erreur.
            windows_impl::message_erreur(&message_environnement_echec(e));
        })?;
        constructeur.with_environment(environnement)
    };
    let fenetre = constructeur.build();
    // Même raison : un échec de la fenêtre ou de la vue (contrôleur WebView2) est montré avant
    // l'arrêt. Message fixe : le texte de l'erreur n'est pas maîtrisé ici.
    #[cfg(target_os = "windows")]
    if fenetre.is_err() {
        windows_impl::message_erreur(MESSAGE_FENETRE_ECHEC);
    }
    fenetre?;
    Ok(())
}

/// Message montré (puis arrêt) si le dossier local de l'application (profil WebView2) ne peut
/// pas être trouvé ou créé. Texte fixe : jamais le chemin (nom du compte Windows).
#[cfg(any(target_os = "windows", test))]
pub const MESSAGE_DOSSIER_ECHEC: &str = "PCR Manager ne peut pas ouvrir son dossier de données : \
l'application s'arrête. Vérifiez l'espace disque et les droits du compte, puis relancez PCR Manager.";

/// Message montré (puis arrêt) si la fenêtre principale ou sa vue WebView2 ne peuvent pas être
/// créées après l'environnement.
#[cfg(any(target_os = "windows", test))]
pub const MESSAGE_FENETRE_ECHEC: &str = "PCR Manager ne peut pas créer sa fenêtre (WebView2) : \
l'application s'arrête. Mettez Windows à jour (WebView2), puis relancez PCR Manager.";

/// Message montré (puis arrêt) si l'environnement WebView2 ne peut pas être créé ; `detail`
/// ne contient qu'un code d'erreur (HRESULT), jamais de chemin ni de donnée.
#[cfg(any(target_os = "windows", test))]
pub fn message_environnement_echec(detail: &str) -> String {
    format!(
        "PCR Manager ne peut pas démarrer WebView2 ({detail}) : l'application s'arrête. \
Mettez Windows à jour (WebView2), puis relancez PCR Manager."
    )
}

/// Arguments de WebView2 : ceux que wry pose par défaut (mini-menu, menu PDF et SmartScreen
/// désactivés), repris tels quels puisque l'environnement est créé ici.
pub const ARGUMENTS_WEBVIEW2: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// Démarrage : application exclue des rapports d'erreurs Windows, vidages sans le tas.
pub fn exclure_des_rapports_wer() {
    #[cfg(target_os = "windows")]
    windows_impl::exclure_des_rapports_wer();
}

/// Message montré (puis arrêt de l'application) si la saisie automatique, l'enregistrement des
/// mots de passe ou SmartScreen ne peuvent pas être désactivés : jamais de fenêtre où une saisie
/// pourrait être gardée par WebView2 hors de la base chiffrée.
pub const MESSAGE_REGLAGES_WEBVIEW_ECHEC: &str = "PCR Manager ne peut pas désactiver la saisie automatique \
et l'enregistrement des mots de passe de WebView2 : l'application s'arrête. Mettez Windows à jour \
(WebView2), puis relancez PCR Manager.";

/// Échec fermé des réglages de WebView2 : en cas d'erreur, `arreter` est appelé avec le
/// message à montrer (la nature de l'erreur est journalisée, sans donnée).
pub fn arreter_si_reglages_en_echec(resultat: Result<(), String>, arreter: impl FnOnce(&'static str)) {
    if let Err(e) = resultat {
        eprintln!("[w5] réglages de WebView2 non appliqués : {e}");
        arreter(MESSAGE_REGLAGES_WEBVIEW_ECHEC);
    }
}

/// Démarrage : saisie automatique, mots de passe et SmartScreen désactivés sur la vue WebView2
/// de la fenêtre principale (la seule vue de l'application), vérifiés par relecture. Échec
/// fermé : message puis arrêt de l'application. La closure s'exécute au premier tour de la
/// boucle d'événements, juste après `setup`, donc avant toute saisie possible dans la page.
pub fn configurer_webview(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::Manager;
    let fenetre = app.get_webview_window(FENETRE_PRINCIPALE).ok_or(MESSAGE_REGLAGES_WEBVIEW_ECHEC)?;
    #[cfg(target_os = "windows")]
    {
        let resultat = fenetre.with_webview(|vue| {
            arreter_si_reglages_en_echec(windows_impl::configurer_reglages(&vue.controller()), |message| {
                windows_impl::message_erreur(message);
                std::process::exit(1);
            });
        });
        if resultat.is_err() {
            windows_impl::message_erreur(MESSAGE_REGLAGES_WEBVIEW_ECHEC);
            return Err(MESSAGE_REGLAGES_WEBVIEW_ECHEC.into());
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = fenetre;
    Ok(())
}

/// Dossier des rapports de plantage de WebView2 dans le profil (`EBWebView`).
#[cfg(all(test, target_os = "windows"))]
pub fn dossier_vidages_webview2(base: &Path) -> std::path::PathBuf {
    base.join("EBWebView").join("Crashpad").join("reports")
}

/// Dossiers de la base Crashpad de WebView2 (`EBWebView\Crashpad`) dont tout le contenu est
/// supprimé : vidages en attente ou traités et leurs pièces jointes (mémoire de la page).
pub const DOSSIERS_CRASHPAD_PURGES: [&str; 4] = ["attachments", "new", "pending", "completed"];

/// Profondeur maximale parcourue dans un dossier de Crashpad (garde contre une boucle).
const PROFONDEUR_MAX_CRASHPAD: usize = 8;

/// Supprime ce que WebView2 a laissé dans le profil lors d'une exécution précédente : vidages
/// `reports\*.dmp` et tout le contenu de `DOSSIERS_CRASHPAD_PURGES` (fichiers ordinaires
/// seulement, jamais à travers un lien ou une jonction, dossiers vidés retirés). Rend le nombre
/// de fichiers supprimés. Appelée sur le fil principal **avant** la création de la vue, quand
/// aucun processus de WebView2 de l'application ne tient ces fichiers.
#[cfg(target_os = "windows")]
pub fn purger_vidages_webview2(base: &Path) -> usize {
    // Aucun lien ni jonction sur le chemin, du profil jusqu'à Crashpad.
    let mut crashpad = base.to_path_buf();
    for nom in ["EBWebView", "Crashpad"] {
        crashpad.push(nom);
        if !est_dossier_ordinaire(&crashpad) {
            return 0;
        }
    }
    let mut supprimes = 0;
    let rapports = crashpad.join("reports");
    if est_dossier_ordinaire(&rapports)
        && let Ok(entrees) = std::fs::read_dir(&rapports)
    {
        for entree in entrees.flatten() {
            let chemin = entree.path();
            let est_vidage = chemin.extension().is_some_and(|e| e.eq_ignore_ascii_case("dmp"));
            if est_vidage && est_fichier_ordinaire(&chemin) && std::fs::remove_file(&chemin).is_ok() {
                supprimes += 1;
            }
        }
    }
    for nom in DOSSIERS_CRASHPAD_PURGES {
        let dossier = crashpad.join(nom);
        if est_dossier_ordinaire(&dossier) {
            supprimes += vider_dossier(&dossier, 0);
        }
    }
    supprimes
}

/// Supprime tous les fichiers ordinaires de `dossier` et de ses sous-dossiers ordinaires (les
/// sous-dossiers vidés sont retirés ; `dossier` lui-même est gardé). Liens et jonctions : ni
/// suivis ni supprimés.
#[cfg(target_os = "windows")]
fn vider_dossier(dossier: &Path, profondeur: usize) -> usize {
    if profondeur >= PROFONDEUR_MAX_CRASHPAD {
        return 0;
    }
    let Ok(entrees) = std::fs::read_dir(dossier) else { return 0 };
    let mut supprimes = 0;
    for entree in entrees.flatten() {
        let chemin = entree.path();
        if est_fichier_ordinaire(&chemin) {
            if std::fs::remove_file(&chemin).is_ok() {
                supprimes += 1;
            }
        } else if est_dossier_ordinaire(&chemin) {
            supprimes += vider_dossier(&chemin, profondeur + 1);
            // Seulement s'il est vide (jamais récursif).
            let _ = std::fs::remove_dir(&chemin);
        }
    }
    supprimes
}

/// Dossier des vidages locaux de Windows (`%LOCALAPPDATA%\CrashDumps`), où WER écrirait un
/// vidage si la clé `LocalDumps\pcr-manager.exe` de l'installeur ne suffisait pas.
pub const DOSSIER_VIDAGES_WER: &str = "CrashDumps";

/// Supprime les vidages de **cet** exécutable (`<nom_exe>.<pid>.dmp`, fichiers ordinaires) que
/// WER aurait laissés dans `%LOCALAPPDATA%\CrashDumps` ; jamais à travers un lien, jamais ceux
/// d'un autre programme. Rend le nombre supprimé.
#[cfg(target_os = "windows")]
pub fn purger_vidages_wer(dossier_local: &Path, nom_exe: &str) -> usize {
    let dossier = dossier_local.join(DOSSIER_VIDAGES_WER);
    if nom_exe.is_empty() || !est_dossier_ordinaire(&dossier) {
        return 0;
    }
    let prefixe = format!("{}.", nom_exe.to_lowercase());
    let Ok(entrees) = std::fs::read_dir(&dossier) else { return 0 };
    let mut supprimes = 0;
    for entree in entrees.flatten() {
        let nom = entree.file_name().to_string_lossy().to_lowercase();
        let chemin = entree.path();
        if nom.starts_with(&prefixe)
            && nom.ends_with(".dmp")
            && est_fichier_ordinaire(&chemin)
            && std::fs::remove_file(&chemin).is_ok()
        {
            supprimes += 1;
        }
    }
    supprimes
}

/// Démarrage (fil principal, avant la création de la fenêtre) : vidages de WebView2 du profil
/// et vidages WER de l'exécutable supprimés (Windows seulement). Journal sans chemin.
pub fn purger_vidages_au_demarrage(base: Option<&Path>, dossier_local: Option<&Path>) {
    #[cfg(target_os = "windows")]
    {
        let mut supprimes = base.map_or(0, purger_vidages_webview2);
        if let (Some(local), Some(nom)) = (dossier_local, windows_impl::nom_executable_texte()) {
            supprimes += purger_vidages_wer(local, &nom);
        }
        if supprimes > 0 {
            eprintln!("[w5] {supprimes} fichier(s) de plantage supprimé(s)");
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (base, dossier_local);
}

#[cfg(target_os = "windows")]
fn est_dossier_ordinaire(chemin: &Path) -> bool {
    std::fs::symlink_metadata(chemin).is_ok_and(|m| m.file_type().is_dir() && !est_point_analyse(&m))
}

#[cfg(target_os = "windows")]
fn est_fichier_ordinaire(chemin: &Path) -> bool {
    std::fs::symlink_metadata(chemin).is_ok_and(|m| m.file_type().is_file() && !est_point_analyse(&m))
}

/// Vrai si l'entrée est un point d'analyse Windows (lien, jonction) ; ailleurs, un lien.
fn est_point_analyse(m: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        m.file_type().is_symlink()
    }
}

/// Démarrage (fil à part, après la DACL du lot W1) : dossier de l'application et tout son
/// contenu exclus de l'indexation Windows Search (Windows seulement). Les vidages sont purgés
/// avant, sur le fil principal (`purger_vidages_au_demarrage`).
pub fn au_demarrage(base: Option<&Path>) {
    let Some(base) = base else { return };
    #[cfg(target_os = "windows")]
    if let Err(echecs) = windows_impl::exclure_de_l_indexation(base) {
        let (nature, code) = echecs.premier.as_ref().map_or((None, None), |e| (Some(e.kind()), e.raw_os_error()));
        eprintln!(
            "[w5] exclusion de l'indexation incomplète : {} échec(s), premier {:?} (code {:?})",
            echecs.nombre, nature, code
        );
    }
    #[cfg(not(target_os = "windows"))]
    let _ = base;
}

/// Profondeur maximale parcourue sous le dossier de l'application (garde contre une boucle).
pub const PROFONDEUR_MAX_INDEXATION: usize = 32;

#[cfg(target_os = "windows")]
pub(crate) mod windows_impl {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES,
        FileBasicInfo, SetFileInformationByHandle,
    };
    use windows::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerAddExcludedApplication, WerSetFlags};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };
    use windows::core::PCWSTR;

    /// Nom de l'exécutable (`pcr-manager.exe`), sans le dossier : aucun chemin personnel n'est
    /// écrit dans le registre.
    pub(crate) fn nom_executable() -> Option<Vec<u16>> {
        let exe = std::env::current_exe().ok()?;
        let nom = exe.file_name()?;
        let mut large: Vec<u16> = nom.encode_wide().collect();
        if large.is_empty() || large.contains(&0) {
            return None;
        }
        large.push(0);
        Some(large)
    }

    /// Nom de l'exécutable en texte (pour reconnaître ses vidages WER).
    pub(crate) fn nom_executable_texte() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        exe.file_name()?.to_str().filter(|n| !n.is_empty()).map(str::to_owned)
    }

    /// Boîte de message d'erreur (fil principal), avant un arrêt de l'application.
    pub(crate) fn message_erreur(message: &str) {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let texte = windows::core::HSTRING::from(message);
        let titre = windows::core::HSTRING::from("PCR Manager");
        // SAFETY: chaînes UTF-16 vivantes pendant l'appel ; aucune fenêtre parente.
        unsafe { MessageBoxW(None, &texte, &titre, MB_OK | MB_ICONERROR) };
    }

    pub(crate) fn exclure_des_rapports_wer() {
        // SAFETY: drapeau documenté, appliqué au processus courant.
        if unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) }.is_err() {
            eprintln!("[w5] WerSetFlags refusé");
        }
        let Some(nom) = nom_executable() else {
            eprintln!("[w5] nom de l'exécutable inconnu : exclusion WER non posée");
            return;
        };
        // SAFETY: `nom` est une chaîne UTF-16 terminée par un zéro, vivante pendant l'appel.
        // `false` : utilisateur courant seulement (HKCU), aucun droit d'administrateur requis.
        if let Err(e) = unsafe { WerAddExcludedApplication(PCWSTR(nom.as_ptr()), false) } {
            eprintln!("[w5] exclusion WER non posée : HRESULT {:#010x}", e.code().0 as u32);
        }
    }

    fn hresult(e: windows::core::Error) -> String {
        format!("HRESULT {:#010x}", e.code().0 as u32)
    }

    /// Pose l'affinité d'affichage de `hwnd` (fil de la fenêtre) puis la relit : erreur si la
    /// valeur relue n'est pas celle demandée.
    pub(crate) fn appliquer_affinite(hwnd: isize, exclure: bool) -> Result<(), String> {
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let affinite = if exclure { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: `hwnd` est une fenêtre de ce processus ; un handle invalide fait seulement
        // échouer l'appel.
        unsafe { SetWindowDisplayAffinity(hwnd, affinite) }.map_err(hresult)?;
        let mut lue = u32::MAX;
        // SAFETY: pointeur valide sur un u32 local.
        unsafe { GetWindowDisplayAffinity(hwnd, &mut lue) }.map_err(hresult)?;
        if lue == super::affinite_attendue(exclure) {
            Ok(())
        } else {
            Err(format!("affinité relue {lue:#x}"))
        }
    }

    /// Affinité d'affichage actuelle de `hwnd` (fil de la fenêtre).
    pub(crate) fn affinite_lue(hwnd: isize) -> Result<u32, String> {
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let mut lue = u32::MAX;
        // SAFETY: pointeur valide sur un u32 local ; un handle invalide fait échouer l'appel.
        unsafe { GetWindowDisplayAffinity(hwnd, &mut lue) }.map_err(hresult)?;
        Ok(lue)
    }

    /// Options de l'environnement WebView2 de la fenêtre principale : rapports de plantage
    /// personnalisés (rien n'est envoyé à Microsoft ; vidages laissés dans le profil, purgés au
    /// démarrage) et arguments par défaut de wry.
    pub(crate) fn options_environnement() -> webview2_com::CoreWebView2EnvironmentOptions {
        let options = webview2_com::CoreWebView2EnvironmentOptions::default();
        // SAFETY: objet local, pas encore partagé avec WebView2.
        unsafe {
            options.set_additional_browser_arguments(super::ARGUMENTS_WEBVIEW2.to_string());
            options.set_is_custom_crash_reporting_enabled(true);
        }
        options
    }

    /// COM en appartement monothread (STA) sur le fil courant, comme wry le fait avant de créer
    /// son propre environnement (`CoInitializeEx(COINIT_APARTMENTTHREADED)`, wry
    /// `webview2::InnerWebView::new_in_hwnd`) : WebView2 l'exige (sinon `CO_E_NOTINITIALIZED`,
    /// 0x800401F0, panne de la 2.0.0). `S_OK` ou `S_FALSE` (déjà en STA) : réussi. Jamais
    /// équilibré par `CoUninitialize` : l'environnement et la vue vivent sur ce fil (le fil
    /// principal) jusqu'à la fin de l'application, et wry ni tao n'équilibrent non plus leurs
    /// propres appels ; libérer COM ici pourrait le fermer avant que la vue ne soit créée.
    /// Fil déjà en multithread (`RPC_E_CHANGED_MODE`) : erreur (WebView2 ne fonctionne pas en
    /// MTA ; échec fermé).
    pub(crate) fn initialiser_com_sta() -> Result<(), String> {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        // SAFETY : appel sans pointeur sur le fil courant. Mêmes options que wry (STA seul),
        // compatibles avec l'`OleInitialize` que tao fait ensuite sur ce fil.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        resultat_com(hr)
    }

    /// Interprétation du résultat de `CoInitializeEx` (séparée pour les tests).
    pub(crate) fn resultat_com(hr: windows::core::HRESULT) -> Result<(), String> {
        if hr.is_ok() {
            Ok(())
        } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            Err(format!("COM déjà initialisé en multithread : HRESULT {:#010x}", hr.0 as u32))
        } else {
            Err(format!("COM non initialisé : HRESULT {:#010x}", hr.0 as u32))
        }
    }

    /// Crée l'environnement WebView2 (profil dans `dossier`) avec `options_environnement`.
    /// Fil principal (COM en STA initialisé ici, pompe de messages pendant la création, comme
    /// wry).
    pub(crate) fn environnement_webview2(
        dossier: &Path,
    ) -> Result<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment, String> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2EnvironmentOptions,
        };
        initialiser_com_sta()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let options = ICoreWebView2EnvironmentOptions::from(options_environnement());
        // SAFETY: chaînes et options vivantes pendant l'appel ; le gestionnaire ne fait
        // qu'envoyer le résultat sur le canal.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &windows::core::HSTRING::from(dossier.as_os_str()),
                &options,
                &webview2_com::CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |code, environnement| {
                        let resultat = code.and_then(|()| {
                            environnement.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))
                        });
                        let _ = tx.send(resultat);
                        Ok(())
                    },
                )),
            )
        }
        .map_err(|e| format!("environnement WebView2 non créé : {}", hresult(e)))?;
        webview2_com::wait_with_pump(rx)
            .map_err(|_| "environnement WebView2 non créé".to_string())?
            .map_err(|e| format!("environnement WebView2 non créé : {}", hresult(e)))
    }

    /// Closure du fil de la fenêtre : applique le **dernier** état voulu (pas forcément
    /// `demande`, si un appel plus récent ou une annulation l'a changé entre-temps), puis rend
    /// une erreur si ce n'est pas l'état demandé par l'appelant.
    pub(crate) fn appliquer_affinite_voulue(hwnd: isize, demande: bool) -> Result<(), String> {
        let voulue = super::exclusion_voulue();
        appliquer_affinite(hwnd, voulue)?;
        if voulue == demande { Ok(()) } else { Err("état voulu changé entre-temps".into()) }
    }

    /// Désactive puis relit : remplissage automatique et enregistrement des mots de passe
    /// (`ICoreWebView2Settings4`), contrôle de réputation SmartScreen (`ICoreWebView2Settings8`,
    /// appel réseau). Interface absente (WebView2 trop ancienne) : erreur, journalisée.
    pub(crate) fn configurer_reglages(
        controleur: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
    ) -> Result<(), String> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Settings4, ICoreWebView2Settings8};
        use windows::core::Interface;
        // SAFETY: appels COM sur le fil principal (closure de `with_webview`), sur des
        // interfaces obtenues du contrôleur vivant de la fenêtre.
        unsafe {
            let reglages = controleur.CoreWebView2().map_err(hresult)?.Settings().map_err(hresult)?;
            let r4: ICoreWebView2Settings4 = reglages.cast().map_err(hresult)?;
            r4.SetIsGeneralAutofillEnabled(false).map_err(hresult)?;
            r4.SetIsPasswordAutosaveEnabled(false).map_err(hresult)?;
            let r8: ICoreWebView2Settings8 = reglages.cast().map_err(hresult)?;
            r8.SetIsReputationCheckingRequired(false).map_err(hresult)?;
            let mut autofill = windows::core::BOOL(1);
            let mut mots_de_passe = windows::core::BOOL(1);
            let mut reputation = windows::core::BOOL(1);
            r4.IsGeneralAutofillEnabled(&mut autofill).map_err(hresult)?;
            r4.IsPasswordAutosaveEnabled(&mut mots_de_passe).map_err(hresult)?;
            r8.IsReputationCheckingRequired(&mut reputation).map_err(hresult)?;
            if autofill.as_bool() || mots_de_passe.as_bool() || reputation.as_bool() {
                return Err("valeur relue encore active".into());
            }
        }
        Ok(())
    }

    /// Attributs actuels plus `NOT_CONTENT_INDEXED` ; `NORMAL` retiré (il ne s'emploie que seul).
    pub(crate) fn attributs_sans_indexation(actuels: u32) -> u32 {
        (actuels & !FILE_ATTRIBUTE_NORMAL.0) | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0
    }

    /// Ouvre `chemin` sans suivre de lien (attributs seulement, partage total) ; `None` si c'est
    /// un point d'analyse (lien, jonction : jamais modifié ni parcouru).
    fn ouvrir_attributs(chemin: &Path) -> io::Result<Option<std::fs::File>> {
        let f = std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES.0 | FILE_WRITE_ATTRIBUTES.0)
            // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE : jamais de gêne pour la
            // base ouverte ni pour WebView2.
            .share_mode(7)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(chemin)?;
        if f.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Ok(None);
        }
        Ok(Some(f))
    }

    /// Pose `NOT_CONTENT_INDEXED` sur l'objet ouvert (rien si déjà posé) et le relit.
    fn marquer(f: &std::fs::File) -> io::Result<()> {
        let actuels = f.metadata()?.file_attributes();
        if actuels & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0 != 0 {
            return Ok(());
        }
        // Dates à 0 : inchangées.
        let info = FILE_BASIC_INFO { FileAttributes: attributs_sans_indexation(actuels), ..Default::default() };
        // SAFETY: handle ouvert avec FILE_WRITE_ATTRIBUTES ; structure locale de la bonne taille.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(f.as_raw_handle()),
                FileBasicInfo,
                &info as *const FILE_BASIC_INFO as *const std::ffi::c_void,
                std::mem::size_of::<FILE_BASIC_INFO>() as u32,
            )
        }
        .map_err(|e| io::Error::from_raw_os_error((e.code().0 as u32 & 0xFFFF) as i32))?;
        if f.metadata()?.file_attributes() & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0 == 0 {
            return Err(io::Error::other("attribut non relu"));
        }
        Ok(())
    }

    /// Échecs du marquage : le premier (nature et code, jamais de chemin) et leur nombre.
    #[derive(Debug, Default)]
    pub(crate) struct EchecsIndexation {
        pub(crate) premier: Option<io::Error>,
        pub(crate) nombre: usize,
    }

    impl EchecsIndexation {
        fn noter(&mut self, e: io::Error) {
            self.nombre += 1;
            if self.premier.is_none() {
                self.premier = Some(e);
            }
        }
    }

    /// Marque `dossier` puis tout son contenu (profondeur bornée), sans traverser de lien ni de
    /// jonction. Continue après une erreur ; rend le premier échec et leur nombre. Une entrée
    /// déjà marquée (vu dans le listage du dossier, sans l'ouvrir) n'est pas rouverte : aux
    /// lancements suivants, seules les entrées nouvelles coûtent une ouverture. L'ouverture
    /// demande seulement les attributs, non soumis au partage : un fichier tenu ouvert par
    /// WebView2 ou SQLite est marqué aussi.
    pub(crate) fn exclure_de_l_indexation(dossier: &Path) -> Result<(), EchecsIndexation> {
        let mut echecs = EchecsIndexation::default();
        parcourir(dossier, 0, false, &mut echecs);
        if echecs.nombre == 0 { Ok(()) } else { Err(echecs) }
    }

    /// `deja_marque` : attributs du listage (sans suivre de lien) avec l'attribut déjà posé.
    fn parcourir(chemin: &Path, profondeur: usize, deja_marque: bool, echecs: &mut EchecsIndexation) {
        let est_dossier = if deja_marque {
            std::fs::symlink_metadata(chemin).is_ok_and(|m| m.is_dir() && !super::est_point_analyse(&m))
        } else {
            let f = match ouvrir_attributs(chemin) {
                Ok(Some(f)) => f,
                Ok(None) => return,
                Err(e) => return echecs.noter(e),
            };
            if let Err(e) = marquer(&f) {
                echecs.noter(e);
            }
            f.metadata().is_ok_and(|m| m.is_dir())
        };
        if !est_dossier || profondeur >= super::PROFONDEUR_MAX_INDEXATION {
            return;
        }
        match std::fs::read_dir(chemin) {
            Ok(entrees) => {
                for entree in entrees.flatten() {
                    let attributs = entree.metadata().map(|m| m.file_attributes()).unwrap_or(0);
                    if attributs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                        continue;
                    }
                    let marque = attributs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0 != 0;
                    parcourir(&entree.path(), profondeur + 1, marque, echecs);
                }
            }
            Err(e) => echecs.noter(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_exclues_par_defaut_et_sans_dossier() {
        let dir = tempfile::tempdir().unwrap();
        assert!(exclusion_captures_demandee(Some(dir.path())));
        assert!(exclusion_captures_demandee(None));
        assert!(exclusion_captures_demandee(Some(&dir.path().join("absent"))));
    }

    #[test]
    fn autoriser_puis_exclure_les_captures_est_relu() {
        let dir = tempfile::tempdir().unwrap();
        enregistrer_exclusion_captures(dir.path(), false).unwrap();
        assert!(!exclusion_captures_demandee(Some(dir.path())));
        // Marqueur vide : aucune donnée.
        assert_eq!(std::fs::read(dir.path().join(FICHIER_CAPTURES_AUTORISEES)).unwrap(), b"");
        // Idempotent.
        enregistrer_exclusion_captures(dir.path(), false).unwrap();
        assert!(!exclusion_captures_demandee(Some(dir.path())));
        enregistrer_exclusion_captures(dir.path(), true).unwrap();
        assert!(exclusion_captures_demandee(Some(dir.path())));
        assert!(!dir.path().join(FICHIER_CAPTURES_AUTORISEES).exists());
        enregistrer_exclusion_captures(dir.path(), true).unwrap();
        assert!(exclusion_captures_demandee(Some(dir.path())));
    }

    #[test]
    fn autoriser_les_captures_ne_cree_jamais_le_dossier_manquant() {
        let dir = tempfile::tempdir().unwrap();
        let sous = dir.path().join("PCRManager");
        assert!(enregistrer_exclusion_captures(&sous, false).is_err());
        assert!(!sous.exists(), "dossier jamais recréé (DACL du lot W1)");
        assert!(exclusion_captures_demandee(Some(&sous)));
        // Exclure sans dossier : rien à faire, aucune erreur.
        enregistrer_exclusion_captures(&sous, true).unwrap();
        assert!(!sous.exists());
    }

    #[test]
    fn autoriser_les_captures_refuse_un_lien_a_la_place_du_dossier() {
        let dir = tempfile::tempdir().unwrap();
        let cible = dir.path().join("cible");
        std::fs::create_dir(&cible).unwrap();
        let lien = dir.path().join("PCRManager");
        crate::fichiers_prives::lien_dossier_pour_test(&lien, &cible);
        assert!(enregistrer_exclusion_captures(&lien, false).is_err());
        assert!(!cible.join(FICHIER_CAPTURES_AUTORISEES).exists());
    }

    #[test]
    fn fenetre_principale_et_arguments_webview2() {
        assert_eq!(FENETRE_PRINCIPALE, "main");
        // Arguments par défaut de wry gardés : SmartScreen (appel réseau) reste désactivé.
        assert!(ARGUMENTS_WEBVIEW2.contains("msSmartScreenProtection"));
        assert!(ARGUMENTS_WEBVIEW2.starts_with("--disable-features="));
        assert!(!ARGUMENTS_WEBVIEW2.contains("proxy"));
    }

    #[test]
    fn un_dossier_au_nom_du_marqueur_n_autorise_pas_les_captures() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(FICHIER_CAPTURES_AUTORISEES)).unwrap();
        assert!(exclusion_captures_demandee(Some(dir.path())));
        // Exclure : déjà le cas, aucune erreur, dossier laissé.
        enregistrer_exclusion_captures(dir.path(), true).unwrap();
        assert!(dir.path().join(FICHIER_CAPTURES_AUTORISEES).is_dir());
        // Autoriser : impossible (un dossier occupe le nom), erreur rendue.
        assert!(enregistrer_exclusion_captures(dir.path(), false).is_err());
        assert!(exclusion_captures_demandee(Some(dir.path())));
    }

    #[test]
    fn un_lien_au_nom_du_marqueur_n_autorise_pas_les_captures() {
        let dir = tempfile::tempdir().unwrap();
        let cible = dir.path().join("cible");
        std::fs::create_dir(&cible).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&dir.path().join(FICHIER_CAPTURES_AUTORISEES), &cible);
        assert!(exclusion_captures_demandee(Some(dir.path())));
        enregistrer_exclusion_captures(dir.path(), true).unwrap();
        assert!(cible.is_dir(), "cible du lien jamais touchée");
    }

    #[test]
    fn affinite_attendue_selon_le_choix() {
        assert_eq!(affinite_attendue(true), 0x11);
        assert_eq!(affinite_attendue(false), 0);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_des_vidages_webview2_ne_supprime_que_les_dmp() {
        let dir = tempfile::tempdir().unwrap();
        let rapports = dossier_vidages_webview2(dir.path());
        std::fs::create_dir_all(&rapports).unwrap();
        std::fs::write(rapports.join("a.dmp"), b"x").unwrap();
        std::fs::write(rapports.join("B.DMP"), b"x").unwrap();
        std::fs::write(rapports.join("settings.dat"), b"x").unwrap();
        std::fs::create_dir(rapports.join("dossier.dmp")).unwrap();
        assert_eq!(purger_vidages_webview2(dir.path()), 2);
        assert!(!rapports.join("a.dmp").exists());
        assert!(!rapports.join("B.DMP").exists());
        assert!(rapports.join("settings.dat").exists());
        assert!(rapports.join("dossier.dmp").is_dir());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_sans_profil_ne_fait_rien() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(purger_vidages_webview2(dir.path()), 0);
        assert_eq!(purger_vidages_webview2(&dir.path().join("absent")), 0);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_ne_suit_pas_un_lien_vers_d_autres_vidages() {
        let dir = tempfile::tempdir().unwrap();
        let dehors = dir.path().join("dehors");
        std::fs::create_dir_all(&dehors).unwrap();
        std::fs::write(dehors.join("autre.dmp"), b"x").unwrap();
        let crashpad = dir.path().join("base").join("EBWebView").join("Crashpad");
        std::fs::create_dir_all(&crashpad).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&crashpad.join("reports"), &dehors);
        assert_eq!(purger_vidages_webview2(&dir.path().join("base")), 0);
        assert!(dehors.join("autre.dmp").exists());
    }

    #[test]
    fn au_demarrage_sans_dossier_ne_fait_rien() {
        au_demarrage(None);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_au_demarrage_supprime_les_vidages_webview2_et_wer() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("PCRManager");
        let rapports = dossier_vidages_webview2(&base);
        std::fs::create_dir_all(&rapports).unwrap();
        std::fs::write(rapports.join("a.dmp"), b"x").unwrap();
        let wer = dir.path().join(DOSSIER_VIDAGES_WER);
        std::fs::create_dir_all(&wer).unwrap();
        let nom = windows_impl::nom_executable_texte().unwrap();
        std::fs::write(wer.join(format!("{nom}.4242.dmp")), b"x").unwrap();
        std::fs::write(wer.join("autre.exe.4242.dmp"), b"x").unwrap();
        purger_vidages_au_demarrage(Some(&base), Some(dir.path()));
        assert!(!rapports.join("a.dmp").exists());
        assert!(!wer.join(format!("{nom}.4242.dmp")).exists());
        assert!(wer.join("autre.exe.4242.dmp").exists());
    }

    #[test]
    fn purge_au_demarrage_sans_dossier_ne_fait_rien() {
        purger_vidages_au_demarrage(None, None);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_vide_les_dossiers_crashpad_sans_les_retirer() {
        let dir = tempfile::tempdir().unwrap();
        let crashpad = dir.path().join("EBWebView").join("Crashpad");
        for nom in DOSSIERS_CRASHPAD_PURGES {
            std::fs::create_dir_all(crashpad.join(nom).join("uuid")).unwrap();
            std::fs::write(crashpad.join(nom).join("x.meta"), b"x").unwrap();
            std::fs::write(crashpad.join(nom).join("uuid").join("piece"), b"x").unwrap();
        }
        std::fs::write(crashpad.join("settings.dat"), b"x").unwrap();
        assert_eq!(purger_vidages_webview2(dir.path()), 8);
        for nom in DOSSIERS_CRASHPAD_PURGES {
            assert!(crashpad.join(nom).is_dir());
            assert_eq!(std::fs::read_dir(crashpad.join(nom)).unwrap().count(), 0);
        }
        assert!(crashpad.join("settings.dat").exists());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_crashpad_ne_suit_pas_une_jonction_dans_les_pieces_jointes() {
        let dir = tempfile::tempdir().unwrap();
        let dehors = dir.path().join("dehors");
        std::fs::create_dir_all(&dehors).unwrap();
        std::fs::write(dehors.join("garde"), b"x").unwrap();
        let pieces = dir.path().join("base").join("EBWebView").join("Crashpad").join("attachments");
        std::fs::create_dir_all(&pieces).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&pieces.join("lien"), &dehors);
        assert_eq!(purger_vidages_webview2(&dir.path().join("base")), 0);
        assert!(dehors.join("garde").exists());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_crashpad_lien_a_la_place_de_crashpad_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let dehors = dir.path().join("dehors");
        std::fs::create_dir_all(dehors.join("pending")).unwrap();
        std::fs::write(dehors.join("pending").join("a.dmp"), b"x").unwrap();
        let profil = dir.path().join("base").join("EBWebView");
        std::fs::create_dir_all(&profil).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&profil.join("Crashpad"), &dehors);
        assert_eq!(purger_vidages_webview2(&dir.path().join("base")), 0);
        assert!(dehors.join("pending").join("a.dmp").exists());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_crashpad_arborescence_trop_profonde_arretee_a_la_profondeur_max() {
        let dir = tempfile::tempdir().unwrap();
        let pieces = dir.path().join("EBWebView").join("Crashpad").join("attachments");
        let mut profond = pieces.clone();
        for i in 0..PROFONDEUR_MAX_CRASHPAD {
            profond.push(format!("n{i}"));
        }
        std::fs::create_dir_all(&profond).unwrap();
        std::fs::write(profond.join("trop-loin"), b"x").unwrap();
        std::fs::write(pieces.join("n0").join("proche"), b"x").unwrap();
        assert_eq!(purger_vidages_webview2(dir.path()), 1);
        assert!(profond.join("trop-loin").exists());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_crashpad_profil_ebwebview_lien_rien_supprime() {
        let dir = tempfile::tempdir().unwrap();
        let dehors = dir.path().join("dehors");
        std::fs::create_dir_all(dehors.join("Crashpad").join("reports")).unwrap();
        std::fs::write(dehors.join("Crashpad").join("reports").join("a.dmp"), b"x").unwrap();
        let base = dir.path().join("base");
        std::fs::create_dir_all(&base).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&base.join("EBWebView"), &dehors);
        assert_eq!(purger_vidages_webview2(&base), 0);
        assert!(dehors.join("Crashpad").join("reports").join("a.dmp").exists());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_wer_seulement_les_vidages_de_l_executable() {
        let dir = tempfile::tempdir().unwrap();
        let wer = dir.path().join(DOSSIER_VIDAGES_WER);
        std::fs::create_dir_all(&wer).unwrap();
        for nom in ["pcr-manager.exe.12.dmp", "PCR-MANAGER.EXE.13.DMP", "pcr-manager.exe.log", "pcr-manager.exe2.1.dmp", "autre.exe.1.dmp"] {
            std::fs::write(wer.join(nom), b"x").unwrap();
        }
        std::fs::create_dir(wer.join("pcr-manager.exe.14.dmp")).unwrap();
        assert_eq!(purger_vidages_wer(dir.path(), "pcr-manager.exe"), 2);
        assert!(!wer.join("pcr-manager.exe.12.dmp").exists());
        assert!(!wer.join("PCR-MANAGER.EXE.13.DMP").exists());
        assert!(wer.join("pcr-manager.exe.log").exists());
        assert!(wer.join("pcr-manager.exe2.1.dmp").exists());
        assert!(wer.join("autre.exe.1.dmp").exists());
        assert!(wer.join("pcr-manager.exe.14.dmp").is_dir());
        assert_eq!(purger_vidages_wer(dir.path(), ""), 0);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn purge_wer_ne_suit_pas_un_lien_a_la_place_de_crashdumps() {
        let dir = tempfile::tempdir().unwrap();
        let dehors = dir.path().join("dehors");
        std::fs::create_dir_all(&dehors).unwrap();
        std::fs::write(dehors.join("pcr-manager.exe.1.dmp"), b"x").unwrap();
        let local = dir.path().join("local");
        std::fs::create_dir_all(&local).unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&local.join(DOSSIER_VIDAGES_WER), &dehors);
        assert_eq!(purger_vidages_wer(&local, "pcr-manager.exe"), 0);
        assert!(dehors.join("pcr-manager.exe.1.dmp").exists());
    }

    #[test]
    fn reglages_webview_en_echec_arretent_avec_un_message_sans_donnee() {
        let mut message = None;
        arreter_si_reglages_en_echec(Err("HRESULT 0x80004002".into()), |m| message = Some(m));
        assert_eq!(message, Some(MESSAGE_REGLAGES_WEBVIEW_ECHEC));
        let mut appele = false;
        arreter_si_reglages_en_echec(Ok(()), |_| appele = true);
        assert!(!appele);
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::super::windows_impl::*;
        use std::os::windows::fs::MetadataExt;

        const NON_INDEXE: u32 = 0x2000;

        fn non_indexe(chemin: &std::path::Path) -> bool {
            std::fs::symlink_metadata(chemin).unwrap().file_attributes() & NON_INDEXE != 0
        }

        // Panne de la 2.0.0 (17/12/2026) : environnement créé sur un fil sans COM →
        // CO_E_NOTINITIALIZED (0x800401F0), panique de `setup`. Fil neuf, comme le fil principal
        // au moment de `setup`. Exige le runtime WebView2 (présent sur Windows 11 et sur
        // `windows-latest`) ; profil temporaire, rien n'est envoyé (rapports personnalisés).
        #[test]
        fn environnement_webview2_cree_sur_un_fil_sans_com() {
            let dossier = tempfile::tempdir().unwrap().keep();
            let d = dossier.clone();
            let resultat = std::thread::spawn(move || environnement_webview2(&d).map(|_| ())).join().unwrap();
            assert_eq!(resultat, Ok(()));
            // Environnement libéré : WebView2 lâche le profil ; il est supprimé (rien ne reste
            // dans %TEMP%), en laissant au processus de WebView2 le temps de s'arrêter.
            let fin = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while std::fs::remove_dir_all(&dossier).is_err() && std::time::Instant::now() < fin {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            assert!(!dossier.exists(), "profil WebView2 temporaire non supprimé");
        }

        #[test]
        fn com_sta_initialise_puis_deja_initialise_reussit() {
            let r = std::thread::spawn(|| (initialiser_com_sta(), initialiser_com_sta())).join().unwrap();
            assert_eq!(r, (Ok(()), Ok(())));
        }

        #[test]
        fn com_sur_un_fil_multithread_refuse_sans_creer_l_environnement() {
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            let dir = tempfile::tempdir().unwrap();
            let dossier = dir.path().to_path_buf();
            let (com, env) = std::thread::spawn(move || {
                // SAFETY : appel sans pointeur sur ce fil de test.
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                (initialiser_com_sta(), environnement_webview2(&dossier).map(|_| ()))
            })
            .join()
            .unwrap();
            assert!(com.unwrap_err().contains("0x80010106"));
            assert!(env.unwrap_err().contains("multithread"));
        }

        #[test]
        fn resultat_com_s_ok_et_s_false_reussis_le_reste_refuse() {
            use windows::Win32::Foundation::{E_OUTOFMEMORY, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
            assert_eq!(resultat_com(S_OK), Ok(()));
            assert_eq!(resultat_com(S_FALSE), Ok(()));
            assert!(resultat_com(RPC_E_CHANGED_MODE).unwrap_err().contains("multithread"));
            let e = resultat_com(E_OUTOFMEMORY).unwrap_err();
            assert!(e.contains("0x8007000e") && !e.contains("multithread"));
        }

        #[test]
        fn environnement_webview2_sans_envoi_des_rapports_de_plantage() {
            let options = options_environnement();
            // SAFETY: lecture d'un objet local.
            unsafe {
                assert!(options.is_custom_crash_reporting_enabled());
                assert_eq!(options.additional_browser_arguments(), super::super::ARGUMENTS_WEBVIEW2);
            }
        }

        #[test]
        fn attributs_sans_indexation_retire_normal_et_garde_le_reste() {
            assert_eq!(attributs_sans_indexation(0x80), 0x2000);
            assert_eq!(attributs_sans_indexation(0x20), 0x2020);
            assert_eq!(attributs_sans_indexation(0x10 | 0x1), 0x2011);
            assert_eq!(attributs_sans_indexation(0x2020), 0x2020);
        }

        #[test]
        fn exclusion_de_l_indexation_marque_tout_le_contenu_et_se_relit() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            let documents = base.join("documents").join("travailleur").join("1");
            std::fs::create_dir_all(&documents).unwrap();
            std::fs::write(base.join("pcr.db"), b"x").unwrap();
            std::fs::write(documents.join("visite.pdf"), b"%PDF").unwrap();
            exclure_de_l_indexation(&base).unwrap();
            for chemin in [&base, &base.join("documents"), &documents, &base.join("pcr.db"), &documents.join("visite.pdf")] {
                assert!(non_indexe(chemin), "attribut absent");
            }
            // Contenu intact, deuxième passage sans erreur (rien à changer).
            assert_eq!(std::fs::read(documents.join("visite.pdf")).unwrap(), b"%PDF");
            exclure_de_l_indexation(&base).unwrap();
        }

        #[test]
        fn exclusion_de_l_indexation_ne_traverse_pas_une_jonction() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            std::fs::create_dir_all(&base).unwrap();
            let dehors = dir.path().join("dehors");
            std::fs::create_dir_all(&dehors).unwrap();
            std::fs::write(dehors.join("f.txt"), b"x").unwrap();
            crate::fichiers_prives::lien_dossier_pour_test(&base.join("documents"), &dehors);
            exclure_de_l_indexation(&base).unwrap();
            assert!(non_indexe(&base));
            assert!(!non_indexe(&dehors), "cible de la jonction modifiée");
            assert!(!non_indexe(&dehors.join("f.txt")), "contenu de la cible modifié");
        }

        #[test]
        fn exclusion_de_l_indexation_dossier_absent_echoue_sans_panique() {
            let dir = tempfile::tempdir().unwrap();
            assert!(exclure_de_l_indexation(&dir.path().join("absent")).is_err());
        }

        #[test]
        fn exclusion_de_l_indexation_base_ouverte_par_sqlite() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            std::fs::create_dir_all(&base).unwrap();
            let conn = rusqlite::Connection::open(base.join("pcr.db")).unwrap();
            conn.execute_batch("CREATE TABLE t (x INTEGER);").unwrap();
            exclure_de_l_indexation(&base).unwrap();
            assert!(non_indexe(&base.join("pcr.db")));
            conn.execute_batch("INSERT INTO t VALUES (1);").unwrap();
        }

        #[test]
        fn nom_executable_sans_dossier_et_termine_par_zero() {
            let nom = nom_executable().unwrap();
            assert_eq!(*nom.last().unwrap(), 0);
            let texte = String::from_utf16(&nom[..nom.len() - 1]).unwrap();
            assert!(!texte.contains('\\') && !texte.contains('/'));
            assert!(texte.to_ascii_lowercase().ends_with(".exe"));
        }

        /// Fenêtre de premier niveau cachée de ce processus (classe système `STATIC`).
        fn fenetre_de_test() -> isize {
            use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
            use windows::core::w;
            // SAFETY: classe système, aucun parent ; détruite par le test.
            let hwnd = unsafe {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("w5"), WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, None, None)
            }
            .unwrap();
            hwnd.0 as isize
        }

        fn detruire(hwnd: isize) {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
            // SAFETY: fenêtre créée par ce fil.
            let _ = unsafe { DestroyWindow(HWND(hwnd as *mut std::ffi::c_void)) };
        }

        #[test]
        fn affinite_exclusion_puis_retour_relue() {
            let hwnd = fenetre_de_test();
            let exclure = appliquer_affinite(hwnd, true);
            let autoriser = appliquer_affinite(hwnd, false);
            detruire(hwnd);
            exclure.unwrap();
            autoriser.unwrap();
        }

        #[test]
        fn affinite_lue_rend_l_affinite_reelle_de_la_fenetre() {
            let hwnd = fenetre_de_test();
            appliquer_affinite(hwnd, true).unwrap();
            let exclue = super::super::windows_impl::affinite_lue(hwnd);
            appliquer_affinite(hwnd, false).unwrap();
            let autorisee = super::super::windows_impl::affinite_lue(hwnd);
            detruire(hwnd);
            assert_eq!(exclue, Ok(0x11));
            assert_eq!(autorisee, Ok(0));
        }

        #[test]
        fn affinite_lue_fenetre_invalide_refusee() {
            assert!(super::super::windows_impl::affinite_lue(0x7FFF_0000).is_err());
        }

        #[test]
        fn affinite_fenetre_invalide_refusee() {
            assert!(appliquer_affinite(0x7FFF_0000, true).is_err());
        }

        fn affinite_lue(hwnd: isize) -> u32 {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
            let mut lue = u32::MAX;
            // SAFETY: fenêtre de test vivante, pointeur sur un u32 local.
            unsafe { GetWindowDisplayAffinity(HWND(hwnd as *mut std::ffi::c_void), &mut lue) }.unwrap();
            lue
        }

        #[test]
        fn affinite_voulue_closure_en_retard_applique_l_annulation() {
            let _g = super::VERROU_ETAT_VOULU.lock();
            let hwnd = fenetre_de_test();
            // Demande « autoriser » dont la closure s'exécute après l'annulation (état voulu
            // remis à « exclure ») : elle pose l'exclusion et signale l'écart.
            super::super::noter_exclusion_voulue(true);
            let en_retard = appliquer_affinite_voulue(hwnd, false);
            let affinite = affinite_lue(hwnd);
            detruire(hwnd);
            assert!(en_retard.is_err());
            assert_eq!(affinite, 0x11);
        }

        #[test]
        fn affinite_voulue_a_jour_appliquee_sans_erreur() {
            let _g = super::VERROU_ETAT_VOULU.lock();
            let hwnd = fenetre_de_test();
            super::super::noter_exclusion_voulue(false);
            let resultat = appliquer_affinite_voulue(hwnd, false);
            let affinite = affinite_lue(hwnd);
            super::super::noter_exclusion_voulue(true);
            detruire(hwnd);
            resultat.unwrap();
            assert_eq!(affinite, 0);
        }

        fn retirer_attribut(chemin: &std::path::Path) {
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
            let actuels = std::fs::symlink_metadata(chemin).unwrap().file_attributes();
            let large: Vec<u16> = chemin.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: chaîne UTF-16 terminée par un zéro, vivante pendant l'appel.
            unsafe { SetFileAttributesW(windows::core::PCWSTR(large.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(actuels & !NON_INDEXE)) }
                .unwrap();
            assert!(!non_indexe(chemin));
        }

        #[test]
        fn exclusion_de_l_indexation_parcourt_un_dossier_deja_marque() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            let sous = base.join("documents");
            std::fs::create_dir_all(&sous).unwrap();
            exclure_de_l_indexation(&base).unwrap();
            // Fichier nouveau (attribut retiré, au cas où il serait hérité) dans un dossier
            // déjà marqué : marqué au passage suivant.
            let nouveau = sous.join("nouveau.pdf");
            std::fs::write(&nouveau, b"%PDF").unwrap();
            retirer_attribut(&nouveau);
            exclure_de_l_indexation(&base).unwrap();
            assert!(non_indexe(&nouveau));
        }

        #[test]
        fn exclusion_de_l_indexation_compte_les_echecs() {
            let dir = tempfile::tempdir().unwrap();
            let echecs = exclure_de_l_indexation(&dir.path().join("absent")).unwrap_err();
            assert_eq!(echecs.nombre, 1);
            assert_eq!(echecs.premier.unwrap().kind(), std::io::ErrorKind::NotFound);
        }
    }

    /// Les tests qui changent l'état voulu global (`EXCLUSION_VOULUE`) : un à la fois.
    static VERROU_ETAT_VOULU: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    #[test]
    fn message_environnement_echec_porte_le_code_seul() {
        let m = message_environnement_echec("HRESULT 0x800401f0");
        assert!(m.contains("(HRESULT 0x800401f0)"));
        assert!(m.starts_with("PCR Manager ne peut pas démarrer WebView2"));
        assert!(m.ends_with("relancez PCR Manager."));
    }

    #[test]
    fn message_dossier_echec_sans_chemin() {
        assert!(MESSAGE_DOSSIER_ECHEC.starts_with("PCR Manager ne peut pas ouvrir son dossier"));
        assert!(!MESSAGE_DOSSIER_ECHEC.contains('\\'));
        assert!(!MESSAGE_DOSSIER_ECHEC.contains("PCRManager") && !MESSAGE_DOSSIER_ECHEC.contains("AppData"));
    }

    #[test]
    fn message_fenetre_echec_sans_detail() {
        assert!(MESSAGE_FENETRE_ECHEC.starts_with("PCR Manager ne peut pas créer sa fenêtre"));
        assert!(!MESSAGE_FENETRE_ECHEC.contains('\\') && !MESSAGE_FENETRE_ECHEC.contains("HRESULT"));
    }

    #[test]
    fn etat_voulu_note_puis_relu() {
        let _g = VERROU_ETAT_VOULU.lock();
        noter_exclusion_voulue(false);
        let autorise = exclusion_voulue();
        noter_exclusion_voulue(true);
        assert!(!autorise);
        assert!(exclusion_voulue());
    }
}
