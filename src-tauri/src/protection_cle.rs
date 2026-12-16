//! Protection de la clé de la base sous Windows (lot W2) : Windows Hello et TPM.
//!
//! Deux méthodes de connexion, actives seules ou ensemble (décision W2-Q1 : chacune suffit, la
//! protection vaut alors celle de la plus faible). Chaque méthode active a sa propre copie
//! enveloppée du MÊME contenu (élément combiné `secrets_v2` : clé de la base + secret TOTP) :
//!
//! - **Code TOTP** (`cle_totp.bin`) : clé RSA non exportable du TPM (fournisseur « Microsoft
//!   Platform Crypto Provider », sans code) qui enveloppe une clé AES-256-GCM aléatoire, qui
//!   chiffre le contenu. Refusé sans TPM (sauf fournisseur logiciel de développement,
//!   `debug_assertions` seulement). Le TOTP protège contre une personne au clavier, pas contre un
//!   programme malveillant qui tourne sous le compte de l'utilisateur (`docs/security.md`).
//! - **Windows Hello** (`cle_hello.bin`) : un défi aléatoire de 32 octets (non secret, dans le
//!   fichier) est signé par la clé Hello (`KeyCredentialManager`, vérification de l'utilisateur) ;
//!   KEK = HKDF-SHA256(signature, sel, `PCRManager-win-hello-v1`) chiffre le contenu en
//!   AES-256-GCM ; le résultat est à nouveau enveloppé par une seconde clé TPM non exportable.
//!   Une clé Hello purement logicielle (attestation « non prise en charge ») est refusée.
//!
//! Format versionné (agilité, CLAUDE.md) : `PCRW` | version (1) | algorithme | … ; l'en-tête
//! entier est la donnée authentifiée de chaque couche AES-GCM.
//!
//! Le module se branche dans le point d'extension du lot W1 (`secrets.rs`) en décorateur
//! `SecretStore` : la logique de `keychain.rs` (élément combiné, relecture, migration) reste la
//! même. Ancien élément `secrets_v2` du Gestionnaire d'identifiants (DPAPI seul) : migré vers
//! l'enveloppement, et supprimé seulement après écriture, relecture et ouverture réussie de la
//! base (schéma du lot I). Tant qu'aucune méthode n'est active (premier lancement), la clé reste
//! en mémoire seulement : jamais de clé protégée par DPAPI seul ni en clair sur disque.
//!
//! Tous les appels Hello / TPM passent par le trait `ProtecteurCle` (faux en mémoire pour les
//! tests et la CI, qui n'ont ni Hello ni TPM). Aucun secret n'est journalisé ni renvoyé dans une
//! erreur.

use crate::keychain::{SecretStore, StoreError, ACCOUNT_SECRETS};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use parking_lot::Mutex;
use rand::{RngCore, TryRngCore};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::Zeroizing;

/// Fichier de la méthode « Code TOTP ».
pub const FICHIER_TOTP: &str = "cle_totp.bin";
/// Fichier de la méthode « Windows Hello ».
pub const FICHIER_HELLO: &str = "cle_hello.bin";
/// Fichier non secret : base créée au premier lancement, avant le choix d'une méthode (clé en
/// mémoire seulement). Au lancement suivant, cette base vide (aucune connexion possible, donc
/// aucune donnée saisie) est effacée au lieu d'être mise de côté à chaque démarrage.
pub const FICHIER_BASE_SANS_METHODE: &str = "base_sans_methode";
/// Fichier temporaire de la note du marqueur `FICHIER_BASE_SANS_METHODE`.
const FICHIER_BASE_SANS_METHODE_TMP: &str = "base_sans_methode.tmp";
/// Fichiers d'état de la protection (effacés par la réinitialisation).
pub const FICHIERS_PROTECTION: &[&str] =
    &[FICHIER_TOTP, FICHIER_HELLO, "cle_totp.bin.tmp", "cle_hello.bin.tmp", FICHIER_BASE_SANS_METHODE, FICHIER_BASE_SANS_METHODE_TMP];
/// Windows Hello déjà actif : une nouvelle activation remplacerait la clé Hello du fichier.
pub const MESSAGE_HELLO_DEJA_ACTIF: &str = "Windows Hello est déjà actif sur ce poste.";
/// Marqueur du premier lancement impossible à écrire (dossier de données non inscriptible) :
/// premier lancement refusé, rien n'est créé (revue de sécurité W7, cycle 3).
pub const MESSAGE_MARQUEUR_IMPOSSIBLE: &str = "Le dossier de données de PCR Manager n'est pas accessible en écriture : le premier lancement ne peut pas continuer et rien n'a été créé. Fermez les autres programmes qui pourraient utiliser ce dossier (antivirus, synchronisation), puis relancez PCR Manager. Si le message revient, redémarrez Windows.";
/// Marqueur du premier lancement impossible à retirer avant l'activation de la première
/// méthode : activation refusée, rien n'est modifié (revue de sécurité W7, cycle 3).
pub const MESSAGE_MARQUEUR_BLOQUE: &str = "Un fichier du dossier de données de PCR Manager est bloqué (« base_sans_methode ») : la méthode de connexion n'a pas été activée et rien n'a été modifié. Fermez les autres programmes qui pourraient utiliser ce dossier (antivirus, synchronisation), puis réessayez. Si le message revient, redémarrez Windows.";

/// Nom de la clé TPM de la méthode TOTP.
pub const CLE_TPM_TOTP: &str = "PCRManager-cle-totp";
/// Nom de la clé TPM de la seconde couche de la méthode Hello.
pub const CLE_TPM_HELLO: &str = "PCRManager-cle-hello";
/// Nom de la clé TPM du fichier de référence des échecs du code TOTP (`auth_totp`).
pub const CLE_TPM_ECHECS: &str = "PCRManager-echecs-totp";

const MAGIC: &[u8; 4] = b"PCRW";
const VERSION: u8 = 1;
/// TPM RSA-OAEP-SHA256 enveloppe une clé AES-256-GCM.
const ALGO_TPM: u8 = 1;
/// Hello (signature → HKDF-SHA256 → AES-256-GCM) dans une couche TPM (comme `ALGO_TPM`).
const ALGO_HELLO: u8 = 2;
const INFO_HELLO: &[u8] = b"PCRManager-win-hello-v1";
/// Référence du compteur d'échecs TOTP (valeur du compteur TPM au dernier succès), dans une
/// couche TPM comme `ALGO_TPM`, avec sa propre clé.
const ALGO_ECHECS: u8 = 3;

pub const MESSAGE_HELLO_REQUIS: &str = "Connexion avec Windows Hello requise.";
pub const MESSAGE_TPM_ABSENT: &str = "Aucune puce de sécurité (TPM) utilisable sur ce poste : la clé de la base ne peut pas être protégée. Activez le TPM dans le BIOS ou contactez le service informatique.";
pub const MESSAGE_HELLO_LOGICIEL: &str = "Windows Hello n'utilise pas la puce de sécurité (TPM) de ce poste : la clé Hello est seulement logicielle et n'est pas acceptée. Utilisez le code TOTP, ou faites configurer Windows Hello avec le TPM.";
pub const MESSAGE_DERNIERE_METHODE: &str = "Impossible : il doit toujours rester au moins une méthode de connexion active.";
pub const MESSAGE_PROTECTION_PERDUE: &str = "La clé de la base ne peut plus être déchiffrée (Windows Hello ou la puce de sécurité TPM de ce poste a changé ou n'est plus disponible). La base reste sur le disque, elle n'est jamais supprimée. Réinitialisez l'application (« EFFACER ») puis importez votre dernière sauvegarde chiffrée.";

/// Erreur d'un appel Hello / TPM. Ne contient jamais de secret.
#[derive(Debug, Clone, PartialEq)]
pub struct ErreurProtection(pub String);

/// Résultat de l'attestation de la clé Hello.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attestation {
    /// Clé dans le TPM, attestée.
    Materielle,
    /// Clé purement logicielle : refusée.
    Logicielle,
    /// Attestation impossible pour le moment (souvent hors ligne) : acceptée, la seconde couche
    /// TPM s'applique de toute façon (noté dans `docs/security.md`).
    Inconnue,
}

/// Accès à Windows Hello et au TPM (faux en mémoire dans les tests).
pub trait ProtecteurCle: Send + Sync {
    fn tpm_disponible(&self) -> bool;
    /// Chiffre (RSA-OAEP) au plus 64 octets avec la clé TPM `cle`, créée si elle n'existe pas.
    fn tpm_chiffrer(&self, cle: &str, clair: &[u8]) -> Result<Vec<u8>, ErreurProtection>;
    fn tpm_dechiffrer(&self, cle: &str, chiffre: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection>;
    /// Supprimer une clé absente n'est pas une erreur.
    fn tpm_supprimer(&self, cle: &str) -> Result<(), ErreurProtection>;
    fn hello_disponible(&self) -> bool;
    /// Crée (ou remplace) la clé Hello de l'application et rend son attestation.
    fn hello_creer(&self) -> Result<Attestation, ErreurProtection>;
    /// Signe `defi` avec la clé Hello (demande Windows Hello à l'utilisateur).
    fn hello_signer(&self, defi: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection>;
    /// Supprimer une clé absente n'est pas une erreur.
    fn hello_supprimer(&self) -> Result<(), ErreurProtection>;
    /// Compteur monotone du TPM (échecs du code TOTP, `compteur_tpm.rs`) : valeur actuelle,
    /// `None` s'il n'existe pas encore.
    fn compteur_lire(&self) -> Result<Option<u64>, ErreurProtection>;
    /// Augmente de 1 le compteur existant et rend la nouvelle valeur (ne le crée jamais).
    fn compteur_augmenter(&self) -> Result<u64, ErreurProtection>;
    /// Index du compteur : absent, conforme (exactement nos attributs) ou non conforme.
    fn compteur_etat(&self) -> Result<crate::compteur_tpm::EtatIndex, ErreurProtection>;
    /// Fait créer l'index par l'assistant élevé (confirmation de Windows, invite UAC) et attend
    /// sa fin. `fenetre` : fenêtre parente de la demande (0 : aucune). L'appelant relit ensuite
    /// l'index (`compteur_etat`) : ce retour ne suffit jamais à lui faire confiance.
    fn compteur_creer(&self, fenetre: isize) -> Result<(), ErreurProtection>;
}

fn aleatoire<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::rngs::OsRng.unwrap_err().fill_bytes(&mut b);
    b
}

fn erreur(m: impl Into<String>) -> ErreurProtection {
    ErreurProtection(m.into())
}

fn aes_chiffrer(cle: &[u8; 32], clair: &[u8], aad: &[u8]) -> Vec<u8> {
    let nonce = aleatoire::<12>();
    let c = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle));
    let ct = c
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: clair, aad })
        .expect("AES-GCM : taille dans les limites");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    out
}

fn aes_dechiffrer(cle: &[u8], donnees: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
    if cle.len() != 32 || donnees.len() < 12 + 16 {
        return Err(erreur("contenu enveloppé illisible"));
    }
    let c = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle));
    c.decrypt(Nonce::from_slice(&donnees[..12]), Payload { msg: &donnees[12..], aad })
        .map(Zeroizing::new)
        .map_err(|_| erreur("contenu enveloppé illisible"))
}

