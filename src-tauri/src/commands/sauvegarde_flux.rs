//! Sauvegardes chiffrées par morceaux : format `PCREXP03` (lot S, décision du 07/12/2026
//! « Nouveau format sans limite »).
//!
//! Une sauvegarde n'est jamais tenue en mémoire en entier : elle est écrite et lue au fil de
//! l'eau, morceau par morceau, et chaque document joint passe directement de son fichier au
//! flux chiffré (export) ou du flux chiffré à un fichier de l'application (import). Aucune
//! limite de taille totale ; seules des bornes anti-abus restent (par document, nombre de
//! documents, taille des données).
//!
//! ## Fichier (octets bruts, jamais de base64)
//!
//! ```text
//! en-tête (47 octets, en clair, authentifié avec chaque morceau) :
//!   "PCREXP03" (8) ‖ Argon2id m Kio (4, BE) ‖ t (4, BE) ‖ p (4, BE) ‖ sel (16)
//!   ‖ préfixe de nonce (7) ‖ taille des morceaux en clair (4, BE)
//! puis des morceaux chiffrés AES-256-GCM (construction STREAM, voir plus bas) :
//!   morceau = chiffré de 65 536 octets en clair ‖ étiquette (16) ; le dernier est plus court
//!   (1 à 65 536 octets en clair).
//! ```
//!
//! Le fichier ne choisit jamais ses paramètres : Argon2id, la taille des morceaux et les
//! algorithmes sont fixés par la version. Un en-tête aux paramètres différents est refusé
//! (« pas un export valide ») ; une autre version passe par un nouveau numéro (`PCREXP04`…).
//!
//! ## Chiffrement
//!
//! - clé AES-256 = Argon2id v1.3 (m = 64 Mio, t = 3, p = 4, les paramètres de `PCREXP02`) sur
//!   le code normalisé et le sel aléatoire de 128 bits (clé propre à chaque fichier) ;
//! - construction STREAM de Hoang, Reyhanitabar, Rogaway et Vizár (« Online
//!   Authenticated-Encryption and its Nonce-Reuse Misuse-Resistance », 2015), implémentation
//!   `aead::stream::StreamBE32` de RustCrypto (crate `aead` déjà utilisée par `aes-gcm`, aucune
//!   nouvelle crate) : nonce AES-GCM de 96 bits = préfixe aléatoire (7) ‖ numéro du morceau
//!   (32 bits, BE) ‖ drapeau « dernier morceau » (1 octet). Chaque nonce est donc unique ; un
//!   morceau déplacé, dupliqué, retiré, ajouté après la fin, ou pris dans un autre fichier
//!   (autre sel donc autre clé, autre en-tête) ne s'authentifie plus ; un fichier coupé à la
//!   frontière d'un morceau est refusé (le dernier morceau restant n'a pas le drapeau) ;
//! - données associées de chaque morceau : l'en-tête complet (version et paramètres compris).
//!
//! ## Contenu en clair (suite de cadres, découpée en morceaux sans tenir compte des cadres)
//!
//! ```text
//! cadre = type (1 octet) ‖ longueur (8 octets, BE) ‖ contenu
//! 'J' : données (JSON gzip de `ExportPayload`, sans les documents) — le premier, une fois ;
//! puis pour chaque document :
//!   'D' : description du document (JSON : id, élément, type, nom, date d'ajout) ;
//!   'C' : un morceau de son contenu (1 Mio au plus), autant que nécessaire ;
//!   'F' : document complet,  ou  'A' : document abandonné (fichier devenu illisible ou trop
//!         gros pendant l'export : signalé à l'export, ignoré à l'import) ;
//! 'Z' : fin de la sauvegarde — le dernier cadre, rien après.
//! ```
//!
//! ## Mémoire
//!
//! Tampons fixes : un morceau (64 Kio + étiquette) côté chiffrement, un morceau côté lecture
//! des documents. Seules les données (JSON sans les documents, bornées par `MAX_JSON_DEC`) sont
//! en mémoire, comme avant. Un test mesure le pic d'allocation sur plus de 300 Mo de documents.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::generic_array::GenericArray;
use aes_gcm::aead::stream::{DecryptorBE32, EncryptorBE32};
use aes_gcm::{Aes256Gcm, Key, KeyInit};
use flate2::read::GzDecoder;
use rand::rngs::OsRng;
use rand::{RngCore, TryRngCore};
use zeroize::{Zeroize, Zeroizing};

use crate::commands::export_import::{
    verifier_format, ExportPayload, ERREUR_CODE, ERREUR_PAS_UN_EXPORT, ERREUR_TRONQUE, MAX_JSON_DEC,
};
use crate::commands::import_maintenance::{DOCUMENT_MAX, ECHEC_ECRITURE_DOCUMENTS, MAX_DOCUMENTS, TROP_DE_DOCUMENTS};

/// Version du format par morceaux.
pub(crate) const VERSION_V3: &[u8; 8] = b"PCREXP03";
/// Argon2id v1.3 de `PCREXP03` : (mémoire en Kio, passes, parallélisme), ceux de `PCREXP02`.
pub(crate) const ARGON2_V3: (u32, u32, u32) = (64 * 1024, 3, 4);
/// Taille en clair d'un morceau (sauf le dernier, plus court).
pub(crate) const TAILLE_MORCEAU: usize = 64 * 1024;
const LONGUEUR_ETIQUETTE: usize = 16;
const LONGUEUR_SEL: usize = 16;
/// Préfixe aléatoire du nonce STREAM (96 bits − 32 bits de compteur − 8 bits de drapeau).
const LONGUEUR_PREFIXE: usize = 7;
/// Version (8) + paramètres Argon2id (12) + sel (16) + préfixe (7) + taille des morceaux (4).
pub(crate) const LONGUEUR_EN_TETE_V3: usize = 8 + 12 + LONGUEUR_SEL + LONGUEUR_PREFIXE + 4;

const CADRE_DONNEES: u8 = b'J';
const CADRE_DOCUMENT: u8 = b'D';
const CADRE_CONTENU: u8 = b'C';
const CADRE_FIN_DOCUMENT: u8 = b'F';
const CADRE_ABANDON: u8 = b'A';
const CADRE_FIN: u8 = b'Z';
/// Description d'un document (JSON de quelques centaines d'octets) : borne de lecture.
const MAX_CADRE_DOCUMENT: u64 = 64 * 1024;
/// Toutes les descriptions de documents d'une sauvegarde (gardées en mémoire jusqu'à la fin de
/// l'import) : borne cumulée de leur poids en mémoire (`poids_description`), sans quoi
/// 100 000 descriptions de 64 Kio occuperaient plusieurs Gio (revue sécurité 1, lot S). Le
/// poids compte aussi chaque valeur JSON (revue sécurité 2) : 64 Kio de `[0,0,…]` occupent
/// environ 1 Mio une fois lus. Une description réelle pèse environ 1 Kio (2 Kio au plus, nom de
/// fichier macOS de 255 caractères) : 100 000 documents réels tiennent dans cette borne,
/// vérifiée aussi à l'export (`descriptions_dans_les_bornes`).
pub(crate) const MAX_DESCRIPTIONS: u64 = 256 * 1024 * 1024;
/// Poids en mémoire d'une valeur JSON lue (clé comprise), en plus de ses octets.
const POIDS_VALEUR: u64 = 64;
/// Morceau de contenu d'un document : borne de lecture (l'export écrit des morceaux de 64 Kio).
const MAX_CADRE_CONTENU: u64 = 1024 * 1024;
/// Session revérifiée au moins tous les 16 Mio de documents (et à chaque document).
const CONTROLE_TOUS_LES: u64 = 16 * 1024 * 1024;

pub(crate) const ERREUR_ABIME: &str = "Le fichier d'export est incomplet ou abîmé (tronqué, modifié ou complété après l'export). Aucune donnée n'a été modifiée. Refaites l'export sur le poste d'origine et transférez-le à nouveau.";
pub(crate) const ERREUR_LECTURE: &str = "Impossible de lire le fichier d'export jusqu'au bout. Aucune donnée n'a été modifiée. Vérifiez qu'il n'est pas sur un disque déconnecté puis réessayez.";
const ERREUR_JSON_TROP_GROS: &str = "Le contenu du fichier d'export est trop volumineux (plus de 260 Mo de données une fois décompressées, documents non compris). Import refusé par sécurité.";
const ERREUR_JSON_ILLISIBLE: &str = "Le contenu du fichier d'export est illisible (données mal formées). Refaites l'export sur le poste d'origine avec la même version de PCR Manager.";
const ERREUR_CHIFFREMENT: &str = "Erreur interne lors du chiffrement de l'export. Réessayez.";

// ── En-tête ─────────────────────────────────────────────────────────────────

/// En-tête d'un fichier `PCREXP03` (en clair, authentifié avec chaque morceau).
#[derive(Clone)]
pub(crate) struct EnTeteV3 {
    octets: [u8; LONGUEUR_EN_TETE_V3],
}

impl EnTeteV3 {
    /// Nouvel en-tête : sel et préfixe de nonce tirés au hasard (clé et nonces propres au fichier).
    pub(crate) fn nouveau() -> Self {
        let mut octets = [0u8; LONGUEUR_EN_TETE_V3];
        octets[..8].copy_from_slice(VERSION_V3);
        octets[8..12].copy_from_slice(&ARGON2_V3.0.to_be_bytes());
        octets[12..16].copy_from_slice(&ARGON2_V3.1.to_be_bytes());
        octets[16..20].copy_from_slice(&ARGON2_V3.2.to_be_bytes());
        OsRng.unwrap_err().fill_bytes(&mut octets[20..20 + LONGUEUR_SEL + LONGUEUR_PREFIXE]);
        octets[43..47].copy_from_slice(&(TAILLE_MORCEAU as u32).to_be_bytes());
        Self { octets }
    }

    /// En-tête lu : version et paramètres exactement ceux du format, sinon refus (le fichier ne
    /// choisit jamais le coût de dérivation ni la taille des morceaux).
    pub(crate) fn lire(octets: [u8; LONGUEUR_EN_TETE_V3]) -> Result<Self, &'static str> {
        let attendu = Self::nouveau();
        let fixes = |o: &[u8; LONGUEUR_EN_TETE_V3]| (o[..20].to_vec(), o[43..47].to_vec());
        if fixes(&octets) != fixes(&attendu.octets) {
            return Err(ERREUR_PAS_UN_EXPORT);
        }
        Ok(Self { octets })
    }

    pub(crate) fn octets(&self) -> &[u8; LONGUEUR_EN_TETE_V3] {
        &self.octets
    }

    pub(crate) fn sel(&self) -> &[u8] {
        &self.octets[20..20 + LONGUEUR_SEL]
    }

    fn prefixe(&self) -> &[u8] {
        &self.octets[36..36 + LONGUEUR_PREFIXE]
    }
}

/// Clé AES-256 d'un fichier `PCREXP03` : Argon2id (`ARGON2_V3`) du code normalisé.
pub(crate) fn deriver_cle_v3(code: &str, sel: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    let code = crate::commands::export_import::code_normalise(code);
    crate::commands::export_import::deriver_cle_argon2(ARGON2_V3, &code, sel)
}

// ── Chiffrement par morceaux ────────────────────────────────────────────────

/// Écrit l'en-tête puis le contenu en clair découpé en morceaux chiffrés (STREAM). Un seul
/// tampon d'un morceau, alloué une fois (jamais réalloué : aucune copie du clair laissée en
/// mémoire libérée), effacé à la fin.
pub(crate) struct EcrivainChiffre<W: Write> {
    sortie: W,
    chiffreur: Option<EncryptorBE32<Aes256Gcm>>,
    aad: [u8; LONGUEUR_EN_TETE_V3],
    tampon: Zeroizing<Vec<u8>>,
}

