mod db;
mod auth_totp;
mod auth_mac;
mod keychain;
mod fichiers_prives;
mod secrets;
mod protection_cle;
mod compteur_tpm;
mod assistant_compteur;
#[cfg(target_os = "windows")]
mod protection_windows;
mod auth_windows;
mod models;
mod commands;
mod validators;
mod reinitialisation;
mod durcissement;

use tauri::Manager;

#[tauri::command]
fn ping() -> &'static str {
    "pong"
}

/// Assistant élevé du compteur du TPM (`assistant_compteur.rs`) : appelé par `main` avant
/// Tauri. `None` : application ordinaire ; sinon le code de sortie du processus.
pub fn assistant_compteur_tpm<I: IntoIterator<Item = std::ffi::OsString>>(args: I) -> Option<i32> {
    assistant_compteur::point_entree(args)
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // Aucun accès au Trousseau ni à la DB ici : `setup` bloque le fil principal, et une
            // demande d'accès au trousseau macOS (souvent cachée derrière la fenêtre) figeait
            // l'application sur l'écran de chargement. L'ouverture se fait dans
            // `startup_open_db`, appelée par le frontend une fois la fenêtre affichée.
            app.manage(db::DbState {
                conn: parking_lot::Mutex::new(None),
            });
            app.manage(db::StartupLock::default());
            let session = auth_totp::SessionState::new();
            // Windows Hello et TPM (lot W2) : un seul accès, partagé par le magasin protégé et le
            // compteur d'échecs du code TOTP.
            let protecteur = secrets::protecteur_systeme();
            // Échecs de code TOTP comptés par le TPM : un redémarrage ne les remet pas à zéro.
            auth_totp::charger_echecs(&session, app.path().app_local_data_dir().ok().as_deref(), protecteur.clone());
            app.manage(session);
            // Lot W5 : rapports d'erreurs Windows exclus avant la création de la vue.
            durcissement::exclure_des_rapports_wer();
            app.manage(commands::import_travailleurs_excel::ImportExcelState::default());
            // Construction sans lecture : le trousseau n'est lu qu'au premier besoin.
            // Dossier de données inconnu : jamais le dossier courant (trousseau ni lu ni écrit).
            // Lot W2 : l'élément combiné est enveloppé par Windows Hello et / ou le TPM
            // (`protection_cle.rs`), en décorateur du magasin du système.
            let magasin = std::sync::Arc::new(protection_cle::MagasinProtege::new(
                secrets::magasin_systeme(),
                protecteur,
                app.path().app_local_data_dir().ok(),
                Box::new(db::key_opens_db),
            ));
            // Ancien élément DPAPI avec TOTP (lot W1) : migré avant l'écran de connexion.
            // Référence des échecs du code migré : posée sur un fil à part (commandes du TPM),
            // sous le verrou de démarrage pris avant toute connexion possible.
            if magasin.migrer_au_demarrage() {
                let handle = app.handle().clone();
                let m = magasin.clone();
                std::thread::spawn(move || {
                    let lock = handle.state::<db::StartupLock>();
                    let _guard = lock.0.blocking_lock();
                    m.poser_reference_apres_migration();
                });
            }
            app.manage(magasin.clone());
            app.manage(keychain::Keychain::pour_dossier(
                Box::new(protection_cle::Partage(magasin)),
                app.path().app_local_data_dir().ok(),
                Box::new(db::key_opens_db),
            ));
            // Verrouillage immédiat à la mise en veille et au verrouillage de session (Win+L).
            auth_windows::surveiller_verrouillage(app.handle().clone());
            // Dossier de l'application et `documents/` privés (Windows : DACL protégée utilisateur +
            // SYSTEM ; échec journalisé sans chemin). Fil à part : la première pose propage les
            // droits à tous les fichiers existants et ne doit pas retarder la fenêtre.
            let dossier_donnees = app.path().app_local_data_dir().ok();
            // Puis (lot W5) : dossier exclu de l'indexation.
            std::thread::spawn(move || {
                fichiers_prives::proteger_au_demarrage(dossier_donnees.as_deref());
                durcissement::au_demarrage(dossier_donnees.as_deref());
            });
            // Sauvegardes en cours d'une exécution précédente : supprimées (dossier seul, sans
            // trousseau ni base).
            commands::sauvegarde_flux::purger_au_demarrage(app.path().app_local_data_dir().ok().as_deref());

            // Lot W5 : fenêtre principale créée en dernier (tous les états gérés avant que la page
            // n'appelle une commande), exclue des captures dès sa création (`contentProtected`),
            // avec un environnement WebView2 qui n'envoie aucun rapport de plantage ; puis
            // réglage des captures enregistré et saisie automatique de WebView2 désactivée, avant
            // tout affichage de données.
            // Vidages d'une exécution précédente (WebView2 du profil, WER de l'exécutable)
            // supprimés avant la création de la vue, quand rien ne les tient ouverts.
            durcissement::purger_vidages_au_demarrage(
                app.path().app_local_data_dir().ok().as_deref(),
                app.path().local_data_dir().ok().as_deref(),
            );
            durcissement::creer_fenetre_principale(app)?;
            durcissement::appliquer_exclusion_au_demarrage(app);
            // Échec fermé : sans ces réglages, l'application s'arrête.
            durcissement::configurer_webview(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ping,
            db::init_db,
            db::startup_open_db,
            auth_totp::session_check,
            auth_totp::logout,
            auth_totp::totp_available,
            auth_totp::totp_setup_start,
            auth_totp::totp_setup_confirm,
            auth_totp::totp_login,
            auth_totp::totp_revoke,
            auth_windows::methodes_connexion,
            auth_windows::hello_login,
            auth_windows::connexion_confirmer,
            auth_windows::hello_activer,
            auth_windows::hello_retirer,
            auth_windows::compteur_totp_creer,
            auth_mac::mac_auth_available,
            auth_mac::mac_auth_start,
            auth_mac::mac_se_activate,
            reinitialisation::reinitialiser_application,
            commands::etablissement::etablissement_list,
            commands::etablissement::etablissement_get,
            commands::etablissement::etablissement_create,
            commands::etablissement::etablissement_update,
            commands::etablissement::etablissement_update_echeances,
            commands::etablissement::etablissement_delete,
            commands::etablissement_logo::etablissement_logo_get,
            commands::etablissement_logo::etablissement_logo_set,
            commands::etablissement_logo::etablissement_logo_delete,
            commands::travailleur::travailleur_list,
            commands::travailleur::travailleur_get,
            commands::travailleur::travailleur_create,
            commands::travailleur::travailleur_update,
            commands::travailleur::travailleur_delete,
            commands::import_travailleurs_excel::travailleur_import_excel_analyser,
            commands::import_travailleurs_excel::travailleur_import_excel_appliquer,
            commands::import_travailleurs_excel::travailleur_import_excel_abandonner,
            commands::import_travailleurs_excel::travailleur_import_excel_modele,
            commands::habilitation::habilitation_compute,
            commands::habilitation::habilitation_update,
            commands::habilitation::habilitation_dosimetrie_set,
            commands::habilitation::habilitation_get_for_travailleur,
            commands::habilitation::habilitation_config_get,
            commands::habilitation::habilitation_alerte_propagate,
            commands::appareil::appareil_list,
            commands::appareil::appareil_get,
            commands::appareil::appareil_create,
            commands::appareil::appareil_update,
            commands::appareil::appareil_delete,
            commands::verification::verification_list,
            commands::verification::verification_get,
            commands::verification::verification_create,
            commands::verification::verification_update,
            commands::verification::verification_delete,
            commands::controle_qualite::controle_qualite_list,
            commands::controle_qualite::controle_qualite_get,
            commands::controle_qualite::controle_qualite_create,
            commands::controle_qualite::controle_qualite_update,
            commands::controle_qualite::controle_qualite_delete,
            commands::document::document_list,
            commands::document::document_get,
            commands::document::document_upload,
            commands::document::document_delete,
            commands::document::document_list_for_entity,
            commands::document::document_pick_and_upload,
            commands::document::document_open,
            commands::document::document_save_as,
            commands::maintenance::panne_list,
            commands::maintenance::panne_create,
            commands::maintenance::panne_update,
            commands::maintenance::panne_delete,
            commands::maintenance::preventive_list,
            commands::maintenance::preventive_create,
            commands::maintenance::preventive_update,
            commands::maintenance::preventive_delete,
            commands::vt_interne::vt_interne_grille_list,
            commands::vt_interne::vt_interne_grille_create,
            commands::vt_interne::vt_interne_grille_update,
            commands::vt_interne::vt_interne_ar_fait,
            commands::vt_interne::vt_interne_pdf_enregistrer,
            commands::historique::historique_controles,
            commands::historique::historique_pdf_enregistrer,
            commands::export_import::data_export_encrypted,
            commands::export_import::data_import_encrypted,
            commands::import_etablissement::data_import_analyser,
            commands::export_import::choose_save_path,
            commands::export_import::save_export_file,
            commands::parametres::sauvegarde_etat,
            commands::parametres::captures_ecran_etat,
            commands::parametres::captures_ecran_definir,
            commands::export_import::data_export_abandonner,
            commands::export_import::data_import_fichier_debut,
            commands::export_import::data_import_fichier_ajouter,
            commands::export_import::data_import_fichier_abandonner,
            commands::evaluation::evaluation_create,
            commands::evaluation::evaluation_update,
            commands::evaluation::evaluation_delete,
            commands::evaluation::evaluation_list_for_travailleur,
            commands::evaluation::evaluation_dernieres,
            commands::evaluation::evaluation_pdf_enregistrer,
            commands::formation::formation_set,
            commands::formation::formation_delete,
            commands::formation::formation_list_for_travailleur,
            commands::formation::formation_list_for_appareil,
            commands::formation::formation_a_former,
            commands::formation::formation_count_for_appareil,
            commands::travailleur_appareil::travailleur_appareil_list,
            commands::travailleur_appareil::travailleur_appareil_add,
            commands::travailleur_appareil::travailleur_appareil_remove,
        ])
        .run(tauri::generate_context!())
        .expect("erreur Tauri");
}