/// Couche TPM : `u16 longueur | clé AES enveloppée par le TPM | nonce | chiffré`.
fn tpm_envelopper(
    p: &dyn ProtecteurCle,
    nom: &str,
    clair: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, ErreurProtection> {
    let dek = Zeroizing::new(aleatoire::<32>());
    let enveloppe = p.tpm_chiffrer(nom, dek.as_ref())?;
    let longueur = u16::try_from(enveloppe.len()).map_err(|_| erreur("clé TPM inattendue"))?;
    let mut out = longueur.to_be_bytes().to_vec();
    out.extend_from_slice(&enveloppe);
    out.extend_from_slice(&aes_chiffrer(&dek, clair, aad));
    Ok(out)
}

fn tpm_desenvelopper(
    p: &dyn ProtecteurCle,
    nom: &str,
    donnees: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
    if donnees.len() < 2 {
        return Err(erreur("contenu enveloppé illisible"));
    }
    let n = u16::from_be_bytes([donnees[0], donnees[1]]) as usize;
    if donnees.len() < 2 + n {
        return Err(erreur("contenu enveloppé illisible"));
    }
    let dek = p.tpm_dechiffrer(nom, &donnees[2..2 + n])?;
    aes_dechiffrer(&dek, &donnees[2 + n..], aad)
}

fn entete(algo: u8) -> Vec<u8> {
    let mut e = MAGIC.to_vec();
    e.push(VERSION);
    e.push(algo);
    e
}

/// Vérifie l'en-tête : `PCRW`, version connue, algorithme attendu.
fn lire_entete(donnees: &[u8], algo: u8) -> Result<(), ErreurProtection> {
    if donnees.len() < 6 || &donnees[..4] != MAGIC {
        return Err(erreur("fichier de clé illisible"));
    }
    if donnees[4] != VERSION {
        return Err(erreur("version du fichier de clé inconnue (application plus récente ?)"));
    }
    if donnees[5] != algo {
        return Err(erreur("algorithme du fichier de clé inattendu"));
    }
    Ok(())
}

/// Fichier de la méthode TOTP.
pub fn envelopper_totp(p: &dyn ProtecteurCle, clair: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
    let mut out = entete(ALGO_TPM);
    let corps = tpm_envelopper(p, CLE_TPM_TOTP, clair, &out)?;
    out.extend_from_slice(&corps);
    Ok(out)
}

pub fn desenvelopper_totp(p: &dyn ProtecteurCle, fichier: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
    lire_entete(fichier, ALGO_TPM)?;
    tpm_desenvelopper(p, CLE_TPM_TOTP, &fichier[6..], &fichier[..6])
}

/// Fichier de référence des échecs TOTP : valeur du compteur au dernier succès et index du
/// compteur, authentifiés (AES-GCM, clé enveloppée par le TPM). Une personne au clavier ne peut
/// ni le modifier ni en fabriquer un ; remettre une ancienne copie ne rend qu'une référence plus
/// basse, donc plus d'échecs.
pub fn envelopper_echecs(p: &dyn ProtecteurCle, base: u64) -> Result<Vec<u8>, ErreurProtection> {
    let mut clair = base.to_be_bytes().to_vec();
    clair.extend_from_slice(&crate::compteur_tpm::INDEX_NV.to_be_bytes());
    let mut out = entete(ALGO_ECHECS);
    let corps = tpm_envelopper(p, CLE_TPM_ECHECS, &clair, &out)?;
    out.extend_from_slice(&corps);
    Ok(out)
}

pub fn desenvelopper_echecs(p: &dyn ProtecteurCle, fichier: &[u8]) -> Result<u64, ErreurProtection> {
    lire_entete(fichier, ALGO_ECHECS)?;
    let clair = tpm_desenvelopper(p, CLE_TPM_ECHECS, &fichier[6..], &fichier[..6])?;
    if clair.len() != 12 || clair[8..] != crate::compteur_tpm::INDEX_NV.to_be_bytes() {
        return Err(erreur("référence des échecs illisible"));
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&clair[..8]);
    Ok(u64::from_be_bytes(b))
}

/// KEK de la méthode Hello : HKDF-SHA256(signature, sel, info).
pub fn kek_hello(signature: &[u8], sel: &[u8]) -> Zeroizing<[u8; 32]> {
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(sel), signature);
    let mut kek = Zeroizing::new([0u8; 32]);
    hk.expand(INFO_HELLO, kek.as_mut()).expect("32 octets : longueur valide");
    kek
}

/// En-tête Hello : `PCRW | version | ALGO_HELLO | défi (32) | sel (32)`.
fn entete_hello(defi: &[u8; 32], sel: &[u8; 32]) -> Vec<u8> {
    let mut e = entete(ALGO_HELLO);
    e.extend_from_slice(defi);
    e.extend_from_slice(sel);
    e
}

/// Défi et sel d'un fichier Hello (non secrets).
pub fn defi_et_sel(fichier: &[u8]) -> Result<([u8; 32], [u8; 32]), ErreurProtection> {
    lire_entete(fichier, ALGO_HELLO)?;
    if fichier.len() < 6 + 64 {
        return Err(erreur("fichier de clé illisible"));
    }
    let mut defi = [0u8; 32];
    let mut sel = [0u8; 32];
    defi.copy_from_slice(&fichier[6..38]);
    sel.copy_from_slice(&fichier[38..70]);
    Ok((defi, sel))
}

pub fn envelopper_hello(
    p: &dyn ProtecteurCle,
    kek: &[u8; 32],
    defi: &[u8; 32],
    sel: &[u8; 32],
    clair: &[u8],
) -> Result<Vec<u8>, ErreurProtection> {
    let mut out = entete_hello(defi, sel);
    let interne = Zeroizing::new(aes_chiffrer(kek, clair, &out));
    let corps = tpm_envelopper(p, CLE_TPM_HELLO, &interne, &out)?;
    out.extend_from_slice(&corps);
    Ok(out)
}

pub fn desenvelopper_hello(
    p: &dyn ProtecteurCle,
    kek: &[u8; 32],
    fichier: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
    defi_et_sel(fichier)?;
    let aad = &fichier[..70];
    let interne = tpm_desenvelopper(p, CLE_TPM_HELLO, &fichier[70..], aad)?;
    aes_dechiffrer(kek, &interne, aad)
}

/// Vrai si le contenu JSON de l'élément combiné porte un secret TOTP.
/// Code TOTP d'une installation du lot W1 pas encore migré : Hello n'est pas activé avant.
pub const MESSAGE_TOTP_NON_MIGRE: &str = "Votre code TOTP n'a pas encore pu être protégé par le TPM : relancez PCR Manager et connectez-vous avec votre code avant d'activer Windows Hello.";

/// Champs de l'élément combiné lus pour un contrôle : effacés de la mémoire à la fin (jamais
/// de `serde_json::Value` qui garderait la clé et le secret dans des `String` libérées sans
/// effacement). Chaque champ est rangé dans un `Zeroizing` dès sa lecture : une lecture qui
/// échoue après lui (champ en double, type inattendu) l'efface aussi. Clé (hexadécimal) et
/// secret (base32) n'ont jamais de caractère échappé : aucune copie dans le tampon de serde_json.
#[derive(serde::Deserialize)]
struct ChampsSecrets {
    #[serde(default, deserialize_with = "secret_efface")]
    db_key: Option<Zeroizing<String>>,
    #[serde(default, deserialize_with = "secret_efface")]
    totp_secret: Option<Zeroizing<String>>,
}

fn secret_efface<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Zeroizing<String>>, D::Error> {
    <Option<String> as serde::Deserialize>::deserialize(d).map(|o| o.map(Zeroizing::new))
}

fn porte_totp(json: &str) -> bool {
    serde_json::from_str::<ChampsSecrets>(json).is_ok_and(|c| c.totp_secret.is_some())
}

fn cle_de_base(json: &str) -> Option<Zeroizing<String>> {
    serde_json::from_str::<ChampsSecrets>(json).ok()?.db_key
}

/// Contenu déchiffré en texte, sans copie laissée en mémoire si ce n'est pas de l'UTF-8.
fn texte_dechiffre(c: &[u8]) -> Result<Zeroizing<String>, StoreError> {
    std::str::from_utf8(c)
        .map(|t| Zeroizing::new(t.to_owned()))
        .map_err(|_| StoreError("contenu non UTF-8".into()))
}

/// Essai d'une clé sur la base du dossier (`db::key_opens_db`, remplaçable en test).
pub type Sonde = Box<dyn Fn(&Path, &str) -> crate::keychain::Probe + Send + Sync>;

#[derive(Default)]
struct Memoire {
    /// Aucune méthode active (premier lancement) : contenu gardé en mémoire seulement.
    en_attente: Option<Zeroizing<String>>,
    /// KEK Hello de cette connexion (ré-enveloppe sans nouvelle demande Hello).
    kek_hello: Option<Zeroizing<[u8; 32]>>,
    /// Contenu lu par `deverrouiller_hello`, rendu par la lecture suivante.
    lu_par_hello: Option<Zeroizing<String>>,
    /// Fichier TOTP illisible à la dernière lecture, connexion faite par Hello : signalé dans
    /// Paramètres (code TOTP à reconfigurer) au lieu d'être caché par la copie Hello.
    totp_illisible: bool,
}

/// Méthodes de connexion actives (fichiers présents, non secrets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Methodes {
    pub hello: bool,
    pub totp: bool,
}

/// Décorateur `SecretStore` : l'élément combiné est rangé dans les fichiers enveloppés des
/// méthodes actives ; les autres comptes (anciens éléments de la 1.5.0) passent au magasin du
/// système, ainsi que l'ancien `secrets_v2` (lecture pour la migration, suppression).
pub struct MagasinProtege {
    ancien: Box<dyn SecretStore>,
    protecteur: Arc<dyn ProtecteurCle>,
    dir: Option<PathBuf>,
    sonde: Sonde,
    memoire: Mutex<Memoire>,
}

impl MagasinProtege {
    pub fn new(
        ancien: Box<dyn SecretStore>,
        protecteur: Arc<dyn ProtecteurCle>,
        dir: Option<PathBuf>,
        sonde: Sonde,
    ) -> Self {
        Self { ancien, protecteur, dir, sonde, memoire: Mutex::new(Memoire::default()) }
    }

    pub fn protecteur(&self) -> &dyn ProtecteurCle {
        self.protecteur.as_ref()
    }

    fn dossier(&self) -> Result<&Path, StoreError> {
        self.dir.as_deref().ok_or_else(|| StoreError("dossier de données inconnu".into()))
    }

    fn chemin(&self, nom: &str) -> Result<PathBuf, StoreError> {
        Ok(self.dossier()?.join(nom))
    }

    fn existe(&self, nom: &str) -> bool {
        self.chemin(nom).is_ok_and(|p| p.is_file())
    }

    /// Méthodes dont le fichier enveloppé existe.
    pub fn methodes(&self) -> Methodes {
        Methodes { hello: self.existe(FICHIER_HELLO), totp: self.existe(FICHIER_TOTP) }
    }

    /// Méthodes à proposer à l'écran de connexion : comme `methodes`, plus le code TOTP d'une
    /// installation du lot W1 pas encore migrée (marqueur `totp_actif`, secret encore dans
    /// l'ancien élément DPAPI : la connexion par code le lit et le migre).
    /// Fichier TOTP trouvé illisible à la dernière lecture (connexion faite par Hello).
    pub fn totp_illisible(&self) -> bool {
        self.memoire.lock().totp_illisible
    }

    pub fn methodes_effectives(&self) -> Methodes {
        let m = self.methodes();
        if m.hello || m.totp {
            return m;
        }
        Methodes { hello: false, totp: self.existe(crate::keychain::TOTP_MARKER_FILE) }
    }

    /// Démarrage : un ancien `secrets_v2` avec TOTP (lot W1, DPAPI seul) est migré tout de suite,
    /// avant que l'écran de connexion ne choisisse ce qu'il propose. Rend vrai si un code TOTP
    /// vient d'être migré : sa référence des échecs est alors à poser
    /// (`poser_reference_apres_migration`, hors du fil principal : commandes du TPM).
    pub fn migrer_au_demarrage(&self) -> bool {
        // Réinitialisation inachevée, état invérifiable ou dossier copié depuis l'ancienne
        // version macOS : aucun secret lu ni réécrit, aucun fichier modifié (lot L, revue W7).
        if self.dir.is_none() || crate::reinitialisation::verifier_dossier(self.dir.as_deref()).is_err() {
            return false;
        }
        let m = self.methodes();
        if m.hello || m.totp {
            // Marqueur du premier lancement resté après l'activation d'une méthode (retrait
            // échoué) : retiré, pour qu'une perte ultérieure des fichiers de méthode ne fasse
            // jamais effacer la base remplie (revue de sécurité W7, cycle 2).
            self.retirer_marqueur_sans_methode();
            return false;
        }
        if !self.protecteur.tpm_disponible() {
            return false;
        }
        if let Ok(Some(v)) = self.ancien.get(ACCOUNT_SECRETS) {
            self.migrer_ancien(&v);
            return self.methodes().totp;
        }
        false
    }

    /// Code TOTP du lot W1 migré : référence des échecs posée (aucun échec), sinon la première
    /// connexion la croirait supprimée (attente de 5 min). Appelé sous le verrou de démarrage,
    /// sur un fil à part (le TPM peut faire patienter quelques secondes).
    pub fn poser_reference_apres_migration(&self) {
        if crate::reinitialisation::verifier_dossier(self.dir.as_deref()).is_err() || !self.methodes().totp {
            return;
        }
        if let Some(dir) = self.dir.as_deref() {
            crate::auth_totp::poser_reference_si_absente(dir, self.protecteur.as_ref());
        }
    }

    /// Après une connexion réussie (base ouverte par la clé du contenu enveloppé) : retire
    /// l'ancien `secrets_v2` DPAPI resté après une migration dont la vérification n'avait pas
    /// pu conclure (base occupée au démarrage). Seulement si une méthode est active (jamais la
    /// seule copie) et si la clé de l'ancien élément est la même et ouvre la base (lot I).
    pub fn finir_migration(&self, json: &str) {
        let m = self.methodes();
        if !(m.hello || m.totp) {
            return;
        }
        // Méthode active : un marqueur du premier lancement resté n'a plus lieu d'être.
        self.retirer_marqueur_sans_methode();
        self.retirer_ancien_si_verifie(json);
    }