impl<W: Write> EcrivainChiffre<W> {
    pub(crate) fn nouveau(mut sortie: W, cle: &[u8; 32], en_tete: &EnTeteV3) -> io::Result<Self> {
        sortie.write_all(en_tete.octets())?;
        let chiffreur = EncryptorBE32::<Aes256Gcm>::from_aead(
            Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle)),
            GenericArray::from_slice(en_tete.prefixe()),
        );
        Ok(Self {
            sortie,
            chiffreur: Some(chiffreur),
            aad: *en_tete.octets(),
            tampon: Zeroizing::new(Vec::with_capacity(TAILLE_MORCEAU + LONGUEUR_ETIQUETTE)),
        })
    }

    /// Morceau plein chiffré et écrit (jamais le dernier : il en suit au moins un autre).
    fn emettre_suivant(&mut self) -> io::Result<()> {
        let chiffreur = self.chiffreur.as_mut().ok_or_else(|| io::Error::other("flux terminé"))?;
        chiffreur
            .encrypt_next_in_place(&self.aad, &mut *self.tampon)
            .map_err(|_| io::Error::other("chiffrement"))?;
        self.sortie.write_all(&self.tampon)?;
        self.tampon.clear();
        Ok(())
    }

    /// Cadre `type ‖ longueur ‖ contenu`.
    pub(crate) fn cadre(&mut self, type_: u8, contenu: &[u8]) -> io::Result<()> {
        self.entete_cadre(type_, contenu.len() as u64)?;
        self.write_all(contenu)
    }

    fn entete_cadre(&mut self, type_: u8, longueur: u64) -> io::Result<()> {
        let mut e = [0u8; 9];
        e[0] = type_;
        e[1..].copy_from_slice(&longueur.to_be_bytes());
        self.write_all(&e)
    }

    /// Dernier morceau (drapeau « dernier ») chiffré et écrit ; rend la sortie.
    pub(crate) fn finir(mut self) -> io::Result<W> {
        let chiffreur = self.chiffreur.take().ok_or_else(|| io::Error::other("flux terminé"))?;
        chiffreur
            .encrypt_last_in_place(&self.aad, &mut *self.tampon)
            .map_err(|_| io::Error::other("chiffrement"))?;
        self.sortie.write_all(&self.tampon)?;
        self.tampon.zeroize();
        self.sortie.flush()?;
        let Self { sortie, .. } = self;
        Ok(sortie)
    }

    #[cfg(test)]
    pub(crate) fn capacite_tampon(&self) -> usize {
        self.tampon.capacity()
    }
}

impl<W: Write> Write for EcrivainChiffre<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Morceau plein : émis seulement quand la suite arrive (le dernier l'est par `finir`).
        if self.tampon.len() == TAILLE_MORCEAU {
            self.emettre_suivant()?;
        }
        let n = (TAILLE_MORCEAU - self.tampon.len()).min(buf.len());
        self.tampon.extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Cause d'un échec de lecture du flux chiffré.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErreurFlux {
    /// Premier morceau non authentifié : code incorrect (ou fichier modifié dès le début).
    Code,
    /// Morceau suivant non authentifié, fichier coupé, complété ou réordonné.
    Abime,
    /// Erreur de lecture du disque.
    Lecture,
}

impl ErreurFlux {
    fn message(self) -> &'static str {
        match self {
            ErreurFlux::Code => ERREUR_CODE,
            ErreurFlux::Abime => ERREUR_ABIME,
            ErreurFlux::Lecture => ERREUR_LECTURE,
        }
    }
}

/// Lit le contenu en clair d'un flux `PCREXP03` (après l'en-tête), morceau par morceau. Rien
/// n'est rendu d'un morceau avant que son étiquette ne soit vérifiée ; la fin du contenu
/// (`Ok(0)`) n'est rendue qu'après le morceau marqué « dernier ».
pub(crate) struct LecteurChiffre<R: Read> {
    source: R,
    dechiffreur: Option<DecryptorBE32<Aes256Gcm>>,
    aad: [u8; LONGUEUR_EN_TETE_V3],
    tampon: Zeroizing<Vec<u8>>,
    position: usize,
    fini: bool,
    morceaux: u64,
    /// Octet lu en avance pour savoir si le morceau plein courant est le dernier.
    attente: Option<u8>,
    erreur: Option<ErreurFlux>,
}

impl<R: Read> LecteurChiffre<R> {
    pub(crate) fn nouveau(source: R, cle: &[u8; 32], en_tete: &EnTeteV3) -> Self {
        let dechiffreur = DecryptorBE32::<Aes256Gcm>::from_aead(
            Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle)),
            GenericArray::from_slice(en_tete.prefixe()),
        );
        Self {
            source,
            dechiffreur: Some(dechiffreur),
            aad: *en_tete.octets(),
            tampon: Zeroizing::new(Vec::with_capacity(TAILLE_MORCEAU + LONGUEUR_ETIQUETTE)),
            position: 0,
            fini: false,
            morceaux: 0,
            attente: None,
            erreur: None,
        }
    }

    pub(crate) fn erreur(&self) -> Option<ErreurFlux> {
        self.erreur
    }

    #[cfg(test)]
    pub(crate) fn capacite_tampon(&self) -> usize {
        self.tampon.capacity()
    }

    fn echec(&mut self, e: ErreurFlux) -> io::Error {
        self.erreur = Some(e);
        // AES-GCM déchiffre sur place avant de comparer l'étiquette : rien ne reste en mémoire.
        self.tampon.zeroize();
        self.position = 0;
        io::Error::other("flux de sauvegarde invalide")
    }

    /// Lit `buf.len()` octets au plus, jusqu'à la fin du fichier : nombre d'octets lus.
    fn lire_jusqua(&mut self, debut: usize, fin: usize) -> Result<usize, ()> {
        let mut rempli = debut;
        while rempli < fin {
            match self.source.read(&mut self.tampon[rempli..fin]) {
                Ok(0) => break,
                Ok(n) => rempli += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(()),
            }
        }
        Ok(rempli)
    }

    fn remplir(&mut self) -> io::Result<()> {
        let cible = TAILLE_MORCEAU + LONGUEUR_ETIQUETTE;
        self.position = 0;
        self.tampon.clear();
        let deja = match self.attente.take() {
            Some(b) => {
                self.tampon.push(b);
                1
            }
            None => 0,
        };
        // Taille fixe dans la capacité réservée : aucune réallocation.
        self.tampon.resize(cible, 0);
        let rempli = match self.lire_jusqua(deja, cible) {
            Ok(n) => n,
            Err(()) => return Err(self.echec(ErreurFlux::Lecture)),
        };
        self.tampon.truncate(rempli);
        // Morceau plein : dernier seulement si le fichier s'arrête juste après.
        let dernier = if rempli < cible {
            true
        } else {
            let mut un = [0u8; 1];
            loop {
                match self.source.read(&mut un) {
                    Ok(0) => break true,
                    Ok(_) => {
                        self.attente = Some(un[0]);
                        break false;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => return Err(self.echec(ErreurFlux::Lecture)),
                }
            }
        };
        let cause = if self.morceaux == 0 { ErreurFlux::Code } else { ErreurFlux::Abime };
        if rempli < LONGUEUR_ETIQUETTE {
            // Aucun morceau après l'en-tête, ou fichier coupé dans une étiquette.
            return Err(self.echec(if rempli == 0 { ErreurFlux::Abime } else { cause }));
        }
        let resultat = if dernier {
            match self.dechiffreur.take() {
                Some(d) => d.decrypt_last_in_place(&self.aad, &mut *self.tampon),
                None => return Err(self.echec(ErreurFlux::Abime)),
            }
        } else {
            match self.dechiffreur.as_mut() {
                Some(d) => d.decrypt_next_in_place(&self.aad, &mut *self.tampon),
                None => return Err(self.echec(ErreurFlux::Abime)),
            }
        };
        if resultat.is_err() {
            return Err(self.echec(cause));
        }
        self.morceaux += 1;
        self.fini = dernier;
        Ok(())
    }
}

impl<R: Read> Read for LecteurChiffre<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.erreur.is_some() {
            return Err(io::Error::other("flux de sauvegarde invalide"));
        }
        if buf.is_empty() {
            return Ok(0);
        }
        while self.position == self.tampon.len() {
            if self.fini {
                return Ok(0);
            }
            self.remplir()?;
        }
        let n = (self.tampon.len() - self.position).min(buf.len());
        buf[..n].copy_from_slice(&self.tampon[self.position..self.position + n]);
        self.position += n;
        Ok(n)
    }
}

// ── Export ──────────────────────────────────────────────────────────────────

/// Document à mettre dans la sauvegarde : description (sans contenu) et chemin relatif.
#[derive(Debug, Clone)]
pub(crate) struct DocumentAExporter {
    pub meta: serde_json::Value,
    pub chemin_relatif: String,
}

/// Bilan de l'écriture : documents écrits, documents abandonnés pendant l'export (fichier devenu
/// introuvable ou illisible depuis la liste prise sous le verrou de la base), et documents
/// agrandis au-delà de la taille maximale pendant l'export (signalés par leur nom, comme les
/// documents trop volumineux exclus à la liste, jamais comptés comme manquants).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct BilanEcriture {
    pub documents: usize,
    pub abandonnes: usize,
    pub trop_volumineux: Vec<String>,
}

/// Poids en mémoire d'une description lue (`octets` : sa longueur dans la sauvegarde) : ses
/// octets plus `POIDS_VALEUR` par valeur JSON, clés comprises (profondeur bornée par le
/// lecteur JSON).
fn poids_description(meta: &serde_json::Value, octets: u64) -> u64 {
    fn valeurs(v: &serde_json::Value) -> u64 {
        match v {
            serde_json::Value::Array(a) => 1 + a.iter().map(valeurs).sum::<u64>(),
            serde_json::Value::Object(m) => 1 + m.values().map(|v| 1 + valeurs(v)).sum::<u64>(),
            _ => 1,
        }
    }
    octets.saturating_add(valeurs(meta).saturating_mul(POIDS_VALEUR))
}

/// Vrai si chaque description de `documents`, telle qu'écrite dans la sauvegarde, tient dans la
/// borne d'une description et toutes ensemble dans la borne cumulée de l'import
/// (`MAX_DESCRIPTIONS`) : jamais un export que l'import refuserait.
pub(crate) fn descriptions_dans_les_bornes(documents: &[DocumentAExporter]) -> bool {
    descriptions_dans(documents, MAX_DESCRIPTIONS)
}

fn descriptions_dans(documents: &[DocumentAExporter], max: u64) -> bool {
    let mut total = 0u64;
    for d in documents {
        let Ok(octets) = serde_json::to_vec(&d.meta) else { return false };
        let octets = octets.len() as u64;
        if octets > MAX_CADRE_DOCUMENT {
            return false;
        }
        total = total.saturating_add(poids_description(&d.meta, octets));
        if total > max {
            return false;
        }
    }
    true
}

/// Source du contenu d'un document : ouverture (lecture, taille annoncée).
pub(crate) type OuvrirDocument<'a> = dyn Fn(&DocumentAExporter) -> io::Result<(Box<dyn Read + 'a>, u64)> + 'a;

