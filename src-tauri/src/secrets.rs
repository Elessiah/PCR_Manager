//! Magasin des secrets du système, selon la plateforme (lot W1).
//!
//! La logique (élément combiné `secrets_v2`, migration, marqueurs) est commune et vit dans
//! `keychain.rs`, derrière le trait `SecretStore`. Ce module choisit **explicitement** le magasin
//! réel de chaque plateforme :
//!
//! - **Windows** : Gestionnaire d'identifiants Windows (identifiant générique
//!   `secrets_v2.PCRManager`, chiffré par DPAPI pour la session de l'utilisateur). Ce n'est pas la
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
        Ok(keyring::Entry::new_with_credential(Box::new(identifiant)))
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
}
