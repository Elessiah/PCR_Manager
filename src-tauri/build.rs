fn main() {
    // Lot W5 (assistant élevé du compteur du TPM) : `tbs.dll` n'est pas une « KnownDLL » ;
    // importée normalement, Windows la chercherait d'abord dans le dossier de l'exécutable, avant
    // `main`. Chargée en différé, elle n'est cherchée qu'au premier appel, après
    // `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` posé par l'assistant
    // (`assistant_compteur::point_entree`) : seulement dans System32. Exécutable seul
    // (`-bins`), pas les tests.
    let cible = std::env::var("TARGET").unwrap_or_default();
    if cible.ends_with("-windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:tbs.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    tauri_build::build()
}
