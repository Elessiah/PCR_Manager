//! Fichiers et dossiers privés de l'application, selon la plateforme (lot W1).
//!
//! - **Windows** : DACL **protégée** (sans héritage du dossier parent) donnant le contrôle total
//!   au seul utilisateur courant et à `SYSTEM` (sauvegarde, BitLocker, antivirus), sans le groupe
//!   Administrateurs. Posée au démarrage sur le dossier de l'application (`%LOCALAPPDATA%\PCRManager`)
//!   et sur `documents/` (héritée par leur contenu), et posée **à la création** (aucun instant
//!   où le fichier aurait les droits hérités) sur chaque fichier sensible, temporaire ou « en
//!   cours ». Un lien symbolique ou une jonction au **dernier** nom du chemin n'est jamais
//!   suivi : ouverture avec `FILE_FLAG_OPEN_REPARSE_POINT` puis refus si l'objet ouvert en est
//!   un (comme `O_NOFOLLOW`). Les dossiers parents sont vérifiés par les appelants avant
//!   l'ouverture (`symlink_metadata`), sans garantie contre un échange entre la vérification et
//!   l'ouverture : limite acceptée, documentée dans `docs/security.md`.
//! - **Unix** : fichiers créés en 0600, dossiers en 0700, `O_NOFOLLOW` sur macOS (comme avant).
//!
//! Aucun chemin ni aucune donnée n'est journalisé : seulement la nature de l'erreur.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Crée un fichier **neuf** (`create_new` : jamais un fichier ni un lien existant), ouvert en
/// lecture et écriture, lisible par le seul utilisateur (Windows : DACL protégée utilisateur +
/// SYSTEM posée à la création ; Unix : 0600).
pub(crate) fn creer_fichier_prive(chemin: &Path) -> io::Result<File> {
    #[cfg(target_os = "windows")]
    {
        windows_acl::creer_fichier_prive(chemin)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(chemin)
    }
}

/// Écrit `octets` dans un fichier privé neuf (`creer_fichier_prive`), rendu durable
/// (`sync_all` : `FlushFileBuffers` sous Windows, `F_FULLFSYNC` sous macOS). En cas d'échec
/// après la création, le fichier partiel est supprimé.
pub(crate) fn ecrire_fichier_prive(chemin: &Path, octets: &[u8]) -> io::Result<()> {
    let mut f = creer_fichier_prive(chemin)?;
    let resultat = f.write_all(octets).and_then(|_| f.sync_all());
    drop(f);
    if resultat.is_err() {
        let _ = std::fs::remove_file(chemin);
    }
    resultat
}

/// Ouvre un fichier existant avec `options` sans jamais suivre de lien : Windows
/// (`FILE_FLAG_OPEN_REPARSE_POINT`, puis refus d'un point d'analyse), macOS (`O_NOFOLLOW`).
/// Ailleurs (Linux, CI seulement), la vérification préalable de l'appelant s'applique seule.
pub(crate) fn ouvrir_sans_lien(options: &mut OpenOptions, chemin: &Path) -> io::Result<File> {
    #[cfg(target_os = "windows")]
    {
        windows_acl::ouvrir_sans_lien_avec(options, chemin, 0)
    }
    #[cfg(target_os = "macos")]
    {
        std::os::unix::fs::OpenOptionsExt::custom_flags(options, libc::O_NOFOLLOW);
        options.open(chemin)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        options.open(chemin)
    }
}

/// Renomme `source` en `dest` (remplacé s'il existe) et rend le renommage durable sous Windows
/// (`MoveFileExW` avec `MOVEFILE_WRITE_THROUGH` : rendu seulement une fois le renommage écrit
/// sur le disque). Unix : `rename`, l'appelant synchronise le dossier parent.
pub(crate) fn renommer_durable(source: &Path, dest: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows_acl::renommer_durable(source, dest)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::rename(source, dest)
    }
}

/// Rend `dossier` (existant) privé : Windows, DACL protégée utilisateur + SYSTEM héritée par son
/// contenu (rien n'est modifié si elle est déjà en place) ; Unix, 0700. Windows : la DACL du
/// dossier est posée d'un bloc, puis le système la propage au contenu ; si cette propagation
/// échoue sur un fichier (verrouillé, entrée de refus), elle est reprise à l'appel suivant (un
/// fichier direct qui hérite encore d'un autre compte relance la pose).
/// Un dossier qui est un lien ou une jonction est refusé (jamais protégé à travers le lien).
pub(crate) fn proteger_dossier(dossier: &Path) -> io::Result<()> {
    proteger_dossier_avec(dossier, true)
}

/// `proteger_dossier` ; `reprendre` : reprise de la propagation sur le contenu direct (au
/// démarrage seulement : chaque écriture ouvrirait sinon tous les fichiers du dossier).
fn proteger_dossier_avec(dossier: &Path, reprendre: bool) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows_acl::proteger_dossier(dossier, reprendre)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::symlink_metadata(dossier)?.file_type().is_symlink() {
            return Err(io::Error::other("dossier remplacé par un lien"));
        }
        std::fs::set_permissions(dossier, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        let _ = (dossier, reprendre);
        Ok(())
    }
}

/// `proteger_dossier` sans reprise du contenu (avant une écriture), dont l'échec est seulement
/// journalisé (sans chemin) : l'application continue avec les droits existants, jamais modifiés
/// à moitié (décision utilisateur W1-Q2 ; limite écrite dans `docs/security.md`).
pub(crate) fn proteger_dossier_ou_journaliser(dossier: &Path, quoi: &str) {
    let _garde = PROTECTION.lock();
    journaliser_echec(proteger_dossier_avec(dossier, false), quoi);
}

fn journaliser_echec(resultat: io::Result<()>, quoi: &str) {
    if let Err(e) = resultat {
        eprintln!("[acl] protection du dossier {quoi} impossible : {:?} (code {:?})", e.kind(), e.raw_os_error());
    }
}

/// Tenu pendant toute protection d'un dossier : Windows y garde le dossier ouvert sans partage de
/// suppression (ni renommé ni supprimé), parfois longtemps au démarrage (propagation, reprise).
static PROTECTION: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Attend la fin d'une protection de dossier en cours (thread du démarrage) et l'empêche d'en
/// commencer une tant que le garde vit : une réinitialisation peut alors supprimer les dossiers
/// sans échouer sur un dossier encore ouvert.
pub(crate) fn sans_protection_en_cours() -> parking_lot::MutexGuard<'static, ()> {
    PROTECTION.lock()
}

/// Démarrage : crée le dossier de l'application s'il manque et le rend privé, ainsi que
/// `documents/` s'il existe. Dossier inconnu : rien (jamais le dossier courant).
pub(crate) fn proteger_au_demarrage(base: Option<&Path>) {
    let Some(base) = base else { return };
    let _garde = PROTECTION.lock();
    if std::fs::create_dir_all(base).is_err() {
        eprintln!("[acl] dossier de l'application impossible à créer");
        return;
    }
    journaliser_echec(proteger_dossier(base), "de l'application");
    let documents = base.join("documents");
    if std::fs::symlink_metadata(&documents).is_ok_and(|m| m.is_dir()) {
        journaliser_echec(proteger_dossier(&documents), "des documents");
    }
}

