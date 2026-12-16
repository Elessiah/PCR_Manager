//! Windows Hello et TPM réels (lot W2), derrière `ProtecteurCle`.
//!
//! - TPM : clés RSA 2048 persistantes et non exportables du fournisseur CNG « Microsoft Platform
//!   Crypto Provider » (sans code), chiffrement RSA-OAEP-SHA256 d'une clé AES de 32 octets.
//! - Windows Hello : `KeyCredentialManager` (clé du compte Windows, vérification de
//!   l'utilisateur à chaque signature), attestation demandée à la création.
//!
//! - Compteur d'échecs du code TOTP : compteur monotone du TPM (index NV), commandes TPM 2.0 de
//!   `compteur_tpm.rs` envoyées par TBS (TPM Base Services). Jamais de repli logiciel : sans
//!   compteur, la vérification du code est refusée. Création de l'index par l'assistant élevé
//!   (`assistant_compteur.rs`), lancé avec la confirmation de Windows (invite UAC).
//!
//! Développement seulement (`debug_assertions`) : sans TPM, le fournisseur logiciel CNG
//! (« Microsoft Software Key Storage Provider ») le remplace, pour essayer l'application sur un
//! PC sans TPM. Jamais en version publiée (`FOURNISSEUR_LOGICIEL_AUTORISE`, test de garde).
//!
//! Non vérifiable en CI (ni Hello ni TPM sur les exécuteurs) : contrôlé à la main sur le Dell
//! (liste de contrôle de `docs/plan-migration-windows.md` §5).

use crate::protection_cle::{Attestation, ErreurProtection, ProtecteurCle};
use windows::core::{HSTRING, PCWSTR};
use windows::Security::Credentials::{
    KeyCredentialAttestationStatus, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus,
};
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::Security::Cryptography::{
    NCryptCreatePersistedKey, NCryptDecrypt, NCryptDeleteKey, NCryptEncrypt, NCryptFinalizeKey,
    NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider, NCryptSetProperty,
    BCRYPT_OAEP_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_SHA256_ALGORITHM, CERT_KEY_SPEC,
    MS_KEY_STORAGE_PROVIDER, MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_FLAGS, NCRYPT_HANDLE,
    NCRYPT_KEY_HANDLE, NCRYPT_LENGTH_PROPERTY, NCRYPT_PAD_OAEP_FLAG, NCRYPT_PROV_HANDLE,
    NCRYPT_SILENT_FLAG,
};
use zeroize::Zeroizing;

/// Nom de la clé Windows Hello de l'application (par compte Windows).
const NOM_HELLO: &str = "PCRManager";

/// Le fournisseur logiciel ne remplace le TPM qu'en développement (jamais en version publiée).
pub(crate) const FOURNISSEUR_LOGICIEL_AUTORISE: bool = cfg!(debug_assertions);

/// L'assistant élevé peut être lancé depuis un exécutable hors de Program Files seulement en
/// développement (`tauri dev`, dossier `target`) ; jamais en version publiée (lot W5).
pub(crate) const EMPLACEMENT_LIBRE_AUTORISE: bool = cfg!(debug_assertions);

/// Remet à zéro le contenu d'un tampon WinRT (signature Windows Hello) avant sa libération.
/// Sans accès direct au tampon, rien n'est fait (aucune erreur : la signature est déjà copiée).
fn effacer_tampon(tampon: &windows::Storage::Streams::IBuffer) {
    use windows::core::Interface;
    use windows::Win32::System::WinRT::IBufferByteAccess;
    let (Ok(acces), Ok(n)) = (tampon.cast::<IBufferByteAccess>(), tampon.Length()) else { return };
    // SAFETY : `Buffer` rend l'adresse des `Length()` octets du tampon, vivant tant que
    // `tampon` est référencé (ici, pendant tout l'appel).
    unsafe {
        if let Ok(p) = acces.Buffer()
            && !p.is_null()
        {
            std::ptr::write_bytes(p, 0, n as usize);
        }
    }
}

fn erreur(quoi: &str, e: windows::core::Error) -> ErreurProtection {
    // Code d'erreur seulement : jamais de donnée.
    ErreurProtection(format!("{quoi} (code 0x{:08X})", e.code().0 as u32))
}