    /// Vrai si `pcr.db` est la base vide d'un premier lancement non terminé (marqueur posé,
    /// aucune méthode, aucune clé en mémoire ni dans l'ancien élément) : sa clé est perdue.
    ///
    /// Revue de sécurité W7 : le marqueur porte l'en-tête (sel SQLCipher, aléatoire à chaque
    /// création) de la base créée par ce premier lancement (`noter_base_sans_methode`). Une autre
    /// base posée à sa place (dossier copié depuis un Mac ou un autre ordinateur) n'est jamais
    /// effacée. Marqueur « 1 » (arrêt après la création de la clé, avant la note, ou note
    /// impossible) : rien ne prouve que `pcr.db` est la base de ce lancement, elle n'est jamais
    /// effacée (revue W7 cycle 2 ; `migrate` la refuse alors avec `BaseSansCle`). Marqueur ou base
    /// illisible : jamais effacée.
    pub fn base_sans_methode_a_effacer(&self) -> bool {
        let m = self.methodes();
        !m.hello
            && !m.totp
            && self.existe(FICHIER_BASE_SANS_METHODE)
            && self.memoire.lock().en_attente.is_none()
            && matches!(self.ancien.get(ACCOUNT_SECRETS), Ok(None))
            && self.base_est_celle_du_marqueur()
    }

    /// Vrai si `pcr.db` est absente, ou porte l'en-tête noté dans le marqueur (jamais avec le
    /// marqueur « 1 », qui n'en porte pas).
    fn base_est_celle_du_marqueur(&self) -> bool {
        let (Ok(marqueur), Ok(dir)) = (self.chemin(FICHIER_BASE_SANS_METHODE), self.dossier()) else {
            return false;
        };
        let Ok(note) = std::fs::read(marqueur) else {
            return false;
        };
        match std::fs::symlink_metadata(dir.join("pcr.db")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Err(_) => false,
            Ok(_) if note == b"1" => false,
            Ok(_) => entete_base(dir).is_some_and(|e| e.as_bytes() == note.as_slice()),
        }
    }

    /// Note dans le marqueur du premier lancement l'en-tête de la base qui vient d'être créée
    /// avec la clé en attente (aucune méthode encore choisie). Sans effet sinon.
    pub fn noter_base_sans_methode(&self) {
        let m = self.methodes();
        if m.hello || m.totp || self.memoire.lock().en_attente.is_none() {
            return;
        }
        let (Ok(marqueur), Ok(dir)) = (self.chemin(FICHIER_BASE_SANS_METHODE), self.dossier()) else {
            return;
        };
        if !marqueur.is_file() {
            return;
        }
        // Fichier privé neuf (jamais d'écriture à travers un lien) puis remplacement : un arrêt
        // brutal laisse l'ancien marqueur ou le nouveau, jamais aucun.
        let Some(entete) = entete_base(dir) else {
            return;
        };
        let _ = ecrire_marqueur(dir, entete.as_bytes());
    }

    /// Avant l'activation de la PREMIÈRE méthode (aucune méthode active) : retire le marqueur du
    /// premier lancement et rend sa note, pour la reposer si l'activation échoue. Marqueur
    /// illisible ou impossible à retirer : erreur, l'activation est refusée et rien n'est
    /// modifié. Jamais de base remplie sous un marqueur resté : une perte ultérieure des fichiers
    /// de méthode la ferait effacer (revue de sécurité W7, cycle 3).
    fn retirer_marqueur_avant_activation(&self) -> Result<Option<Vec<u8>>, StoreError> {
        let marqueur = self.chemin(FICHIER_BASE_SANS_METHODE)?;
        let bloque = |e: std::io::Error| StoreError(format!("{MESSAGE_MARQUEUR_BLOQUE} (détail : {})", e.kind()));
        let note = match std::fs::read(&marqueur) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(bloque(e)),
        };
        std::fs::remove_file(&marqueur).map_err(bloque)?;
        Ok(Some(note))
    }

    /// Activation échouée : repose le marqueur retiré par `retirer_marqueur_avant_activation`
    /// (la base reste effaçable au lancement suivant). Échec : marqueur absent, la base est alors
    /// refusée comme base sans clé, jamais effacée.
    fn restaurer_marqueur(&self, note: Option<Vec<u8>>) {
        let (Some(note), Ok(dir)) = (note, self.dossier()) else { return };
        if !self.existe(FICHIER_BASE_SANS_METHODE) {
            let _ = ecrire_marqueur(dir, &note);
        }
    }

    /// Efface la base vide d'un premier lancement non terminé (voir `base_sans_methode_a_effacer`)
    /// puis le marqueur. Rend une erreur si un fichier n'a pas pu être effacé.
    pub fn effacer_base_sans_methode(&self) -> Result<(), StoreError> {
        let dir = self.dossier()?;
        for nom in ["pcr.db", "pcr.db-wal", "pcr.db-shm"] {
            match std::fs::remove_file(dir.join(nom)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(StoreError(e.kind().to_string())),
                _ => {}
            }
        }
        self.retirer_marqueur_sans_methode();
        Ok(())
    }

    fn retirer_marqueur_sans_methode(&self) {
        if let Ok(p) = self.chemin(FICHIER_BASE_SANS_METHODE) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Efface les secrets de la mémoire (déconnexion, verrouillage). Le contenu en attente d'une
    /// première méthode est gardé : c'est la seule copie de la clé d'une base encore sans
    /// protection (aucune donnée à protéger tant qu'aucune méthode n'est choisie).
    pub fn oublier(&self) {
        let mut m = self.memoire.lock();
        m.kek_hello = None;
        m.lu_par_hello = None;
    }

    /// Écrit un fichier enveloppé : `.tmp` privé, relu et contrôlé par `verifier`, puis renommé.
    fn ecrire_verifie(
        &self,
        nom: &str,
        octets: &[u8],
        verifier: impl FnOnce(&[u8]) -> bool,
    ) -> Result<(), StoreError> {
        let dir = self.dossier()?;
        std::fs::create_dir_all(dir).map_err(|e| StoreError(e.kind().to_string()))?;
        let tmp = dir.join(format!("{nom}.tmp"));
        let _ = std::fs::remove_file(&tmp);
        crate::fichiers_prives::ecrire_fichier_prive(&tmp, octets)
            .map_err(|e| StoreError(format!("écriture du fichier de clé : {}", e.kind())))?;
        let relu = std::fs::read(&tmp).unwrap_or_default();
        if relu != octets || !verifier(&relu) {
            let _ = std::fs::remove_file(&tmp);
            return Err(StoreError("vérification du fichier de clé échouée".into()));
        }
        crate::fichiers_prives::renommer_durable(&tmp, &dir.join(nom))
            .map_err(|e| StoreError(format!("renommage du fichier de clé : {}", e.kind())))
    }

    fn ecrire_totp(&self, json: &str) -> Result<(), StoreError> {
        if !self.protecteur.tpm_disponible() {
            return Err(StoreError(MESSAGE_TPM_ABSENT.into()));
        }
        let p = self.protecteur.as_ref();
        let f = envelopper_totp(p, json.as_bytes()).map_err(|e| StoreError(e.0))?;
        self.ecrire_verifie(FICHIER_TOTP, &f, |relu| {
            desenvelopper_totp(p, relu).is_ok_and(|c| c.as_slice() == json.as_bytes())
        })
    }

    fn lire_totp(&self) -> Result<Zeroizing<String>, StoreError> {
        let f = std::fs::read(self.chemin(FICHIER_TOTP)?)
            .map_err(|e| StoreError(format!("lecture du fichier de clé : {}", e.kind())))?;
        let c = desenvelopper_totp(self.protecteur.as_ref(), &f)
            .map_err(|e| StoreError(format!("{MESSAGE_PROTECTION_PERDUE} (détail : {})", e.0)))?;
        texte_dechiffre(&c)
    }

    /// KEK Hello de cette connexion, ou nouvelle signature (demande Hello).
    fn kek_courante(&self, fichier: &[u8]) -> Result<Zeroizing<[u8; 32]>, StoreError> {
        if let Some(k) = self.memoire.lock().kek_hello.clone() {
            return Ok(k);
        }
        let (defi, sel) = defi_et_sel(fichier).map_err(|e| StoreError(e.0))?;
        let sig = self.protecteur.hello_signer(&defi).map_err(|e| StoreError(e.0))?;
        let kek = kek_hello(&sig, &sel);
        self.memoire.lock().kek_hello = Some(kek.clone());
        Ok(kek)
    }

    /// Réécrit le fichier Hello existant avec `json` (même défi, même sel, même KEK).
    fn reecrire_hello(&self, json: &str) -> Result<(), StoreError> {
        let actuel = std::fs::read(self.chemin(FICHIER_HELLO)?).map_err(|e| StoreError(e.kind().to_string()))?;
        let (defi, sel) = defi_et_sel(&actuel).map_err(|e| StoreError(e.0))?;
        let kek = self.kek_courante(&actuel)?;
        let p = self.protecteur.as_ref();
        let f = envelopper_hello(p, &kek, &defi, &sel, json.as_bytes()).map_err(|e| StoreError(e.0))?;
        self.ecrire_verifie(FICHIER_HELLO, &f, |relu| {
            desenvelopper_hello(p, &kek, relu).is_ok_and(|c| c.as_slice() == json.as_bytes())
        })
    }

    /// Ancien `secrets_v2` (DPAPI seul) : supprimé seulement si la clé du contenu désormais
    /// enveloppé ouvre la base (schéma du lot I). Sinon conservé (rien n'est perdu).
    fn retirer_ancien_si_verifie(&self, json: &str) {
        let Ok(dir) = self.dossier() else { return };
        let Some(cle) = cle_de_base(json) else { return };
        let Ok(Some(ancien)) = self.ancien.get(ACCOUNT_SECRETS) else { return };
        if cle_de_base(&ancien).as_deref().map(|s| s.as_str()) != Some(cle.as_str()) {
            // Ancien élément d'une autre clé : jamais supprimé ici.
            return;
        }
        if (self.sonde)(dir, &cle) == crate::keychain::Probe::Opens {
            let _ = self.ancien.delete(ACCOUNT_SECRETS);
        }
    }

    /// Active Windows Hello pour `json` (contenu actuel de l'élément combiné) : création de la
    /// clé Hello, contrôle de l'attestation, écriture du fichier, puis test de déchiffrement avec
    /// une SECONDE signature (déterminisme vérifié avant d'en dépendre). Rend vrai si
    /// l'attestation n'a pas pu être vérifiée (avertissement affiché).
    pub fn activer_hello(&self, json: &str) -> Result<bool, StoreError> {
        let p = self.protecteur.as_ref();
        self.dossier()?;
        if !p.tpm_disponible() {
            return Err(StoreError(MESSAGE_TPM_ABSENT.into()));
        }
        if !p.hello_disponible() {
            return Err(StoreError("Windows Hello n'est pas configuré sur ce poste.".into()));
        }
        if self.existe(FICHIER_HELLO) {
            // `hello_creer` remplacerait la clé dont dépend le fichier existant.
            return Err(StoreError(MESSAGE_HELLO_DEJA_ACTIF.into()));
        }
        if porte_totp(json) && !self.existe(FICHIER_TOTP) {
            // Code TOTP encore dans l'ancien élément DPAPI (migration non faite) : l'activation
            // supprimerait cet élément et le code avec lui.
            return Err(StoreError(MESSAGE_TOTP_NON_MIGRE.into()));
        }
        // Première méthode : marqueur du premier lancement retiré AVANT (reposé si échec).
        let note = if self.methodes().totp { None } else { self.retirer_marqueur_avant_activation()? };
        let attestation = match p.hello_creer() {
            Ok(a) => a,
            Err(e) => {
                self.restaurer_marqueur(note);
                return Err(StoreError(e.0));
            }
        };
        if attestation == Attestation::Logicielle {
            let _ = p.hello_supprimer();
            self.restaurer_marqueur(note);
            return Err(StoreError(MESSAGE_HELLO_LOGICIEL.into()));
        }
        let defi = aleatoire::<32>();
        let sel = aleatoire::<32>();
        // Tout échec après la création de la clé Hello (signature annulée, erreur du TPM,
        // écriture ou relecture) retire la clé Hello et la clé TPM : rien ne reste.
        let ecrit = (|| {
            let sig = p.hello_signer(&defi).map_err(|e| StoreError(e.0))?;
            let kek = kek_hello(&sig, &sel);
            let f = envelopper_hello(p, &kek, &defi, &sel, json.as_bytes()).map_err(|e| StoreError(e.0))?;
            self.ecrire_verifie(FICHIER_HELLO, &f, |relu| {
                // Test de déchiffrement avec une nouvelle signature (nouvelle demande Hello).
                p.hello_signer(&defi).is_ok_and(|sig2| {
                    let kek2 = kek_hello(&sig2, &sel);
                    desenvelopper_hello(p, &kek2, relu).is_ok_and(|c| c.as_slice() == json.as_bytes())
                })
            })?;
            Ok(kek)
        })();
        let kek = match ecrit {
            Ok(k) => k,
            Err(e) => {
                let _ = p.hello_supprimer();
                let _ = p.tpm_supprimer(CLE_TPM_HELLO);
                self.restaurer_marqueur(note);
                return Err(e);
            }
        };
        {
            let mut m = self.memoire.lock();
            m.kek_hello = Some(kek);
            m.en_attente = None;
        }
        self.retirer_marqueur_sans_methode();
        self.retirer_ancien_si_verifie(json);
        Ok(attestation == Attestation::Inconnue)
    }

    /// Retire Windows Hello (le code TOTP doit rester actif).
    pub fn retirer_hello(&self) -> Result<(), StoreError> {
        if !self.methodes().totp {
            return Err(StoreError(MESSAGE_DERNIERE_METHODE.into()));
        }
        // Le code TOTP doit vraiment ouvrir la clé avant de retirer la seule autre méthode.
        self.lire_totp()?;
        match std::fs::remove_file(self.chemin(FICHIER_HELLO)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(StoreError(e.kind().to_string()))
            }
            _ => {}
        }
        {
            let mut m = self.memoire.lock();
            m.kek_hello = None;
            m.lu_par_hello = None;
        }
        let _ = self.protecteur.tpm_supprimer(CLE_TPM_HELLO);
        let _ = self.protecteur.hello_supprimer();
        Ok(())
    }

    /// Connexion par Windows Hello : signature du défi (demande Hello), puis déchiffrement. Le
    /// contenu est rendu par la lecture suivante de l'élément combiné (`Keychain`).
    pub fn deverrouiller_hello(&self) -> Result<(), StoreError> {
        let f = std::fs::read(self.chemin(FICHIER_HELLO)?).map_err(|e| StoreError(e.kind().to_string()))?;
        let (defi, sel) = defi_et_sel(&f).map_err(|e| StoreError(e.0))?;
        let sig = self.protecteur.hello_signer(&defi).map_err(|e| StoreError(e.0))?;
        let kek = kek_hello(&sig, &sel);
        let c = desenvelopper_hello(self.protecteur.as_ref(), &kek, &f)
            .map_err(|e| StoreError(format!("{MESSAGE_PROTECTION_PERDUE} (détail : {})", e.0)))?;
        let json = texte_dechiffre(&c)?;
        let mut m = self.memoire.lock();
        m.kek_hello = Some(kek);
        m.lu_par_hello = Some(json);
        Ok(())
    }

    /// Confirmation par Windows Hello (Paramètres) : signature et déchiffrement d'essai, sans
    /// toucher aux secrets déjà en mémoire (une annulation ne déconnecte rien).
    pub fn verifier_hello(&self) -> Result<(), StoreError> {
        let f = std::fs::read(self.chemin(FICHIER_HELLO)?).map_err(|e| StoreError(e.kind().to_string()))?;
        let (defi, sel) = defi_et_sel(&f).map_err(|e| StoreError(e.0))?;
        let sig = self.protecteur.hello_signer(&defi).map_err(|e| StoreError(e.0))?;
        let kek = kek_hello(&sig, &sel);
        desenvelopper_hello(self.protecteur.as_ref(), &kek, &f)
            .map(|_| ())
            .map_err(|e| StoreError(format!("{MESSAGE_PROTECTION_PERDUE} (détail : {})", e.0)))
    }

    /// Ancien `secrets_v2` avec un secret TOTP (installation Windows protégée par DPAPI seul) :
    /// migré vers la méthode TOTP enveloppée par le TPM, puis supprimé après vérification.
    /// Tout échec garde l'ancien élément (aucune perte).
    fn migrer_ancien(&self, json: &str) {
        if !porte_totp(json) || !self.protecteur.tpm_disponible() {
            return;
        }
        if self.ecrire_totp(json).is_ok() {
            self.retirer_ancien_si_verifie(json);
        }
    }
}