#[cfg(target_os = "windows")]
pub(crate) mod windows_acl {
    //! DACL privées et refus des points d'analyse (API Win32, crate `windows`).

    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
    use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo};
    use windows::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_FLAGS, ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, AclSizeInformation,
        AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE, CreateWellKnownSid, DACL_SECURITY_INFORMATION, GetAce,
        GetAclInformation, GetLengthSid, GetSecurityDescriptorControl, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR,
        UNPROTECTED_DACL_SECURITY_INFORMATION,
        PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE,
        SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser, WinLocalSystemSid,
    };
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, READ_CONTROL,
        WRITE_DAC,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PCWSTR;

    /// `ACCESS_ALLOWED_ACE_TYPE` (winnt.h).
    const ACE_AUTORISATION: u8 = 0;
    /// `SECURITY_DESCRIPTOR_REVISION` (winnt.h).
    const REVISION_DESCRIPTEUR: u32 = 1;
    /// Héritage par les fichiers et sous-dossiers (dossiers seulement).
    const HERITAGE: u8 = (OBJECT_INHERIT_ACE.0 | CONTAINER_INHERIT_ACE.0) as u8;
    /// `INHERITED_ACE` : entrée reçue du dossier parent.
    const ACE_HERITEE: u8 = 0x10;

    /// Erreur Win32 de la crate `windows` en `io::Error` (code d'origine gardé : `ErrorKind`
    /// correct, par exemple `AlreadyExists` ou `PermissionDenied`).
    fn erreur_io(e: windows::core::Error) -> io::Error {
        let hr = e.code().0 as u32;
        if hr & 0xFFFF_0000 == 0x8007_0000 {
            io::Error::from_raw_os_error((hr & 0xFFFF) as i32)
        } else {
            io::Error::other(format!("HRESULT {hr:#010x}"))
        }
    }

    fn erreur_win32(code: WIN32_ERROR) -> io::Result<()> {
        if code.0 == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code.0 as i32)) }
    }

    /// Chemin en UTF-16 terminé par un zéro (un zéro intérieur tronquerait le chemin : refusé).
    fn chemin_large(chemin: &Path) -> io::Result<Vec<u16>> {
        let mut large: Vec<u16> = chemin.as_os_str().encode_wide().collect();
        if large.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "chemin invalide"));
        }
        large.push(0);
        Ok(large)
    }

    /// SID copié dans un tampon aligné sur 4 octets.
    struct Sid {
        mots: Vec<u32>,
        longueur: u32,
    }

    impl Sid {
        fn depuis(psid: PSID) -> Sid {
            // SAFETY: `psid` est un SID valide (rendu par le système), lu sur sa longueur exacte.
            unsafe {
                let longueur = GetLengthSid(psid);
                let mut mots = vec![0u32; (longueur as usize).div_ceil(4)];
                std::ptr::copy_nonoverlapping(psid.0 as *const u8, mots.as_mut_ptr() as *mut u8, longueur as usize);
                Sid { mots, longueur }
            }
        }

        fn psid(&self) -> PSID {
            PSID(self.mots.as_ptr() as *mut c_void)
        }

        fn texte(&self) -> io::Result<String> {
            sid_en_texte(self.psid())
        }
    }

    fn sid_en_texte(psid: PSID) -> io::Result<String> {
        let mut texte = windows::core::PWSTR::null();
        // SAFETY: `psid` valide ; la chaîne allouée par le système est libérée par `LocalFree`.
        unsafe {
            ConvertSidToStringSidW(psid, &mut texte).map_err(erreur_io)?;
            let resultat = texte.to_string().map_err(|_| io::Error::other("SID illisible"));
            let _ = LocalFree(Some(HLOCAL(texte.0 as *mut c_void)));
            resultat
        }
    }

    /// Poignée fermée à la sortie de portée.
    struct Poignee(HANDLE);

    impl Drop for Poignee {
        fn drop(&mut self) {
            // SAFETY: poignée ouverte par ce module et fermée une seule fois.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// SID de l'utilisateur du processus (jeton du processus, `TokenUser`).
    fn sid_utilisateur() -> io::Result<Sid> {
        // SAFETY: appels Win32 avec des tampons dimensionnés par le système ; jeton fermé par `Poignee`.
        unsafe {
            let mut jeton = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut jeton).map_err(erreur_io)?;
            let jeton = Poignee(jeton);
            let mut taille = 0u32;
            let _ = GetTokenInformation(jeton.0, TokenUser, None, 0, &mut taille);
            if taille == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut tampon = vec![0u64; (taille as usize).div_ceil(8)];
            GetTokenInformation(jeton.0, TokenUser, Some(tampon.as_mut_ptr() as *mut c_void), taille, &mut taille)
                .map_err(erreur_io)?;
            let utilisateur = &*(tampon.as_ptr() as *const TOKEN_USER);
            Ok(Sid::depuis(utilisateur.User.Sid))
        }
    }

    /// SID du compte `SYSTEM` (S-1-5-18).
    fn sid_systeme() -> io::Result<Sid> {
        let mut mots = vec![0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
        let mut taille = SECURITY_MAX_SID_SIZE;
        // SAFETY: tampon de `SECURITY_MAX_SID_SIZE` octets, taille passée au système.
        unsafe {
            CreateWellKnownSid(WinLocalSystemSid, None, Some(PSID(mots.as_mut_ptr() as *mut c_void)), &mut taille)
                .map_err(erreur_io)?;
        }
        Ok(Sid { mots, longueur: taille })
    }

    /// DACL privée : contrôle total à l'utilisateur et à SYSTEM, héritée par le contenu si
    /// `heritable` (dossiers). Tampon aligné sur 4 octets, comme l'exige une `ACL`.
    struct Dacl {
        tampon: Vec<u32>,
    }

    impl Dacl {
        fn privee(heritable: bool) -> io::Result<Dacl> {
            Dacl::pour(&[&sid_utilisateur()?, &sid_systeme()?], heritable)
        }

        /// Contrôle total pour chacun des `sids`, dans cet ordre.
        fn pour(sids: &[&Sid], heritable: bool) -> io::Result<Dacl> {
            Dacl::avec_drapeaux(sids, if heritable { HERITAGE as u32 } else { 0 })
        }

        /// Contrôle total pour chacun des `sids`, entrées avec les drapeaux `drapeaux`.
        fn avec_drapeaux(sids: &[&Sid], drapeaux: u32) -> io::Result<Dacl> {
            let taille_ace =
                |sid: &Sid| std::mem::size_of::<ACCESS_ALLOWED_ACE>() - std::mem::size_of::<u32>() + sid.longueur as usize;
            let taille = std::mem::size_of::<ACL>() + sids.iter().map(|s| taille_ace(s)).sum::<usize>();
            let mut tampon = vec![0u32; taille.div_ceil(4)];
            let drapeaux = ACE_FLAGS(drapeaux);
            let acl = tampon.as_mut_ptr() as *mut ACL;
            // SAFETY: `acl` pointe sur un tampon aligné de `tampon.len() * 4` octets, assez grand
            // pour l'en-tête et toutes les entrées.
            unsafe {
                InitializeAcl(acl, (tampon.len() * 4) as u32, ACL_REVISION).map_err(erreur_io)?;
                for sid in sids {
                    AddAccessAllowedAceEx(acl, ACL_REVISION, drapeaux, FILE_ALL_ACCESS.0, sid.psid()).map_err(erreur_io)?;
                }
            }
            Ok(Dacl { tampon })
        }

        fn ptr(&self) -> *const ACL {
            self.tampon.as_ptr() as *const ACL
        }
    }

    /// Entrée lue d'une DACL (tests et vérification avant pose).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct EntreeAce {
        pub(crate) type_ace: u8,
        pub(crate) drapeaux: u8,
        pub(crate) masque: u32,
        /// SID au format texte (`S-1-5-18`…) ; vide pour une entrée d'un autre type.
        pub(crate) sid: String,
    }

    /// DACL relue sur le disque.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct DaclLue {
        /// DACL absente (« NULL DACL » : tout le monde a tous les droits).
        pub(crate) nulle: bool,
        /// Héritage du parent coupé (`SE_DACL_PROTECTED`).
        pub(crate) protegee: bool,
        pub(crate) entrees: Vec<EntreeAce>,
    }

    impl DaclLue {
        /// Exactement la DACL privée attendue : protégée, deux entrées d'autorisation (utilisateur
        /// puis SYSTEM), contrôle total, héritage selon `heritable`, aucune entrée héritée.
        pub(crate) fn est_privee(&self, heritable: bool) -> io::Result<bool> {
            let utilisateur = sid_utilisateur()?.texte()?;
            let systeme = sid_systeme()?.texte()?;
            let drapeaux = if heritable { HERITAGE } else { 0 };
            let attendu =
                |sid: &str| EntreeAce { type_ace: ACE_AUTORISATION, drapeaux, masque: FILE_ALL_ACCESS.0, sid: sid.to_string() };
            Ok(!self.nulle && self.protegee && self.entrees == vec![attendu(&utilisateur), attendu(&systeme)])
        }
    }

    /// Ouvre `chemin` (fichier ou dossier) pour lire et, si `ecriture_dacl`, modifier sa DACL,
    /// sans suivre de point d'analyse ; refuse un point d'analyse.
    fn ouvrir_securite(chemin: &Path, ecriture_dacl: bool) -> io::Result<File> {
        let mut options = OpenOptions::new();
        let acces = READ_CONTROL.0 | if ecriture_dacl { WRITE_DAC.0 } else { 0 };
        options.access_mode(acces);
        ouvrir_sans_lien_avec(&mut options, chemin, FILE_FLAG_BACKUP_SEMANTICS.0)
    }

    /// `ouvrir_securite` en écriture de DACL, partagé sans `FILE_SHARE_DELETE` (dossier ni
    /// renommé ni supprimé tant que la poignée vit).
    fn ouvrir_securite_verrouille(chemin: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        // `FILE_LIST_DIRECTORY` : sans accès aux données, le système n'applique pas le mode de
        // partage (une poignée READ_CONTROL / WRITE_DAC seule n'empêche pas un renommage).
        const FILE_LIST_DIRECTORY: u32 = 0x0001;
        options.access_mode(FILE_LIST_DIRECTORY | READ_CONTROL.0 | WRITE_DAC.0);
        options.share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0);
        ouvrir_sans_lien_avec(&mut options, chemin, FILE_FLAG_BACKUP_SEMANTICS.0)
    }

    #[cfg(test)]
    pub(crate) fn ouvrir_securite_verrouille_pour_test(chemin: &Path) -> io::Result<File> {
        ouvrir_securite_verrouille(chemin)
    }

    /// `ouvrir_sans_lien` avec des drapeaux d'ouverture supplémentaires
    /// (`FILE_FLAG_BACKUP_SEMANTICS` pour un dossier).
    ///
    /// Seuls les liens et jonctions (étiquettes « substitut de nom » : lien symbolique, point de
    /// montage) sont refusés. Un autre point d'analyse (fichier dédupliqué, compressé par WOF,
    /// espace réservé d'un fournisseur de fichiers) est rouvert normalement, puis accepté s'il
    /// s'agit bien du même fichier (volume et index) : un lien posé entre les deux ouvertures
    /// mènerait ailleurs et serait refusé.
    pub(crate) fn ouvrir_sans_lien_avec(options: &mut OpenOptions, chemin: &Path, drapeaux: u32) -> io::Result<File> {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | drapeaux);
        let f = options.open(chemin)?;
        if f.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
            return Ok(f);
        }
        if etiquette_est_un_lien(etiquette_point_analyse(&f)?) {
            return Err(refus_lien());
        }
        options.custom_flags(drapeaux);
        let suivi = options.open(chemin)?;
        if identite(&suivi)? != identite(&f)? {
            return Err(refus_lien());
        }
        Ok(suivi)
    }

    fn refus_lien() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidInput, "lien ou jonction refusé")
    }

    /// Bit « substitut de nom » d'une étiquette de point d'analyse (`IsReparseTagNameSurrogate`) :
    /// présent sur les liens symboliques et les jonctions, qui désignent un autre emplacement.
    pub(crate) fn etiquette_est_un_lien(etiquette: u32) -> bool {
        etiquette & 0x2000_0000 != 0
    }

    fn etiquette_point_analyse(f: &File) -> io::Result<u32> {
        let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
        // SAFETY: poignée valide ; `info` est un tampon de la taille annoncée.
        unsafe {
            GetFileInformationByHandleEx(
                HANDLE(f.as_raw_handle()),
                FileAttributeTagInfo,
                (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast::<c_void>(),
                std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        }
        .map_err(erreur_io)?;
        Ok(info.ReparseTag)
    }

    /// Volume et index du fichier ouvert.
    fn identite(f: &File) -> io::Result<(u32, u32, u32)> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: poignée valide ; `info` est une structure de sortie.
        unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info) }.map_err(erreur_io)?;
        Ok((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
    }

    /// DACL actuelle de `chemin` (jamais à travers un lien).
    #[cfg(test)]
    pub(crate) fn lire_dacl(chemin: &Path) -> io::Result<DaclLue> {
        let f = ouvrir_securite(chemin, false)?;
        lire_dacl_poignee(&f)
    }

    /// Propriétaire (SID texte) et DACL de `chemin` (fichier ou dossier), lus sur une poignée
    /// rendue à l'appelant, jamais à travers un lien (lot W5 : Program Files, dossier et
    /// exécutable avant l'invite UAC du compteur). La poignée est partagée sans
    /// `FILE_SHARE_DELETE` : tant qu'elle vit, l'objet contrôlé ne peut être ni renommé, ni
    /// supprimé, ni remplacé (aucun écart entre le contrôle et le lancement par chemin).
    pub(crate) fn lire_securite_verrouillee(chemin: &Path) -> io::Result<(File, String, DaclLue)> {
        let mut options = OpenOptions::new();
        // `FILE_READ_DATA` / `FILE_LIST_DIRECTORY` : sans accès aux données, le système
        // n'applique pas le mode de partage (voir `ouvrir_securite_verrouille`).
        const LECTURE_DONNEES: u32 = 0x0001;
        options.access_mode(LECTURE_DONNEES | READ_CONTROL.0);
        options.share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0);
        let f = ouvrir_sans_lien_avec(&mut options, chemin, FILE_FLAG_BACKUP_SEMANTICS.0)?;
        let proprietaire = lire_proprietaire_poignee(&f)?;
        let dacl = lire_dacl_poignee(&f)?;
        Ok((f, proprietaire, dacl))
    }

    fn lire_proprietaire_poignee(f: &File) -> io::Result<String> {
        let mut proprietaire = PSID::default();
        let mut descripteur = PSECURITY_DESCRIPTOR::default();
        // SAFETY: poignée ouverte avec READ_CONTROL ; `proprietaire` pointe dans le descripteur
        // alloué par le système, lu avant sa libération par `LocalFree`.
        unsafe {
            erreur_win32(GetSecurityInfo(
                HANDLE(f.as_raw_handle()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut proprietaire),
                None,
                None,
                None,
                Some(&mut descripteur),
            ))?;
            let resultat =
                if proprietaire.0.is_null() { Err(io::Error::other("propriétaire absent")) } else { sid_en_texte(proprietaire) };
            let _ = LocalFree(Some(HLOCAL(descripteur.0)));
            resultat
        }
    }

    fn lire_dacl_poignee(f: &File) -> io::Result<DaclLue> {
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descripteur = PSECURITY_DESCRIPTOR::default();
        // SAFETY: poignée ouverte avec READ_CONTROL ; le descripteur alloué par le système est
        // libéré par `LocalFree` ; `dacl` pointe dans ce descripteur et n'est lu qu'avant.
        unsafe {
            erreur_win32(GetSecurityInfo(
                HANDLE(f.as_raw_handle()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut dacl),
                None,
                Some(&mut descripteur),
            ))?;
            let resultat = (|| {
                let mut controle = 0u16;
                let mut revision = 0u32;
                GetSecurityDescriptorControl(descripteur, &mut controle, &mut revision).map_err(erreur_io)?;
                let protegee = controle & SE_DACL_PROTECTED.0 != 0;
                if dacl.is_null() {
                    return Ok(DaclLue { nulle: true, protegee, entrees: Vec::new() });
                }
                let mut info = ACL_SIZE_INFORMATION::default();
                GetAclInformation(
                    dacl,
                    &mut info as *mut ACL_SIZE_INFORMATION as *mut c_void,
                    std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                )
                .map_err(erreur_io)?;
                let mut entrees = Vec::with_capacity(info.AceCount as usize);
                for i in 0..info.AceCount {
                    let mut ace: *mut c_void = std::ptr::null_mut();
                    GetAce(dacl, i, &mut ace).map_err(erreur_io)?;
                    let entete = &*(ace as *const ACE_HEADER);
                    let (masque, sid) = if entete.AceType == ACE_AUTORISATION {
                        let autorisation = &*(ace as *const ACCESS_ALLOWED_ACE);
                        let psid = PSID(&autorisation.SidStart as *const u32 as *mut c_void);
                        (autorisation.Mask, sid_en_texte(psid)?)
                    } else {
                        (0, String::new())
                    };
                    entrees.push(EntreeAce { type_ace: entete.AceType, drapeaux: entete.AceFlags, masque, sid });
                }
                Ok(DaclLue { nulle: false, protegee, entrees })
            })();
            let _ = LocalFree(Some(HLOCAL(descripteur.0)));
            resultat
        }
    }

    /// Pose la DACL privée héritable sur le dossier `dossier` (déjà en place : rien n'est
    /// modifié). La pose est atomique pour le dossier ; le système la propage à son contenu
    /// (entrées héritées remplacées, entrées explicites gardées). Puis reprise d'une propagation
    /// restée incomplète (`reprendre_contenu_direct`).
    pub(crate) fn proteger_dossier(dossier: &Path, reprendre: bool) -> io::Result<()> {
        // Partage sans suppression : tant que la poignée est ouverte, le dossier ne peut être ni
        // renommé ni supprimé, donc ni remplacé par une jonction avant la lecture de son contenu.
        let f = ouvrir_securite_verrouille(dossier)?;
        if !f.metadata()?.is_dir() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "pas un dossier"));
        }
        if !lire_dacl_poignee(&f)?.est_privee(true)? {
            let dacl = Dacl::privee(true)?;
            // SAFETY: poignée ouverte avec WRITE_DAC ; `dacl` valide pendant l'appel.
            unsafe {
                erreur_win32(SetSecurityInfo(
                    HANDLE(f.as_raw_handle()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(dacl.ptr()),
                    None,
                ))?;
            }
        }
        if reprendre {
            reprendre_contenu_direct(dossier)?;
        }
        drop(f);
        Ok(())
    }

    /// Contenu direct de `dossier` dont la propagation n'a pas abouti (fichier verrouillé,
    /// entrée de refus, arrêt pendant la pose) : un objet non protégé qui garde une entrée
    /// **héritée** d'un autre compte que l'utilisateur et SYSTEM reçoit une DACL vide non
    /// protégée, c'est-à-dire seulement les entrées héritées du dossier (comme `icacls /reset`).
    /// Une nouvelle pose sur le dossier ne suffit pas : Windows garderait ces entrées comme
    /// explicites. Les liens, les objets illisibles et ceux à DACL protégée (fichiers privés,
    /// sous-dossiers protégés) ne sont pas touchés. Un échec sur un objet est journalisé (sans
    /// chemin) et n'empêche pas les autres.
    fn reprendre_contenu_direct(dossier: &Path) -> io::Result<()> {
        let autorises = [sid_utilisateur()?.texte()?, sid_systeme()?.texte()?];
        for entree in std::fs::read_dir(dossier)? {
            let Ok(entree) = entree else { continue };
            let chemin = entree.path();
            let Ok(dacl) = ouvrir_securite(&chemin, false).and_then(|f| lire_dacl_poignee(&f)) else { continue };
            let a_reprendre = !dacl.protegee
                && (dacl.nulle
                    || dacl.entrees.iter().any(|e| e.drapeaux & ACE_HERITEE != 0 && !autorises.contains(&e.sid)));
            if a_reprendre && let Err(e) = reinitialiser_dacl(&chemin) {
                eprintln!("[acl] reprise des droits d'un fichier impossible : {:?} (code {:?})", e.kind(), e.raw_os_error());
            }
        }
        Ok(())
    }

    /// DACL explicite vide, non protégée : l'objet ne garde que les entrées héritées du dossier.
    fn reinitialiser_dacl(chemin: &Path) -> io::Result<()> {
        let f = ouvrir_securite(chemin, true)?;
        let mut tampon = vec![0u32; std::mem::size_of::<ACL>().div_ceil(4)];
        let acl = tampon.as_mut_ptr() as *mut ACL;
        // SAFETY: tampon aligné de la taille d'un en-tête d'ACL ; poignée ouverte avec WRITE_DAC.
        unsafe {
            InitializeAcl(acl, (tampon.len() * 4) as u32, ACL_REVISION).map_err(erreur_io)?;
            erreur_win32(SetSecurityInfo(
                HANDLE(f.as_raw_handle()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(acl),
                None,
            ))
        }
    }

    /// Tests : donne à `chemin` une DACL dont toutes les entrées sont marquées héritées
    /// (utilisateur, SYSTEM et « Tout le monde »), posée telle quelle par `SetKernelObjectSecurity`
    /// (sans calcul d'héritage) : état d'un fichier que la propagation n'a pas atteint.
    #[cfg(test)]
    pub(crate) fn poser_heritage_perime_pour_test(chemin: &Path) {
        use windows::Win32::Security::{SE_DACL_AUTO_INHERITED, SetKernelObjectSecurity, WinWorldSid};
        let mut mots = vec![0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
        let mut taille = SECURITY_MAX_SID_SIZE;
        // SAFETY: tampon de `SECURITY_MAX_SID_SIZE` octets, taille passée au système.
        unsafe { CreateWellKnownSid(WinWorldSid, None, Some(PSID(mots.as_mut_ptr() as *mut c_void)), &mut taille) }
            .unwrap();
        let monde = Sid { mots, longueur: taille };
        let (utilisateur, systeme) = (sid_utilisateur().unwrap(), sid_systeme().unwrap());
        let dacl = Dacl::avec_drapeaux(&[&utilisateur, &systeme, &monde], ACE_HERITEE as u32).unwrap();
        let f = ouvrir_securite(chemin, true).unwrap();
        let mut descripteur = SECURITY_DESCRIPTOR::default();
        let psd = PSECURITY_DESCRIPTOR(&mut descripteur as *mut SECURITY_DESCRIPTOR as *mut c_void);
        // SAFETY: descripteur et DACL vivants pendant les appels ; poignée ouverte avec WRITE_DAC.
        unsafe {
            InitializeSecurityDescriptor(psd, REVISION_DESCRIPTEUR).unwrap();
            SetSecurityDescriptorDacl(psd, true, Some(dacl.ptr()), false).unwrap();
            SetSecurityDescriptorControl(psd, SE_DACL_AUTO_INHERITED, SE_DACL_AUTO_INHERITED).unwrap();
            SetKernelObjectSecurity(HANDLE(f.as_raw_handle()), DACL_SECURITY_INFORMATION, psd).unwrap();
        }
    }

    /// `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
    pub(crate) fn renommer_durable(source: &Path, dest: &Path) -> io::Result<()> {
        let source = chemin_large(source)?;
        let dest = chemin_large(dest)?;
        // SAFETY: chaînes UTF-16 terminées par un zéro, vivantes pendant l'appel.
        unsafe {
            MoveFileExW(
                PCWSTR(source.as_ptr()),
                PCWSTR(dest.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(erreur_io)
    }

    /// Crée un fichier neuf avec la DACL privée (non héritable) posée par `CreateFileW` lui-même :
    /// aucun instant où le fichier existe avec les droits hérités du dossier. `CREATE_NEW` et
    /// `FILE_FLAG_OPEN_REPARSE_POINT` : un fichier ou un lien déjà présent fait échouer la création.
    pub(crate) fn creer_fichier_prive(chemin: &Path) -> io::Result<File> {
        let large = chemin_large(chemin)?;
        let dacl = Dacl::privee(false)?;
        let mut descripteur = SECURITY_DESCRIPTOR::default();
        let psd = PSECURITY_DESCRIPTOR(&mut descripteur as *mut SECURITY_DESCRIPTOR as *mut c_void);
        // SAFETY: `descripteur`, `dacl` et `large` vivent jusqu'après `CreateFileW` ; la poignée
        // rendue est confiée à `File`, qui la fermera.
        unsafe {
            InitializeSecurityDescriptor(psd, REVISION_DESCRIPTEUR).map_err(erreur_io)?;
            SetSecurityDescriptorDacl(psd, true, Some(dacl.ptr()), false).map_err(erreur_io)?;
            SetSecurityDescriptorControl(psd, SE_DACL_PROTECTED, SE_DACL_PROTECTED).map_err(erreur_io)?;
            let attributs = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: psd.0,
                bInheritHandle: false.into(),
            };
            let poignee = CreateFileW(
                PCWSTR(large.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                Some(&attributs),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
            .map_err(erreur_io)?;
            Ok(File::from_raw_handle(poignee.0))
        }
    }
}

/// Tests : lien vers un dossier (Unix : lien symbolique ; Windows : jonction, créée sans droits
/// d'administrateur).
#[cfg(test)]
pub(crate) fn lien_dossier_pour_test(lien: &Path, cible: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(cible, lien).unwrap();
    #[cfg(target_os = "windows")]
    {
        let sortie = std::process::Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(lien).arg(cible).output().unwrap();
        assert!(sortie.status.success(), "mklink /J a échoué");
    }
}

/// Tests Windows : `chemin` porte exactement la DACL privée d'un fichier (utilisateur + SYSTEM,
/// protégée, non héritable).
#[cfg(all(test, target_os = "windows"))]
pub(crate) fn fichier_prive_pour_test(chemin: &Path) -> bool {
    windows_acl::lire_dacl(chemin).unwrap().est_privee(false).unwrap()
}

/// Tests Windows : `chemin` porte la DACL privée héritable d'un dossier.
#[cfg(all(test, target_os = "windows"))]
pub(crate) fn dossier_prive_pour_test(chemin: &Path) -> bool {
    windows_acl::lire_dacl(chemin).unwrap().est_privee(true).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn creer_fichier_prive_cree_un_fichier_neuf_lisible_et_modifiable() {
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("prive.bin");
        let mut f = creer_fichier_prive(&chemin).unwrap();
        f.write_all(b"contenu").unwrap();
        drop(f);
        let mut lu = String::new();
        File::open(&chemin).unwrap().read_to_string(&mut lu).unwrap();
        assert_eq!(lu, "contenu");
    }

    #[test]
    fn creer_fichier_prive_refuse_un_fichier_existant_sans_le_modifier() {
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("existant.bin");
        std::fs::write(&chemin, b"ancien").unwrap();
        let e = creer_fichier_prive(&chemin).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&chemin).unwrap(), b"ancien");
    }

    #[test]
    fn creer_fichier_prive_dossier_absent_echoue() {
        let dir = tempfile::tempdir().unwrap();
        let e = creer_fichier_prive(&dir.path().join("absent").join("f.bin")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn ecrire_fichier_prive_ecrit_le_contenu_et_refuse_d_ecraser() {
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("doc.pdf");
        ecrire_fichier_prive(&chemin, b"%PDF-1.4").unwrap();
        assert_eq!(std::fs::read(&chemin).unwrap(), b"%PDF-1.4");
        assert!(ecrire_fichier_prive(&chemin, b"autre").is_err());
        assert_eq!(std::fs::read(&chemin).unwrap(), b"%PDF-1.4", "fichier existant jamais remplacé ni supprimé");
    }

    #[test]
    fn ouvrir_sans_lien_ouvre_un_fichier_ordinaire() {
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("f.bin");
        std::fs::write(&chemin, b"abc").unwrap();
        let mut lu = Vec::new();
        ouvrir_sans_lien(OpenOptions::new().read(true), &chemin).unwrap().read_to_end(&mut lu).unwrap();
        assert_eq!(lu, b"abc");
        let mut f = ouvrir_sans_lien(OpenOptions::new().append(true), &chemin).unwrap();
        f.write_all(b"d").unwrap();
        drop(f);
        assert_eq!(std::fs::read(&chemin).unwrap(), b"abcd");
    }

    #[test]
    fn ouvrir_sans_lien_fichier_absent_echoue() {
        let dir = tempfile::tempdir().unwrap();
        let e = ouvrir_sans_lien(OpenOptions::new().read(true), &dir.path().join("absent")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn renommer_durable_source_absente_garde_la_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("s.pcrexp");
        std::fs::write(&dest, b"ancienne").unwrap();
        assert!(renommer_durable(&dir.path().join("absent.tmp"), &dest).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"ancienne");
    }

    #[test]
    fn renommer_durable_destination_dossier_echoue_et_garde_la_source() {
        let dir = tempfile::tempdir().unwrap();
        let (tmp, dest) = (dir.path().join(".d.tmp"), dir.path().join("dossier"));
        std::fs::write(&tmp, b"chiffre").unwrap();
        std::fs::create_dir(&dest).unwrap();
        assert!(renommer_durable(&tmp, &dest).is_err());
        assert_eq!(std::fs::read(&tmp).unwrap(), b"chiffre");
        assert!(dest.is_dir());
    }

    #[test]
    fn renommer_durable_cree_la_destination() {
        let dir = tempfile::tempdir().unwrap();
        let (tmp, dest) = (dir.path().join(".n.tmp"), dir.path().join("n.pcrexp"));
        std::fs::write(&tmp, b"chiffre").unwrap();
        renommer_durable(&tmp, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"chiffre");
        assert!(!tmp.exists());
    }

    #[test]
    fn proteger_au_demarrage_sans_dossier_ne_fait_rien() {
        proteger_au_demarrage(None);
    }

    #[test]
    fn proteger_au_demarrage_cree_le_dossier() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("PCRManager");
        proteger_au_demarrage(Some(&base));
        assert!(base.is_dir());
    }

    #[test]
    fn sans_protection_en_cours_retient_la_protection_du_demarrage() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("PCRManager");
        let garde = sans_protection_en_cours();
        let fil = {
            let base = base.clone();
            std::thread::spawn(move || proteger_au_demarrage(Some(&base)))
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!base.exists(), "protection retenue tant que le garde vit");
        drop(garde);
        fil.join().unwrap();
        assert!(base.is_dir());
    }

    #[test]
    fn proteger_dossier_absent_est_une_erreur() {
        let dir = tempfile::tempdir().unwrap();
        assert!(proteger_dossier(&dir.path().join("absent")).is_err());
    }

    #[test]
    fn proteger_au_demarrage_base_est_un_fichier_ne_le_modifie_pas() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("PCRManager");
        std::fs::write(&base, b"pas un dossier").unwrap();

        proteger_au_demarrage(Some(&base));

        assert_eq!(std::fs::read(&base).unwrap(), b"pas un dossier");
    }

    #[test]
    fn proteger_dossier_ou_journaliser_dossier_absent_continue() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("absent");

        proteger_dossier_ou_journaliser(&absent, "de test");

        assert!(!absent.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_proteger_dossier_lien_refuse_sans_toucher_la_cible() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let cible = dir.path().join("cible");
        std::fs::create_dir(&cible).unwrap();
        std::fs::set_permissions(&cible, std::fs::Permissions::from_mode(0o755)).unwrap();
        let lien = dir.path().join("lien");
        std::os::unix::fs::symlink(&cible, &lien).unwrap();

        assert!(proteger_dossier(&lien).is_err());

        assert_eq!(std::fs::metadata(&cible).unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn unix_fichier_prive_en_0600_et_dossier_en_0700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("f");
        creer_fichier_prive(&chemin).unwrap();
        assert_eq!(std::fs::metadata(&chemin).unwrap().permissions().mode() & 0o777, 0o600);
        let sous = dir.path().join("d");
        std::fs::create_dir(&sous).unwrap();
        proteger_dossier(&sous).unwrap();
        assert_eq!(std::fs::metadata(&sous).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn unix_creer_fichier_prive_ne_suit_pas_un_lien_casse() {
        let dir = tempfile::tempdir().unwrap();
        let cible = dir.path().join("cible");
        let lien = dir.path().join("lien");
        std::os::unix::fs::symlink(&cible, &lien).unwrap();
        assert!(creer_fichier_prive(&lien).is_err());
        assert!(!cible.exists(), "la cible du lien n'est jamais créée");
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::super::windows_acl::{lire_dacl, ouvrir_sans_lien_avec};
        use super::super::*;

        /// `FILE_FLAG_BACKUP_SEMANTICS` : ouverture d'un dossier.
        const DOSSIER: u32 = 0x0200_0000;

        fn jonction(lien: &Path, cible: &Path) {
            lien_dossier_pour_test(lien, cible);
        }

        /// Lien symbolique de fichier, si la machine le permet (mode développeur ou droits) :
        /// sinon `false` et le test correspondant s'arrête (la jonction reste vérifiée).
        fn lien_fichier(lien: &Path, cible: &Path) -> bool {
            std::os::windows::fs::symlink_file(cible, lien).is_ok()
        }

        #[test]
        fn windows_fichier_cree_avec_dacl_privee_protegee_non_heritable() {
            let dir = tempfile::tempdir().unwrap();
            let chemin = dir.path().join("prive.bin");
            creer_fichier_prive(&chemin).unwrap();
            let dacl = lire_dacl(&chemin).unwrap();
            assert!(dacl.protegee, "héritage du dossier coupé");
            assert_eq!(dacl.entrees.len(), 2, "utilisateur et SYSTEM seulement : {dacl:?}");
            assert!(dacl.entrees.iter().any(|e| e.sid == "S-1-5-18"), "SYSTEM présent");
            assert!(!dacl.entrees.iter().any(|e| e.sid == "S-1-5-32-544"), "Administrateurs absent");
            assert!(dacl.entrees.iter().all(|e| e.drapeaux == 0 && e.masque == 0x001F_01FF));
            assert!(dacl.est_privee(false).unwrap());
        }

        #[test]
        fn windows_dossier_protege_dacl_heritable_et_propagee_au_contenu() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            std::fs::create_dir(&base).unwrap();
            let existant = base.join("pcr.db");
            std::fs::write(&existant, b"x").unwrap();
            assert!(!lire_dacl(&base).unwrap().est_privee(true).unwrap(), "droits hérités au départ");

            proteger_dossier(&base).unwrap();
            let dacl = lire_dacl(&base).unwrap();
            assert!(dacl.est_privee(true).unwrap(), "{dacl:?}");
            assert!(!dacl.entrees.iter().any(|e| e.sid == "S-1-5-32-544"));

            // Fichier déjà présent : ses entrées héritées sont remplacées par celles du dossier.
            let fichier = lire_dacl(&existant).unwrap();
            assert!(!fichier.entrees.is_empty());
            assert!(!fichier.entrees.iter().any(|e| e.sid == "S-1-5-32-544"), "{fichier:?}");
            // Fichier créé ensuite : hérite utilisateur + SYSTEM.
            let nouveau = base.join("nouveau");
            std::fs::write(&nouveau, b"y").unwrap();
            let herite = lire_dacl(&nouveau).unwrap();
            assert_eq!(herite.entrees.len(), 2, "{herite:?}");
            assert!(herite.entrees.iter().all(|e| e.drapeaux & 0x10 != 0), "entrées héritées");
            assert!(herite.entrees.iter().any(|e| e.sid == "S-1-5-18"));
        }

        /// Propagation interrompue : dossier déjà privé, mais un fichier direct hérite encore
        /// d'un autre compte (« Tout le monde ») ; l'appel suivant reprend la propagation.
        #[test]
        fn windows_proteger_dossier_reprend_une_propagation_incomplete() {
            use super::super::windows_acl::poser_heritage_perime_pour_test;
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("documents");
            std::fs::create_dir(&base).unwrap();
            proteger_dossier(&base).unwrap();
            let doc = base.join("a.pdf");
            std::fs::write(&doc, b"%PDF-").unwrap();
            poser_heritage_perime_pour_test(&doc);
            let monde = |p: &Path| lire_dacl(p).unwrap().entrees.iter().any(|e| e.sid == "S-1-1-0");
            let avant = lire_dacl(&doc).unwrap();
            assert!(avant.entrees.iter().any(|e| e.sid == "S-1-1-0" && e.drapeaux & 0x10 != 0), "{avant:?}");
            assert!(lire_dacl(&base).unwrap().est_privee(true).unwrap(), "dossier déjà privé");

            proteger_dossier(&base).unwrap();
            let apres = lire_dacl(&doc).unwrap();
            assert!(!monde(&doc), "{apres:?}");
            assert_eq!(apres.entrees.len(), 2, "utilisateur et SYSTEM hérités : {apres:?}");
            assert!(apres.entrees.iter().all(|e| e.drapeaux & 0x10 != 0), "{apres:?}");
            assert!(lire_dacl(&base).unwrap().est_privee(true).unwrap());
            assert_eq!(std::fs::read(&doc).unwrap(), b"%PDF-", "contenu intact");
        }

        /// Avant une écriture (`proteger_dossier_ou_journaliser`), le contenu n'est pas relu : la
        /// reprise d'une propagation incomplète est faite au démarrage.
        #[test]
        fn windows_reprise_du_contenu_au_demarrage_seulement() {
            use super::super::windows_acl::poser_heritage_perime_pour_test;
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            let documents = base.join("documents");
            std::fs::create_dir_all(&documents).unwrap();
            proteger_au_demarrage(Some(&base));
            let doc = documents.join("a.pdf");
            std::fs::write(&doc, b"%PDF-").unwrap();
            poser_heritage_perime_pour_test(&doc);
            let monde = |p: &Path| lire_dacl(p).unwrap().entrees.iter().any(|e| e.sid == "S-1-1-0");
            assert!(monde(&doc));

            proteger_dossier_ou_journaliser(&documents, "de test");
            assert!(monde(&doc), "pas de reprise à chaque écriture");
            assert!(lire_dacl(&documents).unwrap().est_privee(true).unwrap());

            proteger_au_demarrage(Some(&base));
            assert!(!monde(&doc), "reprise au démarrage");
            assert_eq!(std::fs::read(&doc).unwrap(), b"%PDF-");
        }

        /// Première protection d'un dossier qui contient, plus bas, une jonction vers un dossier
        /// extérieur (avec un fichier) : la propagation ne la traverse pas.
        #[test]
        fn windows_propagation_ne_traverse_pas_une_jonction_interieure() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            let sous = base.join("documents").join("sous");
            std::fs::create_dir_all(&sous).unwrap();
            let ailleurs = dir.path().join("ailleurs");
            std::fs::create_dir(&ailleurs).unwrap();
            let fichier = ailleurs.join("autre.txt");
            std::fs::write(&fichier, b"x").unwrap();
            let (avant_dossier, avant_fichier) = (lire_dacl(&ailleurs).unwrap(), lire_dacl(&fichier).unwrap());
            jonction(&sous.join("lien"), &ailleurs);
            proteger_au_demarrage(Some(&base));
            assert!(lire_dacl(&base).unwrap().est_privee(true).unwrap());
            assert_eq!(lire_dacl(&ailleurs).unwrap(), avant_dossier);
            assert_eq!(lire_dacl(&fichier).unwrap(), avant_fichier);
        }

        /// Pendant la pose, le dossier est ouvert sans partage de suppression : il ne peut pas
        /// être renommé (donc remplacé par une jonction) ; une fois la pose finie, il le peut.
        #[test]
        fn windows_dossier_verrouille_pendant_la_pose() {
            use super::super::windows_acl::ouvrir_securite_verrouille_pour_test;
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("documents");
            std::fs::create_dir(&base).unwrap();
            let poignee = ouvrir_securite_verrouille_pour_test(&base).unwrap();
            assert!(std::fs::rename(&base, dir.path().join("deplace")).is_err());
            drop(poignee);
            std::fs::rename(&base, dir.path().join("deplace")).unwrap();
        }

        /// Entrée **explicite** d'un autre compte sur un fichier du dossier (posée par
        /// l'utilisateur) : gardée, seules les entrées héritées périmées sont reprises.
        #[test]
        fn windows_proteger_dossier_garde_une_entree_explicite() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("d");
            std::fs::create_dir(&base).unwrap();
            proteger_dossier(&base).unwrap();
            let doc = base.join("a.pdf");
            std::fs::write(&doc, b"%PDF-").unwrap();
            let sortie = std::process::Command::new("icacls").arg(&doc).args(["/grant", "*S-1-1-0:(R)"]).output().unwrap();
            assert!(sortie.status.success());
            let avant = lire_dacl(&doc).unwrap();
            assert!(avant.entrees.iter().any(|e| e.sid == "S-1-1-0" && e.drapeaux & 0x10 == 0), "{avant:?}");
            proteger_dossier(&base).unwrap();
            assert_eq!(lire_dacl(&doc).unwrap(), avant);
        }

        /// Fichier privé (DACL protégée) dans un dossier privé : rien n'est relancé, sa DACL
        /// explicite est gardée.
        #[test]
        fn windows_proteger_dossier_garde_les_fichiers_prives() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("d");
            std::fs::create_dir(&base).unwrap();
            proteger_dossier(&base).unwrap();
            let prive = base.join("p.bin");
            ecrire_fichier_prive(&prive, b"x").unwrap();
            proteger_dossier(&base).unwrap();
            assert!(lire_dacl(&prive).unwrap().est_privee(false).unwrap());
        }

        #[test]
        fn windows_renommer_durable_remplace_la_destination() {
            let dir = tempfile::tempdir().unwrap();
            let (tmp, dest) = (dir.path().join(".s.tmp"), dir.path().join("s.pcrexp"));
            std::fs::write(&dest, b"ancienne").unwrap();
            std::fs::write(&tmp, b"nouvelle").unwrap();
            renommer_durable(&tmp, &dest).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), b"nouvelle");
            assert!(!tmp.exists());
        }

        #[test]
        fn windows_proteger_dossier_deux_fois_ne_change_rien() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("d");
            std::fs::create_dir(&base).unwrap();
            proteger_dossier(&base).unwrap();
            let avant = lire_dacl(&base).unwrap();
            proteger_dossier(&base).unwrap();
            assert_eq!(lire_dacl(&base).unwrap(), avant);
        }

        #[test]
        fn windows_proteger_dossier_refuse_un_fichier() {
            let dir = tempfile::tempdir().unwrap();
            let f = dir.path().join("f");
            std::fs::write(&f, b"x").unwrap();
            let avant = lire_dacl(&f).unwrap();
            assert!(proteger_dossier(&f).is_err());
            assert_eq!(lire_dacl(&f).unwrap(), avant);
        }

        #[test]
        fn windows_etiquette_lien_et_jonction_refusees_autres_points_d_analyse_acceptes() {
            const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
            const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
            const IO_REPARSE_TAG_DEDUP: u32 = 0x8000_0013;
            const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
            const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;

            assert!(windows_acl::etiquette_est_un_lien(IO_REPARSE_TAG_SYMLINK));
            assert!(windows_acl::etiquette_est_un_lien(IO_REPARSE_TAG_MOUNT_POINT));
            assert!(!windows_acl::etiquette_est_un_lien(IO_REPARSE_TAG_DEDUP));
            assert!(!windows_acl::etiquette_est_un_lien(IO_REPARSE_TAG_WOF));
            assert!(!windows_acl::etiquette_est_un_lien(IO_REPARSE_TAG_CLOUD));
        }

        /// Entrée ajoutée après coup (ici « Tout le monde » en lecture, posée par `icacls` sur le
        /// dossier de test) : la DACL privée exacte est reposée au passage suivant.
        #[test]
        fn windows_proteger_dossier_entree_ajoutee_remet_la_dacl_privee() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("d");
            std::fs::create_dir(&base).unwrap();
            proteger_dossier(&base).unwrap();
            let sortie = std::process::Command::new("icacls").arg(&base).arg("/grant").arg("*S-1-1-0:(R)").output().unwrap();
            assert!(sortie.status.success(), "icacls a échoué");
            assert!(!lire_dacl(&base).unwrap().est_privee(true).unwrap(), "entrée ajoutée visible");

            proteger_dossier(&base).unwrap();

            assert!(lire_dacl(&base).unwrap().est_privee(true).unwrap());
        }

        #[test]
        fn windows_proteger_au_demarrage_protege_l_application_et_les_documents() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            std::fs::create_dir_all(base.join("documents")).unwrap();
            proteger_au_demarrage(Some(&base));
            assert!(lire_dacl(&base).unwrap().est_privee(true).unwrap());
            assert!(lire_dacl(&base.join("documents")).unwrap().est_privee(true).unwrap());
        }

        #[test]
        fn windows_proteger_dossier_refuse_une_jonction_et_ne_touche_pas_la_cible() {
            let dir = tempfile::tempdir().unwrap();
            let cible = dir.path().join("ailleurs");
            std::fs::create_dir(&cible).unwrap();
            let avant = lire_dacl(&cible).unwrap();
            let lien = dir.path().join("PCRManager");
            jonction(&lien, &cible);
            assert!(std::fs::symlink_metadata(&lien).unwrap().file_type().is_symlink(), "jonction vue comme un lien");
            assert!(proteger_dossier(&lien).is_err());
            assert_eq!(lire_dacl(&cible).unwrap(), avant, "la cible de la jonction n'est jamais modifiée");
            assert!(lire_dacl(&lien).is_err(), "aucune lecture à travers la jonction");
        }

        #[test]
        fn windows_proteger_au_demarrage_documents_jonction_non_suivie() {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("PCRManager");
            std::fs::create_dir(&base).unwrap();
            let ailleurs = dir.path().join("ailleurs");
            std::fs::create_dir(&ailleurs).unwrap();
            let avant = lire_dacl(&ailleurs).unwrap();
            jonction(&base.join("documents"), &ailleurs);
            proteger_au_demarrage(Some(&base));
            assert_eq!(lire_dacl(&ailleurs).unwrap(), avant);
        }

        #[test]
        fn windows_ouvrir_sans_lien_refuse_une_jonction() {
            let dir = tempfile::tempdir().unwrap();
            let cible = dir.path().join("cible");
            std::fs::create_dir(&cible).unwrap();
            let lien = dir.path().join("lien");
            jonction(&lien, &cible);
            let e = ouvrir_sans_lien_avec(OpenOptions::new().read(true), &lien, DOSSIER).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
            // Un vrai dossier s'ouvre.
            ouvrir_sans_lien_avec(OpenOptions::new().read(true), &cible, DOSSIER).unwrap();
        }

        #[test]
        fn windows_ouvrir_sans_lien_refuse_un_lien_symbolique_de_fichier() {
            let dir = tempfile::tempdir().unwrap();
            let cible = dir.path().join("cible.pcrexp");
            std::fs::write(&cible, b"hors du dossier").unwrap();
            let lien = dir.path().join("lien.pcrexp");
            if !lien_fichier(&lien, &cible) {
                eprintln!("liens symboliques non autorisés sur cette machine : test limité");
                return;
            }
            assert!(ouvrir_sans_lien(OpenOptions::new().read(true), &lien).is_err());
            assert!(ouvrir_sans_lien(OpenOptions::new().append(true), &lien).is_err());
            assert_eq!(std::fs::read(&cible).unwrap(), b"hors du dossier");
            // Création : le lien existant fait échouer `CREATE_NEW`, la cible reste intacte.
            assert!(creer_fichier_prive(&lien).is_err());
            assert_eq!(std::fs::read(&cible).unwrap(), b"hors du dossier");
        }

        #[test]
        fn windows_creer_fichier_prive_ne_suit_pas_un_lien_casse() {
            let dir = tempfile::tempdir().unwrap();
            let cible = dir.path().join("absente");
            let lien = dir.path().join("lien");
            if !lien_fichier(&lien, &cible) {
                eprintln!("liens symboliques non autorisés sur cette machine : test limité");
                return;
            }
            assert!(creer_fichier_prive(&lien).is_err());
            assert!(!cible.exists(), "la cible du lien n'est jamais créée");
        }

        #[test]
        fn windows_chemin_avec_zero_interieur_refuse() {
            let e = creer_fichier_prive(Path::new("a\0b")).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
