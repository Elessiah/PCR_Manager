mod db;
mod auth_totp;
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

/// Assistant élevé du compteur du TPM (`assistant_compteur.rs`) : appelé par `main` avant
/// Tauri. `None` : application ordinaire ; sinon le code de sortie du processus.
pub fn assistant_compteur_tpm<I: IntoIterator<Item = std::ffi::OsString>>(args: I) -> Option<i32> {
    assistant_compteur::point_entree(args)
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // Aucun accès au magasin des secrets ni à la DB ici : `setup` bloque le fil principal.
            // L'ouverture se fait dans `startup_open_db`, appelée par le frontend une fois la
            // fenêtre affichée.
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
            // Construction sans lecture : le magasin des secrets n'est lu qu'au premier besoin.
            // Dossier de données inconnu : jamais le dossier courant (secrets ni lus ni écrits).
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
            // secrets ni base).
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
            db::startup_open_db,
            auth_totp::session_check,
            auth_totp::logout,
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

#[cfg(test)]
mod tests_commandes_sans_session {
    //! Audit des commandes sans session (lot W7, décision du 16/12/2026) : liste figée. Une
    //! nouvelle commande enregistrée sans `ensure_authenticated` fait échouer ce test ; l'ajouter
    //! ici exige une décision de l'utilisateur et la mise à jour de CLAUDE.md (« Auth guard »).

    /// Commandes permises sans session, chacune justifiée dans CLAUDE.md.
    const SANS_SESSION: [&str; 11] = [
        "compteur_totp_creer",
        "hello_activer",
        "hello_login",
        "logout",
        "methodes_connexion",
        "reinitialiser_application",
        "session_check",
        "startup_open_db",
        "totp_login",
        "totp_setup_confirm",
        "totp_setup_start",
    ];

    /// Contrôles de session inconditionnels reconnus dans le corps d'une commande (un contrôle
    /// conditionnel, comme celui de `hello_activer` hors premier lancement, ne compte pas).
    const GARDES: [&str; 2] = ["ensure_authenticated(&session)?", "verrou_captures_authentifie(&session).await?"];

    /// Seules instructions permises avant la garde, au mot près : elles ne lisent ni ne rendent
    /// rien (verrou de réinitialisation, refus d'un dossier copié ou d'un effacement en cours).
    const PREALABLES: [&str; 2] = ["let _guard = lock.0.lock().await;", "crate::reinitialisation::refuser_si_inachevee(&app)?;"];

    #[test]
    fn gardee_garde_dans_un_bloc_ou_un_commentaire_ou_apres_la_base_non_reconnue() {
        let entete = "pub async fn c(session: State) -> Result<(), String> {\n";
        assert!(gardee(&format!("{entete}    ensure_authenticated(&session)?;\n    let conn = state.get()?;")));
        assert!(gardee(&format!("{entete}    let _g = verrou_captures_authentifie(&session).await?;")));
        assert!(!gardee(&format!("{entete}    if x {{\n        ensure_authenticated(&session)?;\n    }}")));
        assert!(gardee(&format!("{entete}    crate::auth_totp::ensure_authenticated(&session)?;")));
        assert!(!gardee(&format!("{entete}    // ensure_authenticated(&session)?;")));
        assert!(!gardee(&format!("{entete}    if x {{ ensure_authenticated(&session)?; }}")));
        assert!(!gardee(&format!("{entete}    let conn = state.get()?;\n    ensure_authenticated(&session)?;")));
    }

    #[test]
    fn gardee_instruction_avant_la_garde_non_reconnue() {
        let entete = "pub async fn c(app: AppHandle, session: State) -> Result<(), String> {\n";
        let fuite = "    if let Ok(c) = app.state::<DbState>().get() {\n        return Ok(lire(&c));\n    }\n";
        assert!(!gardee(&format!("{entete}{fuite}    ensure_authenticated(&session)?;")));
        assert!(!gardee(&format!("{entete}    let s = std::fs::read(\"x\")?;\n    ensure_authenticated(&session)?;")));
        assert!(!gardee(&format!("{entete}    let c = base.get()?;\n    ensure_authenticated(&session)?;")));
        assert!(gardee(&format!("{entete}    // commentaire\n\n    ensure_authenticated(&session)?;")));
        assert!(gardee(&format!("{entete}    use tauri::Manager;\n    ensure_authenticated(&session)?;")));
        assert!(!gardee(&format!("{entete}    use_x();\n    ensure_authenticated(&session)?;")));
        assert!(gardee(&format!(
            "{entete}    let _guard = lock.0.lock().await;\n    crate::reinitialisation::refuser_si_inachevee(&app)?;\n    ensure_authenticated(&session)?;"
        )));
    }

    #[test]
    fn gardee_signature_sur_plusieurs_lignes_reconnue() {
        let corps = "pub async fn c(\n    session: State<'_, SessionState>,\n) -> Result<(), String> {\n    ensure_authenticated(&session)?;";
        assert!(gardee(corps));
        let sans = "pub async fn c(\n    session: State<'_, SessionState>,\n) -> Result<(), String> {\n    let c = state.get()?;";
        assert!(!gardee(sans));
    }

    #[test]
    fn gardee_sans_ouverture_du_corps_non_gardee() {
        assert!(!gardee("pub async fn c(session: State) -> Result<(), String>\n    ensure_authenticated(&session)?;"));
    }

    #[test]
    fn instruction_de_garde_nom_voisin_refuse() {
        assert!(!instruction_de_garde("pas_ensure_authenticated(&session)?;"));
        assert!(!instruction_de_garde("try_ensure_authenticated(&session)?;"));
        assert!(!instruction_de_garde("let x = peut_etre_ensure_authenticated(&session)?;"));
        assert!(!instruction_de_garde("crate::x::pas_ensure_authenticated(&session)?;"));
        assert!(!instruction_de_garde("a::::ensure_authenticated(&session)?;"));
        assert!(instruction_de_garde("crate::auth_totp::ensure_authenticated(&session)?;"));
        assert!(instruction_de_garde("ensure_authenticated(&session)?;"));
        assert!(instruction_de_garde("let _g = verrou_captures_authentifie(&session).await?;"));
    }

    #[test]
    fn corps_ignore_une_chaine_de_test_et_prend_la_definition() {
        let src = "pub fn foo(x: u8) {\n    vraie();\n}\n\nmod tests {\n    fn t() { s.find(\"pub async fn foo(\"); }\n}\n";
        assert!(corps(src, "foo").contains("vraie()"));
        let src2 = "mod tests {\n    const S: &str = \"pub fn bar(\";\n}\n\npub async fn bar() {\n    vraie();\n}\n";
        assert!(corps(src2, "bar").contains("vraie()"));
    }

    /// `verrou_captures_authentifie` n'est reconnue comme garde que si elle vérifie bien la session
    /// avant et après la prise du verrou.
    #[test]
    fn verrou_captures_authentifie_verifie_la_session() {
        let corps = corps(&source("commands::parametres"), "verrou_captures_authentifie");
        let premiere = corps
            .lines()
            .skip_while(|l| !l.ends_with('{') || l.starts_with(' '))
            .skip(1)
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"));
        assert_eq!(premiere, Some("ensure_authenticated(session)?;"));
        assert_eq!(corps.matches("ensure_authenticated(session)?;").count(), 2);
    }

    fn source(module: &str) -> String {
        let chemin = format!("{}/src/{}.rs", env!("CARGO_MANIFEST_DIR"), module.replace("::", "/"));
        std::fs::read_to_string(&chemin).unwrap_or_else(|e| panic!("{chemin} : {e}"))
    }

    /// Chemins `module::fonction` de `generate_handler![]`.
    fn commandes_enregistrees() -> Vec<String> {
        let lib = source("lib");
        let debut = lib.find("generate_handler![").expect("generate_handler!") + "generate_handler![".len();
        let fin = debut + lib[debut..].find(']').expect("fin de la liste");
        lib[debut..fin]
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect()
    }

    /// Corps de la fonction `nom` : première définition en colonne 0 (`[pub[(crate)] ][async ]fn
    /// nom(`), jamais une chaîne ou un test indenté, jusqu'à la première ligne `}` en colonne 0.
    fn corps(src: &str, nom: &str) -> String {
        let cible = format!("fn {nom}(");
        let mut position = 0;
        let mut debut = None;
        for ligne in src.split_inclusive('\n') {
            let mut reste = ligne;
            for prefixe in ["pub(crate) ", "pub ", "async "] {
                reste = reste.strip_prefix(prefixe).unwrap_or(reste);
            }
            if reste.starts_with(&cible) {
                debut = Some(position);
                break;
            }
            position += ligne.len();
        }
        let debut = debut.unwrap_or_else(|| panic!("commande {nom} introuvable"));
        let fin = src[debut..].find("\n}\n").map_or(src.len(), |f| debut + f);
        src[debut..fin].to_string()
    }

    /// Vrai si la première instruction du corps (après la signature, hors lignes vides et
    /// commentaires, importations `use` et `PREALABLES`) est une garde au premier niveau. Toute autre
    /// instruction avant elle (accès à la base, lecture de fichier, `if`, `return`…) : non gardée.
    fn gardee(corps: &str) -> bool {
        let mut lignes = corps.lines();
        // Fin de la signature : première ligne en colonne 0 qui ouvre le corps.
        if !lignes.by_ref().any(|l| !l.starts_with(' ') && l.trim_end().ends_with('{')) {
            return false;
        }
        for ligne in lignes {
            let instruction = ligne.trim();
            if instruction.is_empty() || instruction.starts_with("//") {
                continue;
            }
            let premier_niveau = ligne.starts_with("    ") && !ligne.starts_with("     ");
            if !premier_niveau {
                return false;
            }
            if instruction_de_garde(instruction) {
                return true;
            }
            // Une importation (`use …;`) n'exécute rien.
            let importation = instruction.starts_with("use ") && instruction.ends_with(';');
            if !importation && !PREALABLES.contains(&instruction) {
                return false;
            }
        }
        false
    }

    /// Instruction qui commence par une garde : `[let x = ][chemin::]garde…`, le chemin éventuel
    /// fait d'identifiants séparés par `::` (jamais un nom voisin comme `pas_ensure_…`).
    fn instruction_de_garde(instruction: &str) -> bool {
        let reste = match instruction.strip_prefix("let ") {
            Some(r) => r.split_once("= ").map_or("", |(_, apres)| apres),
            None => instruction,
        };
        GARDES.iter().any(|g| {
            reste.find(g).is_some_and(|i| {
                let chemin = &reste[..i];
                chemin.is_empty()
                    || chemin.strip_suffix("::").is_some_and(|c| {
                        c.split("::").all(|segment| {
                            !segment.is_empty() && segment.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
                        })
                    })
            })
        })
    }

    fn commandes_sans_session() -> Vec<String> {
        let mut sans: Vec<String> = commandes_enregistrees()
            .iter()
            .filter_map(|chemin| {
                let (module, nom) = chemin.rsplit_once("::").unwrap_or(("lib", chemin.as_str()));
                (!gardee(&corps(&source(module), nom))).then(|| nom.to_string())
            })
            .collect();
        sans.sort();
        sans
    }

    #[test]
    fn commandes_sans_session_liste_figee_exactement_les_onze_justifiees() {
        assert_eq!(commandes_sans_session(), SANS_SESSION.to_vec());
    }

    #[test]
    fn commandes_sans_session_commandes_retirees_plus_enregistrees() {
        let enregistrees = commandes_enregistrees();
        for retiree in ["ping", "init_db", "totp_available"] {
            assert!(
                !enregistrees.iter().any(|c| c == retiree || c.ends_with(&format!("::{retiree}"))),
                "{retiree} retirée (audit W7)"
            );
        }
    }
}
