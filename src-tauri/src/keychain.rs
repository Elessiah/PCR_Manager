//! Secrets de PCR Manager dans le trousseau macOS (mode legacy et mode TOTP).
//!
//! Un SEUL élément de trousseau (service `PCRManager`, compte `secrets_v2`) contient la clé de la
//! base et, si le mode TOTP est activé, le secret TOTP. Il est lu au plus une fois par connexion
//! puis gardé en mémoire (effacé à la déconnexion / au verrouillage, et à la libération).
//! Avant ce module, chaque connexion lisait deux éléments distincts, parfois plusieurs fois, et
//! chaque lecture pouvait afficher une demande d'accès au trousseau.
//!
//! La présence du TOTP est signalée par un fichier marqueur NON secret (`totp_actif`) dans le
//! dossier de l'application, pour savoir sans lire le trousseau qu'il faut demander le code.
//! Le marqueur n'est jamais une autorité pour « pas de TOTP » : s'il manque, l'élément est lu et
//! son contenu fait foi (supprimer le marqueur ne permet donc pas d'éviter le code).
//!
//! Migration depuis les anciens éléments (`db_encryption_key`, `totp_secret`) : écriture de
//! l'élément combiné, relecture et comparaison, vérification que la clé ouvre la base, et
//! seulement ensuite suppression des anciens éléments. Un fichier `trousseau_migration_en_cours`
//! rend chaque étape reprenable après un arrêt brutal. En cas d'échec, les anciens éléments sont
//! conservés et utilisés : la clé de la base n'est jamais perdue.
//!
//! Aucun secret n'est journalisé, renvoyé au frontend ni écrit sur disque.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

pub const SERVICE: &str = "PCRManager";
pub const ACCOUNT_SECRETS: &str = "secrets_v2";
pub const LEGACY_ACCOUNT_DB_KEY: &str = "db_encryption_key";
pub const LEGACY_ACCOUNT_TOTP: &str = "totp_secret";
/// Fichier marqueur non secret : le mode TOTP est activé.
pub const TOTP_MARKER_FILE: &str = "totp_actif";
/// Fichier non secret : une migration vers l'élément combiné n'est pas terminée.
pub const MIGRATION_PENDING_FILE: &str = "trousseau_migration_en_cours";

/// Message d'erreur quand le trousseau refuse de livrer un secret de PCR Manager.
pub(crate) const KEYCHAIN_DENIED: &str = "Accès au trousseau macOS refusé. Quittez PCR Manager, relancez-le et, quand macOS demande l'accès au trousseau, saisissez le mot de passe de la session puis cliquez « Toujours autoriser ».";

// ── Abstraction du trousseau (remplaçable en test) ───────────────────────────

/// Erreur d'accès au trousseau autre que « élément absent ». Ne contient jamais de secret.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreError(pub String);

pub trait SecretStore: Send + Sync {
    /// `Ok(None)` = élément absent ; toute autre erreur = refus / trousseau indisponible.
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError>;
    fn set(&self, account: &str, value: &str) -> Result<(), StoreError>;
    /// Supprimer un élément absent n'est pas une erreur.
    fn delete(&self, account: &str) -> Result<(), StoreError>;
}

/// Trousseau réel (crate `keyring`, service `PCRManager`).
pub struct KeyringStore;

fn keyring_error(e: keyring::Error) -> StoreError {
    // `BadEncoding` transporte les octets du secret : jamais formatés.
    match e {
        keyring::Error::BadEncoding(_) => StoreError("contenu non UTF-8".into()),
        other => StoreError(other.to_string()),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(keyring_error)?;
        match entry.get_password() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
        keyring::Entry::new(SERVICE, account)
            .map_err(keyring_error)?
            .set_password(value)
            .map_err(keyring_error)
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        match keyring::Entry::new(SERVICE, account)
            .map_err(keyring_error)?
            .delete_password()
        {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keyring_error(e)),
        }
    }
}

// ── Contenu de l'élément combiné ─────────────────────────────────────────────

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Secrets {
    pub db_key: String,
    #[serde(default)]
    pub totp_secret: Option<String>,
}