/// Écrit une sauvegarde `PCREXP03` complète dans `sortie` : en-tête, données (`json_gz`, JSON
/// déjà compressé), chaque document lu au fil de l'eau, fin. `controle` est appelé avant chaque
/// document et régulièrement pendant les gros documents (session revérifiée) : une erreur
/// arrête l'écriture. Mémoire : un tampon de morceau pour le chiffrement, un pour la lecture.
pub(crate) fn ecrire_sauvegarde<W: Write>(
    sortie: W,
    cle: &[u8; 32],
    en_tete: &EnTeteV3,
    json_gz: &[u8],
    documents: &[DocumentAExporter],
    ouvrir: &OuvrirDocument<'_>,
    controle: &dyn Fn() -> Result<(), String>,
) -> Result<(W, BilanEcriture), String> {
    let erreur_ecriture = |e: io::Error| {
        eprintln!("[export] écriture de la sauvegarde : {:?}", e.kind());
        ERREUR_ECRITURE_EXPORT.to_string()
    };
    let mut ecrivain = EcrivainChiffre::nouveau(sortie, cle, en_tete).map_err(erreur_ecriture)?;
    ecrivain.cadre(CADRE_DONNEES, json_gz).map_err(erreur_ecriture)?;
    let mut bilan = BilanEcriture::default();
    let mut lu = Zeroizing::new(vec![0u8; TAILLE_MORCEAU]);
    let mut depuis_controle = 0u64;
    for doc in documents {
        controle()?;
        let Ok((mut source, _taille)) = ouvrir(doc) else {
            // Supprimé ou devenu illisible depuis la liste : signalé, aucun cadre écrit.
            eprintln!("[export] document introuvable pendant l'écriture, non exporté");
            bilan.abandonnes += 1;
            continue;
        };
        let meta = Zeroizing::new(serde_json::to_vec(&doc.meta).map_err(|_| ERREUR_CHIFFREMENT.to_string())?);
        ecrivain.cadre(CADRE_DOCUMENT, &meta).map_err(erreur_ecriture)?;
        let mut total = 0u64;
        let mut trop_gros = false;
        let complet = loop {
            let n = match source.read(&mut lu[..]) {
                Ok(0) => break true,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break false,
            };
            total += n as u64;
            if total > DOCUMENT_MAX as u64 {
                // Fichier grossi depuis la liste : trop volumineux, abandonné.
                trop_gros = true;
                break false;
            }
            ecrivain.cadre(CADRE_CONTENU, &lu[..n]).map_err(erreur_ecriture)?;
            depuis_controle += n as u64;
            if depuis_controle >= CONTROLE_TOUS_LES {
                depuis_controle = 0;
                controle()?;
            }
        };
        if complet {
            ecrivain.cadre(CADRE_FIN_DOCUMENT, &[]).map_err(erreur_ecriture)?;
            bilan.documents += 1;
        } else {
            eprintln!("[export] document illisible ou trop volumineux pendant l'écriture, non exporté");
            ecrivain.cadre(CADRE_ABANDON, &[]).map_err(erreur_ecriture)?;
            if trop_gros {
                let nom = doc.meta["nom_fichier"].as_str().unwrap_or("document");
                bilan.trop_volumineux.push(format!("{nom} (agrandi pendant l'export : plus de 50 Mo à lui seul)"));
            } else {
                bilan.abandonnes += 1;
            }
        }
    }
    ecrivain.cadre(CADRE_FIN, &[]).map_err(erreur_ecriture)?;
    let sortie = ecrivain.finir().map_err(erreur_ecriture)?;
    Ok((sortie, bilan))
}

// ── Import ──────────────────────────────────────────────────────────────────

/// Document du fichier déjà écrit (préparé) dans `documents/` pendant la lecture du flux, sous un
/// nom aléatoire, en attendant la validation de l'import (jamais référencé avant).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocumentPrepare {
    pub chemin_relatif: String,
    pub taille: u64,
    /// Premiers octets (signature du format, `valider_contenu_document`).
    pub debut: Vec<u8>,
}

/// Reçoit le contenu des documents pendant la lecture du flux.
pub(crate) trait RecepteurDocuments {
    fn commencer(&mut self, meta: &serde_json::Value) -> Result<(), String>;
    fn ecrire(&mut self, octets: &[u8]) -> Result<(), String>;
    /// Document complet : le fichier préparé, s'il est gardé.
    fn terminer(&mut self, taille: u64, debut: &[u8]) -> Result<Option<DocumentPrepare>, String>;
    fn abandonner(&mut self);
    /// Flux entier lu et authentifié, avant tout usage des documents (validation de l'import).
    fn finir(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// Analyse : le contenu des documents est vérifié (authentifié) puis oublié.
pub(crate) struct IgnorerDocuments;

impl RecepteurDocuments for IgnorerDocuments {
    fn commencer(&mut self, _meta: &serde_json::Value) -> Result<(), String> {
        Ok(())
    }
    fn ecrire(&mut self, _octets: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn terminer(&mut self, _taille: u64, _debut: &[u8]) -> Result<Option<DocumentPrepare>, String> {
        Ok(None)
    }
    fn abandonner(&mut self) {}
}

fn lire_entete_cadre<R: Read>(l: &mut R) -> Result<(u8, u64), String> {
    let mut e = [0u8; 9];
    l.read_exact(&mut e).map_err(|_| ERREUR_ABIME.to_string())?;
    let mut n = [0u8; 8];
    n.copy_from_slice(&e[1..]);
    Ok((e[0], u64::from_be_bytes(n)))
}

/// Lit une sauvegarde `PCREXP03` depuis son premier octet (version comprise). Les documents sont
/// passés à `recepteur` au fil de l'eau ; les données (`J`) sont décompressées et lues. Le flux
/// est lu jusqu'à son dernier morceau authentifié : une sauvegarde coupée, modifiée ou complétée
/// est refusée en entier (`Err`), même si son début était valide.
pub(crate) fn lire_sauvegarde_v3<R: Read>(
    source: R,
    code: &str,
    recepteur: &mut dyn RecepteurDocuments,
    controle: &dyn Fn() -> Result<(), String>,
) -> Result<ExportPayload, String> {
    lire_sauvegarde_v3_bornee(source, code, recepteur, controle, MAX_DESCRIPTIONS)
}

/// `lire_sauvegarde_v3` avec la borne cumulée des descriptions en paramètre (tests).
fn lire_sauvegarde_v3_bornee<R: Read>(
    mut source: R,
    code: &str,
    recepteur: &mut dyn RecepteurDocuments,
    controle: &dyn Fn() -> Result<(), String>,
    max_descriptions: u64,
) -> Result<ExportPayload, String> {
    let mut octets = [0u8; LONGUEUR_EN_TETE_V3];
    if let Err(e) = source.read_exact(&mut octets) {
        return Err(if e.kind() == io::ErrorKind::UnexpectedEof { ERREUR_TRONQUE } else { ERREUR_LECTURE }.to_string());
    }
    let en_tete = EnTeteV3::lire(octets)?;
    let mut lecteur = {
        let cle = deriver_cle_v3(code, en_tete.sel())?;
        LecteurChiffre::nouveau(source, &cle, &en_tete)
    };
    controle()?;
    let resultat = lire_cadres(&mut lecteur, recepteur, controle, max_descriptions);
    match (resultat, lecteur.erreur()) {
        (Ok(p), None) => Ok(p),
        // Erreur du flux (étiquette, lecture) : sa cause prime sur celle vue par les cadres.
        (_, Some(e)) => {
            recepteur.abandonner();
            Err(e.message().to_string())
        }
        (Err(e), None) => {
            recepteur.abandonner();
            Err(e)
        }
    }
}

fn lire_cadres<R: Read>(
    l: &mut LecteurChiffre<R>,
    recepteur: &mut dyn RecepteurDocuments,
    controle: &dyn Fn() -> Result<(), String>,
    max_descriptions: u64,
) -> Result<ExportPayload, String> {
    // Données : premier cadre, JSON gzip borné (anti-bombe de décompression).
    let (type_, longueur) = lire_entete_cadre(l)?;
    if type_ != CADRE_DONNEES {
        return Err(ERREUR_ABIME.to_string());
    }
    if longueur > MAX_JSON_DEC {
        return Err(ERREUR_JSON_TROP_GROS.to_string());
    }
    let mut cadre = (&mut *l).take(longueur);
    let mut json = Zeroizing::new(String::new());
    {
        let mut gz = GzDecoder::new(&mut cadre).take(MAX_JSON_DEC + 1);
        if gz.read_to_string(&mut json).is_err() {
            return Err("Le contenu du fichier d'export est illisible (décompression impossible). Refaites l'export sur le poste d'origine.".to_string());
        }
    }
    if json.len() as u64 > MAX_JSON_DEC {
        return Err(ERREUR_JSON_TROP_GROS.to_string());
    }
    if io::copy(&mut cadre, &mut io::sink()).is_err() || cadre.limit() != 0 {
        return Err(ERREUR_ABIME.to_string());
    }
    crate::commands::export_import::verifier_valeurs_json(&json)?;
    let mut payload: ExportPayload = serde_json::from_str(&json).map_err(|e| {
        eprintln!("[import] JSON: {:?} ligne {} colonne {}", e.classify(), e.line(), e.column());
        ERREUR_JSON_ILLISIBLE.to_string()
    })?;
    drop(json);
    verifier_format(payload.version)?;
    // Les documents ne viennent que des cadres `D` : jamais du JSON dans ce format.
    if !payload.documents.is_empty() {
        return Err(ERREUR_ABIME.to_string());
    }

    let mut prepares: Vec<Option<DocumentPrepare>> = Vec::new();
    let mut morceau = Zeroizing::new(vec![0u8; TAILLE_MORCEAU]);
    let mut depuis_controle = 0u64;
    // Tous les documents décrits, abandonnés compris : chacun peut créer un fichier.
    let mut decrits = 0usize;
    // Poids des descriptions lues (borné au total : elles restent en mémoire).
    let mut descriptions = 0u64;
    loop {
        let (type_, longueur) = lire_entete_cadre(l)?;
        match type_ {
            CADRE_FIN if longueur == 0 => break,
            CADRE_DOCUMENT if longueur <= MAX_CADRE_DOCUMENT => {
                if decrits >= MAX_DOCUMENTS {
                    return Err(TROP_DE_DOCUMENTS.to_string());
                }
                decrits += 1;
                // Avant l'allocation : les octets seuls (le poids n'est jamais moindre).
                if descriptions + longueur > max_descriptions {
                    return Err(TROP_DE_DOCUMENTS.to_string());
                }
                let mut meta = Zeroizing::new(vec![0u8; longueur as usize]);
                l.read_exact(&mut meta).map_err(|_| ERREUR_ABIME.to_string())?;
                let meta: serde_json::Value = serde_json::from_slice(&meta).map_err(|_| ERREUR_JSON_ILLISIBLE.to_string())?;
                if !meta.is_object() {
                    return Err(ERREUR_JSON_ILLISIBLE.to_string());
                }
                // Puis le poids lu (valeurs JSON comprises), avant de la garder.
                descriptions = descriptions.saturating_add(poids_description(&meta, longueur));
                if descriptions > max_descriptions {
                    return Err(TROP_DE_DOCUMENTS.to_string());
                }
                controle()?;
                recepteur.commencer(&meta)?;
                let mut taille = 0u64;
                let mut debut: Vec<u8> = Vec::with_capacity(8);
                loop {
                    let (t, n) = lire_entete_cadre(l)?;
                    match t {
                        CADRE_CONTENU if n > 0 && n <= MAX_CADRE_CONTENU => {
                            let mut reste = n;
                            while reste > 0 {
                                let k = reste.min(TAILLE_MORCEAU as u64) as usize;
                                l.read_exact(&mut morceau[..k]).map_err(|_| ERREUR_ABIME.to_string())?;
                                if debut.len() < 8 {
                                    let manque = (8 - debut.len()).min(k);
                                    debut.extend_from_slice(&morceau[..manque]);
                                }
                                recepteur.ecrire(&morceau[..k])?;
                                taille += k as u64;
                                reste -= k as u64;
                                depuis_controle += k as u64;
                                if depuis_controle >= CONTROLE_TOUS_LES {
                                    depuis_controle = 0;
                                    controle()?;
                                }
                            }
                        }
                        CADRE_FIN_DOCUMENT if n == 0 => {
                            prepares.push(recepteur.terminer(taille, &debut)?);
                            payload.documents.push(meta);
                            break;
                        }
                        CADRE_ABANDON if n == 0 => {
                            recepteur.abandonner();
                            break;
                        }
                        _ => return Err(ERREUR_ABIME.to_string()),
                    }
                }
            }
            _ => return Err(ERREUR_ABIME.to_string()),
        }
    }
    // Rien après le cadre de fin, et le flux s'arrête sur son dernier morceau authentifié.
    let mut un = [0u8; 1];
    match l.read(&mut un) {
        Ok(0) => {}
        _ => return Err(ERREUR_ABIME.to_string()),
    }
    recepteur.finir()?;
    payload.documents_prepares = Some(prepares);
    Ok(payload)
}

/// Documents du fichier écrits dans `documents/` pendant la lecture du flux (dossier de
/// l'application, même protection que les documents enregistrés), sous des noms aléatoires que
/// rien ne référence avant la validation de l'import. Chaque chemin est noté dans un marqueur
/// d'écriture (`EcrituresEnCours`) AVANT la création du fichier : un arrêt brutal les fait
/// supprimer à l'ouverture suivante de la base. Tout fichier non gardé (`garder`, après la
/// validation) est supprimé quand cette structure disparaît, y compris après une erreur ou une
/// panique.
pub(crate) struct DocumentsPrepares {
    base: PathBuf,
    marqueur: Option<crate::commands::document::EcrituresEnCours>,
    chemins: Vec<String>,
    gardes: HashSet<String>,
    courant: Option<(fs::File, String)>,
    /// Le document courant dépasse `DOCUMENT_MAX` : son fichier est supprimé, la suite ignorée.
    courant_ignore: bool,
    /// Chemins déjà notés (sur le disque) dans le marqueur et pas encore utilisés, par
    /// extension : réservés par lots de `RESERVATION_CHEMINS`, une synchronisation du disque
    /// par lot au lieu d'une par document (Mac ancien à disque dur, milliers de documents).
    reserves: Vec<(String, Vec<String>)>,
}

/// Chemins notés d'un coup dans le marqueur d'écriture, par extension.
const RESERVATION_CHEMINS: usize = 32;

impl DocumentsPrepares {
    pub(crate) fn nouveau(base: &Path) -> Self {
        Self {
            base: base.to_path_buf(),
            marqueur: None,
            chemins: Vec::new(),
            gardes: HashSet::new(),
            courant: None,
            courant_ignore: false,
            reserves: Vec::new(),
        }
    }

    /// Fichiers enregistrés par l'import validé : gardés.
    pub(crate) fn garder(&mut self, chemins: &[String]) {
        self.gardes.extend(chemins.iter().cloned());
    }

    fn supprimer_courant(&mut self) {
        if let Some((f, chemin)) = self.courant.take() {
            drop(f);
            crate::commands::document::supprimer_fichiers_dans(&self.base, std::slice::from_ref(&chemin));
        }
    }

    /// Chemin libre pour un document d'extension `ext`, déjà noté sur le disque dans le marqueur.
    fn chemin_reserve(&mut self, ext: &str) -> std::io::Result<String> {
        if self.marqueur.is_none() {
            self.marqueur = Some(crate::commands::document::EcrituresEnCours::commencer(&self.base, &[])?);
            // Entrée du marqueur sur le disque avant celle du premier document.
            synchroniser_dossier(&self.base.join("documents"));
        }
        let i = match self.reserves.iter().position(|(e, _)| e == ext) {
            Some(i) => i,
            None => {
                self.reserves.push((ext.to_string(), Vec::new()));
                self.reserves.len() - 1
            }
        };
        if self.reserves[i].1.is_empty() {
            let lot: Vec<String> =
                (0..RESERVATION_CHEMINS).map(|_| format!("documents/{}.{}", uuid::Uuid::new_v4(), ext)).collect();
            if let Some(m) = self.marqueur.as_mut() {
                m.ajouter(&lot)?;
            }
            self.reserves[i].1 = lot;
        }
        self.reserves[i].1.pop().ok_or_else(|| io::Error::other("réservation vide"))
    }

    fn ouvrir(&mut self, ext: &str) -> std::io::Result<()> {
        let chemin = self.chemin_reserve(ext)?;
        let abs = crate::commands::document::resolve_safe_document_path(&self.base, &chemin).map_err(io::Error::other)?;
        // Document en clair : lisible par le seul utilisateur dès sa création (Unix 0600, Windows
        // DACL privée), sans suivre un lien à son nom.
        let f = crate::fichiers_prives::creer_fichier_prive(&abs)?;
        self.chemins.push(chemin.clone());
        self.courant = Some((f, chemin));
        Ok(())
    }
}

impl RecepteurDocuments for DocumentsPrepares {
    fn commencer(&mut self, meta: &serde_json::Value) -> Result<(), String> {
        self.supprimer_courant();
        self.courant_ignore = false;
        // Même nom et même extension que l'import (`importer_documents`) : une extension non
        // acceptée n'est jamais écrite sur le disque (document compté non importé).
        let nom = crate::commands::document::nom_fichier_sur(meta["nom_fichier"].as_str().unwrap_or(""), "document.pdf");
        let ext = Path::new(&nom).extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
        if !crate::validators::EXTENSIONS_DOCUMENT.contains(&ext.as_str()) {
            self.courant_ignore = true;
            return Ok(());
        }
        self.ouvrir(&ext).map_err(|e| {
            eprintln!("[import] préparation d'un document : {:?}", e.kind());
            ECHEC_ECRITURE_DOCUMENTS.to_string()
        })
    }

    fn ecrire(&mut self, octets: &[u8]) -> Result<(), String> {
        if self.courant_ignore {
            return Ok(());
        }
        let Some((f, _)) = self.courant.as_mut() else { return Ok(()) };
        let taille = f.metadata().map(|m| m.len()).unwrap_or(0);
        if taille + octets.len() as u64 > DOCUMENT_MAX as u64 {
            // Plus gros que tout document accepté : non importé, rien n'en est gardé.
            self.supprimer_courant();
            self.courant_ignore = true;
            return Ok(());
        }
        f.write_all(octets).map_err(|e| {
            eprintln!("[import] écriture d'un document : {:?}", e.kind());
            ECHEC_ECRITURE_DOCUMENTS.to_string()
        })
    }

    fn terminer(&mut self, taille: u64, debut: &[u8]) -> Result<Option<DocumentPrepare>, String> {
        if self.courant_ignore {
            self.courant_ignore = false;
            return Ok(None);
        }
        let Some((f, chemin)) = self.courant.take() else { return Ok(None) };
        // Contenu sur le disque avant la validation de l'import : après une coupure de courant,
        // jamais une ligne `document` validée vers un fichier vide ou tronqué.
        let synchro = f.sync_all();
        drop(f);
        if let Err(e) = synchro {
            eprintln!("[import] synchronisation d'un document : {:?}", e.kind());
            crate::commands::document::supprimer_fichiers_dans(&self.base, std::slice::from_ref(&chemin));
            return Err(ECHEC_ECRITURE_DOCUMENTS.to_string());
        }
        // Entrée du fichier dans `documents/` : synchronisée une seule fois pour tous les
        // documents, à la fin du flux (`finir`), toujours avant la validation de l'import.
        Ok(Some(DocumentPrepare { chemin_relatif: chemin, taille, debut: debut.to_vec() }))
    }

    fn finir(&mut self) -> Result<(), String> {
        if !self.chemins.is_empty() {
            synchroniser_dossier(&self.base.join("documents"));
        }
        Ok(())
    }

    fn abandonner(&mut self) {
        self.supprimer_courant();
        self.courant_ignore = false;
    }
}

/// Entrée d'un dossier (fichier créé) sur le disque (Unix ; sans objet sous Windows, où NTFS
/// journalise la création et où un dossier ne se synchronise pas).
fn synchroniser_dossier(dossier: &Path) {
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dossier) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dossier;
}

impl Drop for DocumentsPrepares {
    fn drop(&mut self) {
        self.supprimer_courant();
        let a_supprimer: Vec<String> = self.chemins.iter().filter(|c| !self.gardes.contains(*c)).cloned().collect();
        crate::commands::document::supprimer_fichiers_dans(&self.base, &a_supprimer);
        if let Some(m) = self.marqueur.take() {
            m.terminer();
        }
    }
}

// ── Fichiers chiffrés en cours (dossier de l'application) ───────────────────

/// Sauvegardes chiffrées en cours (export généré pas encore enregistré, fichier d'import
/// transmis par la fenêtre) : TOUJOURS chiffrées (le fichier `.pcrexp` lui-même), dans le
/// dossier de l'application, supprimées après usage, à la fermeture de la fenêtre, au prochain
/// export ou import et au démarrage.
pub(crate) const DOSSIER_EN_COURS: &str = "sauvegardes-en-cours";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sens {
    Export,
    Import,
}

impl Sens {
    fn prefixe(self) -> &'static str {
        match self {
            Sens::Export => "export-",
            Sens::Import => "import-",
        }
    }
}

pub(crate) const JETON_INVALIDE: &str = "Fichier de sauvegarde introuvable : relancez l'opération.";

/// Identifiant aléatoire (128 bits, hexadécimal) d'un fichier en cours.
pub(crate) fn nouveau_jeton() -> String {
    let mut alea = [0u8; 16];
    OsRng.unwrap_err().fill_bytes(&mut alea);
    alea.iter().map(|b| format!("{:02x}", b)).collect()
}

fn dossier_en_cours(base: &Path) -> Result<PathBuf, String> {
    let dossier = base.join(DOSSIER_EN_COURS);
    if fs::symlink_metadata(&dossier).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(JETON_INVALIDE.to_string());
    }
    Ok(dossier)
}