struct Fournisseur(NCRYPT_PROV_HANDLE);
impl Drop for Fournisseur {
    fn drop(&mut self) {
        unsafe {
            let _ = NCryptFreeObject(NCRYPT_HANDLE::from(self.0));
        }
    }
}

struct Cle(NCRYPT_KEY_HANDLE);
impl Drop for Cle {
    fn drop(&mut self) {
        unsafe {
            let _ = NCryptFreeObject(NCRYPT_HANDLE::from(self.0));
        }
    }
}

fn ouvrir_fournisseur(nom: PCWSTR) -> Result<Fournisseur, windows::core::Error> {
    let mut h = NCRYPT_PROV_HANDLE::default();
    unsafe { NCryptOpenStorageProvider(&mut h, nom, 0)? };
    Ok(Fournisseur(h))
}

/// Fournisseur des clés : TPM, ou logiciel en développement seulement.
fn fournisseur() -> Result<Fournisseur, ErreurProtection> {
    match ouvrir_fournisseur(MS_PLATFORM_CRYPTO_PROVIDER) {
        Ok(f) => Ok(f),
        Err(e) if FOURNISSEUR_LOGICIEL_AUTORISE => {
            eprintln!("PCR Manager (développement) : TPM indisponible, fournisseur logiciel utilisé");
            ouvrir_fournisseur(MS_KEY_STORAGE_PROVIDER).map_err(|_| erreur("TPM indisponible", e))
        }
        Err(e) => Err(erreur("TPM indisponible", e)),
    }
}

fn ouvrir_cle(f: &Fournisseur, nom: &str) -> Result<Option<Cle>, ErreurProtection> {
    let nom = HSTRING::from(nom);
    let mut k = NCRYPT_KEY_HANDLE::default();
    match unsafe { NCryptOpenKey(f.0, &mut k, &nom, CERT_KEY_SPEC(0), NCRYPT_SILENT_FLAG) } {
        Ok(()) => Ok(Some(Cle(k))),
        Err(e)
            if e.code() == windows::Win32::Foundation::NTE_BAD_KEYSET
                || e.code() == windows::Win32::Foundation::NTE_NOT_FOUND =>
        {
            Ok(None)
        }
        Err(e) => Err(erreur("ouverture de la clé TPM", e)),
    }
}

fn creer_cle(f: &Fournisseur, nom: &str) -> Result<Cle, ErreurProtection> {
    let nom = HSTRING::from(nom);
    let mut k = NCRYPT_KEY_HANDLE::default();
    unsafe {
        NCryptCreatePersistedKey(f.0, &mut k, BCRYPT_RSA_ALGORITHM, &nom, CERT_KEY_SPEC(0), NCRYPT_FLAGS(0))
            .map_err(|e| erreur("création de la clé TPM", e))?;
        let cle = Cle(k);
        // Politique d'export par défaut : aucune (clé non exportable). Jamais modifiée ici.
        NCryptSetProperty(NCRYPT_HANDLE::from(cle.0), NCRYPT_LENGTH_PROPERTY, &2048u32.to_le_bytes(), NCRYPT_FLAGS(0))
            .map_err(|e| erreur("taille de la clé TPM", e))?;
        NCryptFinalizeKey(cle.0, NCRYPT_SILENT_FLAG).map_err(|e| erreur("finalisation de la clé TPM", e))?;
        Ok(cle)
    }
}

fn oaep() -> BCRYPT_OAEP_PADDING_INFO {
    BCRYPT_OAEP_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM, pbLabel: std::ptr::null_mut(), cbLabel: 0 }
}

/// Résultat d'une opération Hello : `Success`, sinon message clair.
fn statut_hello(s: KeyCredentialStatus) -> Result<(), ErreurProtection> {
    let m = match s {
        KeyCredentialStatus::Success => return Ok(()),
        KeyCredentialStatus::UserCanceled => "Windows Hello : opération annulée.",
        KeyCredentialStatus::NotFound => "Windows Hello : la clé de PCR Manager est introuvable (PIN réinitialisé ou compte changé ?).",
        KeyCredentialStatus::UserPrefersPassword => "Windows Hello : l'utilisateur a choisi le mot de passe.",
        KeyCredentialStatus::SecurityDeviceLocked => "Windows Hello : la puce de sécurité est verrouillée (trop d'essais). Réessayez plus tard.",
        _ => "Windows Hello : erreur inconnue.",
    };
    Err(ErreurProtection(m.into()))
}

