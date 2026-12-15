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
//!   `CRED_PERSIST_ENTERPRISE`. Un identifiant déjà écrit en itinérant est réécrit en local à sa
//!   première lecture. Ce n'est pas la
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

/// Magasin réel des secrets de l'application sur cette plateforme.
pub(crate) fn magasin_systeme() -> Box<dyn SecretStore> {
    Box::new(KeyringStore)
}

/// Entrée `account` du magasin du système. Sous Windows et macOS, l'identifiant est construit
/// explicitement (jamais par le choix par défaut de `keyring`), avec le même nom que les versions
/// précédentes : les éléments déjà enregistrés sont retrouvés.
pub(crate) fn entree_systeme(account: &str) -> Result<keyring::Entry, StoreError> {
    #[cfg(target_os = "windows")]
    {
        let identifiant = keyring::windows::WinCredential::new_with_target(None, SERVICE, account)
            .map_err(crate::keychain::keyring_error)?;
        Ok(keyring::Entry::new_with_credential(Box::new(windows_local::IdentifiantLocal(identifiant))))
    }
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
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{PCWSTR, PWSTR};
    use zeroize::Zeroizing;

    /// Lecture et suppression : `WinCredential` (même format, UTF-16 petit-boutiste).
    /// Écriture : `CredWriteW` en `CRED_PERSIST_LOCAL_MACHINE` (jamais itinérant).
    pub(super) struct IdentifiantLocal(pub(super) WinCredential);

    fn large(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn echec(e: windows::core::Error) -> keyring::Error {
        // Code d'erreur Windows seulement : jamais le secret.
        keyring::Error::PlatformFailure(Box::new(e))
    }

    /// Persistance de l'identifiant `cible` (None : absent ou illisible).
    pub(super) fn persistance(cible: &str) -> Option<CRED_PERSIST> {
        let nom = large(cible);
        let mut lu: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: nom terminé par un zéro ; `lu` libéré par `CredFree` après lecture.
        unsafe {
            CredReadW(PCWSTR(nom.as_ptr()), CRED_TYPE_GENERIC, None, &mut lu).ok()?;
            let persistance = (*lu).Persist;
            CredFree(lu as *const _);
            Some(persistance)
        }
    }

    /// Écrit `secret` sous `c.target_name`, en persistance locale (remplace l'existant).
    pub(super) fn ecrire_local(c: &WinCredential, secret: &str) -> keyring::Result<()> {
        let mut cible = large(&c.target_name);
        let mut utilisateur = large(&c.username);
        let mut alias = large(&c.target_alias);
        let mut commentaire = large(&c.comment);
        let blob: Zeroizing<Vec<u8>> = Zeroizing::new(secret.encode_utf16().flat_map(u16::to_le_bytes).collect());
        let identifiant = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(cible.as_mut_ptr()),
            Comment: PWSTR(commentaire.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            TargetAlias: PWSTR(alias.as_mut_ptr()),
            UserName: PWSTR(utilisateur.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: toutes les chaînes et le blob vivent jusqu'à la fin de l'appel.
        unsafe { CredWriteW(&identifiant, 0) }.map_err(echec)
    }

    impl CredentialApi for IdentifiantLocal {
        fn set_password(&self, password: &str) -> keyring::Result<()> {
            ecrire_local(&self.0, password)
        }

        fn get_password(&self) -> keyring::Result<String> {
            let secret = self.0.get_password()?;
            if persistance(&self.0.target_name).is_some_and(|p| p != CRED_PERSIST_LOCAL_MACHINE)
                && let Err(e) = ecrire_local(&self.0, &secret)
            {
                // L'identifiant reste lisible ; nouvelle tentative à la prochaine lecture.
                eprintln!("[secrets] passage en persistance locale impossible : {e:?}");
            }
            Ok(secret)
        }

        fn delete_password(&self) -> keyring::Result<()> {
            self.0.delete_password()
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
        let local = windows_local::IdentifiantLocal(t.0.clone());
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
        let local = windows_local::IdentifiantLocal(t.0.clone());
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
}
