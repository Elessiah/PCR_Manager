#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Assistant élevé du compteur du TPM (argument fixe, invite UAC) : s'arrête avant Tauri,
    // sans fenêtre, base ni fichier.
    if let Some(code) = pcr_manager_lib::assistant_compteur_tpm(std::env::args_os()) {
        std::process::exit(code);
    }
    pcr_manager_lib::run();
}