/// Contexte TBS (TPM 2.0), fermé à la libération.
pub(crate) struct ContexteTbs(*mut core::ffi::c_void);

/// Contexte TBS pour l'assistant élevé du compteur (`assistant_compteur.rs`).
pub(crate) fn ouvrir_tbs() -> Result<ContexteTbs, ErreurProtection> {
    ContexteTbs::ouvrir()
}

/// Attente maximale de l'assistant élevé une fois la confirmation de Windows acceptée (il ne
/// fait que quelques commandes TPM).
const ATTENTE_ASSISTANT_MS: u32 = 120_000;

/// Dossier Program Files de la machine (dossier connu, jamais lu dans l'environnement, que
/// l'utilisateur peut modifier).
fn dossier_program_files() -> Result<std::path::PathBuf, ErreurProtection> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY : la chaîne rendue est copiée puis libérée une seule fois par CoTaskMemFree. En cas
    // d'échec, la crate `windows` ne rend pas le pointeur (en pratique nul) : rien à libérer.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)
            .map_err(|e| erreur("dossier Program Files", e))?;
        let chemin = p.to_string();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        chemin
            .map(std::path::PathBuf::from)
            .map_err(|_| ErreurProtection("dossier Program Files illisible".into()))
    }
}

/// SID des comptes qui peuvent modifier le dossier d'installation sans rien affaiblir : SYSTEM,
/// Administrateurs, TrustedInstaller (tous déjà au-dessus d'une invite UAC).
const SIDS_ADMINISTRATION: [&str; 3] =
    ["S-1-5-18", "S-1-5-32-544", "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"];

/// Droits qui permettent de remplacer un fichier, d'en ajouter un, de renommer ou de changer
/// la sécurité (y compris les droits génériques).
const DROITS_MODIFICATION: u32 = 0x0002 // FILE_WRITE_DATA / FILE_ADD_FILE
    | 0x0004 // FILE_APPEND_DATA / FILE_ADD_SUBDIRECTORY
    | 0x0010 // FILE_WRITE_EA
    | 0x0040 // FILE_DELETE_CHILD
    | 0x0100 // FILE_WRITE_ATTRIBUTES
    | 0x0001_0000 // DELETE
    | 0x0004_0000 // WRITE_DAC
    | 0x0008_0000 // WRITE_OWNER
    | 0x0200_0000 // MAXIMUM_ALLOWED
    | 0x1000_0000 // GENERIC_ALL
    | 0x4000_0000; // GENERIC_WRITE

/// Vrai si seuls SYSTEM, Administrateurs et TrustedInstaller peuvent modifier l'objet :
/// propriétaire parmi eux, DACL présente, aucune entrée d'autorisation qui s'applique à l'objet
/// et donne un droit de modification à un autre SID ; tout type d'entrée autre qu'autorisation
/// simple ou refus (entrée conditionnelle, d'objet…) est refusé (lot W5).
pub(crate) fn securite_reservee_aux_administrateurs(proprietaire: &str, dacl: &crate::fichiers_prives::windows_acl::DaclLue) -> bool {
    const AUTORISATION: u8 = 0;
    const REFUS: u8 = 1;
    const HERITAGE_SEUL: u8 = 0x08;
    if !SIDS_ADMINISTRATION.contains(&proprietaire) || dacl.nulle {
        return false;
    }
    dacl.entrees.iter().all(|e| {
        if e.drapeaux & HERITAGE_SEUL != 0 || e.type_ace == REFUS {
            return true;
        }
        e.type_ace == AUTORISATION && (e.masque & DROITS_MODIFICATION == 0 || SIDS_ADMINISTRATION.contains(&e.sid.as_str()))
    })
}

