//! Assistant élevé qui crée le compteur monotone du TPM (lot W2, décision utilisateur du
//! 16/12/2026 : invite UAC à la configuration du code TOTP, pas l'installeur).
//!
//! Windows refuse `TPM2_NV_DefineSpace` à un programme non élevé (liste de blocage de TBS).
//! L'application relance donc son propre exécutable, avec la confirmation de Windows (verbe
//! « runas », `protection_windows::lancer_assistant_eleve`), avec UN argument fixe
//! (`ARGUMENT`). Dans ce mode, `main` s'arrête avant Tauri : aucune fenêtre, aucune base, aucun
//! fichier lu ou écrit, aucun journal. Le seul travail est de créer l'index `INDEX_NV` avec les
//! attributs constants de `compteur_tpm::cmd_definir`, puis de rendre un code de sortie.
//!
//! L'assistant ne prend AUCUNE donnée de l'appelant : ni chemin, ni secret, ni index (l'index et
//! les attributs sont des constantes du programme). Tout autre argument que `ARGUMENT` seul est
//! refusé (`CODE_ARGUMENTS_REFUSES`). L'application non élevée ne fait pas confiance au code de
//! sortie : elle relit l'index et ses attributs (`compteur_tpm::etat`) avant de s'en servir.

use crate::compteur_tpm::{Definition, TransportTpm, INDEX_NV};
use crate::protection_cle::ErreurProtection;
use std::ffi::OsString;
use std::path::Path;

/// Seul argument accepté par l'assistant.
pub const ARGUMENT: &str = "--pcr-creer-compteur-tpm";
/// Préfixe réservé aux modes internes : un argument qui le porte, autre que `ARGUMENT` seul,
/// est refusé (jamais l'application ordinaire lancée avec un argument interne inconnu).
const PREFIXE_INTERNE: &str = "--pcr-";

/// Index créé.
pub const CODE_CREE: i32 = 0;
/// Arguments refusés (rien n'a été fait).
pub const CODE_ARGUMENTS_REFUSES: i32 = 2;
/// Un index existait déjà à cette adresse (l'application vérifie ses attributs).
pub const CODE_DEJA_DEFINI: i32 = 3;
/// Le TPM a refusé la création ou ne répond pas.
pub const CODE_ERREUR_TPM: i32 = 4;
/// Windows refuse la commande même à l'assistant (pas élevé).
pub const CODE_BLOQUE: i32 = 5;
/// Chargement des DLL non restreint à System32 (`SetDefaultDllDirectories` refusé) : rien fait.
pub const CODE_DLL: i32 = 7;
/// Mode assistant demandé sur une plate-forme sans TPM Windows.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub const CODE_PLATEFORME: i32 = 6;

/// Erreur rendue quand l'utilisateur refuse ou annule la confirmation de Windows.
pub(crate) const ERREUR_UAC_REFUSEE: &str = "confirmation de Windows refusée";

/// Erreur rendue quand l'exécutable n'est pas dans un dossier protégé (lot W5) : l'invite de
/// Windows n'est jamais demandée pour lui.
pub(crate) const ERREUR_EMPLACEMENT_NON_PROTEGE: &str = "exécutable hors de Program Files";

/// Vrai si `exe` est dans un dossier placé directement dans `program_files` (jamais
/// `program_files` lui-même ni un sous-dossier plus profond),
/// sans composant `..`, comparaison insensible à la casse et au préfixe `\\?\` (lot W5).
/// Program Files n'est modifiable qu'en administrateur : un programme non élevé ne peut ni
/// remplacer l'exécutable ni y déposer une DLL avant l'élévation par l'invite de Windows.
pub fn emplacement_protege(exe: &Path, program_files: &Path) -> bool {
    use std::path::Component;
    if exe.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    fn normaliser(p: &Path) -> String {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{r}")
        } else if let Some(r) = s.strip_prefix(r"\\?\") {
            r.to_string()
        } else {
            s
        };
        s.to_lowercase()
    }
    let racine = normaliser(program_files);
    let racine = racine.trim_end_matches('\\');
    if racine.len() < 3 {
        return false;
    }
    let exe = normaliser(exe);
    let Some(reste) = exe.strip_prefix(racine).and_then(|r| r.strip_prefix('\\')) else {
        return false;
    };
    // Exactement le dossier de l'application puis le fichier (`Program Files\x.exe` et un
    // sous-dossier plus profond refusés : le parent du dossier doit être Program Files lui-même,
    // que seuls les administrateurs modifient ; un dossier d'éditeur tiers peut être ouvert en
    // écriture aux utilisateurs, qui pourraient y renommer ou remplacer un sous-dossier).
    let parties: Vec<&str> = reste.split('\\').collect();
    parties.len() == 2 && parties.iter().all(|c| !c.is_empty() && *c != "." && *c != "..")
}

