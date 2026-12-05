mod db;
mod auth_totp;
mod auth_mac;
mod models;
mod commands;
mod validators;

use tauri::Manager;

#[tauri::command]
fn ping() -> &'static str {
    "pong"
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
            app.manage(auth_totp::SessionState::new());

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
            auth_mac::mac_auth_available,
            auth_mac::mac_auth_start,
            auth_mac::mac_se_activate,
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
            commands::habilitation::habilitation_compute,
            commands::habilitation::habilitation_update,
            commands::habilitation::habilitation_dosimetrie_set,
            commands::habilitation::habilitation_get_for_travailleur,
            commands::habilitation::habilitation_config_get,
            commands::habilitation::habilitation_alerte_propagate,
            commands::competence::competence_list,
            commands::competence::competence_set,
            commands::competence::competence_get_for_travailleur,
            commands::competence::competence_ref_create,
            commands::competence::competence_ref_update,
            commands::competence::competence_ref_delete,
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
            commands::export_import::data_export_encrypted,
            commands::export_import::data_import_encrypted,
            commands::import_etablissement::data_import_analyser,
            commands::export_import::choose_save_path,
            commands::export_import::save_export_file,
            commands::competence::appareil_competence_add,
            commands::competence::appareil_competence_remove,
            commands::competence::appareil_competence_update_links,
            commands::competence::appareil_competence_list,
            commands::competence::appareil_competence_links,
            commands::evaluation::evaluation_create,
            commands::evaluation::evaluation_update,
            commands::evaluation::evaluation_delete,
            commands::evaluation::evaluation_list_for_travailleur,
            commands::evaluation::evaluation_dernieres,
            commands::evaluation::evaluation_pdf_enregistrer,
            commands::travailleur_appareil::travailleur_appareil_list,
            commands::travailleur_appareil::travailleur_appareil_add,
            commands::travailleur_appareil::travailleur_appareil_remove,
        ])
        .run(tauri::generate_context!())
        .expect("erreur Tauri");
}