/// Exécutable installé par l'installeur par machine (lot W5) : directement dans un dossier de
/// Program Files (`emplacement_protege`, un seul niveau : le dossier parent est Program Files
/// lui-même, que personne d'autre ne peut modifier), et ce dossier comme l'exécutable ne sont
/// modifiables que par les administrateurs (un dossier d'éditeur tiers ouvert en écriture aux
/// utilisateurs est refusé). Chemin court 8.3 développé avant la comparaison.
fn emplacement_installe(exe: &std::path::Path) -> Result<bool, ErreurProtection> {
    let exe = chemin_long(exe);
    if !crate::assistant_compteur::emplacement_protege(&exe, &dossier_program_files()?) {
        return Ok(false);
    }
    let Some(dossier) = exe.parent() else { return Ok(false) };
    for objet in [dossier, exe.as_path()] {
        match crate::fichiers_prives::windows_acl::lire_securite(objet) {
            Ok((proprietaire, dacl)) if securite_reservee_aux_administrateurs(&proprietaire, &dacl) => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Chemin long (`GetLongPathNameW`) : `C:\PROGRA~1\...` devient `C:\Program Files\...` ; en cas
/// d'échec, le chemin tel quel (refusé ensuite s'il n'est pas dans Program Files).
fn chemin_long(chemin: &std::path::Path) -> std::path::PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    let large: Vec<u16> = chemin.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    if large[..large.len() - 1].contains(&0) {
        return chemin.to_path_buf();
    }
    let mut tampon = vec![0u16; 1024];
    // SAFETY : `large` est terminé par un zéro ; `tampon` a la taille annoncée.
    let n = unsafe { GetLongPathNameW(PCWSTR(large.as_ptr()), Some(&mut tampon)) } as usize;
    if n == 0 || n >= tampon.len() {
        return chemin.to_path_buf();
    }
    std::path::PathBuf::from(std::ffi::OsString::from_wide(&tampon[..n]))
}

/// Lance l'assistant élevé (`assistant_compteur.rs`) : ce même exécutable avec le seul argument
/// fixe, verbe « runas » (Windows demande la confirmation, ou les identifiants d'un
/// administrateur). Rien d'autre n'est transmis : ni chemin de données, ni secret, ni index ;
/// un processus élevé par « runas » ne reçoit pas l'environnement de l'appelant. Rend le code
/// de sortie de l'assistant ; refus ou annulation : `ERREUR_UAC_REFUSEE`.
fn lancer_assistant_eleve(fenetre: isize) -> Result<u32, ErreurProtection> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let exe = std::env::current_exe().map_err(|e| ErreurProtection(format!("exécutable introuvable ({})", e.kind())))?;
    // Lot W5 : l'invite de Windows n'élève que l'exécutable installé dans Program Files (dossier
    // non modifiable sans élévation : ni exécutable remplacé ni DLL déposée par un programme
    // non élevé). Tout autre emplacement est refusé avant l'invite.
    if !EMPLACEMENT_LIBRE_AUTORISE && !emplacement_installe(&exe)? {
        return Err(ErreurProtection(crate::assistant_compteur::ERREUR_EMPLACEMENT_NON_PROTEGE.into()));
    }
    let fichier = HSTRING::from(exe.as_os_str());
    let verbe = HSTRING::from("runas");
    let parametres = HSTRING::from(crate::assistant_compteur::ARGUMENT);
    // COM initialisé sur ce fil avant ShellExecuteEx (documentation Microsoft : le verbe peut
    // passer par des extensions du shell). Libéré à la fin si l'initialisation a réussi.
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY : un CoUninitialize pour le CoInitializeEx réussi de ce fil.
                unsafe { windows::Win32::System::Com::CoUninitialize() };
            }
        }
    }
    // SAFETY : appel sans pointeur ; S_FALSE (déjà initialisé) compte aussi comme réussi.
    let _com = Com(unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED | windows::Win32::System::Com::COINIT_DISABLE_OLE1DDE,
        )
    }
    .is_ok());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: HWND(fenetre as *mut core::ffi::c_void),
        lpVerb: PCWSTR(verbe.as_ptr()),
        lpFile: PCWSTR(fichier.as_ptr()),
        lpParameters: PCWSTR(parametres.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY : `info` et les chaînes qu'il désigne vivent pendant l'appel.
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            return Err(ErreurProtection(crate::assistant_compteur::ERREUR_UAC_REFUSEE.into()));
        }
        return Err(erreur("lancement de l'assistant du compteur", e));
    }
    let processus = info.hProcess;
    if processus.is_invalid() {
        return Err(ErreurProtection("assistant du compteur sans processus".into()));
    }
    // SAFETY : `processus` est le handle rendu par ShellExecuteExW, fermé une seule fois ici.
    unsafe {
        let attente = WaitForSingleObject(processus, ATTENTE_ASSISTANT_MS);
        let mut code = 0u32;
        let lu = attente == WAIT_OBJECT_0 && GetExitCodeProcess(processus, &mut code).is_ok();
        let _ = CloseHandle(processus);
        if !lu {
            return Err(ErreurProtection("assistant du compteur sans réponse".into()));
        }
        Ok(code)
    }
}