/// Mode de lancement selon les arguments du processus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lancement {
    Application,
    Assistant,
    Refuse,
}

/// Lit les arguments (le premier est le programme). `ARGUMENT` seul : assistant ; un argument
/// interne (préfixe `--pcr-`) dans toute autre forme : refusé ; sinon l'application ordinaire.
pub fn analyser<I: IntoIterator<Item = OsString>>(args: I) -> Lancement {
    let reste: Vec<OsString> = args.into_iter().skip(1).collect();
    if reste.len() == 1 && reste[0] == ARGUMENT {
        return Lancement::Assistant;
    }
    if reste.iter().any(|a| a.to_string_lossy().starts_with(PREFIXE_INTERNE)) {
        return Lancement::Refuse;
    }
    Lancement::Application
}

/// Travail de l'assistant : crée l'index et rend le code de sortie. Aucune donnée, aucun journal.
pub fn executer(t: &dyn TransportTpm) -> i32 {
    match crate::compteur_tpm::definir(t, INDEX_NV) {
        Ok(Definition::Cree) => CODE_CREE,
        Ok(Definition::DejaDefini) => CODE_DEJA_DEFINI,
        Err(e) if crate::compteur_tpm::bloque_par_windows(&e) => CODE_BLOQUE,
        Err(_) => CODE_ERREUR_TPM,
    }
}

/// Code de sortie de l'assistant lu par l'application. Index créé ou déjà présent : `Ok` (ses
/// attributs sont relus ensuite) ; sinon une erreur sans donnée.
pub fn interpreter(code: u32) -> Result<(), ErreurProtection> {
    match i32::try_from(code) {
        Ok(CODE_CREE | CODE_DEJA_DEFINI) => Ok(()),
        // Même message que `compteur_tpm::bloque_par_windows`.
        Ok(CODE_BLOQUE) => Err(ErreurProtection("création du compteur (code TPM 0x80280400)".into())),
        _ => Err(ErreurProtection(format!("assistant du compteur : code de sortie {code}"))),
    }
}

/// Point d'entrée appelé par `main` avant Tauri : `None` pour l'application ordinaire, sinon le
/// code de sortie de l'assistant (le processus s'arrête aussitôt).
pub fn point_entree<I: IntoIterator<Item = OsString>>(args: I) -> Option<i32> {
    match analyser(args) {
        Lancement::Application => None,
        Lancement::Refuse => Some(CODE_ARGUMENTS_REFUSES),
        Lancement::Assistant => Some(if restreindre_dll_a_system32() { assistant_systeme() } else { CODE_DLL }),
    }
}

/// Assistant élevé : les DLL chargées après ce point (dont `tbs.dll`, chargée en différé,
/// `build.rs`) ne viennent que de System32, jamais du dossier de l'exécutable (lot W5).
#[cfg(target_os = "windows")]
fn restreindre_dll_a_system32() -> bool {
    use windows::Win32::System::LibraryLoader::{SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32};
    // SAFETY : appel sans pointeur, avant tout chargement de DLL par l'assistant.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok()
}

#[cfg(not(target_os = "windows"))]
fn restreindre_dll_a_system32() -> bool {
    true
}

#[cfg(target_os = "windows")]
fn assistant_systeme() -> i32 {
    match crate::protection_windows::ouvrir_tbs() {
        Ok(t) => executer(&t),
        Err(_) => CODE_ERREUR_TPM,
    }
}