/// Écrit le marqueur du premier lancement : fichier privé neuf `.tmp` (jamais à travers un lien,
/// contenu synchronisé) puis renommage durable (`MOVEFILE_WRITE_THROUGH`) : un arrêt brutal
/// laisse l'ancien marqueur ou le nouveau, jamais un marqueur vide.
fn ecrire_marqueur(dir: &Path, contenu: &[u8]) -> std::io::Result<()> {
    let tmp = dir.join(FICHIER_BASE_SANS_METHODE_TMP);
    let _ = std::fs::remove_file(&tmp);
    let r = crate::fichiers_prives::ecrire_fichier_prive(&tmp, contenu)
        .and_then(|_| crate::fichiers_prives::renommer_durable(&tmp, &dir.join(FICHIER_BASE_SANS_METHODE)));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Les 16 premiers octets de `pcr.db` (sel SQLCipher, aléatoire à chaque création) en
/// hexadécimal : identifie une base sans rien en lire d'autre. `None` si illisible ou trop courte.
fn entete_base(dir: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(dir.join("pcr.db")).ok()?;
    let mut entete = [0u8; 16];
    f.read_exact(&mut entete).ok()?;
    Some(entete.iter().map(|b| format!("{b:02x}")).collect())
}

impl SecretStore for MagasinProtege {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        if account != ACCOUNT_SECRETS {
            return self.ancien.get(account);
        }
        self.dossier()?;
        let m = self.methodes();
        if m.totp {
            return match self.lire_totp() {
                Ok(v) => {
                    self.memoire.lock().totp_illisible = false;
                    Ok(Some(v))
                }
                // Chaque méthode suffit seule (W2-Q1) : un fichier TOTP illisible n'empêche
                // jamais la connexion par Windows Hello, dont la copie vient d'être déchiffrée.
                // Signalé (`totp_illisible`) pour que Paramètres propose de reconfigurer le code.
                Err(e) => {
                    let mut mem = self.memoire.lock();
                    match mem.lu_par_hello.clone() {
                        Some(v) if m.hello => {
                            mem.totp_illisible = true;
                            Ok(Some(v))
                        }
                        _ => Err(e),
                    }
                }
            };
        }
        if m.hello {
            return match self.memoire.lock().lu_par_hello.clone() {
                Some(v) => Ok(Some(v)),
                None => Err(StoreError(MESSAGE_HELLO_REQUIS.into())),
            };
        }
        if let Some(v) = self.memoire.lock().en_attente.clone() {
            return Ok(Some(v));
        }
        let ancien = self.ancien.get(ACCOUNT_SECRETS)?;
        if let Some(v) = &ancien {
            self.migrer_ancien(v);
        }
        Ok(ancien)
    }

    fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
        if account != ACCOUNT_SECRETS {
            return self.ancien.set(account, value);
        }
        self.dossier()?;
        let m = self.methodes();
        let totp_voulu = porte_totp(value);
        if !m.hello && !totp_voulu {
            if m.totp {
                return Err(StoreError(MESSAGE_DERNIERE_METHODE.into()));
            }
            // Aucune méthode (premier lancement) : mémoire seulement, jamais DPAPI seul. Le
            // marqueur permet d'effacer au lancement suivant la base vide créée avec cette clé.
            // Marqueur impossible à écrire : refus (aucune base créée), sinon la base vide serait
            // refusée à chaque lancement suivant (revue de sécurité W7, cycle 2).
            // Écriture durable (`.tmp` puis renommage `MOVEFILE_WRITE_THROUGH`) : jamais de base
            // sur le disque sans son marqueur après une coupure (revue W7, cycle 3).
            let dir = self.dossier()?;
            let impossible = |e: std::io::Error| StoreError(format!("{MESSAGE_MARQUEUR_IMPOSSIBLE} (détail : {})", e.kind()));
            std::fs::create_dir_all(dir).map_err(impossible)?;
            if !self.existe(FICHIER_BASE_SANS_METHODE) {
                ecrire_marqueur(dir, b"1").map_err(impossible)?;
            }
            self.memoire.lock().en_attente = Some(Zeroizing::new(value.to_string()));
            return Ok(());
        }
        // Première méthode (code TOTP au premier lancement) : marqueur retiré AVANT.
        let note = if m.hello || m.totp { None } else { self.retirer_marqueur_avant_activation()? };
        let ecrit = (|| {
            if m.hello {
                self.reecrire_hello(value)?;
                self.memoire.lock().lu_par_hello = Some(Zeroizing::new(value.to_string()));
            }
            if totp_voulu {
                self.ecrire_totp(value)?;
            } else if m.totp {
                // Code TOTP retiré, Hello reste actif (vérifié ci-dessus).
                std::fs::remove_file(self.chemin(FICHIER_TOTP)?)
                    .map_err(|e| StoreError(e.kind().to_string()))?;
                let _ = self.protecteur.tpm_supprimer(CLE_TPM_TOTP);
            }
            Ok(())
        })();
        if let Err(e) = ecrit {
            self.restaurer_marqueur(note);
            return Err(e);
        }
        self.memoire.lock().en_attente = None;
        self.retirer_marqueur_sans_methode();
        self.retirer_ancien_si_verifie(value);
        Ok(())
    }

    /// Réinitialisation : fichiers enveloppés, clés TPM, clé Hello, ancien élément et mémoire.
    fn delete(&self, account: &str) -> Result<(), StoreError> {
        if account != ACCOUNT_SECRETS {
            return self.ancien.delete(account);
        }
        *self.memoire.lock() = Memoire::default();
        let mut erreur = None;
        if let Some(dir) = &self.dir {
            for f in FICHIERS_PROTECTION {
                match std::fs::remove_file(dir.join(f)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        erreur.get_or_insert(StoreError(e.kind().to_string()));
                    }
                    _ => {}
                }
            }
        }
        for cle in [CLE_TPM_TOTP, CLE_TPM_HELLO, CLE_TPM_ECHECS] {
            if let Err(e) = self.protecteur.tpm_supprimer(cle) {
                erreur.get_or_insert(StoreError(e.0));
            }
        }
        // Compteur d'échecs TOTP : la référence (fichier d'état) et sa clé TPM sont effacées,
        // ce qui remet les échecs à zéro. L'index du TPM est GARDÉ (décision utilisateur du
        // 16/12/2026) : le supprimer exigerait des droits d'administrateur, et il ne recule
        // jamais ; la configuration suivante du code repart de sa valeur actuelle.
        if let Err(e) = self.protecteur.hello_supprimer() {
            erreur.get_or_insert(StoreError(e.0));
        }
        if let Err(e) = self.ancien.delete(ACCOUNT_SECRETS) {
            erreur.get_or_insert(e);
        }
        erreur.map_or(Ok(()), Err)
    }

    fn relire_apres_suppression(&self, account: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        if account != ACCOUNT_SECRETS {
            return self.ancien.relire_apres_suppression(account);
        }
        let m = self.methodes();
        if m.hello || m.totp || self.memoire.lock().en_attente.is_some() {
            return Ok(Some(Zeroizing::new(String::new())));
        }
        self.ancien.relire_apres_suppression(account)
    }

    fn oublier(&self) {
        MagasinProtege::oublier(self);
    }
}

/// `SecretStore` partagé : le `Keychain` garde une boîte, les commandes gardent l'`Arc`.
pub struct Partage(pub Arc<MagasinProtege>);

impl SecretStore for Partage {
    fn get(&self, a: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        self.0.get(a)
    }
    fn set(&self, a: &str, v: &str) -> Result<(), StoreError> {
        self.0.set(a, v)
    }
    fn delete(&self, a: &str) -> Result<(), StoreError> {
        self.0.delete(a)
    }
    fn relire_apres_suppression(&self, a: &str) -> Result<Option<Zeroizing<String>>, StoreError> {
        self.0.relire_apres_suppression(a)
    }
    fn oublier(&self) {
        self.0.oublier()
    }
}

/// Protecteur sans Hello ni TPM (plateformes autres que Windows : CI Linux).
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct SansProtecteur;