impl ContexteTbs {
    fn ouvrir() -> Result<Self, ErreurProtection> {
        use windows::Win32::System::TpmBaseServices::{
            Tbsi_Context_Create, TBS_CONTEXT_PARAMS, TBS_CONTEXT_PARAMS2, TBS_CONTEXT_PARAMS2_0,
            TBS_CONTEXT_VERSION_TWO, TBS_SUCCESS,
        };
        // includeTpm20 (bit 2) : TPM 2.0 seulement.
        let params = TBS_CONTEXT_PARAMS2 { version: TBS_CONTEXT_VERSION_TWO, Anonymous: TBS_CONTEXT_PARAMS2_0 { asUINT32: 1 << 2 } };
        let mut h: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY : `params` vit pendant l'appel ; TBS lit une structure de version 2.
        let rc = unsafe { Tbsi_Context_Create(&params as *const TBS_CONTEXT_PARAMS2 as *const TBS_CONTEXT_PARAMS, &mut h) };
        if rc != TBS_SUCCESS || h.is_null() {
            return Err(ErreurProtection(format!("TPM indisponible pour le compteur (code 0x{rc:08X})")));
        }
        Ok(Self(h))
    }
}

impl Drop for ContexteTbs {
    fn drop(&mut self) {
        // SAFETY : contexte ouvert par `Tbsi_Context_Create`, fermé une seule fois.
        unsafe {
            let _ = windows::Win32::System::TpmBaseServices::Tbsip_Context_Close(self.0);
        }
    }
}

impl crate::compteur_tpm::TransportTpm for ContexteTbs {
    fn envoyer(&self, commande: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
        use windows::Win32::System::TpmBaseServices::{
            Tbsip_Submit_Command, TBS_COMMAND_LOCALITY_ZERO, TBS_COMMAND_PRIORITY_NORMAL, TBS_SUCCESS,
        };
        let mut reponse = vec![0u8; 4096];
        let mut n = reponse.len() as u32;
        // SAFETY : tampon de `n` octets, TBS écrit au plus `n` octets et rend la taille écrite.
        let rc = unsafe {
            Tbsip_Submit_Command(self.0, TBS_COMMAND_LOCALITY_ZERO, TBS_COMMAND_PRIORITY_NORMAL, commande, reponse.as_mut_ptr(), &mut n)
        };
        if rc != TBS_SUCCESS {
            return Err(ErreurProtection(format!("commande TPM refusée par Windows (code 0x{rc:08X})")));
        }
        reponse.truncate((n as usize).min(4096));
        Ok(reponse)
    }
}

pub struct ProtecteurWindows;

impl ProtecteurCle for ProtecteurWindows {
    fn tpm_disponible(&self) -> bool {
        fournisseur().is_ok()
    }

    fn tpm_chiffrer(&self, nom: &str, clair: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
        let f = fournisseur()?;
        let cle = match ouvrir_cle(&f, nom)? {
            Some(c) => c,
            None => creer_cle(&f, nom)?,
        };
        let pad = oaep();
        let mut taille = 0u32;
        unsafe {
            NCryptEncrypt(cle.0, Some(clair), Some(&pad as *const _ as *const _), None, &mut taille, NCRYPT_PAD_OAEP_FLAG)
                .map_err(|e| erreur("chiffrement TPM", e))?;
            let mut sortie = vec![0u8; taille as usize];
            NCryptEncrypt(cle.0, Some(clair), Some(&pad as *const _ as *const _), Some(&mut sortie), &mut taille, NCRYPT_PAD_OAEP_FLAG)
                .map_err(|e| erreur("chiffrement TPM", e))?;
            sortie.truncate(taille as usize);
            Ok(sortie)
        }
    }

