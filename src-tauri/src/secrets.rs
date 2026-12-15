//! Magasin des secrets du système, selon la plateforme (lot W1).
//!
//! La logique (élément combiné `secrets_v2`, migration, marqueurs) est commune et vit dans
//! `keychain.rs`, derrière le trait `SecretStore`. Ce module choisit **explicitement** le magasin
//! réel de chaque plateforme :
//!
//! - **Windows** : Gestionnaire d'identifiants Windows (identifiant générique
//!   `secrets_v2.PCRManager`, chiffré par DPAPI pour la session de l'utilisateur), écrit en
//!   persistance `CRED_PERSIST_LOCAL_MACHINE` : jamais itinérant (profil itinérant, autre poste
//!   du domaine), contrairement à `keyring::windows::WinCredential` qui écrit en
//!   `CRED_PERSIST_ENTERPRISE`. Un identifiant déjà écrit en itinérant passe en local à sa
//!   première lecture, sans réécrire son secret (`CRED_PRESERVE_CREDENTIAL_BLOB`). Ce n'est pas la
//!   protection finale : le lot W2 enveloppe la clé de la base par une clé TPM non exportable
//!   déverrouillée par Windows Hello ou par le code TOTP.
//! - **macOS** (code conservé, inactif, jusqu'au lot W7) : trousseau de session.
//! - **Autres** (Linux, CI seulement) : magasin par défaut de la crate `keyring`.
//!
//! Point d'extension pour W2 : un `SecretStore` qui enveloppe (TPM / Windows Hello) le contenu
//! confié au magasin du système se branche dans `magasin_systeme`, en décorateur de
//! `KeyringStore`, sans toucher à la logique de `keychain.rs` (déjà testée avec `FakeStore`).
//!
//! Aucun secret n'est journalisé ni renvoyé dans une erreur.

use crate::keychain::{KeyringStore, SERVICE, SecretStore, StoreError};

/// Accès réel à Windows Hello et au TPM (lot W2) ; ailleurs, aucun (CI Linux, macOS inactif).
pub(crate) fn protecteur_systeme() -> std::sync::Arc<dyn crate::protection_cle::ProtecteurCle> {
    #[cfg(target_os = "windows")]
    {
        std::sync::Arc::new(crate::protection_windows::ProtecteurWindows)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::sync::Arc::new(crate::protection_cle::SansProtecteur)
    }
}

/// Magasin réel des secrets de l'application sur cette plateforme.
pub(crate) fn magasin_systeme() -> Box<dyn SecretStore> {
    Box::new(KeyringStore)
}

/// Entrée `account` du magasin du système. Sous Windows et macOS, l'identifiant est construit
/// explicitement (jamais par le choix par défaut de `keyring`), avec le même nom que les versions
/// précédentes : les éléments déjà enregistrés sont retrouvés.
pub(crate) fn entree_systeme(account: &str) -> Result<keyring::Entry, StoreError> {
    entree_systeme_avec(account, true)
}

/// `entree_systeme` dont la lecture ne modifie jamais l'élément (Windows : pas de passage en
/// persistance locale) : relecture de contrôle d'une réinitialisation, qui ne fait qu'effacer.
pub(crate) fn entree_systeme_sans_migration(account: &str) -> Result<keyring::Entry, StoreError> {
    entree_systeme_avec(account, false)
}

fn entree_systeme_avec(account: &str, migrer: bool) -> Result<keyring::Entry, StoreError> {
    #[cfg(target_os = "windows")]
    {
        let identifiant = keyring::windows::WinCredential::new_with_target(None, SERVICE, account)
            .map_err(crate::keychain::keyring_error)?;
        Ok(keyring::Entry::new_with_credential(Box::new(windows_local::IdentifiantLocal { identifiant, migrer })))
    }
    #[cfg(not(target_os = "windows"))]
    let _ = migrer;
    #[cfg(target_os = "macos")]
    {
        let element = keyring::macos::MacCredential::new_with_target(None, SERVICE, account)
            .map_err(crate::keychain::keyring_error)?;
        Ok(keyring::Entry::new_with_credential(Box::new(element)))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        keyring::Entry::new(SERVICE, account).map_err(crate::keychain::keyring_error)
    }
}

/// Identifiant générique du Gestionnaire d'identifiants écrit en persistance locale.
#[cfg(target_os = "windows")]
mod windows_local {
    use keyring::credential::CredentialApi;
    use keyring::windows::WinCredential;
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST, CRED_PERSIST_LOCAL_MACHINE,
        CRED_PRESERVE_CREDENTIAL_BLOB, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{PCWSTR, PWSTR};
    use zeroize::{Zeroize, Zeroizing};