impl ProtecteurCle for SansProtecteur {
    fn tpm_disponible(&self) -> bool {
        false
    }
    fn tpm_chiffrer(&self, _: &str, _: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
    fn tpm_dechiffrer(&self, _: &str, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
    fn tpm_supprimer(&self, _: &str) -> Result<(), ErreurProtection> {
        Ok(())
    }
    fn hello_disponible(&self) -> bool {
        false
    }
    fn hello_creer(&self) -> Result<Attestation, ErreurProtection> {
        Err(erreur("Windows Hello indisponible"))
    }
    fn hello_signer(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
        Err(erreur("Windows Hello indisponible"))
    }
    fn hello_supprimer(&self) -> Result<(), ErreurProtection> {
        Ok(())
    }
    fn compteur_lire(&self) -> Result<Option<u64>, ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
    fn compteur_augmenter(&self) -> Result<u64, ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
    fn compteur_etat(&self) -> Result<crate::compteur_tpm::EtatIndex, ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
    fn compteur_creer(&self, _: isize) -> Result<(), ErreurProtection> {
        Err(erreur("TPM indisponible"))
    }
}

// ── Faux protecteur (tests) ──────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod faux {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Hello et TPM simulés en mémoire : « clés » aléatoires par nom, signature déterministe
    /// (HMAC de la clé Hello), chiffrement réversible seulement avec la même clé.
    pub(crate) struct FauxProtecteur {
        pub tpm: AtomicBool,
        pub hello: AtomicBool,
        pub attestation: Mutex<Attestation>,
        pub cles_tpm: Mutex<HashMap<String, [u8; 32]>>,
        pub cle_hello: Mutex<Option<[u8; 32]>>,
        pub signatures: AtomicUsize,
        pub refuser_signature: AtomicBool,
        /// Signature non déterministe (test du déchiffrement après activation).
        pub signature_instable: AtomicBool,
        pub refuser_suppression: AtomicBool,
        /// Compteur monotone simulé par un faux TPM (mêmes commandes que le vrai).
        pub tpm_nv: crate::compteur_tpm::faux::FauxTpm,
        /// Compteur indisponible (TPM qui refuse l'index, TBS absent).
        pub refuser_compteur: AtomicBool,
        /// TPM défaillant : l'augmentation rend la valeur actuelle sans la faire monter.
        pub compteur_fige: AtomicBool,
        /// Réponse simulée à la confirmation de Windows (invite UAC) de `compteur_creer`.
        pub uac: Mutex<FauxUac>,
        /// Nombre de lancements de l'assistant élevé.
        pub assistants: AtomicUsize,
    }

    /// Comportement simulé de l'invite UAC et de l'assistant élevé.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum FauxUac {
        /// Confirmation acceptée : l'assistant (vrai code, faux TPM) crée l'index.
        Acceptee,
        /// Refus ou annulation (compte sans droits d'administrateur compris).
        Refusee,
        /// Exécutable hors de Program Files (lot W5) : invite jamais affichée.
        HorsProgramFiles,
        /// Assistant terminé avec ce code de sortie sans rien créer.
        Code(u32),
        /// Index créé, puis l'attente de l'assistant échoue (délai dépassé).
        CreePuisErreur,
        /// Index créé, puis le TPM ne répond plus (relecture impossible jusqu'au test suivant).
        CreeMaisEtatIllisible,
    }

    impl FauxProtecteur {
        pub fn new(tpm: bool, hello: bool) -> Arc<Self> {
            Arc::new(Self {
                tpm: AtomicBool::new(tpm),
                hello: AtomicBool::new(hello),
                attestation: Mutex::new(Attestation::Materielle),
                cles_tpm: Mutex::new(HashMap::new()),
                cle_hello: Mutex::new(None),
                signatures: AtomicUsize::new(0),
                refuser_signature: AtomicBool::new(false),
                signature_instable: AtomicBool::new(false),
                refuser_suppression: AtomicBool::new(false),
                // Index déjà créé par l'assistant (cas ordinaire) ; les tests de création le retirent.
                tpm_nv: crate::compteur_tpm::faux::FauxTpm::avec_index(),
                refuser_compteur: AtomicBool::new(false),
                compteur_fige: AtomicBool::new(false),
                uac: Mutex::new(FauxUac::Acceptee),
                assistants: AtomicUsize::new(0),
            })
        }
    }