impl Drop for Secrets {
    fn drop(&mut self) {
        self.db_key.zeroize();
        if let Some(t) = self.totp_secret.as_mut() {
            t.zeroize();
        }
    }
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets { <masqué> }")
    }
}

impl Secrets {
    fn parse(raw: &str) -> Option<Secrets> {
        let s: Secrets = serde_json::from_str(raw).ok()?;
        if s.db_key.is_empty() {
            return None;
        }
        Some(s)
    }

    fn to_json(&self) -> Zeroizing<String> {
        Zeroizing::new(serde_json::to_string(self).expect("sérialisation de chaînes"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Creation {
    /// Première installation : une clé de base est générée si aucun secret n'existe.
    CreateIfMissing,
    /// Aucun secret → `LoadError::NotFound` (rien n'est créé).
    MustExist,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    NotFound,
    Denied(String),
    Invalid,
}

impl LoadError {
    pub fn message(&self) -> String {
        match self {
            LoadError::NotFound => "Secret non trouvé dans le trousseau".into(),
            LoadError::Denied(detail) => format!("{KEYCHAIN_DENIED} (détail : {detail})"),
            LoadError::Invalid => "Le contenu du trousseau de PCR Manager est illisible : rien n'a été modifié. Restaurez une sauvegarde.".into(),
        }
    }
}

/// Résultat de l'essai d'une clé sur la base du dossier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// La clé ouvre la base (ou la base n'existe pas encore).
    Opens,
    /// La base existe et cette clé ne l'ouvre pas (SQLITE_NOTADB).
    WrongKey,
    /// Impossible de conclure (base verrouillée, erreur d'E/S…) : rien n'est décidé.
    Unknown,
}

/// Essaie une clé sur la base du dossier.
pub type DbProbe = Box<dyn Fn(&Path, &str) -> Probe + Send + Sync>;

// ── Trousseau de l'application ───────────────────────────────────────────────

pub struct Keychain {
    store: Box<dyn SecretStore>,
    dir: PathBuf,
    probe: DbProbe,
    cache: Mutex<Option<Secrets>>,
}

impl Keychain {
    pub fn new(store: Box<dyn SecretStore>, dir: PathBuf, probe: DbProbe) -> Self {
        Self { store, dir, probe, cache: Mutex::new(None) }
    }

    /// Donne accès aux secrets, en lisant le trousseau seulement s'ils ne sont pas en mémoire.
    /// Le verrou est tenu pendant la lecture : deux appels simultanés ne provoquent qu'une demande.
    pub fn with_secrets<R>(
        &self,
        creation: Creation,
        f: impl FnOnce(&Secrets) -> R,
    ) -> Result<R, LoadError> {
        let mut cache = self.cache.lock();
        if cache.is_none() {
            *cache = Some(self.load(creation)?);
        }
        Ok(f(cache.as_ref().expect("chargé ci-dessus")))
    }

    /// Modifie les secrets : écriture, relecture et comparaison, puis mise à jour de la mémoire.
    /// En cas d'échec, l'ancien contenu est réécrit (jamais de suppression de l'élément).
    pub fn update(&self, f: impl FnOnce(&mut Secrets)) -> Result<(), String> {
        let mut cache = self.cache.lock();
        if cache.is_none() {
            *cache = Some(self.load(Creation::CreateIfMissing).map_err(|e| e.message())?);
        }
        let current = cache.as_ref().expect("chargé ci-dessus");
        let mut next = current.clone();
        f(&mut next);
        if let Err(e) = self.write_verified(&next) {
            if self.write_verified(current).is_err() {
                // Contenu réel du trousseau incertain : la mémoire est vidée, la lecture suivante
                // relira l'élément (jamais une mémoire en désaccord avec le trousseau).
                *cache = None;
            }
            return Err(e);
        }
        *cache = Some(next);
        Ok(())
    }

    /// Efface les secrets de la mémoire (déconnexion, verrouillage).
    pub fn forget(&self) {
        *self.cache.lock() = None;
    }

    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.cache.lock().is_some()
    }

    pub fn totp_marker(&self) -> bool {
        self.dir.join(TOTP_MARKER_FILE).exists()
    }

    pub fn set_totp_marker(&self, on: bool) -> std::io::Result<()> {
        let path = self.dir.join(TOTP_MARKER_FILE);
        if on {
            std::fs::create_dir_all(&self.dir)?;
            std::fs::write(path, b"1")
        } else {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }

    fn pending_path(&self) -> PathBuf {
        self.dir.join(MIGRATION_PENDING_FILE)
    }

    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        self.store.get(account).map_err(|e| LoadError::Denied(e.0))
    }

    fn load(&self, creation: Creation) -> Result<Secrets, LoadError> {
        match self.get(ACCOUNT_SECRETS)? {
            Some(raw) => {
                let Some(s) = Secrets::parse(&raw) else {
                    // Élément combiné illisible pendant une migration inachevée : les anciens
                    // éléments, encore présents, font foi (l'élément illisible est réécrit).
                    if self.pending_path().exists() {
                        return self.migrate_from_legacy_only();
                    }
                    return Err(LoadError::Invalid);
                };
                if self.pending_path().exists() {
                    return Ok(self.finish_migration(s));
                }
                Ok(s)
            }
            None => self.migrate(creation),
        }
    }

    /// Comme `migrate`, mais sans jamais générer de clé : sans ancien élément → `Invalid`.
    fn migrate_from_legacy_only(&self) -> Result<Secrets, LoadError> {
        let old_key = self.get(LEGACY_ACCOUNT_DB_KEY)?;
        if old_key.is_none() {
            return Err(LoadError::Invalid);
        }
        let old_totp = self.get(LEGACY_ACCOUNT_TOTP)?;
        let secrets = Secrets {
            db_key: old_key.as_ref().map(|k| k.to_string()).unwrap_or_default(),
            totp_secret: old_totp.as_ref().map(|t| t.to_string()),
        };
        if self.write_verified(&secrets).is_err() {
            return Ok(secrets);
        }
        Ok(self.finish_migration(secrets))
    }

    /// Élément combiné absent : reprise des anciens éléments, ou première installation.
    fn migrate(&self, creation: Creation) -> Result<Secrets, LoadError> {
        let old_key = self.get(LEGACY_ACCOUNT_DB_KEY)?;
        let old_totp = self.get(LEGACY_ACCOUNT_TOTP)?;
        let legacy = old_key.is_some() || old_totp.is_some();
        if !legacy && creation == Creation::MustExist {
            return Err(LoadError::NotFound);
        }
        let secrets = Secrets {
            db_key: match &old_key {
                Some(k) => k.to_string(),
                None => crate::db::generate_db_key(),
            },
            totp_secret: old_totp.as_ref().map(|t| t.to_string()),
        };
        if !legacy {
            // Première installation : la clé doit être enregistrée avant de créer la base.
            self.write_verified(&secrets).map_err(LoadError::Denied)?;
            return Ok(secrets);
        }
        // Le marqueur est posé AVANT l'écriture : un arrêt brutal après l'écriture laisse une
        // migration reprenable. Sans marqueur, on garde simplement les anciens éléments.
        if std::fs::create_dir_all(&self.dir)
            .and_then(|_| std::fs::write(self.pending_path(), b"1"))
            .is_err()
        {
            return Ok(secrets);
        }
        if self.write_verified(&secrets).is_err() {
            return Ok(secrets);
        }
        Ok(self.finish_migration(secrets))
    }

    /// Élément combiné écrit, anciens éléments peut-être encore présents : on vérifie que la clé
    /// combinée ouvre la base avant de supprimer quoi que ce soit.
    fn finish_migration(&self, combined: Secrets) -> Secrets {
        match (self.probe)(&self.dir, &combined.db_key) {
            Probe::Opens => {
                self.cleanup_legacy();
                return combined;
            }
            // Base momentanément inaccessible : on réessaiera à la connexion suivante.
            Probe::Unknown => return combined,
            Probe::WrongKey => {}
        }
        let legacy = self.get(LEGACY_ACCOUNT_DB_KEY);
        let legacy_probe = match &legacy {
            Ok(Some(k)) => Some((self.probe)(&self.dir, k)),
            _ => None,
        };
        if legacy_probe == Some(Probe::Unknown) {
            return combined;
        }
        match legacy {
            Ok(Some(k)) if legacy_probe == Some(Probe::Opens) => {
                // L'élément combiné porte une mauvaise clé : celle de l'ancien élément est rétablie.
                let fixed = Secrets { db_key: k.to_string(), totp_secret: combined.totp_secret.clone() };
                if self.write_verified(&fixed).is_ok() {
                    self.cleanup_legacy();
                }
                fixed
            }
            // Refus d'accès : on réessaiera à la prochaine connexion.
            Err(_) => combined,
            // Aucune clé connue n'ouvre la base : rien n'est supprimé, on arrête de réessayer.
            _ => {
                let _ = std::fs::remove_file(self.pending_path());
                combined
            }
        }
    }

    fn cleanup_legacy(&self) {
        let totp = self.store.delete(LEGACY_ACCOUNT_TOTP);
        let key = self.store.delete(LEGACY_ACCOUNT_DB_KEY);
        if totp.is_ok() && key.is_ok() {
            let _ = std::fs::remove_file(self.pending_path());
        }
    }

    /// Écrit l'élément combiné puis le relit : l'écriture n'est acquise que si la relecture
    /// redonne exactement le même contenu.
    fn write_verified(&self, s: &Secrets) -> Result<(), String> {
        let denied = |e: StoreError| LoadError::Denied(e.0).message();
        self.store.set(ACCOUNT_SECRETS, &s.to_json()).map_err(denied)?;
        match self.store.get(ACCOUNT_SECRETS).map_err(denied)? {
            Some(raw) if Secrets::parse(&raw).as_ref() == Some(s) => Ok(()),
            _ => Err("Vérification de l'écriture dans le trousseau échouée".into()),
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Trousseau factice : jamais d'accès au trousseau réel. Compte les lectures (chaque lecture
    /// réelle peut afficher une demande macOS).
    #[derive(Default)]
    pub(crate) struct FakeStore {
        pub items: Mutex<HashMap<String, String>>,
        pub deny_get: Mutex<HashSet<String>>,
        pub deny_set: Mutex<HashSet<String>>,
        pub deny_delete: Mutex<HashSet<String>>,
        /// Contenu relu à la place de ce qui a été écrit (simule une écriture corrompue).
        pub corrupt_readback: Mutex<Option<String>>,
        pub reads: AtomicUsize,
    }

    impl FakeStore {
        pub fn with(items: &[(&str, &str)]) -> Arc<Self> {
            let s = Self::default();
            for (k, v) in items {
                s.items.lock().insert(k.to_string(), v.to_string());
            }
            Arc::new(s)
        }
        pub fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
        pub fn has(&self, account: &str) -> bool {
            self.items.lock().contains_key(account)
        }
        pub fn combined(&self) -> Option<Secrets> {
            self.items.lock().get(ACCOUNT_SECRETS).and_then(|r| Secrets::parse(r))
        }
    }

    impl SecretStore for Arc<FakeStore> {
        fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.deny_get.lock().contains(account) {
                return Err(StoreError("refus".into()));
            }
            if account == ACCOUNT_SECRETS
                && let Some(c) = self.corrupt_readback.lock().clone()
                && self.items.lock().contains_key(account)
            {
                return Ok(Some(Zeroizing::new(c)));
            }
            Ok(self.items.lock().get(account).cloned().map(Zeroizing::new))
        }
        fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
            if self.deny_set.lock().contains(account) {
                return Err(StoreError("refus".into()));
            }
            self.items.lock().insert(account.into(), value.into());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<(), StoreError> {
            if self.deny_delete.lock().contains(account) {
                return Err(StoreError("refus".into()));
            }
            self.items.lock().remove(account);
            Ok(())
        }
    }

    /// Crée une vraie base SQLCipher chiffrée avec `key` dans `dir`.
    pub(crate) fn make_db(dir: &Path, key: &str) {
        let conn = rusqlite::Connection::open(dir.join("pcr.db")).unwrap();
        conn.execute_batch(&format!("PRAGMA key = '{key}'; CREATE TABLE t(x);")).unwrap();
    }

    pub(crate) fn keychain(store: &Arc<FakeStore>, dir: &Path) -> Keychain {
        Keychain::new(
            Box::new(store.clone()),
            dir.to_path_buf(),
            Box::new(crate::db::key_opens_db),
        )
    }

    pub(crate) fn json(db_key: &str, totp: Option<&str>) -> String {
        Secrets { db_key: db_key.into(), totp_secret: totp.map(Into::into) }.to_json().to_string()
    }

    fn db_key(kc: &Keychain, creation: Creation) -> Result<String, LoadError> {
        kc.with_secrets(creation, |s| s.db_key.clone())
    }

    #[test]
    fn premiere_installation_cree_une_cle_unique_et_la_garde_en_memoire() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        let k1 = db_key(&kc, Creation::CreateIfMissing).unwrap();
        assert_eq!(k1.len(), 64);
        assert_eq!(store.combined().unwrap().db_key, k1);
        let reads = store.reads();
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), k1);
        assert_eq!(store.reads(), reads, "deuxième accès servi par la mémoire");
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn must_exist_sans_aucun_secret_ne_cree_rien() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::NotFound));
        assert!(store.items.lock().is_empty());
        assert!(!kc.is_loaded());
    }

    #[test]
    fn premiere_installation_ecriture_refusee_est_une_erreur() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        store.deny_set.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        assert!(matches!(db_key(&kc, Creation::CreateIfMissing), Err(LoadError::Denied(_))));
        assert!(!kc.is_loaded(), "jamais de clé non enregistrée utilisée");
    }

    #[test]
    fn element_combine_lu_une_seule_fois() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("SECRET")))]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        let totp = kc.with_secrets(Creation::MustExist, |s| s.totp_secret.clone()).unwrap();
        assert_eq!(totp.as_deref(), Some("SECRET"));
        assert_eq!(store.reads(), 1);
    }

    #[test]
    fn element_combine_illisible_n_est_jamais_ecrase() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "pas du json"), (LEGACY_ACCOUNT_DB_KEY, "old")]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing), Err(LoadError::Invalid));
        assert_eq!(store.items.lock().get(ACCOUNT_SECRETS).unwrap(), "pas du json");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn refus_de_lecture_est_une_erreur_denied_avec_message_trousseau() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        store.deny_get.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        let err = db_key(&kc, Creation::CreateIfMissing).unwrap_err();
        assert!(matches!(err, LoadError::Denied(_)));
        assert!(err.message().starts_with(KEYCHAIN_DENIED));
        assert!(!kc.is_loaded());
    }

    #[test]
    fn migration_complete_avec_base_existante() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "SECRET")]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        let c = store.combined().unwrap();
        assert_eq!(c.db_key, "old-key");
        assert_eq!(c.totp_secret.as_deref(), Some("SECRET"));
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());

        // Connexion suivante : une seule lecture.
        let kc2 = keychain(&store, dir.path());
        let before = store.reads();
        db_key(&kc2, Creation::MustExist).unwrap();
        assert_eq!(store.reads() - before, 1);
    }

    #[test]
    fn migration_mode_legacy_sans_totp() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert_eq!(store.combined().unwrap().totp_secret, None);
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn migration_lecture_ancien_totp_refusee_ne_modifie_rien() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        store.deny_get.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let kc = keychain(&store, dir.path());
        assert!(matches!(db_key(&kc, Creation::MustExist), Err(LoadError::Denied(_))));
        assert!(!store.has(ACCOUNT_SECRETS));
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
    }

    #[test]
    fn migration_ecriture_refusee_garde_les_anciens_elements_et_fonctionne() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        store.deny_set.lock().insert(ACCOUNT_SECRETS.into());
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(!store.has(ACCOUNT_SECRETS));

        // Relance : la migration est retentée et réussit.
        store.deny_set.lock().clear();
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::CreateIfMissing).unwrap(), "old-key");
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert_eq!(store.combined().unwrap().db_key, "old-key");
    }

    #[test]
    fn migration_relecture_corrompue_garde_les_anciens_puis_repare() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        *store.corrupt_readback.lock() = Some(json("mauvaise", Some("S")));
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY), "anciens éléments conservés");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());

        // Relance : l'élément combiné porte une mauvaise clé → rétabli depuis l'ancien élément.
        *store.corrupt_readback.lock() = None;
        store.items.lock().insert(ACCOUNT_SECRETS.into(), json("mauvaise", Some("S")));
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist).unwrap(), "old-key");
        let c = store.combined().unwrap();
        assert_eq!(c.db_key, "old-key");
        assert_eq!(c.totp_secret.as_deref(), Some("S"));
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn migration_interrompue_avant_suppression_reprend_au_lancement_suivant() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        // État après un arrêt brutal entre l'écriture et la suppression.
        let store = FakeStore::with(&[
            (LEGACY_ACCOUNT_DB_KEY, "old-key"),
            (LEGACY_ACCOUNT_TOTP, "S"),
            (ACCOUNT_SECRETS, &json("old-key", Some("S"))),
        ]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY) && !store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn migration_interrompue_avant_ecriture_est_refaite() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert_eq!(store.combined().unwrap().db_key, "old-key");
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn suppression_refusee_garde_le_marqueur_et_reessaie() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
        store.deny_delete.lock().clear();
        let kc2 = keychain(&store, dir.path());
        db_key(&kc2, Creation::CreateIfMissing).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn ancienne_cle_qui_n_ouvre_pas_la_base_n_est_jamais_supprimee() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "autre-cle");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY), "clé conservée : jamais de perte");
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists(), "plus de nouvelle tentative");
    }

    #[test]
    fn migration_totp_seul_sans_base_genere_une_cle() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        let k = db_key(&kc, Creation::MustExist).unwrap();
        assert_eq!(k.len(), 64);
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some("S"));
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
    }

    #[test]
    fn update_ecrit_verifie_et_met_a_jour_la_memoire() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("NEW".into())).unwrap();
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some("NEW"));
        assert_eq!(store.combined().unwrap().db_key, "k");
        let t = kc.with_secrets(Creation::MustExist, |s| s.totp_secret.clone()).unwrap();
        assert_eq!(t.as_deref(), Some("NEW"));
    }

    #[test]
    fn update_echoue_garde_l_ancien_contenu_et_ne_supprime_jamais() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("OLD")))]);
        let kc = keychain(&store, dir.path());
        kc.with_secrets(Creation::MustExist, |_| ()).unwrap();
        store.deny_set.lock().insert(ACCOUNT_SECRETS.into());
        assert!(kc.update(|s| s.totp_secret = None).is_err());
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some("OLD"));
        let t = kc.with_secrets(Creation::MustExist, |s| s.totp_secret.clone()).unwrap();
        assert_eq!(t.as_deref(), Some("OLD"));
    }

    #[test]
    fn update_relecture_corrompue_reecrit_l_ancien_contenu() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        kc.with_secrets(Creation::MustExist, |_| ()).unwrap();
        *store.corrupt_readback.lock() = Some(json("x", None));
        assert!(kc.update(|s| s.totp_secret = Some("N".into())).is_err());
        *store.corrupt_readback.lock() = None;
        let c = store.combined().unwrap();
        assert_eq!(c.db_key, "k");
        assert_eq!(c.totp_secret, None);
    }

    #[test]
    fn forget_efface_la_memoire_et_la_lecture_suivante_relit() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        kc.forget();
        assert!(!kc.is_loaded());
        db_key(&kc, Creation::MustExist).unwrap();
        assert_eq!(store.reads(), 2);
    }

    #[test]
    fn marqueur_totp_pose_et_retire() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, &dir.path().join("sous-dossier"));
        assert!(!kc.totp_marker());
        kc.set_totp_marker(true).unwrap();
        assert!(kc.totp_marker());
        kc.set_totp_marker(false).unwrap();
        kc.set_totp_marker(false).unwrap();
        assert!(!kc.totp_marker());
        assert_eq!(store.reads(), 0);
    }

    #[test]
    fn finish_migration_cle_combinee_fausse_et_ancienne_illisible_garde_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("bad", None)), (LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        store.deny_get.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "bad");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists(), "réessai à la connexion suivante");
    }

    #[test]
    fn finish_migration_cle_combinee_fausse_sans_ancienne_retire_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("bad", None))]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "bad");
        assert_eq!(store.combined().unwrap().db_key, "bad");
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn finish_migration_reparation_ecriture_refusee_garde_l_ancienne_cle() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("bad", None)), (LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        store.deny_set.lock().insert(ACCOUNT_SECRETS.into());
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn load_cle_vide_dans_l_element_combine_est_invalide() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, r#"{"db_key":"","totp_secret":null}"#)]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing), Err(LoadError::Invalid));
        assert_eq!(store.items.lock().len(), 1, "rien n'est écrit");
    }

    #[test]
    fn migrate_marqueur_de_migration_impossible_utilise_l_ancienne_cle_sans_ecrire() {
        let dir = tempfile::tempdir().unwrap();
        let file_as_dir = dir.path().join("pas-un-dossier");
        std::fs::write(&file_as_dir, b"x").unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, &file_as_dir);
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
        assert!(!store.has(ACCOUNT_SECRETS));
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn update_trousseau_vide_cree_la_cle_et_le_totp() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        let c = store.combined().unwrap();
        assert_eq!(c.db_key.len(), 64);
        assert_eq!(c.totp_secret.as_deref(), Some("T"));
    }

    #[test]
    fn update_retour_arriere_echoue_vide_la_memoire() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        kc.with_secrets(Creation::MustExist, |_| ()).unwrap();
        *store.corrupt_readback.lock() = Some(json("x", None));
        assert!(kc.update(|s| s.totp_secret = Some("N".into())).is_err());
        assert!(!kc.is_loaded(), "contenu incertain : relu à l'accès suivant");
    }

    #[test]
    fn load_element_illisible_pendant_migration_reprend_les_anciens_elements() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, "{illisible"),
            (LEGACY_ACCOUNT_DB_KEY, "old-key"),
            (LEGACY_ACCOUNT_TOTP, "S"),
        ]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        let c = store.combined().unwrap();
        assert_eq!(c.db_key, "old-key");
        assert_eq!(c.totp_secret.as_deref(), Some("S"));
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn load_element_illisible_pendant_migration_sans_ancienne_cle_reste_invalide() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "{illisible"), (LEGACY_ACCOUNT_TOTP, "S")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::CreateIfMissing), Err(LoadError::Invalid));
        assert_eq!(store.items.lock().get(ACCOUNT_SECRETS).unwrap(), "{illisible");
        assert!(store.has(LEGACY_ACCOUNT_TOTP));
    }

    #[test]
    fn finish_migration_base_inaccessible_ne_supprime_rien_et_garde_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(|_, _| Probe::Unknown));
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn finish_migration_ancienne_cle_non_verifiable_garde_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("bad", None)), (LEGACY_ACCOUNT_DB_KEY, "old")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"1").unwrap();
        let probe = |_: &Path, k: &str| if k == "bad" { Probe::WrongKey } else { Probe::Unknown };
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(probe));
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "bad");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn key_opens_db_distingue_bonne_cle_mauvaise_cle_et_base_absente() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(crate::db::key_opens_db(dir.path(), "x"), Probe::Opens);
        make_db(dir.path(), "bonne");
        assert_eq!(crate::db::key_opens_db(dir.path(), "bonne"), Probe::Opens);
        assert_eq!(crate::db::key_opens_db(dir.path(), "mauvaise"), Probe::WrongKey);
    }

    #[test]
    fn debug_ne_montre_aucun_secret() {
        let s = Secrets { db_key: "CLE-SECRETE".into(), totp_secret: Some("TOTP-SECRET".into()) };
        let d = format!("{s:?}");
        assert!(!d.contains("CLE-SECRETE") && !d.contains("TOTP-SECRET"));
    }

    #[test]
    fn keyring_bad_encoding_ne_formate_pas_les_octets() {
        let e = keyring_error(keyring::Error::BadEncoding(b"SECRET-BYTES".to_vec()));
        assert!(!e.0.contains("SECRET"));
    }
}