/// Chemin du fichier en cours `jeton` (32 caractères hexadécimaux, jamais un chemin).
pub(crate) fn chemin_en_cours(base: &Path, sens: Sens, jeton: &str) -> Result<PathBuf, String> {
    if jeton.len() != 32 || !jeton.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(JETON_INVALIDE.to_string());
    }
    let chemin = dossier_en_cours(base)?.join(format!("{}{jeton}.pcrexp", sens.prefixe()));
    if fs::symlink_metadata(&chemin).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(JETON_INVALIDE.to_string());
    }
    Ok(chemin)
}

/// Supprime les fichiers en cours d'un sens (nouvel export ou nouvel import : un seul à la fois).
pub(crate) fn purger(base: &Path, sens: Sens) {
    let Ok(dossier) = dossier_en_cours(base) else { return };
    let Ok(entrees) = fs::read_dir(dossier) else { return };
    for e in entrees.flatten() {
        if e.file_name().to_string_lossy().starts_with(sens.prefixe()) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Plus aucun fichier en cours (tous chiffrés de toute façon).
pub(crate) fn purger_tout(base: &Path) {
    purger(base, Sens::Export);
    purger(base, Sens::Import);
}

/// Démarrage de l'application (une seule fois, avant toute fenêtre) : les sauvegardes en cours
/// d'une exécution précédente (export non enregistré, fichier d'import transmis) sont
/// supprimées. Jamais à l'ouverture de la base, qui suit chaque connexion. Dossier de données
/// inconnu : rien (jamais le dossier courant).
pub(crate) fn purger_au_demarrage(base: Option<&Path>) {
    if let Some(base) = base {
        purger_tout(base);
    }
}

/// Crée le fichier en cours `jeton` (lisible par le seul utilisateur, jamais un lien suivi).
pub(crate) fn creer_en_cours(base: &Path, sens: Sens, jeton: &str) -> io::Result<fs::File> {
    let chemin = chemin_en_cours(base, sens, jeton).map_err(io::Error::other)?;
    let dossier = base.join(DOSSIER_EN_COURS);
    fs::create_dir_all(&dossier)?;
    // Dossier privé (Unix 0700, Windows DACL protégée) ; un échec n'empêche pas l'opération :
    // le fichier lui-même est toujours créé privé.
    crate::fichiers_prives::proteger_dossier_ou_journaliser(&dossier, "des sauvegardes en cours");
    crate::fichiers_prives::creer_fichier_prive(&chemin)
}

/// Ouvre le fichier en cours `jeton` existant, en lecture ou en ajout à la fin, sans jamais
/// suivre un lien : vérifié par `chemin_en_cours`, puis à l'ouverture (`fichiers_prives::
/// ouvrir_sans_lien` : Windows `FILE_FLAG_OPEN_REPARSE_POINT` et refus d'un point d'analyse,
/// Linux en CI : vérification préalable seule) : aucun lien posé entre la vérification et l'ouverture n'est suivi.
pub(crate) fn ouvrir_en_cours(base: &Path, sens: Sens, jeton: &str, ajout: bool) -> io::Result<fs::File> {
    let chemin = chemin_en_cours(base, sens, jeton).map_err(io::Error::other)?;
    let mut options = fs::OpenOptions::new();
    if ajout {
        options.append(true);
    } else {
        options.read(true);
    }
    crate::fichiers_prives::ouvrir_sans_lien(&mut options, &chemin)
}

/// Supprime le fichier en cours `jeton` (absent : rien).
pub(crate) fn supprimer_en_cours(base: &Path, sens: Sens, jeton: &str) {
    if let Ok(chemin) = chemin_en_cours(base, sens, jeton) {
        let _ = fs::remove_file(chemin);
    }
}

/// Export : écrit la sauvegarde `PCREXP03` complète dans le fichier en cours `jeton` (dossier
/// de l'application, chiffré uniquement), les documents étant lus au fil de l'eau dans
/// `documents/`. Dérivation Argon2id ici (fil bloquant de l'appelant), session revérifiée
/// (`controle`) après elle, avant chaque document et tous les 16 Mio. Tout échec supprime le
/// fichier en cours. Rend la taille du fichier et le bilan des documents.
pub(crate) fn ecrire_export_en_cours(
    base: &Path,
    jeton: &str,
    code: &str,
    json_gz: &[u8],
    documents: &[DocumentAExporter],
    controle: &dyn Fn() -> Result<(), String>,
) -> Result<(u64, BilanEcriture), String> {
    // Un seul export préparé à la fois.
    purger(base, Sens::Export);
    let en_tete = EnTeteV3::nouveau();
    let cle = deriver_cle_v3(code, en_tete.sel())?;
    controle()?;
    let fichier = creer_en_cours(base, Sens::Export, jeton).map_err(|e| {
        eprintln!("[export] fichier en cours : {:?}", e.kind());
        "Impossible de préparer la sauvegarde dans le dossier de l'application. Vérifiez l'espace disque disponible puis recommencez.".to_string()
    })?;
    let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
        let abs = crate::commands::document::resolve_safe_document_path(base, &d.chemin_relatif).map_err(io::Error::other)?;
        let f = crate::fichiers_prives::ouvrir_sans_lien(fs::OpenOptions::new().read(true), &abs)?;
        let taille = f.metadata()?.len();
        Ok((Box::new(f), taille))
    };
    let sortie = io::BufWriter::with_capacity(TAILLE_MORCEAU + LONGUEUR_ETIQUETTE, fichier);
    let resultat = ecrire_sauvegarde(sortie, &cle, &en_tete, json_gz, documents, &ouvrir, controle).and_then(|(sortie, bilan)| {
        let f = sortie.into_inner().map_err(|e| {
            eprintln!("[export] écriture de la sauvegarde : {:?}", e.error().kind());
            ERREUR_ECRITURE_EXPORT.to_string()
        })?;
        f.sync_all().map_err(|_| ERREUR_ECRITURE_EXPORT.to_string())?;
        let taille = f.metadata().map(|m| m.len()).map_err(|_| ERREUR_ECRITURE_EXPORT.to_string())?;
        Ok((taille, bilan))
    });
    if resultat.is_err() {
        supprimer_en_cours(base, Sens::Export, jeton);
    }
    resultat
}

const ERREUR_ECRITURE_EXPORT: &str = "Impossible d'écrire la sauvegarde dans le dossier de l'application. Vérifiez l'espace disque disponible puis recommencez.";

#[cfg(test)]
pub(crate) mod memoire {
    //! Pic d'allocation mesuré sur le fil du test seulement (les autres tests, en parallèle,
    //! n'y comptent pas) : compteur par fil, activé à la demande.
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    pub struct Compteur;

    thread_local! {
        static ACTIF: Cell<bool> = const { Cell::new(false) };
        static COURANT: Cell<i64> = const { Cell::new(0) };
        static PIC: Cell<i64> = const { Cell::new(0) };
    }

    fn compter(delta: i64) {
        let _ = ACTIF.try_with(|a| {
            if a.get() {
                let _ = COURANT.try_with(|c| {
                    let v = c.get() + delta;
                    c.set(v);
                    let _ = PIC.try_with(|p| if v > p.get() { p.set(v) });
                });
            }
        });
    }

    unsafe impl GlobalAlloc for Compteur {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                compter(layout.size() as i64);
            }
            p
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) };
            compter(-(layout.size() as i64));
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                compter(layout.size() as i64);
            }
            p
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                compter(new_size as i64 - layout.size() as i64);
            }
            p
        }
    }

    #[global_allocator]
    static ALLOCATEUR: Compteur = Compteur;

    /// Pic (octets) des allocations faites par ce fil pendant `f`, au-delà du niveau de départ.
    pub fn pic_pendant<T>(f: impl FnOnce() -> T) -> (T, i64) {
        COURANT.with(|c| c.set(0));
        PIC.with(|p| p.set(0));
        ACTIF.with(|a| a.set(true));
        let r = f();
        ACTIF.with(|a| a.set(false));
        (r, PIC.with(|p| p.get()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::export_import::FORMAT_EXPORT;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use serde_json::json;

    const CODE: &str = "AB3K-D7XQ-2MPR-9TW4";

    fn ok() -> Result<(), String> {
        Ok(())
    }

    fn json_gz(p: &ExportPayload) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(serde_json::to_string(p).unwrap().as_bytes()).unwrap();
        gz.finish().unwrap()
    }

    fn payload() -> ExportPayload {
        ExportPayload {
            version: FORMAT_EXPORT,
            exported_at: "2026-12-07T10:00:00+00:00".to_string(),
            etablissements: vec![json!({"id": 1, "denomination": "Établissement fictif"})],
            travailleurs: vec![json!({"id": 1, "etablissement_id": 1, "nom": "Fictif", "prenom": "Zoé"})],
            ..Default::default()
        }
    }

    fn doc(i: i64, nom: &str) -> DocumentAExporter {
        DocumentAExporter {
            meta: json!({"id": i, "entity_type": "appareil", "entity_id": 3, "type_document": "notice", "nom_fichier": nom, "uploaded_at": null}),
            chemin_relatif: format!("documents/{i}.pdf"),
        }
    }

    /// Contenu déterministe d'un document de `taille` octets (signature PDF en tête).
    fn contenu(i: i64, taille: usize) -> Vec<u8> {
        let mut v: Vec<u8> = b"%PDF-1.7 ".to_vec();
        let mut x = (i as u32).wrapping_mul(2654435761u32);
        while v.len() < taille {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            v.push(x as u8);
        }
        v.truncate(taille);
        v
    }

    /// Sauvegarde en mémoire (petits documents) : octets du fichier.
    fn sauvegarde(docs: &[(DocumentAExporter, Vec<u8>)]) -> Vec<u8> {
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let liste: Vec<DocumentAExporter> = docs.iter().map(|(d, _)| d.clone()).collect();
        let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
            let (_, c) = docs.iter().find(|(x, _)| x.chemin_relatif == d.chemin_relatif).unwrap();
            Ok((Box::new(io::Cursor::new(c.clone())), c.len() as u64))
        };
        let (f, bilan) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        assert_eq!(bilan, BilanEcriture { documents: docs.len(), abandonnes: 0, trop_volumineux: vec![] });
        f
    }

    /// Récepteur de test : contenus reçus en mémoire.
    #[derive(Default)]
    struct Memoire {
        docs: Vec<Vec<u8>>,
        courant: Vec<u8>,
        abandons: usize,
    }

    impl RecepteurDocuments for Memoire {
        fn commencer(&mut self, _meta: &serde_json::Value) -> Result<(), String> {
            self.courant.clear();
            Ok(())
        }
        fn ecrire(&mut self, octets: &[u8]) -> Result<(), String> {
            self.courant.extend_from_slice(octets);
            Ok(())
        }
        fn terminer(&mut self, taille: u64, debut: &[u8]) -> Result<Option<DocumentPrepare>, String> {
            assert_eq!(taille as usize, self.courant.len());
            assert_eq!(debut, &self.courant[..self.courant.len().min(8)]);
            self.docs.push(std::mem::take(&mut self.courant));
            Ok(None)
        }
        fn abandonner(&mut self) {
            self.abandons += 1;
        }
    }

    fn lire(f: &[u8], code: &str) -> Result<(ExportPayload, Memoire), String> {
        let mut m = Memoire::default();
        let p = lire_sauvegarde_v3(io::Cursor::new(f), code, &mut m, &ok)?;
        Ok((p, m))
    }

    fn trois_documents() -> Vec<(DocumentAExporter, Vec<u8>)> {
        vec![
            (doc(1, "a.pdf"), contenu(1, 3 * TAILLE_MORCEAU + 17)),
            (doc(2, "b.pdf"), contenu(2, 10)),
            (doc(3, "c.pdf"), contenu(3, 2 * TAILLE_MORCEAU)),
        ]
    }

    /// Positions des morceaux chiffrés : (début, fin) de chacun après l'en-tête.
    fn morceaux(f: &[u8]) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        let mut i = LONGUEUR_EN_TETE_V3;
        while i < f.len() {
            let fin = (i + TAILLE_MORCEAU + LONGUEUR_ETIQUETTE).min(f.len());
            v.push((i, fin));
            i = fin;
        }
        v
    }

    #[test]
    fn aller_retour_donnees_et_documents_identiques() {
        let docs = trois_documents();
        let f = sauvegarde(&docs);
        assert!(f.starts_with(b"PCREXP03"));
        assert!(morceaux(&f).len() > 5, "plusieurs morceaux");
        let (p, m) = lire(&f, "ab3k d7xq 2mpr 9tw4").unwrap();
        assert_eq!(p.etablissements, payload().etablissements);
        assert_eq!(p.travailleurs, payload().travailleurs);
        assert_eq!(p.documents, docs.iter().map(|(d, _)| d.meta.clone()).collect::<Vec<_>>());
        assert_eq!(m.docs, docs.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>());
        assert_eq!(p.documents_prepares, Some(vec![None, None, None]));
    }

    #[test]
    fn sans_document_et_document_vide() {
        let f = sauvegarde(&[]);
        let (p, m) = lire(&f, CODE).unwrap();
        assert!(p.documents.is_empty() && m.docs.is_empty());
        let f = sauvegarde(&[(doc(1, "vide.pdf"), Vec::new())]);
        let (p, m) = lire(&f, CODE).unwrap();
        assert_eq!(p.documents.len(), 1);
        assert_eq!(m.docs, vec![Vec::<u8>::new()]);
    }

    #[test]
    fn en_tete_porte_version_parametres_et_taille_des_morceaux() {
        let e = EnTeteV3::nouveau();
        let o = e.octets();
        assert_eq!(&o[..8], b"PCREXP03");
        assert_eq!(u32::from_be_bytes(o[8..12].try_into().unwrap()), 65536);
        assert_eq!(u32::from_be_bytes(o[12..16].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(o[16..20].try_into().unwrap()), 4);
        assert_eq!(u32::from_be_bytes(o[43..47].try_into().unwrap()), 65536);
        // Sel et préfixe aléatoires : deux en-têtes diffèrent.
        assert_ne!(EnTeteV3::nouveau().octets()[20..43], o[20..43]);
        // Paramètres de PCREXP02 (lot Q) : mêmes coûts.
        assert_eq!(ARGON2_V3, (65536, 3, 4));
    }

    #[test]
    fn code_incorrect_refuse() {
        let f = sauvegarde(&trois_documents());
        assert_eq!(lire(&f, "AB3K-D7XQ-2MPR-9TW5").err().unwrap(), ERREUR_CODE);
    }

    #[test]
    fn octet_modifie_n_importe_ou_refuse() {
        let f = sauvegarde(&trois_documents());
        let m = morceaux(&f);
        // En-tête (version, paramètres, sel, préfixe, taille), premier morceau, milieu, dernier.
        let positions = [0, 9, 13, 17, 21, 37, 44, LONGUEUR_EN_TETE_V3, m[2].0 + 5, m[m.len() - 1].1 - 1];
        for i in positions {
            let mut g = f.clone();
            g[i] ^= 0x01;
            let err = lire(&g, CODE).err().unwrap_or_else(|| panic!("octet {i} modifié accepté"));
            assert!(
                [ERREUR_CODE, ERREUR_ABIME, ERREUR_PAS_UN_EXPORT].contains(&err.as_str()),
                "octet {i} : {err}"
            );
        }
        // Morceau intermédiaire modifié : fichier abîmé (le code était bon).
        let mut g = f.clone();
        g[m[3].0 + 100] ^= 0x80;
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
    }

    #[test]
    fn morceaux_reordonnes_ou_dupliques_refuses() {
        let f = sauvegarde(&trois_documents());
        let m = morceaux(&f);
        let morceau = |k: usize| f[m[k].0..m[k].1].to_vec();
        // Échange de deux morceaux pleins.
        let mut g = f[..m[1].0].to_vec();
        g.extend(morceau(2));
        g.extend(morceau(1));
        g.extend_from_slice(&f[m[3].0..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
        // Morceau dupliqué.
        let mut g = f[..m[2].1].to_vec();
        g.extend(morceau(2));
        g.extend_from_slice(&f[m[3].0..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
        // Morceau retiré au milieu.
        let mut g = f[..m[1].0].to_vec();
        g.extend_from_slice(&f[m[2].0..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
    }

    #[test]
    fn coupe_a_la_frontiere_d_un_morceau_ou_dernier_retire_refuse() {
        let f = sauvegarde(&trois_documents());
        let m = morceaux(&f);
        // Dernier morceau retiré : l'avant-dernier n'a pas le drapeau « dernier ».
        assert_eq!(lire(&f[..m[m.len() - 1].0], CODE).err().unwrap(), ERREUR_ABIME);
        // Coupé après chaque morceau (frontière exacte), et au milieu d'un morceau.
        for k in 1..m.len() - 1 {
            let err = lire(&f[..m[k].1], CODE).err().unwrap();
            assert_eq!(err, ERREUR_ABIME, "coupé après le morceau {k}");
            let err = lire(&f[..m[k].0 + 40], CODE).err().unwrap();
            assert_eq!(err, ERREUR_ABIME, "coupé dans le morceau {k}");
        }
        // Coupé après le premier morceau : il passe pour le dernier, refusé (code ou fichier).
        assert_eq!(lire(&f[..m[0].1], CODE).err().unwrap(), ERREUR_CODE);
        // En-tête seul ou incomplet.
        assert_eq!(lire(&f[..LONGUEUR_EN_TETE_V3], CODE).err().unwrap(), ERREUR_ABIME);
        assert_eq!(lire(&f[..LONGUEUR_EN_TETE_V3 - 1], CODE).err().unwrap(), ERREUR_TRONQUE);
        assert_eq!(lire(&f[..LONGUEUR_EN_TETE_V3 + 10], CODE).err().unwrap(), ERREUR_CODE);
    }

    #[test]
    fn octets_ajoutes_apres_la_fin_refuses() {
        let f = sauvegarde(&trois_documents());
        for ajout in [vec![0u8], vec![0u8; 16], vec![7u8; TAILLE_MORCEAU + LONGUEUR_ETIQUETTE]] {
            let mut g = f.clone();
            g.extend(ajout);
            assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
        }
        // Morceau valide d'un autre fichier ajouté à la fin.
        let autre = sauvegarde(&[]);
        let mut g = f.clone();
        g.extend_from_slice(&autre[LONGUEUR_EN_TETE_V3..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
    }

    #[test]
    fn morceaux_echanges_entre_deux_fichiers_refuses() {
        // Même code, mêmes documents : clés différentes (sel), donc aucun morceau transposable.
        let a = sauvegarde(&trois_documents());
        let b = sauvegarde(&trois_documents());
        let ma = morceaux(&a);
        let mb = morceaux(&b);
        assert_eq!(ma, mb);
        let mut g = a[..ma[2].0].to_vec();
        g.extend_from_slice(&b[mb[2].0..mb[2].1]);
        g.extend_from_slice(&a[ma[3].0..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_ABIME);
        // En-tête de l'un avec les morceaux de l'autre.
        let mut g = b[..LONGUEUR_EN_TETE_V3].to_vec();
        g.extend_from_slice(&a[LONGUEUR_EN_TETE_V3..]);
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_CODE);
    }

    #[test]
    fn en_tete_aux_parametres_differents_refuse_sans_derivation() {
        let f = sauvegarde(&[]);
        // Coût Argon2 imposé par le fichier : jamais suivi.
        let mut g = f.clone();
        g[8..12].copy_from_slice(&(4u32 * 1024 * 1024).to_be_bytes());
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_PAS_UN_EXPORT);
        let mut g = f.clone();
        g[43..47].copy_from_slice(&(1u32 << 30).to_be_bytes());
        assert_eq!(lire(&g, CODE).err().unwrap(), ERREUR_PAS_UN_EXPORT);
    }

    /// Vecteurs : nonce STREAM = préfixe ‖ compteur (BE32) ‖ drapeau, chaque morceau étant un
    /// AES-256-GCM ordinaire avec l'en-tête en données associées (recalculé ici sans le module).
    #[test]
    fn construction_stream_conforme_aux_nonces_attendus() {
        use aes_gcm::aead::{Aead, Payload};
        let docs = [(doc(1, "a.pdf"), contenu(1, TAILLE_MORCEAU + 5))];
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let ouvrir = |_: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
            Ok((Box::new(io::Cursor::new(docs[0].1.clone())), 0))
        };
        let (f, _) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &[docs[0].0.clone()], &ouvrir, &ok).unwrap();
        let aes = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(cle.as_ref()));
        let m = morceaux(&f);
        let mut clair = Vec::new();
        for (k, (a, b)) in m.iter().enumerate() {
            let mut nonce = [0u8; 12];
            nonce[..7].copy_from_slice(&en_tete.octets()[36..43]);
            nonce[7..11].copy_from_slice(&(k as u32).to_be_bytes());
            nonce[11] = (k == m.len() - 1) as u8;
            let p = aes
                .decrypt(GenericArray::from_slice(&nonce), Payload { msg: &f[*a..*b], aad: en_tete.octets() })
                .unwrap_or_else(|_| panic!("morceau {k}"));
            assert!(k == m.len() - 1 || p.len() == TAILLE_MORCEAU);
            clair.extend(p);
        }
        // Cadres en clair : J, D, C…, F, Z.
        assert_eq!(clair[0], b'J');
        assert_eq!(&clair[clair.len() - 9..], &[b'Z', 0, 0, 0, 0, 0, 0, 0, 0]);
        // Vecteur fixe de la clé (Argon2id v1.3, 64 Mio, t = 3, p = 4) : code et sel connus.
        let cle_connue = deriver_cle_v3("ABCD", &[0u8; 16]).unwrap();
        let mut attendue = [0u8; 32];
        argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, argon2::Params::new(65536, 3, 4, Some(32)).unwrap())
            .hash_password_into(b"ABCD", &[0u8; 16], &mut attendue)
            .unwrap();
        assert_eq!(*cle_connue, attendue);
    }

    #[test]
    fn document_agrandi_au_dela_de_la_borne_pendant_l_export_signale_par_son_nom() {
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let liste = vec![doc(1, "grossi.pdf"), doc(2, "ok.pdf")];
        let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
            match d.meta["id"].as_i64() {
                // Annoncé petit à la liste, devenu plus gros que la borne depuis.
                Some(1) => Ok((Box::new(io::repeat(b'%').take(DOCUMENT_MAX as u64 + 1)), 10)),
                _ => Ok((Box::new(io::Cursor::new(b"%PDF-1.4".to_vec())), 8)),
            }
        };
        let (f, bilan) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        // Ni écrit ni compté comme manquant : signalé avec les documents trop volumineux.
        assert_eq!(bilan.documents, 1);
        assert_eq!(bilan.abandonnes, 0);
        assert_eq!(bilan.trop_volumineux, vec!["grossi.pdf (agrandi pendant l'export : plus de 50 Mo à lui seul)".to_string()]);
        let (p, m) = lire(&f, CODE).unwrap();
        assert_eq!(p.documents.len(), 1);
        assert_eq!(p.documents[0]["id"], 2);
        assert_eq!(m.abandons, 1);
    }

    #[test]
    fn documents_abandonnes_comptes_dans_la_borne_du_nombre_de_documents() {
        // MAX_DOCUMENTS + 1 couples « description + abandon » : refusé, sans attendre la fin.
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let liste: Vec<DocumentAExporter> = (0..=MAX_DOCUMENTS as i64).map(|i| doc(i, "a.pdf")).collect();
        struct Illisible;
        impl Read for Illisible {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("illisible"))
            }
        }
        let ouvrir = |_: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> { Ok((Box::new(Illisible), 1)) };
        let (f, bilan) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        assert_eq!(bilan.abandonnes, MAX_DOCUMENTS + 1);
        let erreur = lire(&f, CODE).err().unwrap();
        assert_eq!(erreur, TROP_DE_DOCUMENTS);
    }

    /// Revue sécurité 1 : une sauvegarde `PCREXP03` présentée comme `PCREXP02` ou `PCREXP01`
    /// n'est jamais lue. Même pour le cas le plus favorable à un attaquant (sel recopié, donc
    /// même clé qu'en `PCREXP02`, et nonce du morceau recopié), l'étiquette GCM porte sur l'en-tête
    /// `PCREXP03` complet : l'en-tête `PCREXP02` (autres données associées) ne s'authentifie pas.
    #[test]
    fn retour_a_un_ancien_format_refuse() {
        use aes_gcm::aead::{Aead, Payload};
        use base64::Engine;
        let lire_ancien = |f: &[u8]| {
            crate::commands::export_import::lire_fichier_import(&base64::engine::general_purpose::STANDARD.encode(f), CODE)
        };
        let f = sauvegarde(&[]);
        assert_eq!(morceaux(&f).len(), 1);
        let en_tete = EnTeteV3::lire(f[..LONGUEUR_EN_TETE_V3].try_into().unwrap()).unwrap();
        // Version seule réécrite.
        for v in [b"PCREXP02", b"PCREXP01"] {
            let mut g = f.clone();
            g[..8].copy_from_slice(v);
            assert!(lire_ancien(&g).is_err());
        }
        // Fichier `PCREXP02` construit avec le sel, le nonce et le morceau de la sauvegarde.
        let mut nonce = [0u8; 12];
        nonce[..LONGUEUR_PREFIXE].copy_from_slice(en_tete.prefixe());
        nonce[11] = 1; // compteur 0, drapeau « dernier »
        let morceau = &f[LONGUEUR_EN_TETE_V3..];
        let mut v2 = b"PCREXP02".to_vec();
        v2.extend_from_slice(en_tete.sel());
        v2.extend_from_slice(&nonce);
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let aes = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&cle[..]));
        let n = aes_gcm::Nonce::from_slice(&nonce);
        // Contrôle du test : même clé et même nonce, le morceau s'ouvre avec l'en-tête PCREXP03…
        assert!(aes.decrypt(n, Payload { msg: morceau, aad: en_tete.octets() }).is_ok());
        // … et jamais avec l'en-tête PCREXP02.
        assert!(aes.decrypt(n, Payload { msg: morceau, aad: &v2 }).is_err());
        let mut g = v2.clone();
        g.extend_from_slice(morceau);
        assert_eq!(lire_ancien(&g).err().unwrap(), ERREUR_CODE);
        g[..8].copy_from_slice(b"PCREXP01");
        assert_eq!(lire_ancien(&g).err().unwrap(), ERREUR_CODE);
    }

    /// Revue sécurité 1 : descriptions de documents bornées au total (elles restent en
    /// mémoire) ; au-delà, refus avant de lire la description suivante, sans fichier préparé.
    #[test]
    fn descriptions_bornees_au_total() {
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        // Descriptions de 4 Kio environ (nom gonflé), contenu vide puis fin.
        let gros_nom = "n".repeat(4000);
        let liste: Vec<DocumentAExporter> = (0..10).map(|i| doc(i, &gros_nom)).collect();
        let ouvrir = |_: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> { Ok((Box::new(io::empty()), 0)) };
        let (f, _) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        let une = poids_description(&liste[0].meta, serde_json::to_vec(&liste[0].meta).unwrap().len() as u64);
        // Neuf descriptions et demie : la dixième dépasse.
        let mut m = Memoire::default();
        let borne = une * 9 + une / 2;
        let erreur = lire_sauvegarde_v3_bornee(io::Cursor::new(&f), CODE, &mut m, &ok, borne).err().unwrap();
        assert_eq!(erreur, TROP_DE_DOCUMENTS);
        // Juste à la borne : accepté.
        let mut m = Memoire::default();
        let p = lire_sauvegarde_v3_bornee(io::Cursor::new(&f), CODE, &mut m, &ok, une * 10).unwrap();
        assert_eq!(p.documents.len(), 10);
        // Même borne à l'export : jamais une sauvegarde que l'import refuserait.
        assert!(descriptions_dans(&liste, une * 10));
        assert!(!descriptions_dans(&liste, une * 10 - 1));
        assert!(descriptions_dans_les_bornes(&liste));
        // Borne réelle : 100 000 descriptions réelles y tiennent, même avec le plus long nom de
        // fichier macOS (255 caractères, ici sur 4 octets chacun) : l'export n'est pas refusé.
        let reel = DocumentAExporter {
            meta: json!({"id": i64::MAX, "entity_type": "verification_technique", "entity_id": i64::MAX,
                "type_document": "rapport_verification_initiale", "nom_fichier": "𝔸".repeat(255),
                "uploaded_at": "2026-12-07 10:00:00"}),
            chemin_relatif: String::new(),
        };
        let poids_reel = poids_description(&reel.meta, serde_json::to_vec(&reel.meta).unwrap().len() as u64);
        assert!(poids_reel * crate::commands::import_maintenance::MAX_DOCUMENTS as u64 <= MAX_DESCRIPTIONS);
    }

    /// Revue sécurité 2 : une description dense (64 Kio de `[0,0,…]`, environ 1 Mio une fois
    /// lue) pèse ses valeurs JSON, pas seulement ses octets ; au-delà de la borne, refus.
    #[test]
    fn descriptions_denses_bornees_par_leur_poids_en_memoire() {
        let zeros = vec![0u8; 30_000];
        let dense = DocumentAExporter { meta: json!({"nom_fichier": "a.pdf", "x": zeros}), chemin_relatif: String::new() };
        let octets = serde_json::to_vec(&dense.meta).unwrap().len() as u64;
        assert!(octets <= MAX_CADRE_DOCUMENT);
        let poids = poids_description(&dense.meta, octets);
        assert!(poids > octets * 20, "{poids} pour {octets} octets");
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let liste = vec![dense.clone(), dense.clone(), dense];
        let ouvrir = |_: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> { Ok((Box::new(io::empty()), 0)) };
        let (f, _) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        // Les octets des trois tiennent dans la borne, pas leur poids : refus.
        let borne = poids * 2 + octets;
        assert!(octets * 3 <= borne);
        let erreur = lire_sauvegarde_v3_bornee(io::Cursor::new(&f), CODE, &mut Memoire::default(), &ok, borne).err().unwrap();
        assert_eq!(erreur, TROP_DE_DOCUMENTS);
        assert!(!descriptions_dans(&liste, borne));
        let p = lire_sauvegarde_v3_bornee(io::Cursor::new(&f), CODE, &mut Memoire::default(), &ok, poids * 3).unwrap();
        assert_eq!(p.documents.len(), 3);
        assert!(descriptions_dans(&liste, poids * 3));
    }

    /// Revue sécurité 2 : une description plus longue que ce que l'import lit (64 Kio) n'est
    /// jamais exportée (refus clair) : sinon la sauvegarde serait refusée comme abîmée.
    #[test]
    fn description_trop_longue_refusee_a_l_export() {
        let long = DocumentAExporter { meta: json!({"nom_fichier": "n".repeat(70_000)}), chemin_relatif: String::new() };
        assert!(!descriptions_dans_les_bornes(&[long]));
        let juste = DocumentAExporter { meta: json!({"nom_fichier": "n".repeat(60_000)}), chemin_relatif: String::new() };
        assert!(descriptions_dans_les_bornes(&[juste]));
    }

    /// Fichier en cours ouvert sans suivre un lien à son nom ; jamais créé par l'ouverture.
    #[test]
    fn fichier_en_cours_ouvert_sans_creation_ni_lien() {
        let dir = tempfile::tempdir().unwrap();
        let j = nouveau_jeton();
        assert!(ouvrir_en_cours(dir.path(), Sens::Import, &j, true).is_err());
        assert!(!chemin_en_cours(dir.path(), Sens::Import, &j).unwrap().exists());
        creer_en_cours(dir.path(), Sens::Import, &j).unwrap();
        ouvrir_en_cours(dir.path(), Sens::Import, &j, true).unwrap().write_all(b"PCREXP03").unwrap();
        let mut lu = Vec::new();
        ouvrir_en_cours(dir.path(), Sens::Import, &j, false).unwrap().read_to_end(&mut lu).unwrap();
        assert_eq!(lu, b"PCREXP03");
        assert!(ouvrir_en_cours(dir.path(), Sens::Import, "../x", false).is_err());
        #[cfg(unix)]
        {
            let k = nouveau_jeton();
            fs::write(dir.path().join("cible"), b"hors du dossier").unwrap();
            std::os::unix::fs::symlink(dir.path().join("cible"), chemin_en_cours(dir.path(), Sens::Import, &k).unwrap()).unwrap();
            assert!(ouvrir_en_cours(dir.path(), Sens::Import, &k, true).is_err());
            assert!(ouvrir_en_cours(dir.path(), Sens::Import, &k, false).is_err());
            assert_eq!(fs::read(dir.path().join("cible")).unwrap(), b"hors du dossier");
        }
    }

    #[test]
    fn document_abandonne_pendant_l_export_ignore_a_l_import() {
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        struct Casse(usize);
        impl Read for Casse {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.0 == 0 {
                    return Err(io::Error::other("disque retiré"));
                }
                self.0 -= 1;
                buf[0] = b'%';
                Ok(1)
            }
        }
        let liste = vec![doc(1, "casse.pdf"), doc(2, "absent.pdf"), doc(3, "ok.pdf")];
        let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
            match d.meta["id"].as_i64() {
                Some(1) => Ok((Box::new(Casse(3)), 10)),
                Some(2) => Err(io::Error::other("introuvable")),
                _ => Ok((Box::new(io::Cursor::new(b"%PDF-1.4".to_vec())), 8)),
            }
        };
        let (f, bilan) = ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &ok).unwrap();
        assert_eq!(bilan, BilanEcriture { documents: 1, abandonnes: 2, trop_volumineux: vec![] });
        let (p, m) = lire(&f, CODE).unwrap();
        assert_eq!(p.documents.len(), 1);
        assert_eq!(p.documents[0]["id"], 3);
        assert_eq!(m.docs, vec![b"%PDF-1.4".to_vec()]);
        assert_eq!(m.abandons, 1);
    }

    #[test]
    fn controle_de_session_arrete_l_ecriture_et_la_lecture() {
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let docs = trois_documents();
        let liste: Vec<DocumentAExporter> = docs.iter().map(|(d, _)| d.clone()).collect();
        let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
            let (_, c) = docs.iter().find(|(x, _)| x.chemin_relatif == d.chemin_relatif).unwrap();
            Ok((Box::new(io::Cursor::new(c.clone())), c.len() as u64))
        };
        let refus = || Err("Non authentifié".to_string());
        assert_eq!(
            ecrire_sauvegarde(Vec::new(), &cle, &en_tete, &json_gz(&payload()), &liste, &ouvrir, &refus).err().unwrap(),
            "Non authentifié"
        );
        let f = sauvegarde(&docs);
        let mut m = Memoire::default();
        assert_eq!(lire_sauvegarde_v3(io::Cursor::new(&f), CODE, &mut m, &refus).err().unwrap(), "Non authentifié");
    }

    // ── Préparation des documents (import) ──────────────────────────────────

    fn fichiers_documents(base: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(base.join("documents"))
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn documents_prepares_gardes_ou_supprimes_et_marqueur_retire() {
        let dir = tempfile::tempdir().unwrap();
        let docs = vec![
            (doc(1, "a.pdf"), contenu(1, TAILLE_MORCEAU * 2 + 3)),
            (doc(2, "b.exe"), contenu(2, 100)),
            (doc(3, "c.PDF"), contenu(3, 20)),
        ];
        let f = sauvegarde(&docs);
        let mut prep = DocumentsPrepares::nouveau(dir.path());
        let p = lire_sauvegarde_v3(io::Cursor::new(&f), CODE, &mut prep, &ok).unwrap();
        let prepares = p.documents_prepares.clone().unwrap();
        assert_eq!(prepares.len(), 3);
        // Extension refusée : jamais écrite.
        assert!(prepares[1].is_none());
        let a = prepares[0].clone().unwrap();
        let c = prepares[2].clone().unwrap();
        assert!(a.chemin_relatif.starts_with("documents/") && a.chemin_relatif.ends_with(".pdf"));
        assert!(c.chemin_relatif.ends_with(".pdf"));
        assert_eq!(a.taille, docs[0].1.len() as u64);
        assert_eq!(a.debut, b"%PDF-1.7".to_vec());
        assert_eq!(fs::read(dir.path().join(&a.chemin_relatif)).unwrap(), docs[0].1);
        // Pendant l'import : les deux fichiers et le marqueur d'écriture.
        let pendant = fichiers_documents(dir.path());
        assert_eq!(pendant.len(), 3, "{pendant:?}");
        assert!(pendant.iter().any(|n| n.starts_with(".ecritures-en-cours-")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(dir.path().join(&a.chemin_relatif)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        #[cfg(target_os = "windows")]
        assert!(crate::fichiers_prives::fichier_prive_pour_test(&dir.path().join(&a.chemin_relatif)));
        #[cfg(target_os = "windows")]
        assert!(crate::fichiers_prives::dossier_prive_pour_test(&dir.path().join("documents")));
        // Import validé avec le seul document A : C supprimé, marqueur retiré.
        prep.garder(std::slice::from_ref(&a.chemin_relatif));
        drop(prep);
        assert_eq!(fichiers_documents(dir.path()), vec![a.chemin_relatif.trim_start_matches("documents/").to_string()]);
    }

    /// Chemins réservés par lots dans le marqueur (une synchronisation par lot) : chaque fichier
    /// préparé y est noté, quelle que soit son extension et au-delà d'un lot. Base rouverte
    /// pendant l'import (reconnexion) : le nettoyage laisse les documents préparés ; arrêt
    /// brutal (préparation disparue sans retrait du marqueur) : il les supprime.
    #[test]
    fn documents_prepares_notes_dans_le_marqueur_et_proteges_pendant_l_import() {
        let dir = tempfile::tempdir().unwrap();
        let mut docs: Vec<(DocumentAExporter, Vec<u8>)> =
            (0..RESERVATION_CHEMINS as i64 + 5).map(|i| (doc(i, &format!("d{i}.pdf")), contenu(i, 10))).collect();
        docs.push((doc(99, "photo.png"), contenu(9, 10)));
        let f = sauvegarde(&docs);
        let mut prep = DocumentsPrepares::nouveau(dir.path());
        let p = lire_sauvegarde_v3(io::Cursor::new(&f), CODE, &mut prep, &ok).unwrap();
        let chemins: Vec<String> = p.documents_prepares.unwrap().into_iter().map(|d| d.unwrap().chemin_relatif).collect();
        assert_eq!(chemins.len(), docs.len());
        assert!(chemins.last().unwrap().ends_with(".png"));
        let marqueur = fichiers_documents(dir.path()).into_iter().find(|n| n.starts_with(".ecritures-en-cours-")).unwrap();
        let notes = fs::read_to_string(dir.path().join("documents").join(&marqueur)).unwrap();
        let notes: HashSet<&str> = notes.lines().filter(|l| !l.is_empty()).collect();
        for c in &chemins {
            assert!(notes.contains(c.as_str()), "{c} absent du marqueur");
        }
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE document (chemin_relatif TEXT)").unwrap();
        crate::commands::document::nettoyer_ecritures_interrompues(dir.path(), &conn);
        assert_eq!(fichiers_documents(dir.path()).len(), chemins.len() + 1);
        // Arrêt brutal simulé : la préparation disparaît sans supprimer ses fichiers ni son
        // marqueur ; le nettoyage de l'ouverture suivante supprime tout.
        drop(prep.marqueur.take());
        prep.chemins.clear();
        drop(prep);
        crate::commands::document::nettoyer_ecritures_interrompues(dir.path(), &conn);
        assert!(fichiers_documents(dir.path()).is_empty(), "{:?}", fichiers_documents(dir.path()));
    }

    #[test]
    fn documents_prepares_tous_supprimes_si_le_flux_est_abime() {
        let dir = tempfile::tempdir().unwrap();
        let f = sauvegarde(&trois_documents());
        let m = morceaux(&f);
        // Coupé juste avant le dernier morceau : des documents ont déjà été écrits.
        let mut prep = DocumentsPrepares::nouveau(dir.path());
        let err = lire_sauvegarde_v3(io::Cursor::new(&f[..m[m.len() - 1].0]), CODE, &mut prep, &ok).err().unwrap();
        assert_eq!(err, ERREUR_ABIME);
        drop(prep);
        assert!(fichiers_documents(dir.path()).is_empty(), "{:?}", fichiers_documents(dir.path()));
    }

    #[test]
    fn documents_prepares_supprimes_meme_apres_une_panique() {
        let dir = tempfile::tempdir().unwrap();
        let f = sauvegarde(&trois_documents());
        let base = dir.path().to_path_buf();
        let r = std::panic::catch_unwind(move || {
            let mut prep = DocumentsPrepares::nouveau(&base);
            lire_sauvegarde_v3(io::Cursor::new(&f), CODE, &mut prep, &ok).unwrap();
            panic!("panique pendant l'import");
        });
        assert!(r.is_err());
        assert!(fichiers_documents(dir.path()).is_empty());
    }

    #[test]
    fn document_plus_gros_que_la_borne_non_garde() {
        let dir = tempfile::tempdir().unwrap();
        let mut prep = DocumentsPrepares::nouveau(dir.path());
        prep.commencer(&json!({"nom_fichier": "gros.pdf"})).unwrap();
        let morceau = vec![b'x'; 1024 * 1024];
        for _ in 0..DOCUMENT_MAX / morceau.len() {
            prep.ecrire(&morceau).unwrap();
        }
        assert_eq!(fichiers_documents(dir.path()).len(), 2);
        prep.ecrire(b"1").unwrap();
        assert_eq!(prep.terminer(DOCUMENT_MAX as u64 + 1, b"xxxxxxxx").unwrap(), None);
        drop(prep);
        assert!(fichiers_documents(dir.path()).is_empty());
    }

    #[test]
    fn fichiers_en_cours_jeton_strict_et_purge() {
        let dir = tempfile::tempdir().unwrap();
        for mauvais in ["", "../x", "ABCDEF0123456789abcdef0123456789", "0123456789abcdef0123456789abcde", "0123456789abcdef0123456789abcdeg"] {
            assert!(chemin_en_cours(dir.path(), Sens::Import, mauvais).is_err(), "{mauvais}");
        }
        let j = nouveau_jeton();
        assert_eq!(j.len(), 32);
        let mut f = creer_en_cours(dir.path(), Sens::Export, &j).unwrap();
        f.write_all(b"chiffre").unwrap();
        // Déjà présent : jamais écrasé ni suivi.
        assert!(creer_en_cours(dir.path(), Sens::Export, &j).is_err());
        let k = nouveau_jeton();
        creer_en_cours(dir.path(), Sens::Import, &k).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = fs::metadata(chemin_en_cours(dir.path(), Sens::Export, &j).unwrap()).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        #[cfg(target_os = "windows")]
        {
            assert!(crate::fichiers_prives::fichier_prive_pour_test(&chemin_en_cours(dir.path(), Sens::Export, &j).unwrap()));
            assert!(crate::fichiers_prives::dossier_prive_pour_test(&dir.path().join(DOSSIER_EN_COURS)));
        }
        purger(dir.path(), Sens::Export);
        assert!(!chemin_en_cours(dir.path(), Sens::Export, &j).unwrap().exists());
        assert!(chemin_en_cours(dir.path(), Sens::Import, &k).unwrap().exists());
        purger_tout(dir.path());
        assert_eq!(fs::read_dir(dir.path().join(DOSSIER_EN_COURS)).unwrap().count(), 0);
    }

    /// Dossier des sauvegardes en cours remplacé par un lien (Unix) ou une jonction (Windows) :
    /// aucun fichier créé, ouvert ni supprimé à travers lui.
    #[test]
    fn dossier_en_cours_lien_refuse_sans_toucher_sa_cible() {
        let dir = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        let j = nouveau_jeton();
        fs::write(ailleurs.path().join(format!("export-{j}.pcrexp")), b"hors du dossier").unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&dir.path().join(DOSSIER_EN_COURS), ailleurs.path());
        assert!(chemin_en_cours(dir.path(), Sens::Export, &j).is_err());
        assert!(creer_en_cours(dir.path(), Sens::Export, &nouveau_jeton()).is_err());
        assert!(ouvrir_en_cours(dir.path(), Sens::Export, &j, false).is_err());
        assert!(ouvrir_en_cours(dir.path(), Sens::Export, &j, true).is_err());
        purger_tout(dir.path());
        supprimer_en_cours(dir.path(), Sens::Export, &j);
        assert_eq!(fs::read(ailleurs.path().join(format!("export-{j}.pcrexp"))).unwrap(), b"hors du dossier");
        assert_eq!(fs::read_dir(ailleurs.path()).unwrap().count(), 1);
    }

    /// Windows : un lien symbolique posé à la place du fichier en cours APRÈS la vérification
    /// du chemin n'est pas suivi à l'ouverture (`FILE_FLAG_OPEN_REPARSE_POINT` puis refus). Lien
    /// impossible à créer sans le mode développeur : test limité à la vérification du chemin.
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_fichier_en_cours_lien_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let k = nouveau_jeton();
        creer_en_cours(dir.path(), Sens::Import, &nouveau_jeton()).unwrap();
        let cible = dir.path().join("cible");
        fs::write(&cible, b"hors du dossier").unwrap();
        let chemin = chemin_en_cours(dir.path(), Sens::Import, &k).unwrap();
        if std::os::windows::fs::symlink_file(&cible, &chemin).is_err() {
            eprintln!("liens symboliques non autorisés sur cette machine : test limité");
            return;
        }
        assert!(ouvrir_en_cours(dir.path(), Sens::Import, &k, true).is_err());
        assert!(ouvrir_en_cours(dir.path(), Sens::Import, &k, false).is_err());
        let mut options = fs::OpenOptions::new();
        options.append(true);
        assert!(crate::fichiers_prives::ouvrir_sans_lien(&mut options, &chemin).is_err(), "refus à l'ouverture même");
        assert_eq!(fs::read(&cible).unwrap(), b"hors du dossier");
    }

    #[test]
    fn purge_au_demarrage_seulement_avec_un_dossier_connu() {
        let dir = tempfile::tempdir().unwrap();
        let (j, k) = (nouveau_jeton(), nouveau_jeton());
        creer_en_cours(dir.path(), Sens::Export, &j).unwrap();
        creer_en_cours(dir.path(), Sens::Import, &k).unwrap();
        purger_au_demarrage(None);
        assert!(chemin_en_cours(dir.path(), Sens::Export, &j).unwrap().exists());
        purger_au_demarrage(Some(dir.path()));
        assert_eq!(fs::read_dir(dir.path().join(DOSSIER_EN_COURS)).unwrap().count(), 0);
        // L'ouverture de la base (chaque connexion) ne purge plus : appel retiré de `db.rs`.
        let source_db = include_str!("../db.rs");
        assert!(!source_db.contains("sauvegarde_flux::purger"));
    }

    // ── Mémoire bornée ──────────────────────────────────────────────────────

    /// Document synthétique de `taille` octets, produit à la demande (rien en mémoire).
    struct Genere {
        reste: usize,
        x: u32,
    }

    impl Read for Genere {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.reste.min(buf.len());
            for b in &mut buf[..n] {
                self.x ^= self.x << 13;
                self.x ^= self.x >> 17;
                self.x ^= self.x << 5;
                *b = self.x as u8;
            }
            self.reste -= n;
            Ok(n)
        }
    }

    /// Plus de 300 Mo de documents écrits puis relus (analyse, puis préparation sur le disque) :
    /// le pic d'allocation reste celui de quelques tampons, sans rapport avec la taille totale.
    #[test]
    fn memoire_bornee_sur_plus_de_300_mo_de_documents() {
        const N: usize = 7;
        const TAILLE: usize = 45 * 1024 * 1024; // 7 × 45 Mio = 315 Mio
        const BORNE: i64 = 8 * 1024 * 1024;
        // La lecture dérive la clé (Argon2id : 64 Mio fixes, rendus aussitôt), quelle que soit la
        // taille de la sauvegarde.
        const BORNE_LECTURE: i64 = BORNE + 64 * 1024 * 1024;
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("grosse.pcrexp");
        let liste: Vec<DocumentAExporter> = (1..=N as i64).map(|i| doc(i, &format!("d{i}.pdf"))).collect();
        let en_tete = EnTeteV3::nouveau();
        let cle = deriver_cle_v3(CODE, en_tete.sel()).unwrap();
        let gz = json_gz(&payload());

        let (bilan, pic_export) = memoire::pic_pendant(|| {
            let sortie = io::BufWriter::with_capacity(TAILLE_MORCEAU, fs::File::create(&chemin).unwrap());
            let ouvrir = |d: &DocumentAExporter| -> io::Result<(Box<dyn Read>, u64)> {
                let x = d.meta["id"].as_i64().unwrap() as u32 * 7919 + 1;
                Ok((Box::new(Genere { reste: TAILLE, x }), TAILLE as u64))
            };
            let (sortie, bilan) = ecrire_sauvegarde(sortie, &cle, &en_tete, &gz, &liste, &ouvrir, &ok).unwrap();
            sortie.into_inner().unwrap().sync_all().unwrap();
            bilan
        });
        assert_eq!(bilan, BilanEcriture { documents: N, abandonnes: 0, trop_volumineux: vec![] });
        let taille_fichier = fs::metadata(&chemin).unwrap().len();
        assert!(taille_fichier > 300 * 1024 * 1024, "{taille_fichier}");
        assert!(pic_export < BORNE, "pic de l'export : {pic_export} octets");

        // Analyse : tout le flux authentifié, documents oubliés.
        let (p, pic_analyse) = memoire::pic_pendant(|| {
            let source = io::BufReader::with_capacity(TAILLE_MORCEAU, fs::File::open(&chemin).unwrap());
            lire_sauvegarde_v3(source, CODE, &mut IgnorerDocuments, &ok).unwrap()
        });
        assert_eq!(p.documents.len(), N);
        assert!(pic_analyse < BORNE_LECTURE, "pic de l'analyse : {pic_analyse} octets");

        // Import : documents préparés sur le disque, au fil de l'eau.
        let base = dir.path().join("app");
        let (prepares, pic_import) = memoire::pic_pendant(|| {
            let mut prep = DocumentsPrepares::nouveau(&base);
            let source = io::BufReader::with_capacity(TAILLE_MORCEAU, fs::File::open(&chemin).unwrap());
            let p = lire_sauvegarde_v3(source, CODE, &mut prep, &ok).unwrap();
            (p.documents_prepares.unwrap(), prep)
        });
        assert!(pic_import < BORNE_LECTURE, "pic de l'import : {pic_import} octets");
        let (prepares, prep) = prepares;
        assert_eq!(prepares.len(), N);
        for (i, d) in prepares.iter().enumerate() {
            let d = d.as_ref().unwrap();
            assert_eq!(d.taille, TAILLE as u64);
            // Contenu identique à celui généré.
            let mut attendu = Genere { reste: TAILLE, x: (i as u32 + 1) * 7919 + 1 };
            let mut lu = fs::File::open(base.join(&d.chemin_relatif)).unwrap();
            let (mut a, mut b) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
            loop {
                let n = attendu.read(&mut a).unwrap();
                if n == 0 {
                    break;
                }
                lu.read_exact(&mut b[..n]).unwrap();
                assert!(a[..n] == b[..n], "document {i}");
            }
        }
        drop(prep);
        // Les tampons du chiffrement et du déchiffrement ont gardé leur taille d'un morceau.
        let e = EcrivainChiffre::nouveau(Vec::new(), &cle, &en_tete).unwrap();
        assert_eq!(e.capacite_tampon(), TAILLE_MORCEAU + LONGUEUR_ETIQUETTE);
        let l = LecteurChiffre::nouveau(io::empty(), &cle, &en_tete);
        assert_eq!(l.capacite_tampon(), TAILLE_MORCEAU + LONGUEUR_ETIQUETTE);
    }
}