    impl ProtecteurCle for FauxProtecteur {
        fn tpm_disponible(&self) -> bool {
            self.tpm.load(Ordering::SeqCst)
        }
        fn tpm_chiffrer(&self, cle: &str, clair: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
            if !self.tpm_disponible() {
                return Err(erreur("TPM absent"));
            }
            let k = *self.cles_tpm.lock().entry(cle.to_string()).or_insert_with(aleatoire::<32>);
            Ok(aes_chiffrer(&k, clair, cle.as_bytes()))
        }
        fn tpm_dechiffrer(&self, cle: &str, chiffre: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
            let k = self.cles_tpm.lock().get(cle).copied().ok_or_else(|| erreur("clé TPM absente"))?;
            aes_dechiffrer(&k, chiffre, cle.as_bytes())
        }
        fn tpm_supprimer(&self, cle: &str) -> Result<(), ErreurProtection> {
            if self.refuser_suppression.load(Ordering::SeqCst) {
                return Err(erreur("refus"));
            }
            self.cles_tpm.lock().remove(cle);
            Ok(())
        }
        fn hello_disponible(&self) -> bool {
            self.hello.load(Ordering::SeqCst)
        }
        fn hello_creer(&self) -> Result<Attestation, ErreurProtection> {
            *self.cle_hello.lock() = Some(aleatoire::<32>());
            Ok(*self.attestation.lock())
        }
        fn hello_signer(&self, defi: &[u8]) -> Result<Zeroizing<Vec<u8>>, ErreurProtection> {
            use hmac::{Hmac, Mac};
            self.signatures.fetch_add(1, Ordering::SeqCst);
            if self.refuser_signature.load(Ordering::SeqCst) {
                return Err(erreur("Windows Hello annulé"));
            }
            let k = self.cle_hello.lock().ok_or_else(|| erreur("clé Hello absente"))?;
            let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(&k).expect("clé");
            mac.update(defi);
            if self.signature_instable.load(Ordering::SeqCst) {
                mac.update(&aleatoire::<8>());
            }
            Ok(Zeroizing::new(mac.finalize().into_bytes().to_vec()))
        }
        fn hello_supprimer(&self) -> Result<(), ErreurProtection> {
            if self.refuser_suppression.load(Ordering::SeqCst) {
                return Err(erreur("refus"));
            }
            *self.cle_hello.lock() = None;
            Ok(())
        }
        fn compteur_lire(&self) -> Result<Option<u64>, ErreurProtection> {
            if self.refuser_compteur.load(Ordering::SeqCst) {
                return Err(erreur("compteur indisponible"));
            }
            crate::compteur_tpm::lire(&self.tpm_nv, crate::compteur_tpm::INDEX_NV)
        }
        fn compteur_augmenter(&self) -> Result<u64, ErreurProtection> {
            if self.refuser_compteur.load(Ordering::SeqCst) {
                return Err(erreur("compteur indisponible"));
            }
            if self.compteur_fige.load(Ordering::SeqCst) {
                return crate::compteur_tpm::lire(&self.tpm_nv, crate::compteur_tpm::INDEX_NV)?
                    .ok_or_else(|| erreur("compteur jamais augmenté"));
            }
            crate::compteur_tpm::augmenter(&self.tpm_nv, crate::compteur_tpm::INDEX_NV)
        }
        fn compteur_etat(&self) -> Result<crate::compteur_tpm::EtatIndex, ErreurProtection> {
            if self.refuser_compteur.load(Ordering::SeqCst) {
                return Err(erreur("compteur indisponible"));
            }
            crate::compteur_tpm::etat(&self.tpm_nv, crate::compteur_tpm::INDEX_NV)
        }
        fn compteur_creer(&self, _: isize) -> Result<(), ErreurProtection> {
            self.assistants.fetch_add(1, Ordering::SeqCst);
            match *self.uac.lock() {
                FauxUac::Acceptee => crate::assistant_compteur::interpreter(
                    crate::assistant_compteur::executer(&self.tpm_nv) as u32,
                ),
                FauxUac::Refusee => Err(erreur(crate::assistant_compteur::ERREUR_UAC_REFUSEE)),
                FauxUac::HorsProgramFiles => Err(erreur(crate::assistant_compteur::ERREUR_EMPLACEMENT_NON_PROTEGE)),
                FauxUac::Code(c) => crate::assistant_compteur::interpreter(c),
                FauxUac::CreePuisErreur => {
                    crate::assistant_compteur::executer(&self.tpm_nv);
                    Err(erreur("assistant du compteur sans réponse"))
                }
                FauxUac::CreeMaisEtatIllisible => {
                    crate::assistant_compteur::executer(&self.tpm_nv);
                    self.refuser_compteur.store(true, Ordering::SeqCst);
                    Err(erreur("assistant du compteur sans réponse"))
                }
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::faux::FauxProtecteur;
    use super::*;
    use crate::keychain::tests::{json, make_db, FakeStore};
    use crate::keychain::{Creation, Keychain, Probe};
    use std::sync::atomic::Ordering;

    struct Banc {
        dir: tempfile::TempDir,
        ancien: Arc<FakeStore>,
        p: Arc<FauxProtecteur>,
    }

    impl Banc {
        fn new(tpm: bool, hello: bool, ancien: &[(&str, &str)]) -> Self {
            Banc { dir: tempfile::tempdir().unwrap(), ancien: FakeStore::with(ancien), p: FauxProtecteur::new(tpm, hello) }
        }
        /// Nouveau magasin + trousseau sur le même dossier (simule un redémarrage).
        fn ouvrir(&self) -> (Arc<MagasinProtege>, Keychain) {
            let m = Arc::new(MagasinProtege::new(
                Box::new(self.ancien.clone()),
                self.p.clone(),
                Some(self.dir.path().to_path_buf()),
                Box::new(crate::db::key_opens_db),
            ));
            let kc = Keychain::new(
                Box::new(Partage(m.clone())),
                self.dir.path().to_path_buf(),
                Box::new(crate::db::key_opens_db),
            );
            (m, kc)
        }
        fn existe(&self, nom: &str) -> bool {
            self.dir.path().join(nom).is_file()
        }
    }

    fn cle(kc: &Keychain) -> String {
        kc.with_secrets(Creation::MustExist, |s| s.db_key.clone()).unwrap()
    }
    fn totp(kc: &Keychain) -> Option<String> {
        kc.with_secrets(Creation::MustExist, |s| s.totp_secret.clone()).unwrap()
    }

    // ── Format ──

    #[test]
    fn format_totp_aller_retour_et_entete_versionne() {
        let p = FauxProtecteur::new(true, false);
        let f = envelopper_totp(p.as_ref(), b"contenu").unwrap();
        assert_eq!(&f[..4], b"PCRW");
        assert_eq!(f[4], 1, "version");
        assert_eq!(f[5], 1, "algorithme TPM");
        assert_eq!(desenvelopper_totp(p.as_ref(), &f).unwrap().as_slice(), b"contenu");
        assert!(!f.windows(7).any(|w| w == b"contenu"), "jamais en clair");
    }

    #[test]
    fn format_version_inconnue_ou_algorithme_inattendu_refuses() {
        let p = FauxProtecteur::new(true, false);
        let f = envelopper_totp(p.as_ref(), b"x").unwrap();
        let mut v2 = f.clone();
        v2[4] = 2;
        assert!(desenvelopper_totp(p.as_ref(), &v2).unwrap_err().0.contains("version"));
        let mut a = f.clone();
        a[5] = 2;
        assert!(desenvelopper_totp(p.as_ref(), &a).is_err());
        let mut m = f.clone();
        m[0] = b'X';
        assert!(desenvelopper_totp(p.as_ref(), &m).is_err());
        assert!(desenvelopper_totp(p.as_ref(), &f[..5]).is_err());
        assert!(desenvelopper_totp(p.as_ref(), &[]).is_err());
    }

    #[test]
    fn format_contenu_modifie_refuse() {
        let p = FauxProtecteur::new(true, false);
        let mut f = envelopper_totp(p.as_ref(), b"contenu").unwrap();
        let n = f.len();
        f[n - 1] ^= 1;
        assert!(desenvelopper_totp(p.as_ref(), &f).is_err());
    }

    #[test]
    fn format_autre_tpm_ne_dechiffre_pas() {
        let p1 = FauxProtecteur::new(true, false);
        let p2 = FauxProtecteur::new(true, false);
        let f = envelopper_totp(p1.as_ref(), b"contenu").unwrap();
        assert!(desenvelopper_totp(p2.as_ref(), &f).is_err(), "copie du fichier sur un autre poste");
    }

    #[test]
    fn format_hello_aller_retour_mauvaise_kek_et_defi_modifie() {
        let p = FauxProtecteur::new(true, true);
        let (defi, sel) = ([1u8; 32], [2u8; 32]);
        let kek = kek_hello(b"signature", &sel);
        let f = envelopper_hello(p.as_ref(), &kek, &defi, &sel, b"secret").unwrap();
        assert_eq!(f[5], 2, "algorithme Hello");
        assert_eq!(defi_et_sel(&f).unwrap(), (defi, sel));
        assert_eq!(desenvelopper_hello(p.as_ref(), &kek, &f).unwrap().as_slice(), b"secret");
        let autre = kek_hello(b"autre signature", &sel);
        assert!(desenvelopper_hello(p.as_ref(), &autre, &f).is_err());
        let mut g = f.clone();
        g[10] ^= 1;
        assert!(desenvelopper_hello(p.as_ref(), &kek, &g).is_err(), "défi authentifié");
        assert!(desenvelopper_totp(p.as_ref(), &f).is_err(), "fichier Hello lu comme TOTP refusé");
    }

    #[test]
    fn kek_hello_depend_du_sel_et_de_la_signature() {
        assert_eq!(*kek_hello(b"s", b"a"), *kek_hello(b"s", b"a"));
        assert_ne!(*kek_hello(b"s", b"a"), *kek_hello(b"s", b"b"));
        assert_ne!(*kek_hello(b"s", b"a"), *kek_hello(b"t", b"a"));
    }

    // ── Premier lancement ──

    #[test]
    fn premier_lancement_cle_en_memoire_seulement() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        assert_eq!(k.len(), 64);
        assert!(!b.ancien.has(ACCOUNT_SECRETS), "jamais DPAPI seul");
        assert!(!b.existe(FICHIER_TOTP) && !b.existe(FICHIER_HELLO));
        assert_eq!(m.methodes(), Methodes { hello: false, totp: false });
        kc.forget();
        assert_eq!(cle(&kc), k, "la mémoire en attente survit au verrouillage");
    }

    // ── TOTP ──

    #[test]
    fn totp_active_ecrit_le_fichier_tpm_et_survit_au_redemarrage() {
        let b = Banc::new(true, false, &[]);
        let (m, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        kc.update(|s| s.totp_secret = Some("SECRET".into())).unwrap();
        assert!(b.existe(FICHIER_TOTP));
        assert!(!b.existe("cle_totp.bin.tmp"));
        assert_eq!(m.methodes(), Methodes { hello: false, totp: true });
        let brut = std::fs::read(b.dir.path().join(FICHIER_TOTP)).unwrap();
        assert!(!brut.windows(6).any(|w| w == b"SECRET"));
        let (_, kc2) = b.ouvrir();
        assert_eq!(cle(&kc2), k);
        assert_eq!(totp(&kc2).as_deref(), Some("SECRET"));
    }

    #[test]
    fn totp_refuse_sans_tpm_et_cle_conservee() {
        let b = Banc::new(false, false, &[]);
        let (_, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        let e = kc.update(|s| s.totp_secret = Some("S".into())).unwrap_err();
        assert!(e.contains("TPM"), "{e}");
        assert!(!b.existe(FICHIER_TOTP));
        assert_eq!(cle(&kc), k);
        assert_eq!(totp(&kc), None);
    }

    #[test]
    fn totp_tpm_perdu_message_clair_base_jamais_supprimee() {
        let b = Banc::new(true, false, &[]);
        let (_, kc) = b.ouvrir();
        kc.with_secrets(Creation::CreateIfMissing, |_| ()).unwrap();
        kc.update(|s| s.totp_secret = Some("S".into())).unwrap();
        b.p.cles_tpm.lock().clear();
        let (_, kc2) = b.ouvrir();
        let e = kc2.with_secrets(Creation::MustExist, |_| ()).unwrap_err().message();
        assert!(e.contains("EFFACER"), "{e}");
        assert!(b.existe(FICHIER_TOTP), "rien n'est supprimé");
    }

    #[test]
    fn dernier_code_totp_jamais_retire_sans_hello() {
        let b = Banc::new(true, false, &[]);
        let (_, kc) = b.ouvrir();
        kc.with_secrets(Creation::CreateIfMissing, |_| ()).unwrap();
        kc.update(|s| s.totp_secret = Some("S".into())).unwrap();
        let e = kc.update(|s| s.totp_secret = None).unwrap_err();
        assert!(e.contains("au moins une méthode"), "{e}");
        assert!(b.existe(FICHIER_TOTP));
        assert_eq!(totp(&kc).as_deref(), Some("S"));
    }

    // ── Hello ──

    #[test]
    fn hello_active_puis_connexion_apres_redemarrage() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        let k = cle(&kc);
        assert!(!m.activer_hello(&j).unwrap(), "attestation matérielle : pas d'avertissement");
        assert_eq!(b.p.signatures.load(Ordering::SeqCst), 2, "signature + test de déchiffrement");
        assert!(b.existe(FICHIER_HELLO));
        let (m2, kc2) = b.ouvrir();
        let e = kc2.with_secrets(Creation::MustExist, |_| ()).unwrap_err().message();
        assert!(e.contains(MESSAGE_HELLO_REQUIS), "{e}");
        crate::auth_windows::deverrouiller_par_hello(&kc2, &m2).unwrap();
        assert_eq!(cle(&kc2), k);
    }

    #[test]
    fn hello_logiciel_refuse() {
        let b = Banc::new(true, true, &[]);
        *b.p.attestation.lock() = Attestation::Logicielle;
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        assert!(m.activer_hello(&j).unwrap_err().0.contains("logicielle"));
        assert!(!b.existe(FICHIER_HELLO));
        assert!(b.p.cle_hello.lock().is_none(), "clé Hello supprimée");
    }

    #[test]
    fn hello_attestation_inconnue_acceptee_avec_avertissement() {
        let b = Banc::new(true, true, &[]);
        *b.p.attestation.lock() = Attestation::Inconnue;
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        assert!(m.activer_hello(&j).unwrap());
        assert!(b.existe(FICHIER_HELLO));
    }

    #[test]
    fn hello_signature_instable_refusee_par_le_test_de_dechiffrement() {
        let b = Banc::new(true, true, &[]);
        b.p.signature_instable.store(true, Ordering::SeqCst);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        assert!(m.activer_hello(&j).is_err());
        assert!(!b.existe(FICHIER_HELLO) && !b.existe("cle_hello.bin.tmp"));
        assert!(b.p.cles_tpm.lock().get(CLE_TPM_HELLO).is_none());
    }

    #[test]
    fn hello_sans_tpm_refuse() {
        let b = Banc::new(false, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        assert!(m.activer_hello(&j).unwrap_err().0.contains("TPM"));
    }

    #[test]
    fn activer_hello_premiere_signature_refusee_cle_hello_et_tpm_retirees() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        b.p.refuser_signature.store(true, Ordering::SeqCst);

        assert!(m.activer_hello(&j).is_err());

        assert!(b.p.cle_hello.lock().is_none(), "clé Hello retirée");
        assert!(!b.p.cles_tpm.lock().contains_key(CLE_TPM_HELLO), "clé TPM retirée");
        assert!(!m.methodes().hello);
    }

    #[test]
    fn porte_totp_selon_le_champ() {
        assert!(porte_totp(r#"{"db_key":"k","totp_secret":"S"}"#));
        assert!(!porte_totp(r#"{"db_key":"k","totp_secret":null}"#));
        assert!(!porte_totp(r#"{"db_key":"k"}"#));
        assert!(!porte_totp("pas du json"));
    }

    #[test]
    fn cle_de_base_avec_et_sans_cle() {
        assert_eq!(cle_de_base(r#"{"db_key":"k","totp_secret":"S"}"#).as_deref().map(|s| s.as_str()), Some("k"));
        assert!(cle_de_base(r#"{"totp_secret":"S"}"#).is_none());
        assert!(cle_de_base("pas du json").is_none());
    }

    #[test]
    fn texte_dechiffre_non_utf8_erreur() {
        assert_eq!(texte_dechiffre(&[0xff, 0xfe]).unwrap_err().0, "contenu non UTF-8");
        assert_eq!(texte_dechiffre(b"{}").unwrap().as_str(), "{}");
    }

    #[test]
    fn hello_annule_a_la_connexion_base_fermee() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        b.p.refuser_signature.store(true, Ordering::SeqCst);
        let (m2, kc2) = b.ouvrir();
        assert!(crate::auth_windows::deverrouiller_par_hello(&kc2, &m2).is_err());
        assert!(kc2.with_secrets(Creation::MustExist, |_| ()).is_err());
    }

    #[test]
    fn oublier_efface_la_kek_hello() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        kc.forget();
        assert!(m.memoire.lock().kek_hello.is_none());
        let avant = b.p.signatures.load(Ordering::SeqCst);
        crate::auth_windows::deverrouiller_par_hello(&kc, &m).unwrap();
        assert_eq!(b.p.signatures.load(Ordering::SeqCst), avant + 1);
        // Ré-enveloppe sans nouvelle demande Hello (KEK de la connexion).
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        assert_eq!(b.p.signatures.load(Ordering::SeqCst), avant + 1);
    }

    // ── Les deux méthodes ──

    #[test]
    fn deux_methodes_chacune_suffit() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        let k = cle(&kc);
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        assert_eq!(m.methodes(), Methodes { hello: true, totp: true });
        // Par TOTP (fichier TPM).
        let (_, kc2) = b.ouvrir();
        assert_eq!(cle(&kc2), k);
        assert_eq!(totp(&kc2).as_deref(), Some("T"));
        // Par Hello : même contenu, secret TOTP compris (réécrit dans le fichier Hello).
        let (m3, _) = b.ouvrir();
        m3.deverrouiller_hello().unwrap();
        let lu = m3.memoire.lock().lu_par_hello.clone().unwrap();
        assert_eq!(lu.as_str(), json(&k, Some("T")));
    }

    #[test]
    fn get_fichier_totp_illisible_connexion_hello_rend_la_copie_hello() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        let k = cle(&kc);
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        // Fichier TOTP abîmé (disque, antivirus) : la connexion Hello suffit.
        std::fs::write(b.dir.path().join(FICHIER_TOTP), b"PCRW abime").unwrap();
        let (m2, kc2) = b.ouvrir();
        assert!(!m2.totp_illisible());
        m2.deverrouiller_hello().unwrap();
        assert_eq!(cle(&kc2), k);
        assert!(b.existe(FICHIER_TOTP), "rien n'est supprimé");
        assert!(m2.totp_illisible(), "signalé pour Paramètres, pas caché");
        // Code TOTP reconfiguré : fichier réécrit, plus signalé à la lecture suivante.
        kc2.update(|s| s.totp_secret = Some("T2".into())).unwrap();
        m2.get(ACCOUNT_SECRETS).unwrap();
        assert!(!m2.totp_illisible());
    }

    #[test]
    fn get_fichier_totp_illisible_sans_connexion_hello_erreur_claire() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        std::fs::write(b.dir.path().join(FICHIER_TOTP), b"PCRW abime").unwrap();
        let (m2, _) = b.ouvrir();
        let e = m2.get(ACCOUNT_SECRETS).unwrap_err();
        assert!(e.0.contains(MESSAGE_PROTECTION_PERDUE));
    }

    #[test]
    fn retirer_totp_quand_hello_reste() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        kc.update(|s| s.totp_secret = None).unwrap();
        assert!(!b.existe(FICHIER_TOTP));
        assert!(b.p.cles_tpm.lock().get(CLE_TPM_TOTP).is_none());
        assert_eq!(m.methodes(), Methodes { hello: true, totp: false });
    }

    #[test]
    fn retirer_hello_seulement_si_totp_reste() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        assert!(m.retirer_hello().unwrap_err().0.contains("au moins une méthode"));
        assert!(b.existe(FICHIER_HELLO));
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        m.retirer_hello().unwrap();
        assert!(!b.existe(FICHIER_HELLO));
        assert!(b.p.cle_hello.lock().is_none());
        assert!(b.p.cles_tpm.lock().get(CLE_TPM_HELLO).is_none());
        let (_, kc2) = b.ouvrir();
        assert_eq!(totp(&kc2).as_deref(), Some("T"));
    }

    #[test]
    fn hello_deja_actif_nouvelle_activation_refusee_sans_rien_casser() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        let k = cle(&kc);
        m.activer_hello(&j).unwrap();
        let avant = b.p.signatures.load(Ordering::SeqCst);
        assert_eq!(m.activer_hello(&j).unwrap_err().0, MESSAGE_HELLO_DEJA_ACTIF);
        assert_eq!(b.p.signatures.load(Ordering::SeqCst), avant, "aucune nouvelle clé Hello");
        let (m2, kc2) = b.ouvrir();
        crate::auth_windows::deverrouiller_par_hello(&kc2, &m2).unwrap();
        assert_eq!(cle(&kc2), k, "le fichier Hello existant s'ouvre toujours");
    }

    #[test]
    fn retirer_hello_refuse_si_le_code_totp_ne_dechiffre_plus() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        b.p.cles_tpm.lock().remove(CLE_TPM_TOTP);
        assert!(m.retirer_hello().unwrap_err().0.contains("EFFACER"));
        assert!(b.existe(FICHIER_HELLO), "Hello gardé : seule méthode encore utilisable");
        assert!(b.p.cle_hello.lock().is_some());
    }

    #[test]
    fn verifier_hello_annule_ne_touche_pas_aux_secrets_de_la_session() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        let (m2, kc2) = b.ouvrir();
        crate::auth_windows::deverrouiller_par_hello(&kc2, &m2).unwrap();
        m2.verifier_hello().unwrap();
        b.p.refuser_signature.store(true, Ordering::SeqCst);
        assert!(m2.verifier_hello().is_err());
        assert!(m2.memoire.lock().kek_hello.is_some());
        kc2.update(|s| s.totp_secret = Some("T".into())).unwrap();
        assert_eq!(totp(&kc2).as_deref(), Some("T"));
    }

    #[test]
    fn methodes_effectives_comptent_le_totp_non_migre_du_lot_w1() {
        let b = Banc::new(false, false, &[(ACCOUNT_SECRETS, &json("k", Some("S")))]);
        std::fs::write(b.dir.path().join(crate::keychain::TOTP_MARKER_FILE), b"1").unwrap();
        let (m, _) = b.ouvrir();
        assert_eq!(m.methodes(), Methodes { hello: false, totp: false });
        assert_eq!(m.methodes_effectives(), Methodes { hello: false, totp: true });
    }

    #[test]
    fn migration_au_demarrage_avant_l_ecran_de_connexion() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", Some("S")));
        let (m, _) = b.ouvrir();
        m.migrer_au_demarrage();
        assert_eq!(m.methodes(), Methodes { hello: false, totp: true });
        assert!(!b.ancien.has(ACCOUNT_SECRETS), "ancien supprimé après ouverture vérifiée");
    }

    #[test]
    fn migration_au_demarrage_code_w1_reference_des_echecs_posee() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", Some("S")));
        let (m, _) = b.ouvrir();

        assert!(m.migrer_au_demarrage(), "code TOTP migré");
        assert!(!b.existe(crate::auth_totp::FICHIER_ECHECS_TOTP), "aucune commande du TPM sur le fil principal");
        m.poser_reference_apres_migration();

        assert!(b.existe(crate::auth_totp::FICHIER_ECHECS_TOTP), "pas d'attente à la première connexion");
    }