    fn tpm_dechiffrer(&self, nom: &str, chiffre: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
        let f = fournisseur()?;
        let cle = ouvrir_cle(&f, nom)?.ok_or_else(|| ErreurProtection("clé TPM introuvable".into()))?;
        let pad = oaep();
        let mut taille = 0u32;
        unsafe {
            NCryptDecrypt(cle.0, Some(chiffre), Some(&pad as *const _ as *const _), None, &mut taille, NCRYPT_PAD_OAEP_FLAG)
                .map_err(|e| erreur("déchiffrement TPM", e))?;
            let mut sortie = Zeroizing::new(vec![0u8; taille as usize]);
            NCryptDecrypt(cle.0, Some(chiffre), Some(&pad as *const _ as *const _), Some(&mut sortie), &mut taille, NCRYPT_PAD_OAEP_FLAG)
                .map_err(|e| erreur("déchiffrement TPM", e))?;
            sortie.truncate(taille as usize);
            Ok(sortie)
        }
    }

    fn tpm_supprimer(&self, nom: &str) -> Result<(), ErreurProtection> {
        let f = match fournisseur() {
            Ok(f) => f,
            // Aucun TPM : aucune clé à supprimer.
            Err(_) => return Ok(()),
        };
        if let Some(cle) = ouvrir_cle(&f, nom)? {
            // `NCryptDeleteKey` libère aussi la poignée.
            let h = cle.0;
            std::mem::forget(cle);
            unsafe { NCryptDeleteKey(h, NCRYPT_SILENT_FLAG.0) }.map_err(|e| erreur("suppression de la clé TPM", e))?;
        }
        Ok(())
    }

    fn hello_disponible(&self) -> bool {
        KeyCredentialManager::IsSupportedAsync().and_then(|op| op.join()).unwrap_or(false)
    }

    fn hello_creer(&self) -> Result<Attestation, ErreurProtection> {
        let r = KeyCredentialManager::RequestCreateAsync(
            &HSTRING::from(NOM_HELLO),
            KeyCredentialCreationOption::ReplaceExisting,
        )
        .and_then(|op| op.join())
        .map_err(|e| erreur("Windows Hello", e))?;
        statut_hello(r.Status().map_err(|e| erreur("Windows Hello", e))?)?;
        let cred = r.Credential().map_err(|e| erreur("Windows Hello", e))?;
        let att = cred.GetAttestationAsync().and_then(|op| op.join()).and_then(|a| a.Status());
        Ok(match att {
            Ok(KeyCredentialAttestationStatus::Success) => Attestation::Materielle,
            Ok(KeyCredentialAttestationStatus::NotSupported) => Attestation::Logicielle,
            _ => Attestation::Inconnue,
        })
    }

    fn hello_signer(&self, defi: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
        let r = KeyCredentialManager::OpenAsync(&HSTRING::from(NOM_HELLO))
            .and_then(|op| op.join())
            .map_err(|e| erreur("Windows Hello", e))?;
        statut_hello(r.Status().map_err(|e| erreur("Windows Hello", e))?)?;
        let cred = r.Credential().map_err(|e| erreur("Windows Hello", e))?;
        let tampon = CryptographicBuffer::CreateFromByteArray(defi).map_err(|e| erreur("Windows Hello", e))?;
        let s = cred
            .RequestSignAsync(&tampon)
            .and_then(|op| op.join())
            .map_err(|e| erreur("Windows Hello", e))?;
        statut_hello(s.Status().map_err(|e| erreur("Windows Hello", e))?)?;
        let sig = s.Result().map_err(|e| erreur("Windows Hello", e))?;
        let mut octets = windows::core::Array::<u8>::new();
        let copie = CryptographicBuffer::CopyToByteArray(&sig, &mut octets).map_err(|e| erreur("Windows Hello", e));
        let resultat = copie.map(|()| Zeroizing::new(octets.to_vec()));
        // La signature dérive la KEK : effacée du tableau WinRT et du tampon de Windows.
        zeroize::Zeroize::zeroize(&mut octets[..]);
        effacer_tampon(&sig);
        resultat
    }

