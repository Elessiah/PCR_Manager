//! Secrets de PCR Manager dans le magasin des secrets du système (Gestionnaire d'identifiants
//! Windows, choisi dans `secrets.rs`), enveloppés par Windows Hello et / ou le TPM
//! (`protection_cle.rs`, décorateur du `SecretStore`). Le nom du module (`keychain`, « trousseau »
//! dans les commentaires) vient de la version macOS, retirée au lot W7.
//!
//! Un SEUL élément (service `PCRManager`, compte `secrets_v2`) contient la clé de la
//! base et, si le mode TOTP est activé, le secret TOTP. Il est lu au plus une fois par connexion
//! puis gardé en mémoire (effacé à la déconnexion / au verrouillage, et à la libération).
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
/// Fichier non secret : les anciens éléments de la 1.5.0 encore présents ne suivent plus le
/// secret TOTP actuel (leur mise à jour a été refusée). Ils ne servent alors plus jamais à
/// reconstruire l'élément combiné : un secret remplacé ou révoqué ne revient pas, un code ne
/// disparaît pas.
pub const LEGACY_STALE_FILE: &str = "anciens_elements_perimes";
/// Nombre de suppressions refusées des anciens éléments après lequel on arrête de réessayer.
const MAX_CLEANUP_ATTEMPTS: u32 = 3;

/// Message d'erreur quand le magasin des secrets refuse de livrer un secret de PCR Manager.
pub(crate) const KEYCHAIN_DENIED: &str = "Accès au Gestionnaire d'identifiants Windows refusé : la base reste fermée et rien n'a été modifié. Quittez PCR Manager puis relancez-le ; si le problème persiste, redémarrez Windows.";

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
    /// Relecture de contrôle après une suppression (réinitialisation) : comme `get`, mais ne
    /// modifie jamais l'élément relu (Windows : pas de passage en persistance locale).
    fn relire_apres_suppression(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        self.get(account)
    }
    /// Efface les secrets gardés en mémoire par le magasin (déconnexion, verrouillage).
    fn oublier(&self) {}
}

/// Magasin réel du système (crate `keyring`, service `PCRManager`) : Gestionnaire
/// d'identifiants Windows (magasin par défaut de `keyring` ailleurs, CI Linux seulement).
/// Choix de la plateforme : `secrets.rs`.
pub struct KeyringStore;

pub(crate) fn keyring_error(e: keyring::Error) -> StoreError {
    // `BadEncoding` transporte les octets du secret : jamais formatés.
    match e {
        keyring::Error::BadEncoding(_) => StoreError("contenu non UTF-8".into()),
        other => StoreError(other.to_string()),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        let entry = crate::secrets::entree_systeme(account)?;
        match entry.get_password() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
        crate::secrets::entree_systeme(account)?
            .set_password(value)
            .map_err(keyring_error)
    }

    fn relire_apres_suppression(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        match crate::secrets::entree_systeme_sans_migration(account)?.get_password() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        let entry = crate::secrets::entree_systeme(account)?;
        supprimer_jusqu_a_absence(|| match entry.delete_password() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(keyring_error(e)),
        })
    }
}

/// Nombre maximal de suppressions d'un même compte (doublons dans d'autres trousseaux).
const SUPPRESSIONS_MAX: usize = 16;

/// Supprime un élément jusqu'à ce qu'il soit absent : `supprimer_une_fois` rend `Ok(true)` si une
/// copie a été supprimée, `Ok(false)` si l'élément est absent. Un seul élément est supprimé par
/// appel au magasin du système : des doublons (autres trousseaux) sont supprimés jusqu'au dernier,
/// avec une limite pour ne jamais boucler. Un refus en cours de route est une erreur.
fn supprimer_jusqu_a_absence(
    mut supprimer_une_fois: impl FnMut() -> Result<bool, StoreError>,
) -> Result<(), StoreError> {
    for _ in 0..SUPPRESSIONS_MAX {
        if !supprimer_une_fois()? {
            return Ok(());
        }
    }
    Err(StoreError("éléments en double impossibles à supprimer".into()))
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
    /// Migration inachevée : l'ancien élément `db_encryption_key`, seul à pouvoir confirmer la clé
    /// de la base, est refusé. Base fermée, rien n'est modifié.
    LegacyKeyDenied(String),
    /// Migration inachevée : l'élément combiné et l'ancien élément `db_encryption_key` portent
    /// deux clés différentes, et la base n'a pas pu être ouverte pour savoir laquelle est la
    /// bonne. Base fermée, rien n'est modifié.
    KeyConflictUnverified,
    /// Le marqueur annonce le mode TOTP mais aucun secret TOTP n'est disponible pour reconstruire
    /// l'élément combiné absent ou illisible. Base fermée, rien n'est écrit.
    TotpSecretMissing,
    /// Élément combiné absent ou illisible et anciens éléments périmés (`LEGACY_STALE_FILE`) :
    /// ils ne sont pas réutilisés. Base fermée, rien n'est écrit.
    LegacyStale,
    /// Dossier de données inconnu ou état de réinitialisation invérifiable (dossier illisible) :
    /// trousseau ni lu ni écrit, aucun fichier d'état écrit (jamais dans le dossier courant).
    EtatInverifiable,
    /// Réinitialisation commencée et non terminée (marqueur présent) : vérifié SOUS le verrou des
    /// secrets, juste avant toute lecture du trousseau. Ni lecture, ni migration, ni écriture :
    /// une lecture en attente du verrou pendant l'effacement ne recrée jamais `secrets_v2`.
    ReinitialisationInachevee,
    /// Aucun secret (ni élément combiné, ni ancien élément) alors qu'une base non vide existe
    /// dans le dossier : elle n'a pas été créée sur ce PC (dossier copié depuis l'ancienne
    /// version macOS ou un autre ordinateur) ou sa clé est perdue. Aucune clé n'est générée, la
    /// base n'est ni ouverte ni mise de côté : rien n'est modifié (revue de sécurité W7).
    BaseSansCle,
    /// Dossier copié depuis l'ancienne version macOS (`db::refuser_dossier_mac`) : contrôlé SOUS
    /// le verrou des secrets, avant toute lecture ou migration (revue de sécurité W7, cycle 2).
    DossierMac,
    /// Comme `BaseSansCle`, mais le marqueur du premier lancement est présent : la base a sans
    /// doute été créée par un premier lancement interrompu (clé gardée en mémoire seulement).
    /// Message distinct : l'exception « rien à perdre » n'est jamais montrée pour un dossier sans
    /// ce marqueur (copié d'un autre ordinateur ; revue de sécurité W7, cycle 3). Rien modifié.
    PremierLancementInterrompu,
    /// Premier lancement : le marqueur du premier lancement n'a pas pu être écrit (dossier de
    /// données non inscriptible) ; message `protection_cle::MESSAGE_MARQUEUR_IMPOSSIBLE`, rien créé.
    DossierNonInscriptible(String),
}

/// Message de `LoadError::BaseSansCle`.
pub const MESSAGE_BASE_SANS_CLE: &str = "Le dossier de données contient une base PCR Manager dont la clé n'est pas enregistrée sur ce PC (dossier copié depuis un Mac ou un autre ordinateur, ou clé perdue) : elle ne peut pas être ouverte. Rien n'a été modifié.\n1. Sur l'ordinateur d'origine, faites une sauvegarde chiffrée (.pcrexp).\n2. Sur ce PC, cliquez « Code perdu ? Réinitialiser l'application » : cela efface définitivement ce dossier, d'où l'étape 1.\n3. Importez la sauvegarde .pcrexp.\nSans sauvegarde .pcrexp, ne réinitialisez pas : gardez ce dossier.";