    /// Lecture : `CredReadW` (blob effacé avant `CredFree`). Suppression : `WinCredential`.
    /// Écriture : `CredWriteW` en `CRED_PERSIST_LOCAL_MACHINE` (jamais itinérant), même format
    /// que `keyring` (UTF-16 petit-boutiste). `migrer` : un identifiant encore itinérant est
    /// passé en local à la lecture (jamais pendant la relecture d'une réinitialisation).
    pub(super) struct IdentifiantLocal {
        pub(super) identifiant: WinCredential,
        pub(super) migrer: bool,
    }

    /// Contenu lu : secret (effacé de la mémoire à la fin) et persistance.
    pub(super) struct Lu {
        pub(super) blob: Zeroizing<Vec<u8>>,
        pub(super) persistance: CRED_PERSIST,
    }

    fn large(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn echec(e: windows::core::Error) -> keyring::Error {
        // Code d'erreur Windows seulement : jamais le secret.
        keyring::Error::PlatformFailure(Box::new(e))
    }

    /// Lit l'identifiant `cible` en un seul appel (`None` : absent). La copie du secret rendue
    /// par le système est effacée avant d'être libérée.
    pub(super) fn lire(cible: &str) -> keyring::Result<Option<Lu>> {
        let nom = large(cible);
        let mut lu: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: nom terminé par un zéro ; `lu` n'est lu que si l'appel réussit, puis libéré
        // par `CredFree` ; le blob (`CredentialBlobSize` octets) appartient à ce bloc.
        unsafe {
            if let Err(e) = CredReadW(PCWSTR(nom.as_ptr()), CRED_TYPE_GENERIC, None, &mut lu) {
                return if e.code() == ERROR_NOT_FOUND.to_hresult() { Ok(None) } else { Err(echec(e)) };
            }
            let c = &*lu;
            let taille = c.CredentialBlobSize as usize;
            let mut blob = Zeroizing::new(Vec::with_capacity(taille));
            if taille > 0 && !c.CredentialBlob.is_null() {
                let origine = std::slice::from_raw_parts_mut(c.CredentialBlob, taille);
                blob.extend_from_slice(origine);
                origine.zeroize();
            }
            let persistance = c.Persist;
            CredFree(lu as *const _);
            Ok(Some(Lu { blob, persistance }))
        }
    }

    /// Persistance de l'identifiant `cible` (None : absent ou illisible).
    #[cfg(test)]
    pub(super) fn persistance(cible: &str) -> Option<CRED_PERSIST> {
        lire(cible).ok().flatten().map(|l| l.persistance)
    }

    /// Secret UTF-16 petit-boutiste (format de `keyring`) ; contenu invalide : `BadEncoding`
    /// (jamais formaté, voir `keychain::keyring_error`).
    pub(super) fn decoder(blob: &[u8]) -> keyring::Result<String> {
        if !blob.len().is_multiple_of(2) {
            return Err(keyring::Error::BadEncoding(blob.to_vec()));
        }
        let mut mots: Zeroizing<Vec<u16>> =
            Zeroizing::new(blob.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect());
        let texte = String::from_utf16(&mots).map_err(|_| keyring::Error::BadEncoding(blob.to_vec()));
        mots.zeroize();
        texte
    }

    /// Blob UTF-16 de `secret`, refusé au-delà de la limite du Gestionnaire d'identifiants
    /// (même contrôle que `keyring`, erreur claire plutôt qu'un échec Windows).
    pub(super) fn encoder(secret: &str) -> keyring::Result<Zeroizing<Vec<u8>>> {
        let blob: Zeroizing<Vec<u8>> = Zeroizing::new(secret.encode_utf16().flat_map(u16::to_le_bytes).collect());
        if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err(keyring::Error::TooLong("password".into(), CRED_MAX_CREDENTIAL_BLOB_SIZE));
        }
        Ok(blob)
    }