    #[test]
    fn migration_au_demarrage_sans_totp_rien_a_poser() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", None));
        let (m, _) = b.ouvrir();
        assert!(!m.migrer_au_demarrage());
        m.poser_reference_apres_migration();
        assert!(!b.existe(crate::auth_totp::FICHIER_ECHECS_TOTP));
    }

    #[test]
    fn reference_apres_migration_jamais_posee_pendant_une_reinitialisation() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", Some("S")));
        let (m, _) = b.ouvrir();
        assert!(m.migrer_au_demarrage());
        std::fs::write(b.dir.path().join(crate::reinitialisation::MARQUEUR_REINITIALISATION), b"").unwrap();
        m.poser_reference_apres_migration();
        assert!(!b.existe(crate::auth_totp::FICHIER_ECHECS_TOTP));
    }

    #[test]
    fn cle_de_base_champ_invalide_apres_la_cle_refuse() {
        assert!(cle_de_base(r#"{"db_key":"k","db_key":"l"}"#).is_none());
        assert!(cle_de_base(r#"{"db_key":"k","totp_secret":5}"#).is_none());
    }

    #[test]
    fn migration_au_demarrage_pendant_une_reinitialisation_inachevee_ne_fait_rien() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        std::fs::write(b.dir.path().join(crate::reinitialisation::MARQUEUR_REINITIALISATION), b"").unwrap();
        let (m, _) = b.ouvrir();
        m.migrer_au_demarrage();
        assert!(!b.existe(FICHIER_TOTP));
        assert!(b.ancien.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn finir_migration_retire_l_ancien_reste_apres_une_verification_inconclusive() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        b.ancien.deny_delete.lock().insert(ACCOUNT_SECRETS.into());
        let (m, kc) = b.ouvrir();
        m.migrer_au_demarrage();
        assert!(b.existe(FICHIER_TOTP) && b.ancien.has(ACCOUNT_SECRETS));
        b.ancien.deny_delete.lock().clear();
        let j = kc.json_actuel(Creation::MustExist).unwrap();
        m.finir_migration(&j);
        assert!(!b.ancien.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn finir_migration_sans_methode_active_garde_l_ancien() {
        let b = Banc::new(false, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", None));
        let (m, _) = b.ouvrir();
        m.finir_migration(&json("k", None));
        assert!(b.ancien.has(ACCOUNT_SECRETS), "seule copie de la clé");
    }

    #[test]
    fn activer_hello_refuse_tant_que_le_code_totp_n_est_pas_migre() {
        let b = Banc::new(true, true, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        let (m, _) = b.ouvrir();
        let e = m.activer_hello(&json("k", Some("S"))).unwrap_err();
        assert_eq!(e.0, MESSAGE_TOTP_NON_MIGRE);
        assert!(!b.existe(FICHIER_HELLO));
        assert!(b.ancien.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn migration_au_demarrage_sans_tpm_ne_lit_rien() {
        let b = Banc::new(false, false, &[(ACCOUNT_SECRETS, &json("k", Some("S")))]);
        let (m, _) = b.ouvrir();
        m.migrer_au_demarrage();
        assert!(b.ancien.has(ACCOUNT_SECRETS));
        assert!(!b.existe(FICHIER_TOTP));
    }

    #[test]
    fn premier_lancement_non_termine_base_vide_effacee_au_lancement_suivant() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        make_db(b.dir.path(), &k);
        m.noter_base_sans_methode();
        assert!(b.existe(FICHIER_BASE_SANS_METHODE));
        assert!(!m.base_sans_methode_a_effacer(), "clé encore en mémoire");
        // Application fermée avant le choix d'une méthode : clé perdue.
        let (m2, _) = b.ouvrir();
        assert!(m2.base_sans_methode_a_effacer());
        m2.effacer_base_sans_methode().unwrap();
        assert!(!b.existe("pcr.db"));
        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
    }

    #[test]
    fn methode_choisie_base_gardee() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        make_db(b.dir.path(), &cle(&kc));
        m.activer_hello(&j).unwrap();
        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
        let (m2, _) = b.ouvrir();
        assert!(!m2.base_sans_methode_a_effacer());
    }

    #[test]
    fn ancien_element_dpapi_base_jamais_effacee() {
        let b = Banc::new(false, false, &[(ACCOUNT_SECRETS, &json("k", None))]);
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();
        let (m, _) = b.ouvrir();
        assert!(!m.base_sans_methode_a_effacer(), "clé connue par l'ancien élément");
    }

    // ── Revue de sécurité W7 : en-tête de la base noté dans le marqueur ──

    /// Premier lancement non terminé : base créée avec la clé en attente, en-tête noté.
    fn premier_lancement_note(b: &Banc) {
        let (m, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        make_db(b.dir.path(), &k);
        m.noter_base_sans_methode();
    }

    #[test]
    fn noter_base_sans_methode_premier_lancement_marqueur_porte_l_entete() {
        let b = Banc::new(true, true, &[]);
        premier_lancement_note(&b);

        let note = std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap();
        let base = std::fs::read(b.dir.path().join("pcr.db")).unwrap();
        let attendu: String = base[..16].iter().map(|o| format!("{o:02x}")).collect();
        assert_eq!(note, attendu.as_bytes());
        assert!(!b.existe(FICHIER_BASE_SANS_METHODE_TMP));
    }

    #[test]
    fn base_sans_methode_a_effacer_meme_base_effacee() {
        let b = Banc::new(true, true, &[]);
        premier_lancement_note(&b);

        let (m2, _) = b.ouvrir();

        assert!(m2.base_sans_methode_a_effacer());
    }

    #[test]
    fn base_sans_methode_a_effacer_autre_base_posee_jamais_effacee() {
        let b = Banc::new(true, true, &[]);
        premier_lancement_note(&b);
        std::fs::remove_file(b.dir.path().join("pcr.db")).unwrap();
        make_db(b.dir.path(), "cle-du-mac");

        let (m2, _) = b.ouvrir();

        assert!(!m2.base_sans_methode_a_effacer(), "base copiée d'un autre ordinateur");
        assert!(b.existe("pcr.db"));
    }

    // Revue de sécurité W7, cycle 2 : le marqueur « 1 » ne prouve pas que `pcr.db` est la base
    // de ce lancement (arrêt avant la note, ou base copiée ensuite) : jamais effacée.
    #[test]
    fn base_sans_methode_a_effacer_marqueur_un_base_presente_jamais_effacee() {
        let b = Banc::new(true, true, &[]);
        let (_, kc) = b.ouvrir();
        let k = kc.with_secrets(Creation::CreateIfMissing, |s| s.db_key.clone()).unwrap();
        make_db(b.dir.path(), &k);
        assert_eq!(std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap(), b"1");

        let (m2, kc2) = b.ouvrir();

        assert!(!m2.base_sans_methode_a_effacer());
        assert_eq!(
            kc2.with_secrets(Creation::CreateIfMissing, |_| ()).unwrap_err(),
            crate::keychain::LoadError::PremierLancementInterrompu,
            "refus explicite, aucune nouvelle clé"
        );
        assert!(b.existe("pcr.db"));
    }

    #[test]
    fn base_sans_methode_a_effacer_marqueur_un_base_copiee_ensuite_jamais_effacee() {
        let b = Banc::new(true, true, &[]);
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();
        make_db(b.dir.path(), "cle-d-un-autre-pc");

        let (m, _) = b.ouvrir();

        assert!(!m.base_sans_methode_a_effacer());
    }

    #[test]
    fn base_sans_methode_a_effacer_marqueur_un_base_absente_vrai() {
        let b = Banc::new(true, true, &[]);
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();

        let (m, _) = b.ouvrir();

        assert!(m.base_sans_methode_a_effacer(), "rien à effacer, marqueur retiré");
    }

    #[test]
    fn set_premier_lancement_marqueur_impossible_refuse_sans_cle_en_memoire() {
        let b = Banc::new(true, true, &[]);
        std::fs::create_dir(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap();
        let (m, _) = b.ouvrir();

        let resultat = m.set(ACCOUNT_SECRETS, &json("k", None));

        assert!(resultat.unwrap_err().0.starts_with(MESSAGE_MARQUEUR_IMPOSSIBLE));
        assert!(m.memoire.lock().en_attente.is_none());
    }

    // ── Revue de sécurité W7, cycle 3 : marqueur du premier lancement ──

    /// Premier lancement (clé en mémoire, marqueur « 1 ») puis marqueur remplacé par un dossier :
    /// ni lisible comme fichier ni supprimable par `remove_file`.
    fn marqueur_bloque(b: &Banc) {
        let marqueur = b.dir.path().join(FICHIER_BASE_SANS_METHODE);
        std::fs::remove_file(&marqueur).unwrap();
        std::fs::create_dir(&marqueur).unwrap();
    }

    #[test]
    fn set_premier_lancement_marqueur_ecrit_sans_tmp_restant() {
        let b = Banc::new(true, true, &[]);
        let (m, _) = b.ouvrir();

        m.set(ACCOUNT_SECRETS, &json("k", None)).unwrap();

        assert_eq!(std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap(), b"1");
        assert!(!b.dir.path().join(FICHIER_BASE_SANS_METHODE_TMP).exists());
    }

    #[test]
    fn activer_hello_premiere_methode_succes_marqueur_retire() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        assert!(b.existe(FICHIER_BASE_SANS_METHODE));

        m.activer_hello(&j).unwrap();

        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
    }

    #[test]
    fn activer_hello_premiere_methode_marqueur_bloque_refuse_sans_rien_modifier() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        marqueur_bloque(&b);

        let resultat = m.activer_hello(&j);

        assert!(resultat.unwrap_err().0.starts_with(MESSAGE_MARQUEUR_BLOQUE));
        assert!(!b.existe(FICHIER_HELLO));
        assert!(b.p.cle_hello.lock().is_none(), "aucune clé Hello créée");
        assert!(m.memoire.lock().en_attente.is_some(), "clé du premier lancement gardée");
    }

    #[test]
    fn activer_hello_premiere_methode_echec_signature_repose_le_marqueur() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        make_db(b.dir.path(), &cle(&kc));
        m.noter_base_sans_methode();
        let note = std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap();
        b.p.refuser_signature.store(true, Ordering::SeqCst);

        assert!(m.activer_hello(&j).is_err());

        assert!(!b.existe(FICHIER_HELLO));
        assert_eq!(std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap(), note);
    }

    #[test]
    fn set_premiere_methode_totp_echec_repose_le_marqueur() {
        let b = Banc::new(false, false, &[]);
        let (m, _) = b.ouvrir();
        m.set(ACCOUNT_SECRETS, &json("k", None)).unwrap();

        let resultat = m.set(ACCOUNT_SECRETS, &json("k", Some("S")));

        assert_eq!(resultat.unwrap_err().0, MESSAGE_TPM_ABSENT);
        assert!(!b.existe(FICHIER_TOTP));
        assert_eq!(std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap(), b"1");
    }

    #[test]
    fn set_premiere_methode_totp_marqueur_bloque_refuse_sans_rien_ecrire() {
        let b = Banc::new(true, false, &[]);
        let (m, _) = b.ouvrir();
        m.set(ACCOUNT_SECRETS, &json("k", None)).unwrap();
        marqueur_bloque(&b);

        let resultat = m.set(ACCOUNT_SECRETS, &json("k", Some("S")));

        assert!(resultat.unwrap_err().0.starts_with(MESSAGE_MARQUEUR_BLOQUE));
        assert!(!b.existe(FICHIER_TOTP));
    }

    #[test]
    fn set_premiere_methode_totp_succes_marqueur_retire() {
        let b = Banc::new(true, false, &[]);
        let (m, _) = b.ouvrir();
        m.set(ACCOUNT_SECRETS, &json("k", None)).unwrap();

        m.set(ACCOUNT_SECRETS, &json("k", Some("S"))).unwrap();

        assert!(b.existe(FICHIER_TOTP));
        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
    }

    #[test]
    fn migrate_premier_lancement_marqueur_impossible_message_dossier_non_inscriptible() {
        let b = Banc::new(true, true, &[]);
        std::fs::create_dir(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap();
        let (_, kc) = b.ouvrir();

        let erreur = kc.with_secrets(Creation::CreateIfMissing, |_| ()).unwrap_err();

        assert!(matches!(erreur, crate::keychain::LoadError::DossierNonInscriptible(_)));
        assert!(erreur.message().starts_with(MESSAGE_MARQUEUR_IMPOSSIBLE), "{}", erreur.message());
    }

    #[test]
    fn migrer_au_demarrage_dossier_mac_ne_lit_ni_n_ecrit_rien() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", Some("S")));
        std::fs::write(b.dir.path().join(crate::db::ANCIEN_FICHIER_MAC), [4u8; 97]).unwrap();
        let (m, _) = b.ouvrir();

        m.migrer_au_demarrage();

        assert_eq!(b.ancien.reads(), 0);
        assert!(!b.existe(FICHIER_TOTP));
        assert!(b.ancien.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn migrer_au_demarrage_methode_active_retire_le_marqueur_reste() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        make_db(b.dir.path(), &cle(&kc));
        m.activer_hello(&j).unwrap();
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();
        let (m2, _) = b.ouvrir();

        m2.migrer_au_demarrage();

        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
        assert!(b.existe("pcr.db"));
    }

    #[test]
    fn finir_migration_methode_active_retire_le_marqueur_reste() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        make_db(b.dir.path(), &cle(&kc));
        m.activer_hello(&j).unwrap();
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();

        m.finir_migration(&j);

        assert!(!b.existe(FICHIER_BASE_SANS_METHODE));
    }

    #[test]
    fn base_sans_methode_a_effacer_base_absente_vrai() {
        let b = Banc::new(true, true, &[]);
        premier_lancement_note(&b);
        std::fs::remove_file(b.dir.path().join("pcr.db")).unwrap();

        let (m2, _) = b.ouvrir();

        assert!(m2.base_sans_methode_a_effacer(), "rien à effacer, marqueur retiré");
    }

    #[test]
    fn noter_base_sans_methode_methode_active_sans_effet() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        make_db(b.dir.path(), &cle(&kc));
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();
        m.activer_hello(&j).unwrap();
        std::fs::write(b.dir.path().join(FICHIER_BASE_SANS_METHODE), b"1").unwrap();

        m.noter_base_sans_methode();

        assert_eq!(std::fs::read(b.dir.path().join(FICHIER_BASE_SANS_METHODE)).unwrap(), b"1");
    }

    #[test]
    fn effacement_fichiers_protection_contient_le_temporaire_du_marqueur() {
        assert!(FICHIERS_PROTECTION.contains(&FICHIER_BASE_SANS_METHODE_TMP));
    }

    // ── Migration de l'ancien secrets_v2 (DPAPI seul) ──

    #[test]
    fn migration_ancien_totp_vers_tpm_puis_suppression_apres_ouverture() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "cleancienne");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("cleancienne", Some("S")));
        let (_, kc) = b.ouvrir();
        assert_eq!(cle(&kc), "cleancienne");
        assert!(b.existe(FICHIER_TOTP));
        assert!(!b.ancien.has(ACCOUNT_SECRETS), "ancien supprimé après vérification");
        let (_, kc2) = b.ouvrir();
        assert_eq!(totp(&kc2).as_deref(), Some("S"));
    }

    #[test]
    fn migration_sans_tpm_garde_l_ancien() {
        let b = Banc::new(false, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        let (_, kc) = b.ouvrir();
        assert_eq!(cle(&kc), "k");
        assert!(b.ancien.has(ACCOUNT_SECRETS));
        assert!(!b.existe(FICHIER_TOTP));
    }

    #[test]
    fn migration_cle_qui_n_ouvre_pas_la_base_garde_l_ancien() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "autre");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        let (m, _) = b.ouvrir();
        let v = m.get(ACCOUNT_SECRETS).unwrap().unwrap();
        assert_eq!(v.as_str(), json("k", Some("S")));
        assert!(b.ancien.has(ACCOUNT_SECRETS), "jamais supprimé sans ouverture réussie");
    }

    #[test]
    fn migration_interrompue_suppression_refusee_aucune_perte() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        b.ancien.deny_delete.lock().insert(ACCOUNT_SECRETS.into());
        let (_, kc) = b.ouvrir();
        assert_eq!(cle(&kc), "k");
        assert!(b.ancien.has(ACCOUNT_SECRETS) && b.existe(FICHIER_TOTP), "les deux copies restent");
        // Relance : le fichier fait foi, l'ancien est retiré dès que possible.
        b.ancien.deny_delete.lock().clear();
        let (_, kc2) = b.ouvrir();
        assert_eq!(cle(&kc2), "k");
        kc2.update(|s| s.totp_secret = Some("S".into())).unwrap();
        assert!(!b.ancien.has(ACCOUNT_SECRETS));
    }

    #[test]
    fn migration_ecriture_echouee_garde_l_ancien() {
        let b = Banc::new(true, false, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", Some("S")));
        // Fichier temporaire impossible à créer : un dossier porte son nom.
        std::fs::create_dir(b.dir.path().join("cle_totp.bin.tmp")).unwrap();
        let (_, kc) = b.ouvrir();
        assert_eq!(cle(&kc), "k");
        assert!(b.ancien.has(ACCOUNT_SECRETS));
        assert!(!b.existe(FICHIER_TOTP));
    }

    #[test]
    fn migration_ancien_sans_totp_retire_a_l_activation_de_hello() {
        let b = Banc::new(true, true, &[]);
        make_db(b.dir.path(), "k");
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), json("k", None));
        let (m, kc) = b.ouvrir();
        assert_eq!(cle(&kc), "k");
        assert!(b.ancien.has(ACCOUNT_SECRETS), "aucune méthode encore : ancien gardé");
        let j = kc.json_actuel(Creation::MustExist).unwrap();
        m.activer_hello(&j).unwrap();
        assert!(!b.ancien.has(ACCOUNT_SECRETS));
        assert_eq!(crate::db::key_opens_db(b.dir.path(), "k"), Probe::Opens);
    }

    // ── Réinitialisation ──

    #[test]
    fn reinitialisation_efface_fichiers_cles_tpm_hello_et_ancien() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        kc.update(|s| s.totp_secret = Some("T".into())).unwrap();
        b.ancien.items.lock().insert(ACCOUNT_SECRETS.into(), "x".into());
        kc.effacer_elements().unwrap();
        assert!(!b.existe(FICHIER_TOTP) && !b.existe(FICHIER_HELLO));
        assert!(b.p.cles_tpm.lock().is_empty());
        assert!(b.p.cle_hello.lock().is_none());
        assert!(!b.ancien.has(ACCOUNT_SECRETS));
        assert_eq!(m.methodes(), Methodes { hello: false, totp: false });
    }

    #[test]
    fn reinitialisation_efface_cle_tpm_des_echecs_mais_garde_l_index_du_compteur() {
        let b = Banc::new(true, false, &[]);
        let (_m, kc) = b.ouvrir();
        envelopper_echecs(b.p.as_ref(), 4).unwrap();
        b.p.compteur_augmenter().unwrap();
        b.p.compteur_augmenter().unwrap();
        kc.effacer_elements().unwrap();
        assert!(!b.p.cles_tpm.lock().contains_key(CLE_TPM_ECHECS));
        // Index gardé (sa suppression exigerait des droits d'administrateur) et jamais reculé.
        assert_eq!(b.p.compteur_etat(), Ok(crate::compteur_tpm::EtatIndex::Conforme));
        assert_eq!(b.p.compteur_lire(), Ok(Some(2)));
        assert_eq!(b.p.assistants.load(std::sync::atomic::Ordering::SeqCst), 0, "aucune élévation");
    }

    #[test]
    fn reinitialisation_compteur_indisponible_ne_bloque_pas() {
        let b = Banc::new(true, false, &[]);
        let (_m, kc) = b.ouvrir();
        b.p.refuser_compteur.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(kc.effacer_elements().is_ok());
    }

    // ── Référence des échecs TOTP ──

    #[test]
    fn format_echecs_aller_retour_entete_algorithme_3() {
        let p = FauxProtecteur::new(true, false);
        let f = envelopper_echecs(p.as_ref(), 1234).unwrap();
        assert_eq!(&f[..6], &[b'P', b'C', b'R', b'W', 1, 3]);
        assert_eq!(desenvelopper_echecs(p.as_ref(), &f), Ok(1234));
    }

    #[test]
    fn format_echecs_contenu_ou_entete_modifie_refuse() {
        let p = FauxProtecteur::new(true, false);
        let f = envelopper_echecs(p.as_ref(), 1234).unwrap();
        let mut corps = f.clone();
        let n = corps.len() - 1;
        corps[n] ^= 1;
        assert!(desenvelopper_echecs(p.as_ref(), &corps).is_err());
        let mut entete = f.clone();
        entete[5] = 1;
        assert!(desenvelopper_echecs(p.as_ref(), &entete).is_err());
    }

    #[test]
    fn format_echecs_fichier_totp_refuse_comme_reference() {
        let p = FauxProtecteur::new(true, false);
        let f = envelopper_totp(p.as_ref(), &[0u8; 12]).unwrap();
        assert!(desenvelopper_echecs(p.as_ref(), &f).is_err());
    }

    #[test]
    fn reinitialisation_refus_de_suppression_signale() {
        let b = Banc::new(true, true, &[]);
        let (m, kc) = b.ouvrir();
        let j = kc.json_actuel(Creation::CreateIfMissing).unwrap();
        m.activer_hello(&j).unwrap();
        b.p.refuser_suppression.store(true, Ordering::SeqCst);
        assert!(kc.effacer_elements().is_err());
        assert!(!b.existe(FICHIER_HELLO), "fichiers effacés malgré tout");
    }

    #[test]
    fn dossier_inconnu_refuse() {
        let p = FauxProtecteur::new(true, true);
        let m = MagasinProtege::new(Box::new(FakeStore::with(&[])), p, None, Box::new(crate::db::key_opens_db));
        assert!(m.get(ACCOUNT_SECRETS).is_err());
        assert!(m.set(ACCOUNT_SECRETS, &json("k", Some("S"))).is_err());
        assert!(m.activer_hello(&json("k", None)).is_err());
    }

    #[test]
    fn autres_comptes_passent_au_magasin_du_systeme() {
        let b = Banc::new(true, false, &[("db_encryption_key", "v")]);
        let (m, _) = b.ouvrir();
        assert_eq!(m.get("db_encryption_key").unwrap().unwrap().as_str(), "v");
        m.set("totp_secret", "t").unwrap();
        assert!(b.ancien.has("totp_secret"));
    }
}