/// Message de `LoadError::PremierLancementInterrompu`.
pub const MESSAGE_PREMIER_LANCEMENT_INTERROMPU: &str = "Le premier lancement de PCR Manager sur ce PC a sans doute été interrompu avant le choix de la méthode de connexion : la base créée à ce moment ne peut plus être ouverte (sa clé n'était gardée qu'en mémoire). Rien n'a été modifié.\nSi ce dossier n'a jamais été copié depuis un autre ordinateur et qu'aucune donnée n'a jamais été saisie dans PCR Manager sur ce PC, cliquez « Code perdu ? Réinitialiser l'application » : rien ne sera perdu.\nSinon, ne réinitialisez pas : faites d'abord une sauvegarde chiffrée (.pcrexp) sur l'ordinateur d'origine, car la réinitialisation efface définitivement ce dossier.";

/// Vrai si `pcr.db` existe et n'est pas vide dans `dir`. Erreur autre que « absent » : `Err`.
fn base_non_vide(dir: &std::path::Path) -> Result<bool, ()> {
    match std::fs::symlink_metadata(dir.join("pcr.db")) {
        Ok(m) => Ok(!m.is_file() || m.len() > 0),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(()),
    }
}

impl LoadError {
    pub fn message(&self) -> String {
        match self {
            LoadError::NotFound => "Secret non trouvé dans le Gestionnaire d'identifiants Windows".into(),
            LoadError::Denied(detail) => format!("{KEYCHAIN_DENIED} (détail : {detail})"),
            LoadError::Invalid => "Le contenu de l'élément de PCR Manager dans le Gestionnaire d'identifiants Windows est illisible : rien n'a été modifié. Restaurez une sauvegarde.".into(),
            LoadError::LegacyKeyDenied(detail) => format!("La clé de la base de données se trouve encore dans l'ancien élément « PCRManager » (compte « db_encryption_key ») du Gestionnaire d'identifiants Windows, dont l'accès est refusé : la base reste fermée et rien n'a été modifié (aucune donnée perdue). Quittez PCR Manager puis relancez-le ; si le problème persiste, redémarrez Windows. (détail : {detail})"),
            LoadError::TotpSecretMissing => "Le code TOTP est activé sur ce PC, mais le secret TOTP est introuvable dans le Gestionnaire d'identifiants Windows (élément « PCRManager », compte « secrets_v2 », absent ou illisible). La base reste fermée et rien n'a été modifié (aucune donnée supprimée) : PCR Manager ne crée jamais de base sans code à la place. Quittez PCR Manager puis relancez-le. Si le message revient, restaurez l'élément « PCRManager » du Gestionnaire d'identifiants Windows (sauvegarde de Windows) ; en dernier recours seulement, « Code perdu ? Réinitialiser l'application » efface définitivement toutes les données de ce PC, puis importez votre dernière sauvegarde chiffrée. Si ce dossier a été copié depuis un Mac (ancienne version macOS de PCR Manager), ne réinitialisez pas avant d'avoir fait une sauvegarde chiffrée (.pcrexp) sur le Mac.".into(),
            LoadError::LegacyStale => "L'élément « PCRManager » (compte « secrets_v2 ») du Gestionnaire d'identifiants Windows est absent ou illisible, et les anciens éléments « db_encryption_key » / « totp_secret » ne correspondent plus au secret TOTP actuel : ils ne sont pas réutilisés. La base reste fermée et rien n'a été modifié (aucune donnée supprimée). Quittez PCR Manager puis relancez-le. Si le message revient, restaurez l'élément « PCRManager » du Gestionnaire d'identifiants Windows (sauvegarde de Windows) ; en dernier recours seulement, « Code perdu ? Réinitialiser l'application » efface définitivement toutes les données de ce PC, puis importez votre dernière sauvegarde chiffrée.".into(),
            LoadError::EtatInverifiable => crate::reinitialisation::MESSAGE_ETAT_INVERIFIABLE.into(),
            LoadError::ReinitialisationInachevee => crate::reinitialisation::MESSAGE_INACHEVEE.into(),
            LoadError::BaseSansCle => MESSAGE_BASE_SANS_CLE.into(),
            LoadError::DossierMac => crate::db::MESSAGE_DOSSIER_MAC.into(),
            LoadError::PremierLancementInterrompu => MESSAGE_PREMIER_LANCEMENT_INTERROMPU.into(),
            LoadError::DossierNonInscriptible(m) => m.clone(),
            LoadError::KeyConflictUnverified => "Migration des secrets de PCR Manager inachevée : la clé de la base enregistrée dans l'élément « secrets_v2 » diffère de celle de l'ancien élément « db_encryption_key », et la base n'a pas pu être ouverte pour savoir laquelle est la bonne (base occupée ou dossier inaccessible). La base reste fermée, rien n'a été modifié et aucune donnée n'est perdue. Fermez les autres programmes qui utilisent la base, vérifiez que le dossier de données de PCR Manager est accessible en écriture, puis relancez PCR Manager.".into(),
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
    /// Faux si le dossier de données de l'application est inconnu : `dir` est alors vide et
    /// jamais utilisé (aucune lecture ni écriture du trousseau, aucun fichier d'état).
    dir_connu: bool,
    probe: DbProbe,
    cache: Mutex<Option<Secrets>>,
}

impl Keychain {
    #[cfg(test)]
    pub fn new(store: Box<dyn SecretStore>, dir: PathBuf, probe: DbProbe) -> Self {
        Self::pour_dossier(store, Some(dir), probe)
    }

    /// Comme `new`, avec un dossier de données peut-être inconnu (`None`) : jamais le dossier
    /// courant à la place ; toute lecture des secrets est alors refusée (`EtatInverifiable`).
    pub fn pour_dossier(store: Box<dyn SecretStore>, dir: Option<PathBuf>, probe: DbProbe) -> Self {
        let dir_connu = dir.is_some();
        Self { store, dir: dir.unwrap_or_default(), dir_connu, probe, cache: Mutex::new(None) }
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
        self.update_with(Creation::CreateIfMissing, f)
    }

    /// Comme `update`, avec la règle de création à appliquer si les secrets doivent être relus
    /// (`MustExist` : jamais de clé de base générée par une relecture).
    pub fn update_with(&self, creation: Creation, f: impl FnOnce(&mut Secrets)) -> Result<(), String> {
        let mut cache = self.cache.lock();
        if cache.is_none() {
            *cache = Some(self.load(creation).map_err(|e| e.message())?);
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
        if next.totp_secret != current.totp_secret {
            self.drop_stale_legacy_totp(&next);
        }
        *cache = Some(next);
        Ok(())
    }

    /// Efface les secrets de la mémoire (déconnexion, verrouillage).
    pub fn forget(&self) {
        *self.cache.lock() = None;
        self.store.oublier();
    }

    /// Contenu actuel de l'élément combiné (JSON), pour l'envelopper par une nouvelle méthode
    /// (lot W2). Jamais journalisé ni renvoyé au frontend.
    pub fn json_actuel(&self, creation: Creation) -> Result<Zeroizing<String>, LoadError> {
        self.with_secrets(creation, |s| s.to_json())
    }

    /// Vrai si le fichier d'état `nom` existe dans le dossier de données (non secret).
    pub fn fichier_present(&self, nom: &str) -> bool {
        self.dir_connu && self.dir.join(nom).is_file()
    }

    /// Vrai si Windows Hello est une méthode de connexion active (lot W2).
    pub fn hello_actif(&self) -> bool {
        self.fichier_present(crate::protection_cle::FICHIER_HELLO)
    }

    /// Réinitialisation complète (lot L) : supprime TOUS les éléments de PCR Manager du trousseau
    /// (élément combiné et anciens éléments) et vide la mémoire. Un élément absent n'est pas une
    /// erreur. Invariant du lot I : jamais d'ancienne clé de base sans son ancien secret TOTP.
    /// L'ancien élément TOTP n'est donc supprimé qu'après l'ancienne clé ; si celle-ci est
    /// refusée, il est conservé (relance nécessaire de toute façon).
    pub fn effacer_elements(&self) -> Result<(), StoreError> {
        let mut cache = self.cache.lock();
        *cache = None;
        // Suppression vérifiée par une relecture : un élément en double (autre trousseau) qui
        // survit ne doit jamais laisser annoncer une réinitialisation réussie. Avec le trousseau
        // réel, `delete` ne rend `Ok` qu'après une recherche « élément absent » dans le même
        // trousseau (`supprimer_jusqu_a_absence`) : la relecture ne trouve alors rien et ne lit
        // aucun secret (aucune lecture supplémentaire). Conservée (cycle data-2/data-3).
        let supprimer = |compte: &str| -> Result<(), StoreError> {
            self.store.delete(compte)?;
            match self.store.relire_apres_suppression(compte)? {
                None => Ok(()),
                Some(_) => Err(StoreError("élément encore présent".into())),
            }
        };
        let mut erreur = None;
        if let Err(e) = supprimer(ACCOUNT_SECRETS) {
            erreur.get_or_insert(e);
        }
        match supprimer(LEGACY_ACCOUNT_DB_KEY) {
            Ok(()) => {
                if let Err(e) = supprimer(LEGACY_ACCOUNT_TOTP) {
                    erreur.get_or_insert(e);
                }
            }
            Err(e) => {
                erreur.get_or_insert(e);
            }
        }
        erreur.map_or(Ok(()), Err)
    }

    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.cache.lock().is_some()
    }

    /// État du dossier de données (`reinitialisation::verifier_dossier`) : `MESSAGE_INACHEVEE`
    /// (réinitialisation commencée, non terminée), `MESSAGE_ETAT_INVERIFIABLE` (dossier inconnu ou
    /// illisible) ou `db::MESSAGE_DOSSIER_MAC` (dossier copié depuis l'ancienne version macOS :
    /// aucun secret lu ni écrit, revue de sécurité W7 cycle 2).
    pub fn etat_reinitialisation(&self) -> Result<(), &'static str> {
        crate::reinitialisation::verifier_dossier(self.dir_connu.then_some(self.dir.as_path()))
    }

    pub fn totp_marker(&self) -> bool {
        self.dir_connu && self.dir.join(TOTP_MARKER_FILE).is_file()
    }

    pub fn set_totp_marker(&self, on: bool) -> std::io::Result<()> {
        if !self.dir_connu {
            return Err(std::io::Error::other("dossier de données inconnu"));
        }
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

    fn legacy_stale(&self) -> bool {
        self.dir.join(LEGACY_STALE_FILE).exists()
    }

    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        self.store.get(account).map_err(|e| LoadError::Denied(e.0))
    }

    /// Ancienne clé de la base, lue pour confirmer ou contredire la clé combinée : un refus garde
    /// la base fermée avec un message qui désigne l'élément à autoriser.
    fn legacy_key_for_check(&self) -> Result<Option<Zeroizing<String>>, LoadError> {
        self.store.get(LEGACY_ACCOUNT_DB_KEY).map_err(|e| LoadError::LegacyKeyDenied(e.0))
    }

    /// Pose le marqueur TOTP avant de supprimer l'ancien élément TOTP : la 1.5.0 ne le posait
    /// pas, et sans lui un élément combiné devenu illisible pourrait être reconstruit sans TOTP.
    /// Faux si le marqueur ne peut pas être posé (l'ancien élément TOTP est alors conservé).
    fn mark_totp_before_legacy_delete(&self) -> bool {
        self.set_totp_marker(true).is_ok()
    }

    fn load(&self, creation: Creation) -> Result<Secrets, LoadError> {
        // Dossier inconnu : ni lecture du trousseau ni migration (qui écrirait des fichiers
        // d'état), jamais dans le dossier courant.
        if !self.dir_connu {
            return Err(LoadError::EtatInverifiable);
        }
        // Réinitialisation (lot L) : contrôle fait ici, sous le verrou des secrets que
        // `effacer_elements` prend aussi. Un appel qui a passé un contrôle antérieur puis attendu
        // le verrou pendant l'effacement trouve le marqueur et ne relit (ni ne migre, ni ne
        // réécrit) jamais les éléments du trousseau, même si l'un d'eux a survécu.
        match self.etat_reinitialisation() {
            Ok(()) => {}
            Err(m) if m == crate::reinitialisation::MESSAGE_INACHEVEE => {
                return Err(LoadError::ReinitialisationInachevee)
            }
            Err(m) if m == crate::db::MESSAGE_DOSSIER_MAC => return Err(LoadError::DossierMac),
            Err(_) => return Err(LoadError::EtatInverifiable),
        }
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
                    return self.finish_migration(s, None);
                }
                Ok(s)
            }
            None => self.migrate(creation),
        }
    }

    /// Comme `migrate`, mais sans jamais générer de clé : sans ancien élément → `Invalid`.
    /// Jamais de reconstruction sans TOTP quand le marqueur annonce le mode TOTP (l'ancien
    /// élément TOTP déjà supprimé ne fait pas disparaître le code).
    fn migrate_from_legacy_only(&self) -> Result<Secrets, LoadError> {
        let old_key = self.get(LEGACY_ACCOUNT_DB_KEY)?;
        let Some(old_key) = old_key else {
            return Err(LoadError::Invalid);
        };
        if self.legacy_stale() {
            return Err(LoadError::LegacyStale);
        }
        let old_totp = self.get(LEGACY_ACCOUNT_TOTP)?;
        if old_totp.is_none() && self.totp_marker() {
            return Err(LoadError::TotpSecretMissing);
        }
        let secrets = Secrets {
            db_key: old_key.to_string(),
            totp_secret: old_totp.as_ref().map(|t| t.to_string()),
        };
        if self.write_verified(&secrets).is_err() {
            return Ok(secrets);
        }
        self.finish_migration(secrets, Some(Some(old_key)))
    }

    /// Élément combiné absent : reprise des anciens éléments, ou première installation.
    /// Exception à `MustExist` (comportement de la 1.5.0 conservé) : ancien élément TOTP sans
    /// ancienne clé de base → une clé est générée ; si une base existe, elle est ensuite mise de
    /// côté (renommée, jamais supprimée) par `open_and_migrate`.
    fn migrate(&self, creation: Creation) -> Result<Secrets, LoadError> {
        let old_key = self.get(LEGACY_ACCOUNT_DB_KEY)?;
        let old_totp = self.get(LEGACY_ACCOUNT_TOTP)?;
        let legacy = old_key.is_some() || old_totp.is_some();
        if !legacy && creation == Creation::MustExist {
            return Err(LoadError::NotFound);
        }
        // Anciens éléments périmés (leur mise à jour après un changement de secret TOTP a été
        // refusée) : jamais réutilisés, un secret remplacé ou révoqué ne revient pas.
        if legacy && self.legacy_stale() {
            return Err(LoadError::LegacyStale);
        }
        // Jamais de reconstruction sans TOTP quand le marqueur annonce le mode TOTP (même règle
        // que `migrate_from_legacy_only`) : l'élément combiné supprimé à côté d'une ancienne clé
        // restante ne doit pas faire disparaître le code.
        if old_key.is_some() && old_totp.is_none() && self.totp_marker() {
            return Err(LoadError::TotpSecretMissing);
        }
        let secrets = Secrets {
            db_key: match &old_key {
                Some(k) => k.to_string(),
                None => crate::db::generate_db_key(),
            },
            totp_secret: old_totp.as_ref().map(|t| t.to_string()),
        };
        if !legacy {
            // Aucun secret mais une base non vide : jamais de nouvelle clé (la base serait mise de
            // côté et remplacée par une base vide sans rien dire) ; refus explicite, rien modifié.
            match base_non_vide(&self.dir) {
                Ok(false) => {}
                Ok(true) if self.dir.join(crate::protection_cle::FICHIER_BASE_SANS_METHODE).exists() => {
                    return Err(LoadError::PremierLancementInterrompu)
                }
                Ok(true) => return Err(LoadError::BaseSansCle),
                Err(()) => return Err(LoadError::EtatInverifiable),
            }
            // Première installation : la clé doit être enregistrée avant de créer la base.
            // Marqueur du premier lancement impossible à écrire : message propre (pas un refus du
            // Gestionnaire d'identifiants), rien n'est créé.
            self.write_verified(&secrets).map_err(|m| {
                if m.starts_with(crate::protection_cle::MESSAGE_MARQUEUR_IMPOSSIBLE) {
                    LoadError::DossierNonInscriptible(m)
                } else {
                    LoadError::Denied(m)
                }
            })?;
            return Ok(secrets);
        }
        // Le marqueur est posé AVANT l'écriture : un arrêt brutal après l'écriture laisse une
        // migration reprenable. Sans marqueur, on garde simplement les anciens éléments.
        if std::fs::create_dir_all(&self.dir)
            .and_then(|_| std::fs::write(self.pending_path(), b"0"))
            .is_err()
        {
            return Ok(secrets);
        }
        if self.write_verified(&secrets).is_err() {
            return Ok(secrets);
        }
        self.finish_migration(secrets, Some(old_key))
    }

    /// Élément combiné écrit, anciens éléments peut-être encore présents : on vérifie que la clé
    /// combinée ouvre la base existante avant de supprimer quoi que ce soit.
    /// Une clé combinée qui n'ouvre pas la base n'est jamais rendue tant qu'une autre clé connue
    /// n'a pas été écartée : sinon la base serait mise de côté avec une clé fausse.
    /// `known_legacy_key` : ancienne clé déjà lue dans cette même lecture (`Some`), pour ne pas
    /// relire l'ancien élément (une lecture de plus) ; `None` : à lire si nécessaire.
    fn finish_migration(
        &self,
        combined: Secrets,
        known_legacy_key: Option<Option<Zeroizing<String>>>,
    ) -> Result<Secrets, LoadError> {
        let legacy_key = || match &known_legacy_key {
            Some(k) => Ok(k.clone()),
            None => self.legacy_key_for_check(),
        };
        if !self.dir.join("pcr.db").exists() {
            // Base absente (déplacée, en cours de restauration…) : aucune vérification possible,
            // rien n'est supprimé ; on réessaiera quand la base existera.
            return Ok(combined);
        }
        match (self.probe)(&self.dir, &combined.db_key) {
            Probe::Opens => {
                self.cleanup_legacy(&combined);
                return Ok(combined);
            }
            // Base momentanément inaccessible : rien n'est supprimé, on réessaiera à la connexion
            // suivante. La clé combinée n'est rendue que si aucune ancienne clé différente ne la
            // contredit : sinon, si elle est fausse, la base serait mise de côté avec elle.
            Probe::Unknown => {
                return match legacy_key()? {
                    Some(k) if k.as_str() != combined.db_key => Err(LoadError::KeyConflictUnverified),
                    _ => Ok(combined),
                };
            }
            Probe::WrongKey => {}
        }
        // L'élément combiné ne porte pas la clé de la base : l'ancienne clé est vérifiée. Tant
        // qu'elle ne peut pas l'être (refus, base occupée), la base reste fermée.
        match legacy_key()? {
            Some(k) => match (self.probe)(&self.dir, &k) {
                Probe::Opens => {
                    // La clé de l'ancien élément est rétablie dans l'élément combiné.
                    let fixed = Secrets { db_key: k.to_string(), totp_secret: combined.totp_secret.clone() };
                    if self.write_verified(&fixed).is_ok() {
                        self.cleanup_legacy(&fixed);
                    }
                    Ok(fixed)
                }
                Probe::Unknown => Err(LoadError::KeyConflictUnverified),
                Probe::WrongKey => self.give_up_migration(combined),
            },
            None => self.give_up_migration(combined),
        }
    }

    /// Aucune clé connue n'ouvre la base (comportement de la 1.5.0 : elle sera mise de côté,
    /// jamais supprimée). On arrête de réessayer. L'ancienne clé de base est toujours conservée
    /// (elle peut encore ouvrir la base mise de côté) ; seul un ancien élément TOTP identique à
    /// celui de l'élément combiné est supprimé (aucune perte, pas d'élément orphelin). Si cet
    /// ancien TOTP ne peut pas être supprimé (lecture ou suppression refusée, marqueur impossible
    /// à poser), la migration reste marquée en cours et compte un essai (`MAX_CLEANUP_ATTEMPTS`).
    fn give_up_migration(&self, combined: Secrets) -> Result<Secrets, LoadError> {
        let totp_left = match self.store.get(LEGACY_ACCOUNT_TOTP) {
            Ok(Some(t)) if Some(t.as_str()) == combined.totp_secret.as_deref() => {
                !(self.mark_totp_before_legacy_delete()
                    && self.store.delete(LEGACY_ACCOUNT_TOTP).is_ok())
            }
            Ok(_) => false,
            Err(_) => true,
        };
        if totp_left {
            self.count_failed_cleanup();
        } else {
            let _ = std::fs::remove_file(self.pending_path());
        }
        Ok(combined)
    }

    /// Un nettoyage des anciens éléments a échoué : un essai de plus est compté dans le fichier
    /// de migration ; après `MAX_CLEANUP_ATTEMPTS` essais au total, on arrête de réessayer.
    fn count_failed_cleanup(&self) {
        let path = self.pending_path();
        let attempts = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0)
            + 1;
        if attempts >= MAX_CLEANUP_ATTEMPTS {
            let _ = std::fs::remove_file(&path);
        } else {
            let _ = std::fs::write(&path, attempts.to_string());
        }
    }

    /// Le secret TOTP vient de changer (nouvelle configuration, révocation) : un ancien élément
    /// TOTP de la 1.5.0 encore présent et différent est périmé. Pour qu'une reconstruction depuis
    /// les anciens éléments ne fasse jamais revenir un secret remplacé ou révoqué :
    /// - nouvelle configuration : l'ancien élément TOTP est RÉÉCRIT avec le nouveau secret, jamais
    ///   supprimé (une ancienne clé de base restante sans ancien TOTP laisserait une 1.5.x
    ///   réinstallée ouvrir la base sans code) ; absent alors que l'ancienne clé de base existe,
    ///   il est créé pour la même raison ;
    /// - révocation : l'ancien élément TOTP est supprimé (plus aucun code voulu).
    ///
    /// En cas d'échec (lecture ou écriture refusée) : la migration n'est plus marquée en cours,
    /// les anciens éléments sont déclarés périmés (`LEGACY_STALE_FILE` : plus jamais utilisés
    /// pour reconstruire l'élément combiné) et l'ancienne clé de base, si elle est identique à
    /// celle de l'élément combiné (aucune perte), est supprimée : une 1.5.x réinstallée ne
    /// trouve alors plus de clé à côté d'un ancien TOTP absent ou périmé. Un ancien TOTP
    /// identique au nouveau est gardé. Réussite : les anciens éléments ne sont plus périmés.
    fn drop_stale_legacy_totp(&self, next: &Secrets) {
        let totp = next.totp_secret.as_deref();
        let synced = match (self.store.get(LEGACY_ACCOUNT_TOTP), totp) {
            (Ok(Some(t)), _) if Some(t.as_str()) == totp => true,
            (Ok(None), None) => true,
            (Ok(Some(_)), None) => self.store.delete(LEGACY_ACCOUNT_TOTP).is_ok(),
            (Ok(Some(_)), Some(new)) => self.store.set(LEGACY_ACCOUNT_TOTP, new).is_ok(),
            (Ok(None), Some(new)) => match self.store.get(LEGACY_ACCOUNT_DB_KEY) {
                Ok(None) => true,
                Ok(Some(_)) => self.store.set(LEGACY_ACCOUNT_TOTP, new).is_ok(),
                Err(_) => false,
            },
            (Err(_), _) => false,
        };
        let stale = self.dir.join(LEGACY_STALE_FILE);
        if synced {
            let _ = std::fs::remove_file(stale);
            return;
        }
        let _ = std::fs::remove_file(self.pending_path());
        let _ = std::fs::create_dir_all(&self.dir).and_then(|_| std::fs::write(&stale, b"1"));
        if let Ok(Some(k)) = self.store.get(LEGACY_ACCOUNT_DB_KEY)
            && k.as_str() == next.db_key
        {
            let _ = self.store.delete(LEGACY_ACCOUNT_DB_KEY);
        }
    }

    /// Supprime les anciens éléments dont la valeur est conservée à l'identique dans l'élément
    /// combiné (vérifié par relecture) : une suppression ne fait donc jamais disparaître une clé
    /// ou un secret. Un ancien élément de valeur différente est conservé. Clé de la base d'abord,
    /// TOTP ensuite : un arrêt entre les deux ne laisse jamais un ancien TOTP absent à côté
    /// d'une ancienne clé qui servirait à reconstruire l'élément sans TOTP.
    /// Si la suppression est refusée : au plus `MAX_CLEANUP_ATTEMPTS` essais au total (premier
    /// essai compris, une lecture à chaque fois), puis les anciens éléments sont laissés en
    /// place.
    fn cleanup_legacy(&self, combined: &Secrets) {
        let done = (|| -> Result<(), ()> {
            let old_key = self.store.get(LEGACY_ACCOUNT_DB_KEY).map_err(|_| ())?;
            if old_key.as_deref().is_some_and(|k| k.as_str() == combined.db_key) {
                self.store.delete(LEGACY_ACCOUNT_DB_KEY).map_err(|_| ())?;
            }
            let old_totp = self.store.get(LEGACY_ACCOUNT_TOTP).map_err(|_| ())?;
            if old_totp.as_deref().is_some_and(|t| Some(t.as_str()) == combined.totp_secret.as_deref()) {
                if !self.mark_totp_before_legacy_delete() {
                    return Err(());
                }
                self.store.delete(LEGACY_ACCOUNT_TOTP).map_err(|_| ())?;
            }
            Ok(())
        })();
        if done.is_ok() {
            let _ = std::fs::remove_file(self.pending_path());
        } else {
            self.count_failed_cleanup();
        }
    }

    /// Écrit l'élément combiné puis le relit : l'écriture n'est acquise que si la relecture
    /// redonne exactement le même contenu.
    fn write_verified(&self, s: &Secrets) -> Result<(), String> {
        let denied = |e: StoreError| {
            if e.0.starts_with(crate::protection_cle::MESSAGE_MARQUEUR_IMPOSSIBLE) {
                e.0
            } else {
                LoadError::Denied(e.0).message()
            }
        };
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
    /// réelle coûte un accès au magasin du système).
    #[derive(Default)]
    pub(crate) struct FakeStore {
        pub items: Mutex<HashMap<String, String>>,
        pub deny_get: Mutex<HashSet<String>>,
        pub deny_set: Mutex<HashSet<String>>,
        pub deny_delete: Mutex<HashSet<String>>,
        /// Copies supplémentaires d'un élément (autres trousseaux) : chaque suppression n'en
        /// retire qu'une, l'élément reste lisible tant qu'il en reste.
        pub doublons: Mutex<HashMap<String, usize>>,
        /// Contenu relu à la place de ce qui a été écrit (simule une écriture corrompue).
        pub corrupt_readback: Mutex<Option<String>>,
        pub reads: AtomicUsize,
        /// Lectures par compte.
        pub reads_by: Mutex<HashMap<String, usize>>,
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
        pub fn reads_of(&self, account: &str) -> usize {
            self.reads_by.lock().get(account).copied().unwrap_or(0)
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
            *self.reads_by.lock().entry(account.to_string()).or_default() += 1;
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
            if let Some(n) = self.doublons.lock().get_mut(account)
                && *n > 0
            {
                *n -= 1;
                return Ok(());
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

    // ── Revue de sécurité W7 : base sans clé connue sur ce PC ──

    #[test]
    fn migrate_base_non_vide_sans_secret_refuse_sans_generer_de_cle() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "cle-d-un-autre-ordinateur");
        let avant = std::fs::read(dir.path().join("pcr.db")).unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());

        let resultat = db_key(&kc, Creation::CreateIfMissing);

        assert_eq!(resultat, Err(LoadError::BaseSansCle));
        assert!(store.items.lock().is_empty(), "aucune clé générée ni enregistrée");
        assert_eq!(std::fs::read(dir.path().join("pcr.db")).unwrap(), avant, "base intacte");
    }

    #[test]
    fn migrate_base_vide_premiere_installation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"").unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());

        let cle = db_key(&kc, Creation::CreateIfMissing).unwrap();

        assert_eq!(store.combined().unwrap().db_key, cle);
    }

    #[test]
    fn migrate_base_non_vide_avec_ancienne_cle_reprend_la_cle() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, dir.path());

        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap(), "old-key");
    }

    // Revue de sécurité W7, cycle 3 : l'exception « rien à perdre » n'est montrée qu'avec le
    // marqueur du premier lancement, jamais pour un dossier copié sans ce marqueur.
    #[test]
    fn migrate_base_non_vide_avec_marqueur_premier_lancement_interrompu() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "cle-perdue");
        std::fs::write(dir.path().join(crate::protection_cle::FICHIER_BASE_SANS_METHODE), b"1").unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());

        let resultat = db_key(&kc, Creation::CreateIfMissing);

        assert_eq!(resultat, Err(LoadError::PremierLancementInterrompu));
        assert!(store.items.lock().is_empty(), "aucune clé générée");
        assert!(dir.path().join("pcr.db").exists());
    }

    #[test]
    fn premier_lancement_interrompu_message_conditionne_a_un_dossier_jamais_copie() {
        let m = LoadError::PremierLancementInterrompu.message();
        assert!(m.contains("Rien n'a été modifié"));
        assert!(m.contains("n'a jamais été copié depuis un autre ordinateur"));
        assert!(m.contains("ne réinitialisez pas"));
    }

    #[test]
    fn base_sans_cle_message_sans_exception_rien_a_perdre() {
        let m = LoadError::BaseSansCle.message();
        assert!(!m.contains("rien ne sera perdu"));
        assert!(!m.contains("ne fait rien perdre"));
    }

    #[test]
    fn base_sans_cle_message_rien_modifie_et_sauvegarde_d_abord() {
        let m = LoadError::BaseSansCle.message();
        assert!(m.starts_with("Le dossier de données contient une base PCR Manager dont la clé"));
        assert!(m.contains("Rien n'a été modifié"));
        assert!(m.contains(".pcrexp"));
        assert!(m.contains("ne réinitialisez pas"));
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
        assert!(store.has(LEGACY_ACCOUNT_TOTP), "base absente : rien n'est supprimé");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());

        // La base créée avec la nouvelle clé s'ouvre : l'ancien élément est supprimé.
        make_db(dir.path(), &k);
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist).unwrap(), k);
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn migration_base_absente_ne_supprime_aucun_ancien_element() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("k", Some("S"))),
            (LEGACY_ACCOUNT_DB_KEY, "k"),
            (LEGACY_ACCOUNT_TOTP, "S"),
        ]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn deux_versions_differentes_l_ancienne_cle_differente_n_est_jamais_supprimee() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "new-key");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("new-key", Some("S"))),
            (LEGACY_ACCOUNT_DB_KEY, "autre-cle"),
            (LEGACY_ACCOUNT_TOTP, "AUTRE"),
        ]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "new-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY), "valeur absente de l'élément combiné : conservée");
        assert!(store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn totp_seul_avec_base_existante_base_mise_de_cote_et_ancien_totp_supprime() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "cle-perdue");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        let k = db_key(&kc, Creation::MustExist).unwrap();
        assert_eq!(k.len(), 64);
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some("S"));
        assert!(!store.has(LEGACY_ACCOUNT_TOTP), "pas d'élément orphelin");
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
        assert!(dir.path().join("pcr.db").exists(), "la base n'est jamais supprimée ici");
    }

    #[test]
    fn suppression_dans_l_ordre_cle_puis_totp() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP),
            "ancienne clé non supprimée : l'ancien TOTP reste aussi");
    }

    #[test]
    fn element_illisible_marqueur_totp_sans_ancien_totp_jamais_reconstruit_sans_totp() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "{illisible"), (LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::TotpSecretMissing));
        assert_eq!(store.items.lock().get(ACCOUNT_SECRETS).unwrap(), "{illisible");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn suppression_refusee_plus_de_nouvelle_tentative_apres_trois_essais() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        for essai in 1..=MAX_CLEANUP_ATTEMPTS {
            assert!(dir.path().join(MIGRATION_PENDING_FILE).exists() || essai == 1);
            let kc = keychain(&store, dir.path());
            assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        }
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists(), "plus de demande à chaque connexion");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY), "rien de perdu : la valeur est dans l'élément combiné");
        assert_eq!(store.combined().unwrap().db_key, "old-key");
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
    fn activation_hello_refusee_sans_session_efface_les_secrets_lus() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("s")))]);
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(kc.is_loaded());
        let r: Result<bool, String> = crate::auth_windows::refuser_sans_session(Err("non connecté".into()), &kc);
        assert_eq!(r.unwrap_err(), "non connecté");
        assert!(!kc.is_loaded());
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
        // Jamais la clé combinée fausse : la base serait mise de côté et, au lancement suivant,
        // la nouvelle base vide « validerait » la suppression de la seule bonne clé.
        assert!(matches!(db_key(&kc, Creation::MustExist), Err(LoadError::LegacyKeyDenied(_))));
        assert!(!kc.is_loaded());
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists(), "réessai à la connexion suivante");

        // Lancement suivant, accès accordé : la bonne clé est rétablie, puis l'ancien élément supprimé.
        store.deny_get.lock().clear();
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist).unwrap(), "old-key");
        assert_eq!(store.combined().unwrap().db_key, "old-key");
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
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
        // Marqueur de migration impossible à écrire (un dossier à sa place) dans un dossier de
        // données lisible (un dossier illisible est refusé dès la lecture : `EtatInverifiable`).
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(MIGRATION_PENDING_FILE)).unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, dir.path());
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
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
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
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        let probe = |_: &Path, k: &str| if k == "bad" { Probe::WrongKey } else { Probe::Unknown };
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(probe));
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::KeyConflictUnverified), "base fermée");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn finish_migration_base_occupee_ancienne_cle_differente_base_fermee() {
        // Clé combinée fausse, base momentanément verrouillée : jamais rendue, sinon la base serait
        // mise de côté une fois le verrou levé alors que l'ancienne clé l'ouvre.
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("bad", None)), (LEGACY_ACCOUNT_DB_KEY, "old")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        let probe = |_: &Path, k: &str| if k == "bad" { Probe::Unknown } else { Probe::Opens };
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(probe));
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::KeyConflictUnverified));
        assert!(!kc.is_loaded());
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert_eq!(store.combined().unwrap().db_key, "bad", "rien n'est réécrit");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn finish_migration_base_occupee_ancienne_cle_refusee_base_fermee_avec_message() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        store.deny_get.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(|_, _| Probe::Unknown));
        let err = db_key(&kc, Creation::MustExist).unwrap_err();
        assert!(matches!(err, LoadError::LegacyKeyDenied(_)));
        assert!(!kc.is_loaded(), "rien en mémoire : la lecture suivante refait la vérification");
        assert_eq!(store.combined().unwrap().db_key, "k", "élément combiné inchangé");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn finish_migration_base_occupee_sans_ancienne_cle_rend_la_cle_combinee() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("S"))), (LEGACY_ACCOUNT_TOTP, "S")]);
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(|_, _| Probe::Unknown));
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        assert!(store.has(LEGACY_ACCOUNT_TOTP), "rien n'est supprimé sans vérification");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn message_ancienne_cle_refusee_designe_l_element_sans_secret() {
        let m = LoadError::LegacyKeyDenied("refus".into()).message();
        assert!(m.contains("db_encryption_key") && m.contains("relancez-le"));
        assert!(m.contains("aucune donnée perdue"));
    }

    #[test]
    fn migration_pose_le_marqueur_totp_avant_de_supprimer_l_ancien_totp() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        assert!(!kc.totp_marker(), "la 1.5.0 ne posait pas le marqueur");
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
        assert!(kc.totp_marker());
    }

    #[test]
    fn migration_legacy_sans_totp_ne_pose_pas_le_marqueur() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key")]);
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(!kc.totp_marker());
    }

    #[test]
    fn abandon_de_migration_pose_le_marqueur_puis_jamais_de_reconstruction_sans_totp() {
        // Ancienne clé qui n'ouvre pas la base : abandon, l'ancienne clé est gardée et l'ancien
        // TOTP identique supprimé. Si l'élément combiné devient illisible avec une migration
        // marquée en cours (arrêt brutal), il n'est jamais reconstruit sans TOTP.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "autre-cle");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && !store.has(LEGACY_ACCOUNT_TOTP));
        assert!(kc.totp_marker());

        store.items.lock().insert(ACCOUNT_SECRETS.into(), "{illisible".into());
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist), Err(LoadError::TotpSecretMissing));
        assert_eq!(store.items.lock().get(ACCOUNT_SECRETS).unwrap(), "{illisible");
    }

    #[test]
    fn marqueur_totp_impossible_a_poser_l_ancien_totp_est_conserve() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        // Un dossier à la place du fichier marqueur : l'écriture échoue.
        std::fs::create_dir(dir.path().join(TOTP_MARKER_FILE)).unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        assert!(!kc.totp_marker(), "un dossier n'est pas un marqueur posé");
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert!(!kc.totp_marker());
        assert!(store.has(LEGACY_ACCOUNT_TOTP), "jamais supprimé sans marqueur posé");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists(), "réessai à la connexion suivante");
    }

    #[test]
    fn migration_base_occupee_ne_relit_pas_l_ancienne_cle() {
        // Première migration, base momentanément verrouillée : l'ancienne clé vient d'être lue,
        // elle n'est pas relue (pas de lecture de plus, pas de refus possible).
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "k"), (LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(|_, _| Probe::Unknown));
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        assert_eq!(store.reads_of(LEGACY_ACCOUNT_DB_KEY), 1);
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP), "rien n'est supprimé");
        assert!(dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn reprise_illisible_base_occupee_ne_relit_pas_l_ancienne_cle() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"x").unwrap();
        std::fs::write(dir.path().join(MIGRATION_PENDING_FILE), b"0").unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "{illisible"), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        let kc = Keychain::new(Box::new(store.clone()), dir.path().to_path_buf(), Box::new(|_, _| Probe::Unknown));
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "k");
        assert_eq!(store.reads_of(LEGACY_ACCOUNT_DB_KEY), 1);
    }

    #[test]
    fn message_conflit_de_cles_explique_la_migration_inachevee() {
        let m = LoadError::KeyConflictUnverified.message();
        assert!(m.contains("secrets_v2") && m.contains("db_encryption_key"));
        assert!(m.contains("aucune donnée n'est perdue"));
    }

    #[test]
    fn abandon_ancien_totp_non_supprimable_garde_la_migration_en_cours() {
        // Aucune clé connue n'ouvre la base, suppression de l'ancien TOTP refusée : la migration
        // reste marquée en cours (essai compté), puis s'arrête après trois essais.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "autre-cle");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let pending = dir.path().join(MIGRATION_PENDING_FILE);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist).unwrap(), "old-key");
        assert_eq!(std::fs::read_to_string(&pending).unwrap(), "1");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
        keychain(&store, dir.path()).with_secrets(Creation::MustExist, |_| ()).unwrap();
        assert_eq!(std::fs::read_to_string(&pending).unwrap(), "2");
        keychain(&store, dir.path()).with_secrets(Creation::MustExist, |_| ()).unwrap();
        assert!(!pending.exists(), "plus de nouvel essai après trois");
    }

    #[test]
    fn abandon_ancien_totp_supprime_retire_la_migration_en_cours() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "autre-cle");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "S")]);
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
    }

    #[test]
    fn nouveau_totp_reecrit_l_ancien_totp_perime() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("S1"))), (LEGACY_ACCOUNT_TOTP, "S1")]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert_eq!(
            store.items.lock().get(LEGACY_ACCOUNT_TOTP).map(String::as_str),
            Some("S2"),
            "un secret remplacé ne peut plus revenir"
        );
        assert_eq!(store.combined().unwrap().totp_secret.as_deref(), Some("S2"));
    }

    #[test]
    fn nouveau_totp_ancienne_cle_restante_l_ancien_totp_n_est_jamais_supprime() {
        // Nettoyage abandonné (anciens éléments restés), puis nouveau secret : l'ancienne clé de
        // base est toujours là ; l'ancien TOTP est réécrit, jamais supprimé (une 1.5.x réinstallée
        // ouvrirait sinon la base sans code).
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("k", Some("S1"))),
            (LEGACY_ACCOUNT_DB_KEY, "k"),
            (LEGACY_ACCOUNT_TOTP, "S1"),
        ]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert_eq!(store.items.lock().get(LEGACY_ACCOUNT_TOTP).map(String::as_str), Some("S2"));
    }

    #[test]
    fn premier_totp_avec_ancienne_cle_restante_cree_l_ancien_totp() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert_eq!(store.items.lock().get(LEGACY_ACCOUNT_TOTP).map(String::as_str), Some("S2"));
    }

    #[test]
    fn premier_totp_sans_ancienne_cle_ne_cree_aucun_ancien_element() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_TOTP) && !store.has(LEGACY_ACCOUNT_DB_KEY));
    }

    #[test]
    fn element_combine_supprime_ancienne_cle_seule_et_marqueur_jamais_reconstruit_sans_totp() {
        // Ancienne clé restante, ancien TOTP absent, mode TOTP annoncé par le marqueur : l'élément
        // combiné supprimé n'est jamais reconstruit sans TOTP (le code ne disparaît pas).
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "k")]);
        let kc = keychain(&store, dir.path());
        kc.set_totp_marker(true).unwrap();
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::TotpSecretMissing));
        assert_eq!(db_key(&kc, Creation::CreateIfMissing), Err(LoadError::TotpSecretMissing));
        assert!(!store.has(ACCOUNT_SECRETS), "rien n'est écrit");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(kc.totp_marker());
    }

    #[test]
    fn revocation_supprime_l_ancien_totp_perime() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("S1"))), (LEGACY_ACCOUNT_TOTP, "S1")]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = None).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_TOTP));
    }

    #[test]
    fn ancien_totp_identique_au_nouveau_est_garde() {
        // Retour au secret précédent (annulation d'une configuration) : l'ancien élément identique
        // est conservé (sa suppression suit la règle du marqueur, dans la migration).
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_TOTP, "S1")]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S1".into())).unwrap();
        assert!(store.has(LEGACY_ACCOUNT_TOTP));
    }

    #[test]
    fn ancien_totp_perime_non_supprimable_jamais_reconstruit() {
        // Migration en cours (suppression de l'ancien TOTP refusée), puis nouveau secret dont la
        // réécriture dans l'ancien élément est refusée : si l'ancien élément reste périmé, la migration n'est plus marquée en cours, et un élément combiné
        // devenu illisible n'est jamais reconstruit avec l'ancien secret.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("k", Some("S1"))),
            (LEGACY_ACCOUNT_DB_KEY, "k"),
            (LEGACY_ACCOUNT_TOTP, "S1"),
        ]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        store.deny_set.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let pending = dir.path().join(MIGRATION_PENDING_FILE);
        std::fs::write(&pending, b"0").unwrap();
        let kc = keychain(&store, dir.path());
        db_key(&kc, Creation::MustExist).unwrap();
        assert!(pending.exists(), "suppression refusée : réessai prévu");
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(!pending.exists());

        store.items.lock().insert(ACCOUNT_SECRETS.into(), "{illisible".into());
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist), Err(LoadError::Invalid));
    }

    #[test]
    fn nouveau_totp_ancien_totp_non_reecrit_jamais_reconstruit_avec_le_secret_remplace() {
        // Anciens éléments restés (nettoyage abandonné), nouveau secret S2 dont la réécriture dans
        // l'ancien TOTP est refusée : l'ancienne clé identique est supprimée, les anciens éléments
        // sont déclarés périmés ; si l'élément combiné disparaît, S1 ne revient jamais.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("k", Some("S1"))),
            (LEGACY_ACCOUNT_DB_KEY, "k"),
            (LEGACY_ACCOUNT_TOTP, "S1"),
        ]);
        store.deny_set.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(dir.path().join(LEGACY_STALE_FILE).exists());
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY), "clé identique conservée dans secrets_v2");
        assert_eq!(store.combined().unwrap().db_key, "k");

        store.items.lock().remove(ACCOUNT_SECRETS);
        let kc2 = keychain(&store, dir.path());
        assert_eq!(db_key(&kc2, Creation::MustExist), Err(LoadError::LegacyStale));
        assert_eq!(db_key(&kc2, Creation::CreateIfMissing), Err(LoadError::LegacyStale));
        assert!(!store.has(ACCOUNT_SECRETS), "rien n'est écrit");
        assert_eq!(store.items.lock().get(LEGACY_ACCOUNT_TOTP).map(String::as_str), Some("S1"));
    }

    #[test]
    fn premier_totp_ancienne_cle_illisible_supprimee_si_identique_ou_perimee() {
        // Ancienne clé restante sans ancien TOTP, TOTP activé : création de l'ancien TOTP refusée.
        // L'ancienne clé identique est supprimée (une 1.5.x réinstallée n'ouvre pas la base sans
        // code) et les anciens éléments ne servent plus à reconstruire sans TOTP.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        store.deny_set.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(!store.has(LEGACY_ACCOUNT_DB_KEY));
        assert!(dir.path().join(LEGACY_STALE_FILE).exists());
    }

    #[test]
    fn ancienne_cle_differente_jamais_supprimee_quand_la_synchro_echoue() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "autre")]);
        store.deny_set.lock().insert(LEGACY_ACCOUNT_TOTP.into());
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert_eq!(store.items.lock().get(LEGACY_ACCOUNT_DB_KEY).map(String::as_str), Some("autre"));
        assert!(dir.path().join(LEGACY_STALE_FILE).exists());

        store.items.lock().remove(ACCOUNT_SECRETS);
        assert_eq!(db_key(&keychain(&store, dir.path()), Creation::CreateIfMissing), Err(LoadError::LegacyStale));
    }

    #[test]
    fn ancienne_cle_refusee_pendant_la_synchro_anciens_elements_perimes() {
        // Lecture de l'ancienne clé refusée (accès refusé) : jamais de silence, les
        // anciens éléments sont déclarés périmés.
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None)), (LEGACY_ACCOUNT_DB_KEY, "k")]);
        store.deny_get.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(dir.path().join(LEGACY_STALE_FILE).exists());
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY), "jamais supprimée sans avoir été comparée");
    }

    #[test]
    fn synchro_reussie_retire_le_fichier_perime() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "k");
        std::fs::write(dir.path().join(LEGACY_STALE_FILE), b"1").unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", Some("S1"))), (LEGACY_ACCOUNT_TOTP, "S1")]);
        let kc = keychain(&store, dir.path());
        kc.update(|s| s.totp_secret = Some("S2".into())).unwrap();
        assert!(!dir.path().join(LEGACY_STALE_FILE).exists());
    }

    #[test]
    fn fichier_perime_sans_ancien_element_premiere_installation_inchangee() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(LEGACY_STALE_FILE), b"1").unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        assert_eq!(db_key(&kc, Creation::MustExist), Err(LoadError::NotFound));
        assert_eq!(db_key(&kc, Creation::CreateIfMissing).unwrap().len(), 64);
    }

    #[test]
    fn update_with_must_exist_ne_genere_jamais_de_cle() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[]);
        let kc = keychain(&store, dir.path());
        assert!(kc.update_with(Creation::MustExist, |s| s.totp_secret = Some("S".into())).is_err());
        assert!(!store.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn messages_totp_introuvable_et_anciens_perimes_sans_secret_ni_invitation_a_base_vide() {
        for m in [LoadError::TotpSecretMissing.message(), LoadError::LegacyStale.message()] {
            assert!(m.contains("secrets_v2") && m.contains("rien n'a été modifié"));
            assert!(!m.contains("Restaurez une sauvegarde."), "pas le message « illisible » générique");
            // Étape sans perte d'abord ; la réinitialisation n'est proposée qu'en dernier recours,
            // avec son effet (l'ancienne clé peut encore ouvrir la base).
            let relance = m.find("relancez-le").expect("relance proposée");
            let reinit = m.find("Réinitialiser l'application").expect("réinitialisation citée");
            assert!(relance < reinit, "relance proposée avant la réinitialisation");
            assert!(m.contains("en dernier recours") && m.contains("efface définitivement"));
        }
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

    #[test]
    fn suppression_jusqu_a_absence_retire_tous_les_doublons_en_un_appel() {
        let mut copies = 3;
        let mut appels = 0;
        let r = super::supprimer_jusqu_a_absence(|| {
            appels += 1;
            if copies > 0 {
                copies -= 1;
                Ok(true)
            } else {
                Ok(false)
            }
        });
        assert!(r.is_ok());
        assert_eq!(copies, 0);
        assert_eq!(appels, 4, "jusqu'à « absent »");
    }

    #[test]
    fn suppression_jusqu_a_absence_limitee() {
        let mut appels = 0;
        let r = super::supprimer_jusqu_a_absence(|| {
            appels += 1;
            Ok(true)
        });
        assert!(r.is_err(), "jamais annoncé supprimé");
        assert_eq!(appels, super::SUPPRESSIONS_MAX);
    }

    #[test]
    fn suppression_jusqu_a_absence_refus_en_cours_de_route() {
        let mut appels = 0;
        let r = super::supprimer_jusqu_a_absence(|| {
            appels += 1;
            if appels == 2 { Err(StoreError("refus".into())) } else { Ok(true) }
        });
        assert!(r.is_err());
        assert_eq!(appels, 2, "arrêt au refus");
        assert!(super::supprimer_jusqu_a_absence(|| Ok(false)).is_ok(), "absent : rien à faire");
    }

    #[test]
    fn message_etat_inverifiable() {
        assert_eq!(LoadError::EtatInverifiable.message(), crate::reinitialisation::MESSAGE_ETAT_INVERIFIABLE);
    }

    #[test]
    fn message_reinitialisation_inachevee() {
        assert_eq!(
            LoadError::ReinitialisationInachevee.message(),
            crate::reinitialisation::MESSAGE_INACHEVEE
        );
    }

    #[test]
    fn marqueur_de_reinitialisation_aucune_lecture_ni_migration_sous_le_verrou() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[(LEGACY_ACCOUNT_DB_KEY, "old-key"), (LEGACY_ACCOUNT_TOTP, "SECRET")]);
        let kc = keychain(&store, dir.path());
        std::fs::write(dir.path().join(crate::reinitialisation::MARQUEUR_REINITIALISATION), b"").unwrap();
        for creation in [Creation::MustExist, Creation::CreateIfMissing] {
            assert_eq!(
                kc.with_secrets(creation, |_| ()).unwrap_err(),
                LoadError::ReinitialisationInachevee
            );
        }
        assert!(kc.update(|s| s.totp_secret = None).is_err());
        assert_eq!(store.reads(), 0, "trousseau jamais lu");
        assert!(!store.has(ACCOUNT_SECRETS), "secrets_v2 jamais recréé depuis les anciens éléments");
        assert!(store.has(LEGACY_ACCOUNT_DB_KEY) && store.has(LEGACY_ACCOUNT_TOTP));
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists(), "aucun fichier d'état écrit");
        assert!(!kc.is_loaded(), "aucun secret en mémoire");
    }

    /// Course reset / lecture : une lecture qui a passé le contrôle de `has_totp_checked` avant
    /// le marqueur puis attendu le verrou des secrets pendant l'effacement (ici : ancienne clé
    /// dont la suppression est refusée) ne recrée jamais `secrets_v2` et ne garde rien en mémoire.
    #[test]
    fn lecture_en_attente_pendant_l_effacement_ne_recree_rien() {
        let dir = tempfile::tempdir().unwrap();
        make_db(dir.path(), "old-key");
        let store = FakeStore::with(&[
            (ACCOUNT_SECRETS, &json("old-key", Some("SECRET"))),
            (LEGACY_ACCOUNT_DB_KEY, "old-key"),
            (LEGACY_ACCOUNT_TOTP, "SECRET"),
        ]);
        store.deny_delete.lock().insert(LEGACY_ACCOUNT_DB_KEY.into());
        let kc = keychain(&store, dir.path());
        let resultat = std::thread::scope(|scope| {
            // Le verrou des secrets est tenu comme pendant `effacer_elements`.
            let mut cache = kc.cache.lock();
            let lecture = scope.spawn(|| crate::auth_totp::has_totp_checked(&kc));
            std::thread::sleep(std::time::Duration::from_millis(100));
            std::fs::write(dir.path().join(crate::reinitialisation::MARQUEUR_REINITIALISATION), b"")
                .unwrap();
            *cache = None;
            store.items.lock().remove(ACCOUNT_SECRETS);
            drop(cache);
            lecture.join().unwrap()
        });
        assert_eq!(resultat, Ok(true), "réinitialisation inachevée : mode protégé");
        assert!(!store.has(ACCOUNT_SECRETS), "secrets_v2 jamais réécrit");
        assert!(!dir.path().join(MIGRATION_PENDING_FILE).exists());
        assert!(!kc.is_loaded(), "aucun secret gardé en mémoire");
    }

    /// Magasin dont la relecture de contrôle (réinitialisation) voit encore l'élément.
    struct RelectureSurvivante(Arc<FakeStore>);

    impl SecretStore for RelectureSurvivante {
        fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
            self.0.get(account)
        }
        fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
            self.0.set(account, value)
        }
        fn delete(&self, account: &str) -> Result<(), StoreError> {
            self.0.delete(account)
        }
        fn relire_apres_suppression(&self, _account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
            Ok(Some(Zeroizing::new("survivant".into())))
        }
    }

    #[test]
    fn effacer_elements_relecture_de_controle_par_relire_apres_suppression() {
        let dir = tempfile::tempdir().unwrap();
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, &json("k", None))]);
        let kc = Keychain::new(
            Box::new(RelectureSurvivante(store.clone())),
            dir.path().to_path_buf(),
            Box::new(|_, _| Probe::Unknown),
        );
        let err = kc.effacer_elements().unwrap_err();
        assert_eq!(err, StoreError("élément encore présent".into()));
        assert_eq!(store.reads_of(ACCOUNT_SECRETS), 0, "jamais relu par `get` (qui peut migrer)");
    }

    #[test]
    fn relire_apres_suppression_par_defaut_comme_get() {
        let store = FakeStore::with(&[(ACCOUNT_SECRETS, "v")]);
        let lu = SecretStore::relire_apres_suppression(&store, ACCOUNT_SECRETS).unwrap();
        assert_eq!(lu.as_deref().map(String::as_str), Some("v"));
    }
}