    /// Écrit l'identifiant de `c` en persistance locale : avec `blob`, il remplace l'existant ;
    /// sans (`None`), seule la persistance change et le secret déjà enregistré est gardé tel quel
    /// par le système (`CRED_PRESERVE_CREDENTIAL_BLOB`) : une valeur plus récente écrite entre
    /// la lecture et la migration n'est jamais remplacée par l'ancienne.
    fn ecrire(c: &WinCredential, blob: Option<&[u8]>) -> keyring::Result<()> {
        let mut cible = large(&c.target_name);
        let mut utilisateur = large(&c.username);
        let mut alias = large(&c.target_alias);
        let mut commentaire = large(&c.comment);
        let (pointeur, taille, drapeaux) = match blob {
            Some(b) => (b.as_ptr() as *mut u8, b.len() as u32, 0),
            None => (std::ptr::null_mut(), 0, CRED_PRESERVE_CREDENTIAL_BLOB),
        };
        let identifiant = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(cible.as_mut_ptr()),
            Comment: PWSTR(commentaire.as_mut_ptr()),
            CredentialBlobSize: taille,
            CredentialBlob: pointeur,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            TargetAlias: PWSTR(alias.as_mut_ptr()),
            UserName: PWSTR(utilisateur.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: toutes les chaînes et le blob vivent jusqu'à la fin de l'appel.
        unsafe { CredWriteW(&identifiant, drapeaux) }.map_err(echec)
    }

    /// Écrit `secret` sous `c.target_name`, en persistance locale (remplace l'existant).
    pub(super) fn ecrire_local(c: &WinCredential, secret: &str) -> keyring::Result<()> {
        let blob = encoder(secret)?;
        ecrire(c, Some(&blob))
    }

    /// Passe l'identifiant existant en persistance locale sans réécrire son secret.
    pub(super) fn passer_en_local(c: &WinCredential) -> keyring::Result<()> {
        ecrire(c, None)
    }

    impl CredentialApi for IdentifiantLocal {
        fn set_password(&self, password: &str) -> keyring::Result<()> {
            ecrire_local(&self.identifiant, password)
        }

        fn get_password(&self) -> keyring::Result<String> {
            let lu = lire(&self.identifiant.target_name)?.ok_or(keyring::Error::NoEntry)?;
            let secret = decoder(&lu.blob)?;
            if self.migrer
                && lu.persistance != CRED_PERSIST_LOCAL_MACHINE
                && let Err(e) = passer_en_local(&self.identifiant)
            {
                // L'identifiant reste lisible et inchangé ; nouvelle tentative à la prochaine lecture.
                eprintln!("[secrets] passage en persistance locale impossible : {e:?}");
            }
            Ok(secret)
        }

        fn delete_password(&self) -> keyring::Result<()> {
            self.identifiant.delete_password()
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain::{ACCOUNT_SECRETS, LEGACY_ACCOUNT_DB_KEY, LEGACY_ACCOUNT_TOTP};

    #[test]
    fn entree_systeme_se_construit_sans_acceder_au_magasin() {
        // Construire une entrée ne lit ni n'écrit rien dans le magasin réel.
        for compte in [ACCOUNT_SECRETS, LEGACY_ACCOUNT_DB_KEY, LEGACY_ACCOUNT_TOTP] {
            assert!(entree_systeme(compte).is_ok());
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_identifiant_du_gestionnaire_identique_aux_versions_precedentes() {
        // `keyring::Entry::new` (versions précédentes) nomme l'identifiant `<compte>.<service>` :
        // le nom explicite doit rester le même, sinon la clé de la base ne serait plus retrouvée.
        let c = keyring::windows::WinCredential::new_with_target(None, SERVICE, ACCOUNT_SECRETS).unwrap();
        assert_eq!(c.target_name, "secrets_v2.PCRManager");
        assert_eq!(c.username, ACCOUNT_SECRETS);
        let ancien = keyring::windows::WinCredential::new_with_target(None, SERVICE, LEGACY_ACCOUNT_DB_KEY).unwrap();
        assert_eq!(ancien.target_name, "db_encryption_key.PCRManager");
    }

    /// Identifiant de test propre (service distinct de celui de l'application), supprimé à la fin.
    #[cfg(target_os = "windows")]
    struct IdentifiantDeTest(keyring::windows::WinCredential);

    /// Ces tests écrivent dans le vrai Gestionnaire d'identifiants (sous un service de test) :
    /// seulement sur la CI (runner jetable), jamais sur le poste d'un développeur.
    #[cfg(target_os = "windows")]
    fn magasin_reel_autorise() -> bool {
        std::env::var("CI").is_ok_and(|v| v == "true")
    }

    #[cfg(target_os = "windows")]
    impl IdentifiantDeTest {
        fn nouveau() -> Self {
            let compte = format!("test-{}", uuid::Uuid::new_v4());
            Self(keyring::windows::WinCredential::new_with_target(None, "PCRManagerTestsW1", &compte).unwrap())
        }
    }

    #[cfg(target_os = "windows")]
    impl Drop for IdentifiantDeTest {
        fn drop(&mut self) {
            let _ = keyring::credential::CredentialApi::delete_password(&self.0);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_ecriture_en_persistance_locale_jamais_itinerante() {
        if !magasin_reel_autorise() {
            return;
        }
        use keyring::credential::CredentialApi;
        use windows::Win32::Security::Credentials::CRED_PERSIST_LOCAL_MACHINE;
        let t = IdentifiantDeTest::nouveau();
        let local = windows_local::IdentifiantLocal { identifiant: t.0.clone(), migrer: true };
        local.set_password("secret-é-1").unwrap();
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_LOCAL_MACHINE));
        // Même format que `keyring` : relu à l'identique par les deux.
        assert_eq!(local.get_password().unwrap(), "secret-é-1");
        assert_eq!(t.0.get_password().unwrap(), "secret-é-1");
        local.set_password("secret-2").unwrap();
        assert_eq!(local.get_password().unwrap(), "secret-2");
        local.delete_password().unwrap();
        assert!(matches!(local.get_password(), Err(keyring::Error::NoEntry)));
        assert_eq!(windows_local::persistance(&t.0.target_name), None);
        // Absent : `NoEntry` (attendu par `supprimer_jusqu_a_absence`).
        assert!(matches!(local.delete_password(), Err(keyring::Error::NoEntry)));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_identifiant_itinerant_reecrit_en_local_a_la_lecture() {
        if !magasin_reel_autorise() {
            return;
        }
        use keyring::credential::CredentialApi;
        use windows::Win32::Security::Credentials::{CRED_PERSIST_ENTERPRISE, CRED_PERSIST_LOCAL_MACHINE};
        let t = IdentifiantDeTest::nouveau();
        // Écrit par `keyring` (versions précédentes) : persistance « entreprise » (itinérante).
        t.0.set_password("ancien").unwrap();
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_ENTERPRISE));
        let local = windows_local::IdentifiantLocal { identifiant: t.0.clone(), migrer: true };
        assert_eq!(local.get_password().unwrap(), "ancien");
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_LOCAL_MACHINE));
        assert_eq!(local.get_password().unwrap(), "ancien");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_entree_systeme_utilise_la_persistance_locale() {
        let e = entree_systeme(ACCOUNT_SECRETS).unwrap();
        assert!(e.get_credential().downcast_ref::<windows_local::IdentifiantLocal>().is_some());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_encoder_decoder_aller_retour_accents() {
        let blob = windows_local::encoder("secret-é-1").unwrap();
        assert_eq!(blob.len(), "secret-é-1".encode_utf16().count() * 2);
        assert_eq!(windows_local::decoder(&blob).unwrap(), "secret-é-1");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_decoder_longueur_impaire_refusee() {
        assert!(matches!(windows_local::decoder(&[0x61, 0x00, 0x62]), Err(keyring::Error::BadEncoding(_))));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_decoder_demi_paire_isolee_refusee() {
        assert!(matches!(windows_local::decoder(&[0x00, 0xD8]), Err(keyring::Error::BadEncoding(_))));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_encoder_limite_du_gestionnaire() {
        assert_eq!(windows_local::encoder(&"a".repeat(1280)).unwrap().len(), 2560);
        assert!(matches!(windows_local::encoder(&"a".repeat(1281)), Err(keyring::Error::TooLong(_, 2560))));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_entree_sans_migration_ne_migre_pas() {
        let e = entree_systeme_sans_migration(ACCOUNT_SECRETS).unwrap();
        let c = e.get_credential().downcast_ref::<windows_local::IdentifiantLocal>().unwrap();
        assert!(!c.migrer);
        let e = entree_systeme(ACCOUNT_SECRETS).unwrap();
        assert!(e.get_credential().downcast_ref::<windows_local::IdentifiantLocal>().unwrap().migrer);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lire_identifiant_absent_rend_none() {
        if !magasin_reel_autorise() {
            return;
        }
        let t = IdentifiantDeTest::nouveau();
        assert!(windows_local::lire(&t.0.target_name).unwrap().is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_passage_en_local_garde_le_secret_plus_recent() {
        if !magasin_reel_autorise() {
            return;
        }
        use keyring::credential::CredentialApi;
        use windows::Win32::Security::Credentials::{CRED_PERSIST_ENTERPRISE, CRED_PERSIST_LOCAL_MACHINE};
        let t = IdentifiantDeTest::nouveau();
        t.0.set_password("ancien").unwrap();
        // Écriture concurrente (autre instance) entre la lecture et la migration.
        t.0.set_password("nouveau").unwrap();
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_ENTERPRISE));
        windows_local::passer_en_local(&t.0).unwrap();
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_LOCAL_MACHINE));
        assert_eq!(t.0.get_password().unwrap(), "nouveau");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lecture_sans_migration_garde_la_persistance() {
        if !magasin_reel_autorise() {
            return;
        }
        use keyring::credential::CredentialApi;
        use windows::Win32::Security::Credentials::CRED_PERSIST_ENTERPRISE;
        let t = IdentifiantDeTest::nouveau();
        t.0.set_password("ancien").unwrap();
        let relecture = windows_local::IdentifiantLocal { identifiant: t.0.clone(), migrer: false };
        assert_eq!(relecture.get_password().unwrap(), "ancien");
        assert_eq!(windows_local::persistance(&t.0.target_name), Some(CRED_PERSIST_ENTERPRISE));
    }
}