    fn hello_supprimer(&self) -> Result<(), ErreurProtection> {
        match KeyCredentialManager::DeleteAsync(&HSTRING::from(NOM_HELLO)).and_then(|op| op.join()) {
            Ok(()) => Ok(()),
            // Clé absente (ou Hello non configuré) : rien à supprimer.
            Err(e) if e.code() == windows::Win32::Foundation::NTE_NOT_FOUND
                || e.code() == windows::Win32::Foundation::E_INVALIDARG => Ok(()),
            Err(e) if !self.hello_disponible() => {
                let _ = e;
                Ok(())
            }
            Err(e) => Err(erreur("suppression de la clé Windows Hello", e)),
        }
    }

    fn compteur_lire(&self) -> Result<Option<u64>, ErreurProtection> {
        crate::compteur_tpm::lire(&ContexteTbs::ouvrir()?, crate::compteur_tpm::INDEX_NV)
    }

    fn compteur_augmenter(&self) -> Result<u64, ErreurProtection> {
        crate::compteur_tpm::augmenter(&ContexteTbs::ouvrir()?, crate::compteur_tpm::INDEX_NV)
    }

    fn compteur_etat(&self) -> Result<crate::compteur_tpm::EtatIndex, ErreurProtection> {
        crate::compteur_tpm::etat(&ContexteTbs::ouvrir()?, crate::compteur_tpm::INDEX_NV)
    }