#[cfg(not(target_os = "windows"))]
fn assistant_systeme() -> i32 {
    CODE_PLATEFORME
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compteur_tpm::faux::FauxTpm;
    use crate::compteur_tpm::{EtatIndex, ATTRIBUTS, CC_NV_DEFINE};

    fn args(a: &[&str]) -> Vec<OsString> {
        std::iter::once("pcr-manager.exe").chain(a.iter().copied()).map(OsString::from).collect()
    }

    #[test]
    fn analyser_sans_argument_application() {
        assert_eq!(analyser(args(&[])), Lancement::Application);
    }

    #[test]
    fn analyser_argument_fixe_seul_assistant() {
        assert_eq!(analyser(args(&[ARGUMENT])), Lancement::Assistant);
    }

    #[test]
    fn analyser_argument_fixe_avec_autre_argument_refuse() {
        for a in [
            &[ARGUMENT, "C:\\autre.db"][..],
            &["C:\\autre.db", ARGUMENT],
            &[ARGUMENT, ARGUMENT],
            &[ARGUMENT, "--index=0x01000000"],
            &[ARGUMENT, ""],
        ] {
            assert_eq!(analyser(args(a)), Lancement::Refuse, "{a:?}");
        }
    }

    #[test]
    fn analyser_argument_interne_inconnu_ou_variante_refuse() {
        for a in ["--pcr-creer-compteur-tpm=1", "--pcr-supprimer-compteur-tpm", "--pcr-creer-compteur-tpm ", "--pcr-"] {
            assert_eq!(analyser(args(&[a])), Lancement::Refuse, "{a:?}");
        }
    }

    #[test]
    fn analyser_argument_ordinaire_application() {
        assert_eq!(analyser(args(&["--autre"])), Lancement::Application);
    }

    #[test]
    fn analyser_aucun_programme_application() {
        assert_eq!(analyser(Vec::<OsString>::new()), Lancement::Application);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn analyser_argument_non_unicode_refuse_sans_panique() {
        use std::os::windows::ffi::OsStringExt;
        // « --pcr-» suivi d'une demi-paire UTF-16 isolée.
        let mut w: Vec<u16> = "--pcr-".encode_utf16().collect();
        w.push(0xD800);
        let a = vec![OsString::from("pcr.exe"), OsString::from_wide(&w)];
        assert_eq!(analyser(a), Lancement::Refuse);
    }

    #[test]
    fn point_entree_arguments_refuses_code_sans_rien_faire() {
        assert_eq!(point_entree(args(&[ARGUMENT, "x"])), Some(CODE_ARGUMENTS_REFUSES));
        assert_eq!(point_entree(args(&[])), None);
    }

    #[test]
    fn executer_cree_l_index_avec_nos_attributs() {
        let t = FauxTpm::default();
        assert_eq!(executer(&t), CODE_CREE);
        assert_eq!(t.index.lock()[&INDEX_NV].0, ATTRIBUTS);
        assert_eq!(crate::compteur_tpm::etat(&t, INDEX_NV), Ok(EtatIndex::Conforme));
    }

    #[test]
    fn executer_index_existant_deja_defini() {
        let t = FauxTpm::avec_index();
        assert_eq!(executer(&t), CODE_DEJA_DEFINI);
    }

    #[test]
    fn executer_bloque_par_windows() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x8028_0400));
        assert_eq!(executer(&t), CODE_BLOQUE);
    }

    #[test]
    fn executer_erreur_du_tpm() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x9A2));
        assert_eq!(executer(&t), CODE_ERREUR_TPM);
        assert!(t.index.lock().is_empty());
    }

    #[test]
    fn interpreter_codes() {
        assert_eq!(interpreter(CODE_CREE as u32), Ok(()));
        assert_eq!(interpreter(CODE_DEJA_DEFINI as u32), Ok(()));
        assert!(crate::compteur_tpm::bloque_par_windows(&interpreter(CODE_BLOQUE as u32).unwrap_err()));
        for c in [CODE_ARGUMENTS_REFUSES, CODE_ERREUR_TPM, CODE_PLATEFORME, 1, -1] {
            let e = interpreter(c as u32).unwrap_err();
            assert!(!crate::compteur_tpm::bloque_par_windows(&e), "{c}");
        }
        // Processus tué (STATUS_ACCESS_VIOLATION, etc.) : erreur.
        assert!(interpreter(0xC000_0005).is_err());
    }

    #[test]
    fn emplacement_protege_sous_dossier_de_program_files() {
        let pf = Path::new(r"C:\Program Files");
        assert!(emplacement_protege(Path::new(r"C:\Program Files\PCR Manager\pcr-manager.exe"), pf));
        assert!(emplacement_protege(Path::new(r"c:\PROGRAM FILES\PCR Manager\pcr-manager.exe"), pf));
        assert!(emplacement_protege(Path::new(r"\\?\C:\Program Files\PCR Manager\pcr-manager.exe"), pf));
        assert!(emplacement_protege(Path::new(r"C:\Program Files\PCR Manager\pcr-manager.exe"), Path::new(r"C:\Program Files\")));
    }

    #[test]
    fn emplacement_protege_refuse_les_dossiers_de_l_utilisateur() {
        let pf = Path::new(r"C:\Program Files");
        for exe in [
            r"C:\Users\u\AppData\Local\PCR Manager\pcr-manager.exe",
            r"C:\PCR Manager\pcr-manager.exe",
            r"C:\work\PCR_Manager-target\release\pcr-manager.exe",
            // Préfixe trompeur : « Program Files Evil » n'est pas Program Files.
            r"C:\Program Files Evil\PCR Manager\pcr-manager.exe",
            r"C:\Program FilesX\pcr-manager.exe",
            // Directement dans Program Files (pas de dossier d'application) ou le dossier lui-même.
            r"C:\Program Files\pcr-manager.exe",
            r"C:\Program Files\Editeur\PCR Manager\pcr-manager.exe",
            r"C:\Program Files",
            r"C:\Program Files\",
            // Remontée.
            r"C:\Program Files\..\Users\u\pcr-manager.exe",
            r"C:\Program Files\PCR Manager\..\..\x\pcr-manager.exe",
            r"C:\Program Files\.\pcr-manager.exe",
            r"D:\Program Files\PCR Manager\pcr-manager.exe",
            r"\\serveur\partage\Program Files\PCR Manager\pcr-manager.exe",
        ] {
            assert!(!emplacement_protege(Path::new(exe), pf), "{exe}");
        }
    }

    #[test]
    fn emplacement_protege_chemin_verbatim_unc_refuse() {
        let exe = Path::new(r"\\?\UNC\srv\partage\Program Files\PCR Manager\pcr-manager.exe");
        assert!(!emplacement_protege(exe, Path::new(r"C:\Program Files")));
    }

    #[test]
    fn emplacement_protege_racine_invalide_refusee() {
        let exe = Path::new(r"C:\Program Files\PCR Manager\pcr-manager.exe");
        assert!(!emplacement_protege(exe, Path::new("")));
        assert!(!emplacement_protege(exe, Path::new(r"C:\")));
        assert!(!emplacement_protege(exe, Path::new("C:")));
    }

    #[test]
    fn point_entree_assistant_restreint_les_dll_avant_le_tpm() {
        // Garde de source : la restriction à System32 précède l'assistant, et l'échec n'appelle
        // jamais le TPM.
        let source = include_str!("assistant_compteur.rs");
        assert!(source.contains("Some(if restreindre_dll_a_system32() { assistant_systeme() } else { CODE_DLL })"));
        assert!(source.contains("SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)"));
        let build = include_str!("../build.rs");
        assert!(build.contains("/DELAYLOAD:tbs.dll") && build.contains("delayimp.lib"));
    }

    #[test]
    fn interpreter_code_dll_erreur() {
        assert!(interpreter(CODE_DLL as u32).is_err());
    }

    #[test]
    fn argument_fixe_sans_donnee() {
        // Le seul argument passé à l'assistant élevé est une constante : jamais de chemin, de
        // secret, d'index ou de valeur venant de l'appelant (l'environnement n'est pas lu).
        assert_eq!(ARGUMENT, "--pcr-creer-compteur-tpm");
        assert!(ARGUMENT.is_ascii() && !ARGUMENT.contains(['\\', '/', ':', '=', ' ', '"']));
    }
}