    fn compteur_creer(&self, fenetre: isize) -> Result<(), ErreurProtection> {
        crate::assistant_compteur::interpreter(lancer_assistant_eleve(fenetre)?)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fournisseur_logiciel_jamais_en_version_publiee() {
        // Garde : le repli logiciel dépend de `debug_assertions` seulement (absent en release).
        assert_eq!(super::FOURNISSEUR_LOGICIEL_AUTORISE, cfg!(debug_assertions));
        let source = include_str!("protection_windows.rs");
        assert!(source.contains("FOURNISSEUR_LOGICIEL_AUTORISE: bool = cfg!(debug_assertions);"));
        assert_eq!(source.matches("MS_KEY_STORAGE_PROVIDER").count(), 3, "un seul usage, gardé");
    }

    #[test]
    fn emplacement_libre_jamais_en_version_publiee() {
        // Garde (lot W5) : hors de Program Files, l'invite de Windows n'est permise qu'en
        // développement, et le contrôle précède ShellExecuteExW.
        assert_eq!(super::EMPLACEMENT_LIBRE_AUTORISE, cfg!(debug_assertions));
        let source = include_str!("protection_windows.rs");
        assert!(source.contains("EMPLACEMENT_LIBRE_AUTORISE: bool = cfg!(debug_assertions);"));
        let lancer = &source[source.find("fn lancer_assistant_eleve").unwrap()..];
        let controle = lancer.find("!emplacement_installe(&exe)?").unwrap();
        let shell = lancer.find("ShellExecuteExW(&mut info)").unwrap();
        assert!(controle < shell);
    }

    use crate::fichiers_prives::windows_acl::{DaclLue, EntreeAce};

    const ADMINS: &str = "S-1-5-32-544";
    const UTILISATEURS: &str = "S-1-5-32-545";
    const LECTURE_EXECUTION: u32 = 0x0012_00A9;
    const MODIFICATION: u32 = 0x0013_01BF;

    fn ace(type_ace: u8, drapeaux: u8, masque: u32, sid: &str) -> EntreeAce {
        EntreeAce { type_ace, drapeaux, masque, sid: sid.to_string() }
    }

    fn dacl(entrees: Vec<EntreeAce>) -> DaclLue {
        DaclLue { nulle: false, protegee: false, entrees }
    }

    #[test]
    fn securite_reservee_dossier_comme_program_files_accepte() {
        let d = dacl(vec![
            ace(0, 0x10, 0x001F_01FF, super::SIDS_ADMINISTRATION[2]),
            ace(0, 0x10, 0x001F_01FF, "S-1-5-18"),
            ace(0, 0x10, 0x001F_01FF, ADMINS),
            ace(0, 0x10, LECTURE_EXECUTION, UTILISATEURS),
            // CREATOR OWNER en héritage seul : ne s'applique pas au dossier lui-même.
            ace(0, 0x1B, 0x1000_0000, "S-1-3-0"),
        ]);
        assert!(super::securite_reservee_aux_administrateurs(ADMINS, &d));
        assert!(super::securite_reservee_aux_administrateurs(super::SIDS_ADMINISTRATION[2], &d));
    }

    #[test]
    fn securite_reservee_utilisateurs_en_modification_refuse() {
        let d = dacl(vec![ace(0, 0x10, 0x001F_01FF, ADMINS), ace(0, 0x10, MODIFICATION, UTILISATEURS)]);
        assert!(!super::securite_reservee_aux_administrateurs(ADMINS, &d));
    }

    #[test]
    fn securite_reservee_chaque_droit_de_modification_refuse() {
        for droit in [0x2, 0x4, 0x10, 0x40, 0x100, 0x1_0000, 0x4_0000, 0x8_0000, 0x200_0000, 0x1000_0000, 0x4000_0000] {
            let d = dacl(vec![ace(0, 0, LECTURE_EXECUTION | droit, UTILISATEURS)]);
            assert!(!super::securite_reservee_aux_administrateurs(ADMINS, &d), "{droit:#x}");
        }
    }

    #[test]
    fn securite_reservee_proprietaire_utilisateur_refuse() {
        let d = dacl(vec![ace(0, 0, 0x001F_01FF, ADMINS)]);
        assert!(!super::securite_reservee_aux_administrateurs("S-1-5-21-1-2-3-1001", &d));
    }

    #[test]
    fn securite_reservee_dacl_nulle_refuse() {
        let d = DaclLue { nulle: true, protegee: false, entrees: Vec::new() };
        assert!(!super::securite_reservee_aux_administrateurs(ADMINS, &d));
    }

    #[test]
    fn securite_reservee_entree_d_un_autre_type_refuse() {
        // Entrée d'autorisation conditionnelle (ACCESS_ALLOWED_CALLBACK_ACE_TYPE = 9).
        let d = dacl(vec![ace(9, 0, LECTURE_EXECUTION, UTILISATEURS)]);
        assert!(!super::securite_reservee_aux_administrateurs(ADMINS, &d));
    }

    #[test]
    fn securite_reservee_refus_ignore() {
        let d = dacl(vec![ace(1, 0, MODIFICATION, UTILISATEURS), ace(0, 0, LECTURE_EXECUTION, UTILISATEURS)]);
        assert!(super::securite_reservee_aux_administrateurs(ADMINS, &d));
    }

    #[test]
    fn securite_reservee_vrai_dossier_program_files_accepte() {
        // Le vrai dossier Program Files de ce poste (lecture seule de sa sécurité).
        let pf = super::dossier_program_files().unwrap();
        let (proprietaire, d) = crate::fichiers_prives::windows_acl::lire_securite(&pf).unwrap();
        assert!(super::securite_reservee_aux_administrateurs(&proprietaire, &d));
    }

    #[test]
    fn emplacement_installe_dossier_de_l_utilisateur_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("PCR Manager").join("pcr-manager.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(super::emplacement_installe(&exe), Ok(false));
    }

    #[test]
    fn chemin_long_developpe_un_chemin_court() {
        let dir = tempfile::tempdir().unwrap();
        let long = dir.path().join("Dossier au nom long").join("pcr-manager-long.exe");
        std::fs::create_dir_all(long.parent().unwrap()).unwrap();
        std::fs::write(&long, b"").unwrap();
        // Absent : rendu tel quel.
        let absent = dir.path().join("absent").join("x.exe");
        assert_eq!(super::chemin_long(&absent), absent);
        // Existant : même fichier, rendu en forme longue (identique si déjà long).
        assert_eq!(super::chemin_long(&long).file_name(), long.file_name());
    }

    #[test]
    fn dossier_program_files_connu() {
        let pf = super::dossier_program_files().unwrap();
        assert!(pf.is_absolute());
        assert!(pf.is_dir());
        assert!(crate::assistant_compteur::emplacement_protege(&pf.join("PCR Manager").join("pcr-manager.exe"), &pf));
    }
}
