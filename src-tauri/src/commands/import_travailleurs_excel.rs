//! Lot V : import de travailleurs depuis un fichier Excel (.xlsx ou .xls), au modèle fixe.
//!
//! Décisions de l'utilisateur (08/12/2026) :
//! 1. sont importés : nom, prénom, fonction, date de naissance, n° de sécurité sociale,
//!    catégorie, n° de carte de suivi médical, n° Landauer (fiche) et les dates de formation RP
//!    patients, formation RP travailleurs et suivi médical (habilitation) ; « échéance (en
//!    année) », « à faire avant le » et « VALIDE » sont ignorés (l'application recalcule) ;
//! 2. modèle fixe (première feuille : ligne 1 = groupes, ligne 2 = 26 en-têtes, données dès la
//!    ligne 3) ; tout autre format est refusé ; l'application fournit un modèle vide ;
//! 3. un travailleur déjà présent dans l'établissement actif (même n° de sécurité sociale, ou
//!    même nom + prénom + date de naissance) est ignoré et signalé, sa fiche n'est jamais
//!    modifiée ;
//! 4. « Secteur d'activité », « APVL » et « Habilitation » sont ignorées ;
//! 5. durée de la visite médicale : « ECHEANCE (en année) » du suivi médical convertie en mois
//!    (2 → 24), de 1 à 120 mois ; autre valeur → avertissement et 12 mois ; vide → 12 mois ;
//! 6. fonction ou catégorie non reconnue : champ vide et avertissement, la ligne est importée ;
//! 7. l'ancien format .xls est accepté aussi (mêmes bornes, mêmes contrôles).
//!
//! Deux étapes : l'analyse lit le fichier (rien n'est écrit) et garde en mémoire les lignes
//! lues ; la confirmation refait toute l'analyse sur la base (jamais l'aperçu montré) et écrit
//! en une seule transaction dans l'établissement analysé. Le fichier n'est que lu. Aucun
//! message d'erreur, aucune trace ne reprend une valeur du fichier (seulement le n° de ligne,
//! le nom de colonne et la raison ; un en-tête inattendu n'est cité que s'il est lui-même un
//! libellé du modèle, jamais le texte d'une cellule : sans ligne d'en-têtes, la ligne 2 est un
//! travailleur ; revue sécurité, cycle 1).

use crate::auth_totp;
use crate::db::DbState;
use calamine::{DataRef, Reader};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

use super::xlsx_ecriture::{lettres_colonne, CelluleXlsx, FeuilleXlsx, STYLE_DATE, STYLE_GRAS, STYLE_TEXTE};

// ── Bornes ──────────────────────────────────────────────────────────────────

/// Taille maximale du fichier choisi.
pub(crate) const TAILLE_MAX: u64 = 10 * 1024 * 1024;
/// Taille décompressée maximale de toutes les parties du classeur (bombe zip).
pub(crate) const DECOMPRESSE_MAX: u64 = 64 * 1024 * 1024;
/// Nombre maximal de parties dans le classeur.
pub(crate) const PARTIES_MAX: usize = 2000;
/// Lignes de données (non vides) au plus.
pub(crate) const LIGNES_MAX: usize = 5000;
/// Lignes où seule l'échéance du suivi médical est remplie (recopiée sous la liste), gardées
/// au plus en attendant le reste de leur ligne ; au-delà, classeur anormal.
pub(crate) const ECHEANCES_SEULES_MAX: usize = 100_000;
/// Longueur au-delà de laquelle une échéance en texte n'est pas gardée (jamais une durée lisible).
const ECHEANCE_TEXTE_MAX: usize = 32;
/// Cellules lues au plus dans la feuille (cellules vides et colonnes ignorées comprises).
pub(crate) const CELLULES_MAX: usize = 1_000_000;
/// Octets de texte gardés au plus (en-têtes et colonnes importées) : un même texte partagé cité
/// par beaucoup de cellules est recopié pour chacune (revue sécurité, cycle 2). Un fichier réel
/// de 5000 travailleurs en garde moins de 2 Mo.
pub(crate) const TEXTES_GARDES_MAX: usize = 16_000_000;
/// Longueur (octets) au-delà de laquelle un texte des lignes 1 et 2 n'est pas gardé : aucun
/// libellé du modèle n'en approche (revue sécurité, cycle 2).
pub(crate) const EN_TETE_OCTETS_MAX: usize = 256;
/// Éléments `xf`, `font`, `fill`, `border` et `numFmt` au plus (chacun) dans les parties XML d'un
/// .xlsx : l'analyseur bâtit un style complet pour chaque `xf` dès l'ouverture (revue sécurité,
/// cycle 3) et garde chaque format de nombre (cycle 4). Excel n'en écrit pas plus de 65 490.
pub(crate) const XLSX_STYLES_MAX: usize = 100_000;
/// Noms définis (`definedName`) et liens (`Relationship`) au plus (chacun) dans un .xlsx :
/// l'analyseur les garde tous dès l'ouverture, 50 à 200 octets chacun pour 25 à 45 octets de XML
/// (revue sécurité, cycle 4 : 1 200 000 liens vides allouaient 236 Mo). Un classeur réel en a
/// quelques centaines.
pub(crate) const XLSX_NOMS_LIENS_MAX: usize = 100_000;
/// Textes partagés (`si`) au plus dans un .xlsx : l'analyseur les garde tous dès l'ouverture,
/// même vides (revue sécurité, cycle 3).
pub(crate) const XLSX_TEXTES_PARTAGES_MAX: usize = 2_000_000;
/// Octets au plus que l'analyseur peut recopier à l'ouverture d'un .xlsx : pour chaque `xf`, le
/// nom de police et le format de nombre cités ; pour chaque feuille, son chemin (revue sécurité,
/// cycle 3). Un classeur réel en recopie quelques centaines de Ko.
pub(crate) const XLSX_RECOPIES_MAX: usize = 32_000_000;
/// Longueur maximale (caractères) d'une cellule lue ; au-delà, erreur de la ligne.
pub(crate) const CELLULE_MAX: usize = 1000;
/// Longueur maximale du nom et du prénom.
pub(crate) const NOM_MAX: usize = 100;
/// Longueur maximale du n° de carte de suivi médical (comme les numéros de dosimétrie).
pub(crate) const NUMERO_MAX: usize = 50;
/// Durée de validité d'une analyse avant confirmation.
const ANALYSE_DUREE: Duration = Duration::from_secs(30 * 60);
/// Durée de validité d'une visite médicale saisie avec la seule date (comme l'écran :
/// `DEFAULT_VISITE_DUREE_MOIS`, `HabilitationTab.tsx`).
pub(crate) const VISITE_DUREE_MOIS_PAR_DEFAUT: i64 = 12;
/// Bornes de la durée d'une visite médicale, en mois (comme l'écran de l'habilitation).
pub(crate) const VISITE_DUREE_MOIS_MIN: i64 = 1;
pub(crate) const VISITE_DUREE_MOIS_MAX: i64 = 120;

// ── Modèle ──────────────────────────────────────────────────────────────────

/// Nombre de colonnes du modèle.
pub(crate) const NB_COLONNES: usize = 26;

/// En-têtes de la ligne 2, dans l'ordre (texte du modèle).
pub(crate) const EN_TETES: [&str; NB_COLONNES] = [
    "NOM",
    "PRENOM",
    "FONCTION",
    "Date de naissance",
    "N° sécu",
    "SECTEUR D'ACTIVITE",
    "Habilitation",
    "DATE FORMATION (antérieure)",
    "ECHEANCE (en année)",
    "MISE A JOUR FORMATION A FAIRE AVANT LE",
    "MISE A JOUR FAITE LE",
    "VALIDE",
    "DATE FORMATION (antérieure)",
    "ECHEANCE (en année)",
    "MISE A JOUR FORMATION A FAIRE AVANT LE",
    "MISE A JOUR FAITE LE",
    "VALIDE",
    "DATE SUIVI MEDICAL (antérieure)",
    "ECHEANCE (en année)",
    "MISE A JOUR SUIVI MEDICAL A FAIRE AVANT LE",
    "MISE A JOUR FAITE LE",
    "VALIDE",
    "N° Carte Suivi Méd",
    "Catégorie",
    "APVL",
    "Numéro LANDAUER",
];

/// Groupes de la ligne 1 : libellé, colonnes (à partir de 1) où il peut se trouver, colonnes
/// couvertes par la fusion du modèle.
pub(crate) const GROUPES: [(&str, u32, u32, u32, u32); 5] = [
    ("IDENTITE", 1, 7, 1, 7),
    ("FORMATION RP PATIENT", 8, 12, 8, 12),
    ("FORMATION RP TRAVAILLEURS", 13, 17, 13, 17),
    ("SUIVI MEDICAL", 18, 23, 18, 22),
    ("DOSIMETRIE", 23, 26, 23, 26),
];

// Index (à partir de 0) des colonnes lues.
const C_NOM: usize = 0;
const C_PRENOM: usize = 1;
const C_FONCTION: usize = 2;
const C_NAISSANCE: usize = 3;
const C_NSS: usize = 4;
const C_PAT_DATE: usize = 7;
const C_PAT_MAJ: usize = 10;
const C_TRAV_DATE: usize = 12;
const C_TRAV_MAJ: usize = 15;
const C_VISITE_DATE: usize = 17;
const C_VISITE_ECHEANCE: usize = 18;
const C_VISITE_MAJ: usize = 20;
const C_CARTE: usize = 22;
const C_CATEGORIE: usize = 23;
const C_LANDAUER: usize = 25;

/// Colonnes de dates : un nombre y est lu comme une date Excel, selon le calendrier du classeur.
const COLONNES_DATES: [usize; 7] = [C_NAISSANCE, C_PAT_DATE, C_PAT_MAJ, C_TRAV_DATE, C_TRAV_MAJ, C_VISITE_DATE, C_VISITE_MAJ];

/// Colonnes importées : une ligne dont toutes ces colonnes sont vides est ignorée (lignes
/// vides, ou seulement des formules des colonnes ignorées recopiées vers le bas). L'échéance
/// du suivi médical seule ne fait pas une ligne non plus (revue données, cycle 1) : un modèle où
/// elle est recopiée sous la liste ne donne ni lignes en erreur ni refus pour trop de lignes.
const COLONNES_IMPORTEES: [usize; 15] = [
    C_NOM, C_PRENOM, C_FONCTION, C_NAISSANCE, C_NSS, C_PAT_DATE, C_PAT_MAJ, C_TRAV_DATE, C_TRAV_MAJ, C_VISITE_DATE,
    C_VISITE_ECHEANCE, C_VISITE_MAJ, C_CARTE, C_CATEGORIE, C_LANDAUER,
];

/// Nom d'une colonne dans les messages : en-tête du modèle, avec son groupe quand il se répète.
pub(crate) fn nom_colonne(col: usize) -> String {
    let repete = EN_TETES.iter().filter(|e| **e == EN_TETES[col]).count() > 1;
    let groupe = match col {
        _ if !repete => None,
        7..=11 => Some("formation RP patients"),
        12..=16 => Some("formation RP travailleurs"),
        17..=21 => Some("suivi médical"),
        _ => None,
    };
    match groupe {
        Some(g) => format!("{} ({g})", EN_TETES[col]),
        None => EN_TETES[col].to_string(),
    }
}

// ── Normalisation des textes ────────────────────────────────────────────────

/// Minuscules sans accents (lettres latines courantes ; accents combinants retirés) ;
/// apostrophes typographiques ramenées à `'`.
pub(crate) fn plier(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let r = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'č' => "c",
            'ď' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
            'ł' | 'ľ' => "l",
            'ñ' | 'ń' | 'ň' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
            'ř' => "r",
            'ś' | 'š' | 'ș' | 'ş' => "s",
            'ť' | 'ț' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'œ' => "oe",
            'æ' => "ae",
            'ß' => "ss",
            '\u{2018}' | '\u{2019}' | '\u{02bc}' | '`' | '\u{b4}' => "'",
            c if ('\u{300}'..='\u{36f}').contains(&c) => "",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(r);
    }
    out
}

/// En-tête comparable : minuscules sans accents, retours à la ligne et espaces répétés ramenés
/// à un espace, espaces et points de fin retirés.
pub(crate) fn normaliser_en_tete(s: &str) -> String {
    let mut out = String::new();
    let mut espace = false;
    // « Nº » (indicateur ordinal, voisin au clavier du Mac) lu comme « N° ».
    for c in plier(s).chars().map(|c| if c == '\u{ba}' { '\u{b0}' } else { c }) {
        if c.is_whitespace() || c.is_control() {
            espace = true;
        } else {
            if espace && !out.is_empty() {
                out.push(' ');
            }
            espace = false;
            out.push(c);
        }
    }
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Clé de comparaison d'un nom ou prénom : casse, accents et espaces ignorés.
pub(crate) fn cle_nom(s: &str) -> String {
    plier(s).chars().filter(|c| !c.is_whitespace()).collect()
}

/// Libellé du modèle (en-tête de la ligne 2 ou groupe de la ligne 1) écrit dans cette cellule,
/// sous sa forme du modèle ; `None` pour tout autre texte. Seul un libellé du modèle est cité
/// dans un message : le texte d'une cellule peut être une donnée (fichier sans ligne de groupes
/// ou sans en-têtes : la ligne 2 est alors un travailleur ; revue sécurité, cycle 1).
pub(crate) fn libelle_du_modele(s: &str) -> Option<&'static str> {
    let n = normaliser_en_tete(s);
    EN_TETES.iter().copied().find(|e| normaliser_en_tete(e) == n).or_else(|| {
        GROUPES.iter().map(|g| g.0).find(|g| {
            let g2 = normaliser_en_tete(g);
            n == g2 || n == format!("{g2}s")
        })
    })
}

// ── Valeurs lues ────────────────────────────────────────────────────────────

/// Valeur d'une cellule, telle que lue (les textes sont effacés de la mémoire à la fin).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Valeur {
    Vide,
    Texte(String),
    /// Texte de plus de `CELLULE_MAX` caractères (non gardé).
    TropLong,
    Entier(i64),
    Decimal(f64),
    Date(NaiveDate),
    /// Cellule au format date dont la valeur n'est pas un jour (heure seule, durée, jour
    /// inexistant).
    DateInvalide,
    Booleen,
    ErreurExcel,
}

impl Valeur {
    fn est_vide(&self) -> bool {
        matches!(self, Valeur::Vide)
    }
}

impl Drop for Valeur {
    fn drop(&mut self) {
        if let Valeur::Texte(t) = self {
            t.zeroize();
        }
    }
}

fn valeur_texte(s: &str) -> Valeur {
    // Mesure en temps constant d'abord (revue sécurité, cycle 2) : un même texte partagé de
    // plusieurs Mo, cité par un million de cellules, ne doit pas être parcouru à chaque fois.
    // Au-delà de 4 octets par caractère permis, le texte est forcément trop long.
    if s.len() > 4 * CELLULE_MAX {
        return Valeur::TropLong;
    }
    let t = s.trim();
    if t.is_empty() {
        Valeur::Vide
    } else if t.chars().count() > CELLULE_MAX {
        Valeur::TropLong
    } else {
        Valeur::Texte(t.to_string())
    }
}

/// Jour d'une date Excel (n° de série) ; `None` hors des jours représentables.
fn date_de_serie(serie: f64, base_1904: bool) -> Option<NaiveDate> {
    if !serie.is_finite() || !(1.0..2_958_466.0).contains(&serie) {
        return None;
    }
    let jours = serie.floor() as i64;
    if base_1904 {
        return NaiveDate::from_ymd_opt(1904, 1, 1)?.checked_add_signed(chrono::Duration::days(jours));
    }
    // Système 1900 : le 60 est le 29/02/1900 inexistant (erreur historique d'Excel) ; avant,
    // un jour de décalage. Ces dates sont de toute façon hors des bornes de l'application.
    if jours <= 60 {
        return None;
    }
    NaiveDate::from_ymd_opt(1899, 12, 30)?.checked_add_signed(chrono::Duration::days(jours))
}

fn valeur_de(d: &DataRef<'_>) -> Valeur {
    match d {
        DataRef::Empty => Valeur::Vide,
        DataRef::String(s) => valeur_texte(s),
        DataRef::SharedString(s) => valeur_texte(s),
        DataRef::Int(i) => Valeur::Entier(*i),
        DataRef::Float(f) => {
            if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                Valeur::Entier(*f as i64)
            } else {
                Valeur::Decimal(*f)
            }
        }
        DataRef::DateTime(dt) => {
            if !dt.is_datetime() || dt.as_f64() < 1.0 {
                return Valeur::DateInvalide;
            }
            let (a, m, j, ..) = dt.to_ymd_hms_milli();
            NaiveDate::from_ymd_opt(i32::from(a), u32::from(m), u32::from(j)).map_or(Valeur::DateInvalide, Valeur::Date)
        }
        DataRef::DateTimeIso(s) => s
            .get(..10)
            .and_then(|j| NaiveDate::parse_from_str(j, "%Y-%m-%d").ok())
            .map_or(Valeur::DateInvalide, Valeur::Date),
        DataRef::DurationIso(_) => Valeur::DateInvalide,
        DataRef::Bool(_) => Valeur::Booleen,
        DataRef::Error(_) => Valeur::ErreurExcel,
    }
}

/// Nombre d'une colonne de dates converti avec le calendrier du classeur (1900 ou 1904) ;
/// les autres valeurs, et un nombre hors des jours représentables, sont rendus tels quels.
fn date_numerique(v: Valeur, base_1904: bool) -> Valeur {
    let serie = match v {
        Valeur::Entier(n) => n as f64,
        Valeur::Decimal(f) => f,
        _ => return v,
    };
    date_de_serie(serie, base_1904).map_or(v, Valeur::Date)
}

/// Une ligne de données lue : n° de ligne Excel (à partir de 1) et les 26 cellules.
#[derive(Debug, Clone)]
pub(crate) struct LigneBrute {
    pub numero: u32,
    pub cellules: Vec<Valeur>,
}

// ── Lecture du fichier ──────────────────────────────────────────────────────

pub(crate) const MSG_ILLISIBLE: &str = "Le fichier n'a pas pu être lu : ce n'est pas un classeur Excel (.xlsx ou .xls) valide, ou il est endommagé. Ouvrez-le dans Excel et enregistrez-le au format « Classeur Excel (.xlsx) ».";
pub(crate) const MSG_PROTEGE: &str = "Le fichier n'a pas pu être lu : il est protégé par un mot de passe. Dans Excel, retirez le mot de passe puis enregistrez-le au format « Classeur Excel (.xlsx) ».";
pub(crate) const MSG_TROP_GROS: &str = "Le fichier est trop volumineux (10 Mo au maximum). Gardez seulement la liste des travailleurs dans le modèle.";
pub(crate) const MSG_DECOMPRESSE: &str = "Le fichier est trop volumineux une fois ouvert (classeur trop grand ou anormal). Gardez seulement la liste des travailleurs dans le modèle.";
pub(crate) const MSG_EXTENSION: &str = "Format non pris en charge : choisissez un classeur Excel .xlsx ou .xls (dans Excel : Fichier > Enregistrer sous > « Classeur Excel (.xlsx) »).";
pub(crate) const MSG_LIGNES: &str = "Le fichier contient trop de lignes (5000 travailleurs au maximum par import). Découpez-le en plusieurs fichiers.";
pub(crate) const MSG_OUVERTURE: &str = "Impossible d'ouvrir le fichier. Vérifiez qu'il n'est pas ouvert dans une autre application et que vous avez le droit de le lire.";
pub(crate) const MSG_VIDE: &str = "Aucun travailleur à importer : le fichier ne contient aucune ligne remplie sous les en-têtes (données attendues à partir de la ligne 3).";
const MODELE: &str = "Le fichier ne suit pas le modèle d'import : ";
const MODELE_FIN: &str = " Téléchargez le modèle vide depuis la liste des travailleurs et recopiez-y vos données.";

/// Lit le fichier choisi : taille, extension .xlsx ou .xls, puis contenu (voir `lire_classeur`).
pub(crate) fn lire_fichier(chemin: &std::path::Path) -> Result<Vec<LigneBrute>, String> {
    let extension_ok = chemin
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx") || e.eq_ignore_ascii_case("xls"));
    if !extension_ok {
        return Err(MSG_EXTENSION.to_string());
    }
    // Fichier ordinaire seulement, vérifié avant l'ouverture (revue sécurité, cycle 1) : ouvrir un
    // tube nommé « x.xlsx » bloquerait la commande sans fin, un périphérique serait lu sans fin.
    if !std::fs::metadata(chemin).is_ok_and(|m| m.is_file()) {
        return Err(MSG_OUVERTURE.to_string());
    }
    let fichier = std::fs::File::open(chemin).map_err(|e| {
        // Ni le chemin ni le nom du fichier dans la trace.
        eprintln!("[import excel] ouverture : {:?}", e.kind());
        MSG_OUVERTURE.to_string()
    })?;
    // Revérifié sur le fichier ouvert (remplacé entre-temps : refusé).
    let meta = fichier.metadata().map_err(|_| MSG_OUVERTURE.to_string())?;
    if !meta.is_file() {
        return Err(MSG_OUVERTURE.to_string());
    }
    let taille = meta.len();
    if taille > TAILLE_MAX {
        return Err(MSG_TROP_GROS.to_string());
    }
    let mut octets = Vec::new();
    fichier.take(TAILLE_MAX + 1).read_to_end(&mut octets).map_err(|e| {
        eprintln!("[import excel] lecture : {:?}", e.kind());
        "Impossible de lire le fichier. Vérifiez qu'il n'est pas ouvert dans une autre application.".to_string()
    })?;
    let resultat = lire_classeur(&octets);
    octets.zeroize();
    resultat
}

/// Contrôle du conteneur zip avant toute décompression : nombre de parties borné, et données
/// compressées de toutes les parties jamais plus grandes que le fichier (revue sécurité, cycle 4 :
/// des milliers d'entrées du répertoire central peuvent citer les mêmes 10 Mo de données).
/// Entrées lues sans décompresser ; seules les parties utiles le sont ensuite, une fois chacune et
/// bornées (`paquet_xlsx_minimal`, cycle 5).
fn verifier_zip(octets: &[u8]) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(octets)).map_err(|_| MSG_ILLISIBLE.to_string())?;
    if archive.len() > PARTIES_MAX {
        return Err(MSG_DECOMPRESSE.to_string());
    }
    let mut compresse: u64 = 0;
    for i in 0..archive.len() {
        let partie = archive.by_index_raw(i).map_err(|_| MSG_ILLISIBLE.to_string())?;
        compresse = compresse.saturating_add(partie.compressed_size());
        if compresse > octets.len() as u64 {
            return Err(MSG_ILLISIBLE.to_string());
        }
    }
    Ok(())
}

/// Mesures des parties XML lues d'un .xlsx (voir `paquet_xlsx_minimal`).
#[derive(Default, Debug)]
struct MesuresXlsx {
    xf: usize,
    polices: usize,
    remplissages: usize,
    bordures: usize,
    feuilles: usize,
    textes_partages: usize,
    formats: usize,
    noms: usize,
    liens: usize,
    cellules: usize,
    /// Plus longues balises (octets) : `name` (nom de police), `numFmt` (format de nombre),
    /// `Relationship` (chemin d'une partie).
    nom_max: usize,
    format_max: usize,
    lien_max: usize,
}

impl MesuresXlsx {
    /// Compte un élément ; refuse dès qu'un compte dépasse sa borne (aucune table bâtie au-delà).
    fn compter(&mut self, nom: &str, longueur: usize) -> Result<(), String> {
        match nom {
            "xf" => self.xf += 1,
            "font" => self.polices += 1,
            "fill" => self.remplissages += 1,
            "border" => self.bordures += 1,
            "sheet" => self.feuilles += 1,
            "si" => self.textes_partages += 1,
            "c" => self.cellules += 1,
            "name" => self.nom_max = self.nom_max.max(longueur),
            "numFmt" => {
                self.formats += 1;
                self.format_max = self.format_max.max(longueur);
            }
            "definedName" => self.noms += 1,
            "Relationship" => {
                self.liens += 1;
                self.lien_max = self.lien_max.max(longueur);
            }
            _ => return Ok(()),
        }
        let styles = self.xf.max(self.polices).max(self.remplissages).max(self.bordures).max(self.formats);
        if styles > XLSX_STYLES_MAX
            || self.textes_partages > XLSX_TEXTES_PARTAGES_MAX
            || self.noms > XLSX_NOMS_LIENS_MAX
            || self.liens > XLSX_NOMS_LIENS_MAX
            || self.feuilles > XLS_FEUILLES_MAX
            || self.cellules > CELLULES_MAX
        {
            return Err(MSG_DECOMPRESSE.to_string());
        }
        Ok(())
    }

    /// Classeur anormal (bornes des cycles 3 et 4, gardées) : un style cité des milliers de fois
    /// avec un nom de police ou un format énorme, une feuille citée avec un chemin énorme.
    fn verifier(&self) -> Result<(), String> {
        let recopies_styles = self.xf.saturating_mul(self.nom_max.saturating_add(self.format_max));
        let recopies_feuilles = self.feuilles.saturating_mul(self.lien_max.saturating_mul(2));
        if recopies_styles > XLSX_RECOPIES_MAX || recopies_feuilles > XLSX_RECOPIES_MAX {
            return Err(MSG_DECOMPRESSE.to_string());
        }
        Ok(())
    }
}

// ── .xlsx : paquet minimal reconstruit avant l'analyseur (revue sécurité, cycle 5) ──
//
// Les cycles 2 à 4 ont trouvé, un par un, des fichiers forgés qui faisaient allouer ou calculer
// sans fin l'analyseur à l'ouverture (styles, chemins, noms, liens, entrées zip partagées). Au lieu
// d'interdire les pièges un à un, l'analyseur ne reçoit plus le fichier : il reçoit un classeur
// neuf, construit ici, qui ne contient que ce dont le modèle a besoin (liste blanche) :
// - écrits ici, sans rien du fichier : `[Content_Types].xml`, les liens du paquet et du classeur
//   (une seule feuille, aucun lien externe), le classeur (une feuille, calendrier 1900 ou 1904)
//   et les styles réduits à la seule nature du format de nombre de chaque style (date, durée ou
//   autre, sous un format intégré : aucun texte de format, aucune police) ;
// - recopiées octet pour octet, mesurées au passage : la table des textes partagés et la première
//   feuille (l'analyseur les lit en flux : une chaîne par texte partagé, une cellule à la fois) ;
// - tout le reste (autres feuilles, thèmes, dessins, commentaires, liens externes, macros, XML
//   personnalisé, calcChain…) n'est jamais décompressé.
// Chaque partie lue est décompressée une seule fois, sous un budget commun (`DECOMPRESSE_MAX`).
// Lire la feuille entièrement ici, sans l'analyseur, a été écarté : il faudrait refaire la lecture
// des cellules, des textes riches et des dates, déjà éprouvée ; l'analyseur ne voit plus que deux
// parties du fichier, lues en flux, bornées en taille et en éléments.

/// Nom de la seule feuille du paquet reconstruit.
const XLSX_FEUILLE: &str = "Feuille1";
const XLSX_ESPACE_LIENS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XLSX_ESPACE_FEUILLE: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// Format de nombre d'un style, tel que l'analyseur le classe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatNombre {
    Autre,
    Date,
    Duree,
}

impl FormatNombre {
    /// Format intégré de même nature, écrit dans les styles reconstruits.
    fn id_integre(self) -> u8 {
        match self {
            FormatNombre::Autre => 0,
            FormatNombre::Date => 14,
            FormatNombre::Duree => 46,
        }
    }
}

/// Format intégré (`numFmtId`, texte brut comme l'analyseur) : date, durée ou autre.
pub(crate) fn format_integre(id: &str) -> FormatNombre {
    match id {
        "14" | "15" | "16" | "17" | "18" | "19" | "20" | "21" | "22" | "45" | "47" | "27" | "28" | "29" | "30" | "31"
        | "32" | "33" | "34" | "35" | "36" | "50" | "51" | "52" | "53" | "54" | "55" | "56" | "57" | "58" => {
            FormatNombre::Date
        }
        "46" => FormatNombre::Duree,
        _ => FormatNombre::Autre,
    }
}

/// Format personnalisé : date, durée ou autre. Reprise exacte de `detect_custom_number_format` de
/// l'analyseur (calamine 0.40, licence MIT, © Johann Tuffe), qui n'est pas public : le classement
/// reste celui que l'analyseur faisait sur le fichier d'origine.
pub(crate) fn format_personnalise(format: &str) -> FormatNombre {
    let mut escaped = false;
    let mut is_quote = false;
    let mut brackets = 0u8;
    let mut prev = ' ';
    let mut hms = false;
    let mut ap = false;
    let mut a_run = 0u8;
    let mut skip = 0u8;
    for (i, s) in format.char_indices() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if !escaped && !is_quote && brackets == 0 && s.eq_ignore_ascii_case(&'a') {
            a_run += 1;
            if a_run == 3 {
                return FormatNombre::Date;
            }
        } else {
            a_run = 0;
        }
        match (s, escaped, is_quote, ap, brackets) {
            (_, true, ..) => escaped = false,
            ('"', _, true, _, _) => is_quote = false,
            (_, _, true, _, _) => (),
            ('_' | '\\' | '*', ..) => escaped = true,
            ('"', _, _, _, _) => is_quote = true,
            (';', ..) => return FormatNombre::Autre,
            // L'analyseur ajoute sans borne (u8) : 256 crochets ouverts le feraient paniquer en
            // mode débogage ; ici saturé (même classement pour tout format réel).
            ('[', ..) => brackets = brackets.saturating_add(1),
            (']', .., 1) if hms => return FormatNombre::Duree,
            (']', ..) => brackets = brackets.saturating_sub(1),
            ('a' | 'A', _, _, false, 0) => ap = true,
            ('p' | 'm' | '/' | 'P' | 'M', _, _, true, 0) => return FormatNombre::Date,
            ('d' | 'm' | 'h' | 'y' | 's' | 'b' | 'D' | 'M' | 'H' | 'Y' | 'S' | 'B', _, _, false, 0) => {
                return FormatNombre::Date
            }
            ('g' | 'G', _, _, _, 0) if format.get(i..i + 7).is_some_and(|w| w.eq_ignore_ascii_case("general")) => {
                skip = 6;
            }
            ('e' | 'E', _, _, false, 0) if !format[i + 1..].starts_with(['+', '-']) => return FormatNombre::Date,
            ('g' | 'G', _, _, false, 0) => return FormatNombre::Date,
            _ => {
                if !(hms && s.eq_ignore_ascii_case(&prev)) {
                    hms = prev == '[' && matches!(s, 'm' | 'h' | 's' | 'M' | 'H' | 'S');
                }
            }
        }
        prev = s;
    }
    FormatNombre::Autre
}

/// Budget de décompression commun aux parties lues.
struct Budget {
    reste: u64,
    depasse: bool,
}

/// Lecture d'une partie décompressée, bornée par le budget, recopiée au passage si demandé.
struct PartieBornee<'b, 'c, R: Read> {
    source: R,
    budget: &'b mut Budget,
    copie: Option<&'c mut dyn std::io::Write>,
}

impl<R: Read> Read for PartieBornee<'_, '_, R> {
    fn read(&mut self, tampon: &mut [u8]) -> std::io::Result<usize> {
        // Jamais plus que le budget restant (plus un octet, pour voir le dépassement).
        let max = usize::try_from(self.budget.reste.saturating_add(1)).unwrap_or(usize::MAX).min(tampon.len());
        let n = self.source.read(&mut tampon[..max])?;
        if n as u64 > self.budget.reste {
            self.budget.depasse = true;
            return Err(std::io::Error::other("partie trop grande"));
        }
        self.budget.reste -= n as u64;
        if let Some(copie) = self.copie.as_mut() {
            copie.write_all(&tampon[..n])?;
        }
        Ok(n)
    }
}

/// Chemin d'une partie comparable comme l'analyseur : casse ASCII ignorée, `\` lu `/`.
fn chemin_comparable(chemin: &[u8]) -> Vec<u8> {
    chemin.iter().map(|&b| if b == b'\\' { b'/' } else { b.to_ascii_lowercase() }).collect()
}

/// Valeur de l'attribut dont le nom vérifie `cle` : brute, ou entités résolues si `resoudre`.
/// Doublons non vérifiés (vérification quadratique dans le nombre d'attributs), comme l'analyseur.
fn attribut(e: &quick_xml::events::BytesStart<'_>, cle: impl Fn(&str) -> bool, resoudre: bool) -> Result<Option<String>, String> {
    attribut_vu(e, cle, resoudre, |v| v.to_string())
}

/// Comme `attribut`, mais la valeur est passée à `lire` sans être recopiée (revue sécurité,
/// cycle 6 : un format de nombre de 60 Mo était recopié avant d'être classé).
fn attribut_vu<T>(
    e: &quick_xml::events::BytesStart<'_>,
    cle: impl Fn(&str) -> bool,
    resoudre: bool,
    lire: impl FnOnce(&str) -> T,
) -> Result<Option<T>, String> {
    for a in e.attributes().with_checks(false) {
        let a = a.map_err(|_| MSG_ILLISIBLE.to_string())?;
        if cle(a.key.as_ref()) {
            return if resoudre {
                quick_xml::escape::unescape(&a.value).map(|v| Some(lire(&v))).map_err(|_| MSG_ILLISIBLE.to_string())
            } else {
                Ok(Some(lire(&a.value)))
            };
        }
    }
    Ok(None)
}

/// Valeur brute de l'attribut `nom`.
fn attribut_brut(e: &quick_xml::events::BytesStart<'_>, nom: &str) -> Result<Option<String>, String> {
    attribut(e, |k| k == nom, false)
}

/// Repère les balises ouvrantes dans un flux d'octets, morceau par morceau, sans analyser le XML ni
/// garder aucun texte (mémoire constante, même pour un texte de 64 Mo) : chaque nom local est
/// compté. Un `<` d'un commentaire ou d'une section CDATA est compté aussi (majorant).
/// Revue sécurité, cycle 6 : le nom local est celui qui suit le dernier `:`, quelle que soit la
/// longueur du préfixe (un préfixe de 40 lettres cachait `<…:si/>` et `<…:c/>` au compte, alors que
/// l'analyseur compare le nom local) ; un octet nul est refusé : jamais présent dans un XML en
/// UTF-8, il signale un encodage UTF-16 ou UTF-32 que ce compteur ne lit pas, octet par octet.
#[derive(Default)]
struct CompteurBalises {
    /// 0 : hors balise ; 1 : juste après `<` ; 2 : dans le nom.
    etat: u8,
    nom: [u8; 32],
    longueur: usize,
}

impl CompteurBalises {
    fn finir_nom(&mut self, mesures: &mut MesuresXlsx) -> Result<(), String> {
        self.etat = 0;
        if self.longueur > self.nom.len() {
            return Ok(()); // nom local plus long qu'aucun de ceux comptés
        }
        match std::str::from_utf8(&self.nom[..self.longueur]) {
            Ok(l) => mesures.compter(l, 0),
            Err(_) => Ok(()),
        }
    }

    fn avancer(&mut self, octets: &[u8], mesures: &mut MesuresXlsx) -> Result<(), String> {
        for &b in octets {
            if b == 0 {
                return Err(MSG_ILLISIBLE.to_string());
            }
            match self.etat {
                0 if b == b'<' => self.etat = 1,
                0 => {}
                1 if matches!(b, b'/' | b'?' | b'!') || b.is_ascii_whitespace() => self.etat = 0,
                // Préfixe d'espace de noms : seul le nom local qui suit compte.
                1 | 2 if b == b':' => {
                    self.etat = 2;
                    self.longueur = 0;
                }
                1 => {
                    self.etat = 2;
                    self.nom[0] = b;
                    self.longueur = 1;
                }
                _ if b.is_ascii_whitespace() || b == b'>' || b == b'/' => self.finir_nom(mesures)?,
                _ => {
                    if self.longueur < self.nom.len() {
                        self.nom[self.longueur] = b;
                    }
                    self.longueur = self.longueur.saturating_add(1);
                }
            }
        }
        Ok(())
    }
}

/// Archive source et suivi des parties déjà lues (chacune une seule fois).
struct SourceXlsx<'o> {
    archive: zip::ZipArchive<Cursor<&'o [u8]>>,
    index: HashMap<Vec<u8>, usize>,
    lues: HashSet<usize>,
    budget: Budget,
    mesures: MesuresXlsx,
}

impl SourceXlsx<'_> {
    /// N° de l'entrée de cette partie, si le fichier l'a.
    fn entree(&self, chemin: &str) -> Option<usize> {
        self.index.get(&chemin_comparable(chemin.as_bytes())).copied()
    }

    /// Lit une fois la partie `i` (petites parties : liens, classeur, styles) : chaque élément ouvert
    /// est mesuré puis passé à `ouvert`, chaque élément fermé à `ferme`. Une partie déjà lue (deux
    /// chemins vers la même entrée) : fichier forgé, refusé.
    fn parcourir(
        &mut self,
        i: usize,
        mut ouvert: impl FnMut(&quick_xml::events::BytesStart<'_>) -> Result<(), String>,
        mut ferme: impl FnMut(&str),
    ) -> Result<(), String> {
        use quick_xml::events::Event;
        if !self.lues.insert(i) {
            return Err(MSG_ILLISIBLE.to_string());
        }
        let options = zip::read::ZipReadOptions::new().enforce_header_consistency(true);
        let partie = self.archive.by_index_with_options(i, options).map_err(|_| MSG_ILLISIBLE.to_string())?;
        let lecteur = PartieBornee { source: partie, budget: &mut self.budget, copie: None };
        let mut xml = quick_xml::Reader::from_reader(std::io::BufReader::new(lecteur));
        // Mêmes réglages que l'analyseur.
        let reglages = xml.config_mut();
        reglages.check_end_names = false;
        reglages.trim_text(false);
        reglages.check_comments = false;
        reglages.expand_empty_elements = true;
        let mesures = &mut self.mesures;
        let mut tampon = Vec::new();
        let resultat = loop {
            tampon.clear();
            match xml.read_event_into(&mut tampon) {
                Ok(Event::Eof) => break Ok(()),
                Ok(Event::Start(e)) => {
                    if let Err(m) = mesures.compter(e.local_name().as_ref(), e.len()).and_then(|_| ouvert(&e)) {
                        break Err(m);
                    }
                }
                Ok(Event::End(e)) => ferme(e.local_name().as_ref()),
                Ok(_) => {}
                Err(_) => break Err(MSG_ILLISIBLE.to_string()),
            }
        };
        drop(xml);
        tampon.zeroize();
        match resultat {
            Err(_) if self.budget.depasse => Err(MSG_DECOMPRESSE.to_string()),
            r => r,
        }
    }

    /// Recopie une fois la partie `i` dans `copie`, octet pour octet, en comptant ses balises
    /// (`CompteurBalises`) : mémoire constante quel que soit le contenu.
    fn recopier(&mut self, i: usize, copie: &mut dyn std::io::Write) -> Result<(), String> {
        if !self.lues.insert(i) {
            return Err(MSG_ILLISIBLE.to_string());
        }
        let options = zip::read::ZipReadOptions::new().enforce_header_consistency(true);
        let partie = self.archive.by_index_with_options(i, options).map_err(|_| MSG_ILLISIBLE.to_string())?;
        let mut lecteur = PartieBornee { source: partie, budget: &mut self.budget, copie: Some(copie) };
        let mut compteur = CompteurBalises::default();
        let mut tampon = vec![0u8; 64 * 1024];
        let resultat = loop {
            match lecteur.read(&mut tampon) {
                Ok(0) if compteur.etat == 2 => break compteur.finir_nom(&mut self.mesures),
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if let Err(m) = compteur.avancer(&tampon[..n], &mut self.mesures) {
                        break Err(m);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break Err(MSG_ILLISIBLE.to_string()),
            }
        };
        drop(lecteur);
        tampon.zeroize();
        match resultat {
            Err(_) if self.budget.depasse => Err(MSG_DECOMPRESSE.to_string()),
            r => r,
        }
    }
}

/// Classeur minimal reconstruit à partir d'un .xlsx (voir plus haut) : c'est lui, jamais le fichier,
/// que reçoit l'analyseur. Le résultat contient les données du fichier : à effacer après usage.
pub(crate) fn paquet_xlsx_minimal(octets: &[u8]) -> Result<Vec<u8>, String> {
    verifier_zip(octets)?;
    let archive = zip::ZipArchive::new(Cursor::new(octets)).map_err(|_| MSG_ILLISIBLE.to_string())?;
    let index = archive.file_names_raw().enumerate().map(|(i, n)| (chemin_comparable(n), i)).collect();
    let mut source = SourceXlsx {
        archive,
        index,
        lues: HashSet::new(),
        budget: Budget { reste: DECOMPRESSE_MAX, depasse: false },
        mesures: MesuresXlsx::default(),
    };
    let illisible = || MSG_ILLISIBLE.to_string();

    // 1. Liens du paquet : où est le classeur (dernier lien « officeDocument », comme l'analyseur).
    let i = source.entree("_rels/.rels").ok_or_else(illisible)?;
    let mut document: Option<String> = None;
    source.parcourir(
        i,
        |e| {
            if e.local_name().as_ref() == "Relationship"
                && attribut_brut(e, "Type")?.is_some_and(|t| t.ends_with("/relationships/officeDocument"))
                && let Some(cible) = attribut(e, |k| k == "Target", true)?
            {
                document = Some(cible);
            }
            Ok(())
        },
        |_| {},
    )?;
    let document = document.ok_or_else(illisible)?;
    let (dossier, nom) = match document.rfind('/') {
        Some(p) => document.split_at(p + 1),
        None => ("", document.as_str()),
    };
    let dossier = dossier.strip_prefix('/').unwrap_or(dossier).to_string();
    let nom = if nom.is_empty() { "workbook.xml" } else { nom }.to_string();

    // 2. Classeur : lien de la première feuille, calendrier.
    let i = source.entree(&format!("{dossier}{nom}")).ok_or_else(illisible)?;
    let mut lien_feuille: Option<String> = None;
    let mut base_1904 = false;
    source.parcourir(
        i,
        |e| {
            match e.local_name().as_ref() {
                // « r:id » : nom local « id », seul ou sous un préfixe (jamais « sheetId »).
                "sheet" if lien_feuille.is_none() => {
                    let id = attribut(e, |k| k == "id" || k.strip_suffix("id").is_some_and(|p| p.ends_with(':')), false)?;
                    lien_feuille = Some(id.unwrap_or_default());
                }
                "workbookPr" => {
                    if let Some(v) = attribut_brut(e, "date1904")? {
                        base_1904 = v == "1" || v == "true";
                    }
                }
                _ => {}
            }
            Ok(())
        },
        |_| {},
    )?;
    let lien_feuille = lien_feuille.ok_or_else(illisible)?;

    // 3. Liens du classeur : chemin de la première feuille (une feuille de calcul seulement).
    let i = source.entree(&format!("{dossier}_rels/{nom}.rels")).ok_or_else(illisible)?;
    let mut feuille: Option<(String, String)> = None;
    source.parcourir(
        i,
        |e| {
            if e.local_name().as_ref() == "Relationship" && attribut_brut(e, "Id")?.is_some_and(|id| id == lien_feuille) {
                feuille = Some((attribut_brut(e, "Target")?.unwrap_or_default(), attribut_brut(e, "Type")?.unwrap_or_default()));
            }
            Ok(())
        },
        |_| {},
    )?;
    let (cible, genre) = feuille.ok_or_else(illisible)?;
    if genre.rsplit('/').next() != Some("worksheet") {
        return Err(illisible());
    }
    let chemin_feuille = match cible.strip_prefix('/') {
        Some(absolu) => absolu.to_string(),
        None => format!("{dossier}{cible}"),
    };
    let i_feuille = source.entree(&chemin_feuille).ok_or_else(illisible)?;

    // 4. Styles : nature du format de nombre de chaque style de cellule (`cellXfs`), rien d'autre.
    let mut natures: Vec<FormatNombre> = Vec::new();
    if let Some(i) = source.entree(&format!("{dossier}styles.xml")) {
        let mut personnalises: HashMap<String, FormatNombre> = HashMap::new();
        // Dans `numFmts`, dans `cellXfs` (partagé par les deux fonctions de visite).
        let etat = std::cell::Cell::new((false, false));
        source.parcourir(
            i,
            |e| {
                let (formats, styles) = etat.get();
                match e.local_name().as_ref() {
                    "numFmts" => etat.set((true, styles)),
                    "cellXfs" => etat.set((formats, true)),
                    "numFmt" if formats => {
                        // Un n° de format a au plus 10 chiffres : une clé plus longue n'est jamais
                        // citée par un style réel (et ne grossit pas la table). Format classé
                        // sans être recopié.
                        let id = attribut_vu(e, |k| k == "numFmtId", false, |v| (v.len() <= 10).then(|| v.to_string()))?.flatten();
                        let nature = attribut_vu(e, |k| k == "formatCode", true, format_personnalise)?;
                        if let (Some(id), Some(nature)) = (id, nature) {
                            personnalises.insert(id, nature);
                        }
                    }
                    "xf" if styles => natures.push(
                        attribut_vu(e, |k| k == "numFmtId", false, |id| {
                            personnalises.get(id).copied().unwrap_or_else(|| format_integre(id))
                        })?
                        .unwrap_or(FormatNombre::Autre),
                    ),
                    _ => {}
                }
                Ok(())
            },
            |nom| {
                let (formats, styles) = etat.get();
                match nom {
                    "numFmts" => etat.set((false, styles)),
                    "cellXfs" => etat.set((formats, false)),
                    _ => {}
                }
            },
        )?;
    }
    source.mesures.verifier()?;

    // 5. Paquet neuf : parties écrites ici, textes partagés et première feuille recopiés en flux.
    let textes = source.entree(&format!("{dossier}sharedStrings.xml"));
    // Tailles annoncées au-delà du budget restant : refusé sans rien décompresser. Sinon, tampon
    // prévu assez grand : pas de réallocation qui laisserait une copie non effacée (sauf taille
    // annoncée mensongère, alors bornée par le budget).
    let mut prevu: u64 = 0;
    for i in [textes, Some(i_feuille)].into_iter().flatten() {
        prevu = prevu.saturating_add(source.archive.by_index_raw(i).map_err(|_| illisible())?.size());
    }
    if prevu > source.budget.reste {
        return Err(MSG_DECOMPRESSE.to_string());
    }
    let mut sortie: Vec<u8> = Vec::with_capacity(prevu as usize + natures.len() * 24 + 64 * 1024);
    match ecrire_paquet_xlsx(&mut sortie, &mut source, textes, i_feuille, base_1904, &natures) {
        Ok(()) => Ok(sortie),
        Err(m) => {
            sortie.zeroize();
            Err(m)
        }
    }
}

/// Écrit le paquet minimal dans `sortie` (sans compression : il ne quitte jamais la mémoire).
fn ecrire_paquet_xlsx(
    sortie: &mut Vec<u8>,
    source: &mut SourceXlsx<'_>,
    textes: Option<usize>,
    feuille: usize,
    base_1904: bool,
    natures: &[FormatNombre],
) -> Result<(), String> {
    use std::io::Write;
    fn illisible<E>(_: E) -> String {
        MSG_ILLISIBLE.to_string()
    }
    let types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{}</Types>",
        if textes.is_some() {
            "<Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>"
        } else {
            ""
        }
    );
    let paquet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{XLSX_ESPACE_LIENS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let classeur = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><workbook xmlns=\"{XLSX_ESPACE_FEUILLE}\" xmlns:r=\"{XLSX_ESPACE_LIENS}\">{}<sheets><sheet name=\"{XLSX_FEUILLE}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        if base_1904 { "<workbookPr date1904=\"1\"/>" } else { "" }
    );
    let liens = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{XLSX_ESPACE_LIENS}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{XLSX_ESPACE_LIENS}/styles\" Target=\"styles.xml\"/>{}</Relationships>",
        if textes.is_some() {
            format!("<Relationship Id=\"rId3\" Type=\"{XLSX_ESPACE_LIENS}/sharedStrings\" Target=\"sharedStrings.xml\"/>")
        } else {
            String::new()
        }
    );
    let mut styles = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><styleSheet xmlns=\"{XLSX_ESPACE_FEUILLE}\">");
    if !natures.is_empty() {
        styles.push_str(&format!("<cellXfs count=\"{}\">", natures.len()));
        for n in natures {
            styles.push_str(&format!("<xf numFmtId=\"{}\"/>", n.id_integre()));
        }
        styles.push_str("</cellXfs>");
    }
    styles.push_str("</styleSheet>");

    let mut z = zip::ZipWriter::new(Cursor::new(sortie));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (nom, contenu) in [
        ("[Content_Types].xml", &types),
        ("_rels/.rels", &paquet),
        ("xl/workbook.xml", &classeur),
        ("xl/_rels/workbook.xml.rels", &liens),
        ("xl/styles.xml", &styles),
    ] {
        z.start_file(nom, o).map_err(illisible)?;
        z.write_all(contenu.as_bytes()).map_err(illisible)?;
    }
    if let Some(i) = textes {
        z.start_file("xl/sharedStrings.xml", o).map_err(illisible)?;
        source.recopier(i, &mut z)?;
    }
    z.start_file("xl/worksheets/sheet1.xml", o).map_err(illisible)?;
    source.recopier(feuille, &mut z)?;
    z.finish().map_err(illisible)?;
    Ok(())
}

/// Signature d'un fichier composé OLE (CFB) : classeur .xls, ou .xlsx chiffré par mot de passe.
const SIGNATURE_CFB: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Lit le contenu d'un classeur .xlsx ou .xls (reconnu à son contenu, pas à son nom) : première
/// feuille, modèle vérifié (lignes 1 et 2), lignes de données non vides (bornées). Jamais de
/// panique : un fichier malformé est refusé.
pub(crate) fn lire_classeur(octets: &[u8]) -> Result<Vec<LigneBrute>, String> {
    if octets.len() as u64 > TAILLE_MAX {
        return Err(MSG_TROP_GROS.to_string());
    }
    let lecture: fn(&[u8]) -> Result<Vec<LigneBrute>, String> = if octets.starts_with(&SIGNATURE_CFB) {
        lire_xls_verifie
    } else if octets.starts_with(b"PK\x03\x04") {
        // Contrôle du conteneur sous le même filet que l'analyseur (revue sécurité, cycle 1) ;
        // l'analyseur ne lit que le paquet minimal reconstruit (cycle 5).
        |o| {
            let mut paquet = paquet_xlsx_minimal(o)?;
            let lu = lire_xlsx_verifie(&paquet);
            paquet.zeroize();
            lu
        }
    } else {
        return Err(MSG_ILLISIBLE.to_string());
    };
    match sans_trace_de_panique(|| lecture(octets)) {
        Ok(r) => r,
        Err(_) => {
            eprintln!("[import excel] lecture interrompue (fichier malformé)");
            Err(MSG_ILLISIBLE.to_string())
        }
    }
}

thread_local! {
    /// Vrai pendant la lecture d'un classeur sur ce fil (voir `sans_trace_de_panique`).
    static LECTURE_EN_COURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Le crochet de panique est-il muet sur ce fil (lecture d'un classeur en cours) ?
pub(crate) fn panique_muette() -> bool {
    LECTURE_EN_COURS.with(std::cell::Cell::get)
}

/// Exécute `f` sous un filet anti-panique, sans que le message d'une panique soit écrit (revue
/// sécurité, cycle 2) : le crochet par défaut écrit le message sur la sortie d'erreur, et celui
/// d'une panique de l'analyseur pourrait reprendre un texte du fichier. Le crochet installé une
/// fois ne se tait que sur le fil qui lit un classeur ; ailleurs, il appelle le précédent.
pub(crate) fn sans_trace_de_panique<T>(f: impl FnOnce() -> T) -> std::thread::Result<T> {
    /// Remet le fil dans son état d'avant, même en cas de panique.
    struct Garde(bool);
    impl Drop for Garde {
        fn drop(&mut self) {
            let avant = self.0;
            LECTURE_EN_COURS.with(|l| l.set(avant));
        }
    }
    static CROCHET: std::sync::Once = std::sync::Once::new();
    CROCHET.call_once(|| {
        let precedent = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !panique_muette() {
                precedent(info);
            }
        }));
    });
    let _garde = Garde(LECTURE_EN_COURS.with(|l| l.replace(true)));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
}

/// Ligne d'en-tête lue (ligne 1 ou 2) : texte de chaque colonne non vide (une cellule répétée à
/// la même position remplace la précédente : jamais plus d'un texte par colonne).
type LigneEnTete = std::collections::BTreeMap<u32, String>;

/// Texte gardé pour une cellule des lignes 1 et 2 à la place d'un texte trop long (jamais un
/// libellé du modèle, jamais cité).
const EN_TETE_TROP_LONG: &str = "(texte trop long)";

/// Cellules de la première feuille, quel que soit le format : en-têtes (lignes 1 et 2) et
/// colonnes importées des lignes de données (les autres ne sont jamais conservées).
struct Collecte {
    base_1904: bool,
    groupes: LigneEnTete,
    en_tetes: LigneEnTete,
    lignes: std::collections::BTreeMap<u32, Vec<Valeur>>,
    /// Échéance du suivi médical des lignes qui n'ont encore aucune autre colonne importée.
    echeances: std::collections::BTreeMap<u32, Valeur>,
    lues: usize,
    /// Octets de texte gardés (voir `TEXTES_GARDES_MAX`).
    octets_gardes: usize,
}

impl Drop for Collecte {
    /// Les lignes 1 et 2 peuvent être un travailleur (fichier sans en-têtes) : effacées aussi.
    fn drop(&mut self) {
        for t in self.groupes.values_mut().chain(self.en_tetes.values_mut()) {
            t.zeroize();
        }
    }
}

impl Collecte {
    fn new(base_1904: bool) -> Self {
        Collecte {
            base_1904,
            groupes: LigneEnTete::new(),
            en_tetes: LigneEnTete::new(),
            lignes: std::collections::BTreeMap::new(),
            echeances: std::collections::BTreeMap::new(),
            lues: 0,
            octets_gardes: 0,
        }
    }

    /// Compte les octets d'un texte gardé ; au-delà de `TEXTES_GARDES_MAX`, classeur anormal.
    fn garder(&mut self, octets: usize) -> Result<(), String> {
        self.octets_gardes += octets;
        if self.octets_gardes > TEXTES_GARDES_MAX {
            return Err(MSG_DECOMPRESSE.to_string());
        }
        Ok(())
    }

    /// Une cellule (ligne et colonne à partir de 0).
    fn ajouter(&mut self, ligne: u32, col: u32, donnee: &DataRef<'_>) -> Result<(), String> {
        self.lues += 1;
        if self.lues > CELLULES_MAX {
            return Err(MSG_DECOMPRESSE.to_string());
        }
        let valeur = valeur_de(donnee);
        if valeur.est_vide() {
            return Ok(());
        }
        // Seuls les textes gardés sont comptés (lignes 1 et 2, colonnes importées).
        let octets = if let Valeur::Texte(t) = &valeur { t.len() } else { 0 };
        match ligne {
            0 | 1 => {
                let texte = match donnee {
                    DataRef::String(s) => s.as_str(),
                    DataRef::SharedString(s) => s,
                    // Un en-tête qui n'est pas un texte (nombre, date) n'est jamais cité.
                    _ => "(valeur non textuelle)",
                };
                // Borné avant toute copie (revue sécurité, cycle 2) : un texte partagé de
                // plusieurs Mo cité par toutes les cellules des lignes 1 et 2 n'est pas recopié.
                let texte = if texte.len() > EN_TETE_OCTETS_MAX { EN_TETE_TROP_LONG } else { texte }.to_string();
                self.garder(texte.len())?;
                if let Some(mut ancien) = (if ligne == 0 { &mut self.groupes } else { &mut self.en_tetes }).insert(col, texte) {
                    ancien.zeroize();
                }
            }
            // Échéance du suivi médical : gardée à part tant que sa ligne n'a rien d'autre.
            _ if col as usize == C_VISITE_ECHEANCE => {
                let valeur =
                    if matches!(&valeur, Valeur::Texte(t) if t.chars().count() > ECHEANCE_TEXTE_MAX) { Valeur::TropLong } else { valeur };
                if matches!(valeur, Valeur::Texte(_)) {
                    self.garder(octets)?;
                }
                if let Some(cellules) = self.lignes.get_mut(&ligne) {
                    cellules[C_VISITE_ECHEANCE] = valeur;
                } else {
                    if !self.echeances.contains_key(&ligne) && self.echeances.len() >= ECHEANCES_SEULES_MAX {
                        return Err(MSG_DECOMPRESSE.to_string());
                    }
                    self.echeances.insert(ligne, valeur);
                }
            }
            // Seules les colonnes importées sont gardées : une ligne n'existe que si l'une
            // d'elles est remplie.
            _ if COLONNES_IMPORTEES.contains(&(col as usize)) => {
                if !self.lignes.contains_key(&ligne) && self.lignes.len() >= LIGNES_MAX {
                    return Err(MSG_LIGNES.to_string());
                }
                self.garder(octets)?;
                let echeances = &mut self.echeances;
                let cellules = self.lignes.entry(ligne).or_insert_with(|| {
                    let mut cellules = vec![Valeur::Vide; NB_COLONNES];
                    if let Some(e) = echeances.remove(&ligne) {
                        cellules[C_VISITE_ECHEANCE] = e;
                    }
                    cellules
                });
                cellules[col as usize] =
                    if COLONNES_DATES.contains(&(col as usize)) { date_numerique(valeur, self.base_1904) } else { valeur };
            }
            _ => {}
        }
        Ok(())
    }

    fn finir(mut self) -> Result<Vec<LigneBrute>, String> {
        let groupes: Vec<(u32, String)> = self.groupes.iter().map(|(c, t)| (*c, t.clone())).collect();
        let en_tetes: Vec<(u32, String)> = self.en_tetes.iter().map(|(c, t)| (*c, t.clone())).collect();
        let verifie = verifier_modele(&groupes, &en_tetes);
        for (_, mut t) in groupes.into_iter().chain(en_tetes) {
            t.zeroize();
        }
        verifie?;
        let lignes: Vec<LigneBrute> =
            std::mem::take(&mut self.lignes).into_iter().map(|(l, cellules)| LigneBrute { numero: l + 1, cellules }).collect();
        if lignes.is_empty() {
            return Err(MSG_VIDE.to_string());
        }
        Ok(lignes)
    }
}

fn lire_xlsx_verifie(octets: &[u8]) -> Result<Vec<LigneBrute>, String> {
    let mut classeur: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(octets)).map_err(|e| match e {
        calamine::XlsxError::Password => MSG_PROTEGE.to_string(),
        _ => MSG_ILLISIBLE.to_string(),
    })?;
    // Calendrier 1904 (anciens classeurs Mac) : un n° de série y compte depuis le 01/01/1904.
    let mut collecte = Collecte::new(classeur.has_1904_epoch());
    let premiere = classeur.sheet_names().first().cloned().ok_or_else(|| MSG_ILLISIBLE.to_string())?;
    let mut lecteur = classeur.worksheet_cells_reader(&premiere).map_err(|_| MSG_ILLISIBLE.to_string())?;
    while let Some(cellule) = lecteur.next_cell().map_err(|_| MSG_ILLISIBLE.to_string())? {
        let (ligne, col) = cellule.get_position();
        collecte.ajouter(ligne, col, cellule.get_value())?;
    }
    collecte.finir()
}

// ── Ancien format .xls (BIFF dans un fichier composé OLE) ───────────────────

/// Feuilles au plus déclarées dans un classeur .xls.
pub(crate) const XLS_FEUILLES_MAX: usize = 100;
/// Cellules au plus (cellules vides comprises) que l'analyseur .xls peut allouer : il lit la
/// feuille à l'ouverture, en tableau plein.
pub(crate) const XLS_CELLULES_MAX: usize = 2_000_000;
/// Caractères au plus recopiés depuis la table des textes partagés pour les cellules de la
/// première feuille : l'analyseur copie le texte entier pour chaque cellule qui le cite.
pub(crate) const XLS_TEXTES_MAX: u64 = 16_000_000;

const BIFF_FORMULE: u16 = 0x0006;
const BIFF_FIN: u16 = 0x000A;
const BIFF_CHIFFREMENT: u16 = 0x002F;
const BIFF_SUITE: u16 = 0x003C;
const BIFF_FEUILLE: u16 = 0x0085;
const BIFF_TEXTES: u16 = 0x00FC;
const BIFF_CELLULE_TEXTE: u16 = 0x00FD;
const BIFF_DEBUT: u16 = 0x0809;
const BIFF_ETIQUETTE: u16 = 0x0204;
const BIFF_ETIQUETTE_RICHE: u16 = 0x00D6;
const BIFF_CHAINE: u16 = 0x0207;
const BIFF_FORMAT: u16 = 0x041E;
const BIFF_NOMBRES_RK: u16 = 0x00BD;
const BIFF_STYLE: u16 = 0x00E0;
/// Enregistrements CONTINUE au plus après les tables de textes partagés (toutes ensemble) :
/// l'analyseur retire chaque morceau du début de sa liste, en temps quadratique (revue sécurité,
/// cycle 4 : 100 000 CONTINUE vides, 2 s ; 2 500 000 dans un fichier de 10 Mo, une vingtaine de
/// minutes). Une table réelle de 10 Mo en a 1 300.
pub(crate) const XLS_SUITES_TEXTES_MAX: usize = 8192;
/// Seuls enregistrements laissés à l'analyseur (revue sécurité, cycle 4) : ceux dont la lecture
/// de la première feuille a besoin. Tous les autres sont retirés (type neutre, positions
/// inchangées) : l'analyseur ne voit ni noms définis, ni références externes, ni cellules
/// fusionnées, ni formules partagées, ni dessins, quelle que soit sa version.
const BIFF_GARDES: [u16; 20] = [
    BIFF_DEBUT,
    BIFF_FIN,
    BIFF_SUITE,
    BIFF_CHIFFREMENT,
    0x0042, // CodePage
    0x0022, // DateMode
    BIFF_FORMAT,
    BIFF_STYLE,
    BIFF_FEUILLE,
    BIFF_TEXTES,
    0x0200, // Dimensions
    0x0203, // Number
    BIFF_ETIQUETTE,
    BIFF_ETIQUETTE_RICHE,
    0x0205, // BoolErr
    BIFF_CHAINE,
    0x027E, // RK
    BIFF_CELLULE_TEXTE,
    BIFF_NOMBRES_RK,
    BIFF_FORMULE,
];
/// Type sans signification donné aux enregistrements retirés : l'analyseur les saute, les
/// positions dans le flux ne changent pas.
const BIFF_NEUTRE: u16 = 0x0000;

/// Enregistrement BIFF à cette position : type, début et fin des données ; tronqué : illisible.
fn enregistrement_biff(flux: &[u8], pos: usize) -> Result<(u16, usize, usize), String> {
    let entete = flux.get(pos..pos + 4).ok_or_else(|| MSG_ILLISIBLE.to_string())?;
    let debut = pos + 4;
    let fin = debut + u16::from_le_bytes([entete[2], entete[3]]) as usize;
    if fin > flux.len() {
        return Err(MSG_ILLISIBLE.to_string());
    }
    Ok((u16::from_le_bytes([entete[0], entete[1]]), debut, fin))
}

/// Lecture de la table des textes partagés (SST et ses CONTINUE) comme l'analyseur
/// (`XLUnicodeRichExtendedString`) : nombre de caractères de chaque texte. `None` si la table
/// est malformée (l'analyseur la refuserait aussi).
struct LecteurSst<'a> {
    morceaux: Vec<&'a [u8]>,
    suivant: usize,
    donnees: &'a [u8],
}

impl<'a> LecteurSst<'a> {
    fn morceau_suivant(&mut self) -> bool {
        match self.morceaux.get(self.suivant) {
            Some(m) => {
                self.donnees = m;
                self.suivant += 1;
                true
            }
            None => false,
        }
    }

    fn avancer(&mut self, n: usize) -> Option<()> {
        self.donnees = self.donnees.get(n..)?;
        Some(())
    }

    fn sauter(&mut self, mut n: usize) -> Option<()> {
        while n > 0 {
            if self.donnees.is_empty() && !self.morceau_suivant() {
                return None;
            }
            let l = n.min(self.donnees.len());
            self.donnees = &self.donnees[l..];
            n -= l;
        }
        Some(())
    }

    fn texte(&mut self) -> Option<u32> {
        if self.donnees.is_empty() {
            return Some(0);
        }
        let d = self.donnees.get(..3)?;
        let cch = u16::from_le_bytes([d[0], d[1]]) as usize;
        let options = d[2];
        self.avancer(3)?;
        let mut deux_octets = options & 0x1 != 0;
        let mut c_run = 0usize;
        let mut cb_ext = 0usize;
        if options & 0x8 != 0 {
            let d = self.donnees.get(..2)?;
            c_run = u16::from_le_bytes([d[0], d[1]]) as usize;
            self.avancer(2)?;
        }
        if options & 0x4 != 0 {
            let d = self.donnees.get(..4)?;
            cb_ext = i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
            self.avancer(4)?;
        }
        let mut reste = cch;
        while reste > 0 {
            let disponibles = if deux_octets { self.donnees.len() / 2 } else { self.donnees.len() };
            let l = disponibles.min(reste);
            self.avancer(if deux_octets { 2 * l } else { l })?;
            reste -= l;
            if reste > 0 {
                if !self.morceau_suivant() {
                    return None;
                }
                deux_octets = self.donnees.first()? & 0x1 != 0;
                self.avancer(1)?;
            }
        }
        self.sauter(c_run.checked_mul(4)?)?;
        self.sauter(cb_ext)?;
        Some(cch as u32)
    }

    /// Longueurs des textes de la table ; malformée : illisible ; plus de `max` textes : classeur
    /// anormal (revue sécurité, cycle 5 : l'analyseur garde une chaîne par texte, même vide).
    fn longueurs(morceaux: Vec<&'a [u8]>, max: usize) -> Result<Vec<u32>, String> {
        let illisible = || MSG_ILLISIBLE.to_string();
        let premier = morceaux.first().and_then(|m| m.get(8..)).ok_or_else(illisible)?;
        let mut lecteur = LecteurSst { morceaux, suivant: 1, donnees: premier };
        let mut longueurs = Vec::new();
        while !lecteur.donnees.is_empty() || lecteur.morceau_suivant() {
            if longueurs.len() >= max {
                return Err(MSG_DECOMPRESSE.to_string());
            }
            longueurs.push(lecteur.texte().ok_or_else(illisible)?);
        }
        Ok(longueurs)
    }
}

/// Longueur annoncée (`cch`, 2 octets à `pos`) d'un texte se terminant à `fin` ramenée aux octets
/// qui le suivent : jamais plus de caractères annoncés que d'octets présents (un texte réel en a
/// toujours au moins autant). Sans effet si l'enregistrement est trop court pour la porter.
fn borner_longueur_texte(flux: &mut [u8], pos: usize, fin: usize) {
    if pos + 2 > fin {
        return;
    }
    let presents = fin - pos - 2;
    if usize::from(u16::from_le_bytes([flux[pos], flux[pos + 1]])) > presents {
        // `presents` < 65 535 : enregistrement de 65 535 octets au plus.
        flux[pos..pos + 2].copy_from_slice(&(presents as u16).to_le_bytes());
    }
}

/// Prépare le flux « Workbook » avant l'analyseur, sans changer la position d'aucun
/// enregistrement :
/// - classeur chiffré ou masqué (FilePass, quel que soit le procédé) : refusé ;
/// - formules : longueur des jetons (`cce`, octets 20-21 de FORMULA) mise à 0, leur texte n'est
///   jamais produit (seule la valeur calculée, gardée par Excel, est lue) ; noms définis retirés ;
/// - textes des cellules : longueur annoncée ramenée aux octets présents (`borner_longueur_texte`) ;
/// - seuls les enregistrements de `BIFF_GARDES` restent (les autres sont retirés), lignes de
///   nombres cohérentes, au plus `XLS_SUITES_TEXTES_MAX` CONTINUE après les tables de textes ;
/// - seule la première feuille est gardée (les autres déclarations sont retirées : l'analyseur
///   lirait chacune, même à une position déjà lue) ; elle doit commencer sur une limite
///   d'enregistrement, et ses cellules qui citent la table des textes partagés ne peuvent pas
///   recopier plus de `XLS_TEXTES_MAX` caractères au total ;
/// - 100 feuilles déclarées au plus, 2 000 000 textes partagés et 100 000 styles (XF) au plus ;
/// - hors de la partie globale et de la première feuille, tout est retiré (cycle 5).
pub(crate) fn assainir_flux_xls(flux: &mut [u8]) -> Result<(), String> {
    let mut premiere: Option<usize> = None;
    let mut feuilles = 0usize;
    // Plus grande longueur connue de chaque texte partagé (toutes tables confondues).
    let mut longueurs: Vec<u32> = Vec::new();
    // CONTINUE qui suivent une table de textes partagés (voir `XLS_SUITES_TEXTES_MAX`).
    let mut apres_textes = false;
    let mut suites_textes = 0usize;
    // Styles (XF) : l'analyseur en garde un par enregistrement ; une cellule n'en cite que 65 536.
    let mut styles = 0usize;
    // Fin de la partie globale (premier EOF) : l'analyseur n'en lit pas plus.
    let mut fin_globale: Option<usize> = None;
    let mut pos = 0usize;
    while pos < flux.len() {
        let (typ, debut, fin) = enregistrement_biff(flux, pos)?;
        let lon = fin - debut;
        if typ == BIFF_FIN && fin_globale.is_none() {
            fin_globale = Some(fin);
        }
        if typ == BIFF_STYLE {
            styles += 1;
            if styles > XLSX_STYLES_MAX {
                return Err(MSG_DECOMPRESSE.to_string());
            }
        }
        if typ == BIFF_SUITE {
            if apres_textes {
                suites_textes += 1;
                if suites_textes > XLS_SUITES_TEXTES_MAX {
                    return Err(MSG_DECOMPRESSE.to_string());
                }
            }
        } else {
            apres_textes = typ == BIFF_TEXTES;
        }
        let neutraliser = match typ {
            BIFF_CHIFFREMENT => return Err(MSG_PROTEGE.to_string()),
            BIFF_FORMULE if lon >= 22 => {
                flux[debut + 20] = 0;
                flux[debut + 21] = 0;
                false
            }
            // Texte d'une cellule (Label, RString) ou d'un résultat de formule (String) : l'analyseur
            // réserve la longueur annoncée (jusqu'à 65 535) et la garde avec la cellule, quelle
            // que soit la longueur présente ; ramenée aux octets présents (revue sécurité, cycle 3).
            // De même pour le texte d'un format de nombre (réservé puis libéré ; cycle 4).
            BIFF_ETIQUETTE | BIFF_ETIQUETTE_RICHE | BIFF_CHAINE | BIFF_FORMAT => {
                let p = match typ {
                    BIFF_CHAINE => debut,
                    BIFF_FORMAT => debut + 2,
                    _ => debut + 6,
                };
                borner_longueur_texte(flux, p, fin);
                false
            }
            // Ligne de nombres (MulRk) : colonnes et longueur cohérentes, sinon l'analyseur
            // calcule hors des bornes (revue sécurité, cycle 4).
            BIFF_NOMBRES_RK => {
                let d = &flux[debut..fin];
                if d.len() < 6 {
                    return Err(MSG_ILLISIBLE.to_string());
                }
                let premiere_col = u32::from(u16::from_le_bytes([d[2], d[3]]));
                let derniere_col = u32::from(u16::from_le_bytes([d[d.len() - 2], d[d.len() - 1]]));
                if derniere_col < premiere_col || d.len() as u32 != 6 + 6 * (derniere_col - premiere_col + 1) {
                    return Err(MSG_ILLISIBLE.to_string());
                }
                false
            }
            BIFF_FEUILLE => {
                feuilles += 1;
                if feuilles > XLS_FEUILLES_MAX {
                    return Err(MSG_DECOMPRESSE.to_string());
                }
                if premiere.is_none() && lon >= 4 {
                    let d = &flux[debut..debut + 4];
                    premiere = Some(u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize);
                    false
                } else {
                    true
                }
            }
            BIFF_TEXTES => {
                let mut morceaux: Vec<&[u8]> = vec![&flux[debut..fin]];
                let mut p = fin;
                while let Ok((BIFF_SUITE, d, f)) = enregistrement_biff(flux, p) {
                    morceaux.push(&flux[d..f]);
                    p = f;
                }
                let table = LecteurSst::longueurs(morceaux, XLSX_TEXTES_PARTAGES_MAX)?;
                if longueurs.len() < table.len() {
                    longueurs.resize(table.len(), 0);
                }
                for (l, t) in longueurs.iter_mut().zip(table) {
                    *l = (*l).max(t);
                }
                false
            }
            // Noms définis (Lbl) compris : retirés.
            _ => !BIFF_GARDES.contains(&typ),
        };
        if neutraliser {
            flux[pos..pos + 2].copy_from_slice(&BIFF_NEUTRE.to_le_bytes());
        }
        pos = fin;
    }
    // La première feuille doit commencer sur une limite d'enregistrement.
    let premiere = premiere.ok_or_else(|| MSG_ILLISIBLE.to_string())?;
    let mut pos = 0usize;
    while pos < premiere {
        pos = enregistrement_biff(flux, pos)?.2;
    }
    if pos != premiere || pos >= flux.len() {
        return Err(MSG_ILLISIBLE.to_string());
    }
    // Parcours de la première feuille comme l'analyseur : sous-flux imbriqués (graphiques)
    // sautés, arrêt à sa fin.
    let premiere_feuille = pos;
    let mut fin_feuille = flux.len();
    let mut textes: u64 = 0;
    let mut debut_vu = false;
    let mut profondeur = 0usize;
    while pos < flux.len() {
        let (typ, debut, fin) = enregistrement_biff(flux, pos)?;
        pos = fin;
        if profondeur > 0 {
            match typ {
                BIFF_DEBUT => profondeur += 1,
                BIFF_FIN => profondeur -= 1,
                _ => {}
            }
            continue;
        }
        match typ {
            BIFF_DEBUT if debut_vu => profondeur += 1,
            BIFF_DEBUT => debut_vu = true,
            BIFF_FIN => {
                fin_feuille = pos;
                break;
            }
            BIFF_CELLULE_TEXTE if fin - debut >= 10 => {
                let d = &flux[debut + 6..debut + 10];
                let indice = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
                textes += u64::from(longueurs.get(indice).copied().unwrap_or(0));
                if textes > XLS_TEXTES_MAX {
                    return Err(MSG_DECOMPRESSE.to_string());
                }
            }
            _ => {}
        }
    }
    // Liste blanche jusqu'au bout (revue sécurité, cycle 5) : seuls la partie globale et la première
    // feuille gardent leurs enregistrements ; tout le reste du flux (autres feuilles, données après
    // la fin) est retiré, positions inchangées.
    let fin_globale = fin_globale.unwrap_or(flux.len());
    let mut pos = 0usize;
    while pos < flux.len() {
        let (_, _, fin) = enregistrement_biff(flux, pos)?;
        if pos >= fin_globale && !(premiere_feuille..fin_feuille).contains(&pos) {
            flux[pos..pos + 2].copy_from_slice(&BIFF_NEUTRE.to_le_bytes());
        }
        pos = fin;
    }
    Ok(())
}

/// Flux « Workbook » (ou « Book », BIFF5) du fichier composé, lu borné.
fn flux_classeur_xls(octets: &[u8]) -> Result<Vec<u8>, String> {
    let mut composite = cfb::CompoundFile::open(Cursor::new(octets)).map_err(|_| MSG_ILLISIBLE.to_string())?;
    // Un .xlsx chiffré par mot de passe est un fichier composé sans classeur lisible.
    if composite.is_stream("/EncryptedPackage") || composite.is_stream("/EncryptionInfo") {
        return Err(MSG_PROTEGE.to_string());
    }
    let mut flux = match composite.open_stream("/Workbook").or_else(|_| composite.open_stream("/Book")) {
        Ok(f) => f,
        Err(_) => return Err(MSG_ILLISIBLE.to_string()),
    };
    let mut octets_flux = Vec::new();
    (&mut flux).take(DECOMPRESSE_MAX + 1).read_to_end(&mut octets_flux).map_err(|_| MSG_ILLISIBLE.to_string())?;
    if octets_flux.len() as u64 > DECOMPRESSE_MAX {
        octets_flux.zeroize();
        return Err(MSG_DECOMPRESSE.to_string());
    }
    Ok(octets_flux)
}

/// Fichier composé neuf ne contenant que le flux « Workbook » assaini : l'analyseur ne voit ni
/// les autres flux (macros…) ni les formules.
fn composite_assaini(flux: &[u8]) -> Result<Vec<u8>, String> {
    let ecrire = || -> std::io::Result<Vec<u8>> {
        // Tampon prévu assez grand (secteurs et tables du fichier composé compris) : pas de
        // réallocation qui laisserait une copie du flux non effacée.
        let mut composite = cfb::CompoundFile::create(Cursor::new(Vec::with_capacity(flux.len() + flux.len() / 8 + 64 * 1024)))?;
        {
            let mut s = composite.create_stream("/Workbook")?;
            std::io::Write::write_all(&mut s, flux)?;
        }
        composite.flush()?;
        Ok(composite.into_inner().into_inner())
    };
    ecrire().map_err(|_| MSG_ILLISIBLE.to_string())
}

fn donnee_ref(d: &calamine::Data) -> DataRef<'_> {
    use calamine::Data;
    match d {
        Data::Int(i) => DataRef::Int(*i),
        Data::Float(f) => DataRef::Float(*f),
        Data::String(s) => DataRef::SharedString(s),
        Data::Bool(b) => DataRef::Bool(*b),
        Data::DateTime(dt) => DataRef::DateTime(*dt),
        Data::DateTimeIso(s) => DataRef::DateTimeIso(s.clone()),
        Data::DurationIso(s) => DataRef::DurationIso(s.clone()),
        Data::Error(e) => DataRef::Error(e.clone()),
        Data::Empty => DataRef::Empty,
    }
}

fn lire_xls_verifie(octets: &[u8]) -> Result<Vec<LigneBrute>, String> {
    let mut flux = flux_classeur_xls(octets)?;
    let assaini = assainir_flux_xls(&mut flux).and_then(|_| composite_assaini(&flux));
    flux.zeroize();
    let mut composite = assaini?;
    let mut options = calamine::XlsOptions::default();
    options.max_cells = XLS_CELLULES_MAX;
    let lecture = calamine::Xls::new_with_options(Cursor::new(&composite[..]), options);
    let resultat = match lecture {
        Ok(mut classeur) => lire_xls_feuille(&mut classeur),
        Err(calamine::XlsError::Password) => Err(MSG_PROTEGE.to_string()),
        Err(calamine::XlsError::CellLimitExceeded { .. }) => Err(MSG_DECOMPRESSE.to_string()),
        Err(_) => Err(MSG_ILLISIBLE.to_string()),
    };
    composite.zeroize();
    resultat
}

fn lire_xls_feuille<R: std::io::Read + std::io::Seek>(classeur: &mut calamine::Xls<R>) -> Result<Vec<LigneBrute>, String> {
    let mut collecte = Collecte::new(classeur.has_1904_epoch());
    let premiere = classeur.sheet_names().first().cloned().ok_or_else(|| MSG_ILLISIBLE.to_string())?;
    let mut feuille = classeur.worksheet_range(&premiere).map_err(|_| MSG_ILLISIBLE.to_string())?;
    let (l0, c0) = feuille.start().unwrap_or((0, 0));
    let mut resultat = Ok(());
    for (l, c, d) in feuille.used_cells() {
        resultat = collecte.ajouter(l0 + l as u32, c0 + c as u32, &donnee_ref(d));
        if resultat.is_err() {
            break;
        }
    }
    // Textes de cette copie effacés (les copies internes de l'analyseur ne sont pas atteignables).
    for l in 0..feuille.height() {
        for d in feuille[l].iter_mut() {
            if let calamine::Data::String(t) | calamine::Data::DateTimeIso(t) | calamine::Data::DurationIso(t) = d {
                t.zeroize();
            }
        }
    }
    resultat?;
    collecte.finir()
}

/// Vérifie les lignes 1 (groupes) et 2 (en-têtes) du modèle ; le message nomme la première
/// colonne inattendue (texte de l'en-tête seulement, jamais une donnée).
pub(crate) fn verifier_modele(groupes: &[(u32, String)], en_tetes: &[(u32, String)]) -> Result<(), String> {
    let refus = |detail: String| Err(format!("{MODELE}{detail}{MODELE_FIN}"));
    // Ligne 2 : les 26 en-têtes, dans l'ordre, rien au-delà.
    let mut lus: HashMap<u32, &str> = HashMap::new();
    for (col, t) in en_tetes {
        lus.insert(*col, t.as_str());
    }
    let derniere = lus.keys().copied().max().unwrap_or(0).max(NB_COLONNES as u32 - 1);
    for col in 0..=derniere {
        let lettre = lettres_colonne(col);
        let attendu = EN_TETES.get(col as usize);
        match (lus.get(&col), attendu) {
            (Some(t), Some(a)) if normaliser_en_tete(t) == normaliser_en_tete(a) => {}
            (Some(t), Some(a)) => {
                return refus(match libelle_du_modele(t) {
                    Some(l) => format!("ligne 2, colonne {lettre} : en-tête « {l} » au lieu de « {a} »."),
                    None => format!(
                        "ligne 2, colonne {lettre} : en-tête « {a} » attendu ; la cellule contient un autre texte (non reproduit ici). Les lignes 1 (groupes) et 2 (en-têtes) du modèle doivent précéder les travailleurs."
                    ),
                });
            }
            (None, Some(a)) => return refus(format!("ligne 2, colonne {lettre} : en-tête « {a} » manquant.")),
            (Some(t), None) => {
                let cite = libelle_du_modele(t).map(|l| format!(" « {l} »")).unwrap_or_default();
                return refus(format!(
                    "ligne 2, colonne {lettre} : en-tête{cite} inattendu (le modèle s'arrête à la colonne Z, « {} »).",
                    EN_TETES[NB_COLONNES - 1]
                ));
            }
            (None, None) => {}
        }
    }
    // Ligne 1 : chaque groupe une fois, au-dessus de ses colonnes ; rien d'autre.
    let mut vus = [false; GROUPES.len()];
    let mut tries: Vec<&(u32, String)> = groupes.iter().collect();
    tries.sort_by_key(|(c, _)| *c);
    for (col, t) in tries {
        let lettre = lettres_colonne(*col);
        let n = normaliser_en_tete(t);
        let num = col + 1;
        let trouve = GROUPES.iter().position(|(g, min, max, _, _)| {
            let g = normaliser_en_tete(g);
            (n == g || n == format!("{g}s")) && (*min..=*max).contains(&num)
        });
        match trouve {
            Some(i) if !vus[i] => vus[i] = true,
            _ => {
                return refus(match libelle_du_modele(t) {
                    Some(l) => format!("ligne 1, colonne {lettre} : « {l} » n'est pas un groupe attendu à cet endroit."),
                    None => format!(
                        "ligne 1, colonne {lettre} : texte inattendu (non reproduit ici) ; seuls les groupes du modèle sont attendus sur cette ligne."
                    ),
                });
            }
        }
    }
    if let Some(i) = vus.iter().position(|v| !v) {
        let (g, _, _, de, a) = GROUPES[i];
        return refus(format!(
            "ligne 1 : le groupe « {g} » est absent (attendu au-dessus des colonnes {} à {}).",
            lettres_colonne(de - 1),
            lettres_colonne(a - 1)
        ));
    }
    Ok(())
}

// ── Analyse d'une ligne ─────────────────────────────────────────────────────

/// Erreur ou avertissement d'une ligne : colonne et raison (jamais la valeur).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MotifLigne {
    pub colonne: String,
    pub message: String,
}

/// Travailleur valide d'une ligne, prêt à écrire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TravailleurImporte {
    pub nom: String,
    pub prenom: String,
    pub fonction: Option<String>,
    pub date_naissance: Option<String>,
    pub nss: Option<String>,
    pub categorie: Option<String>,
    pub carte_suivi: Option<String>,
    pub landauer: Option<String>,
    pub formation_patients: Option<String>,
    pub formation_travailleurs: Option<String>,
    pub visite_medicale: Option<String>,
    /// Durée de validité de la visite, en mois (renseignée seulement avec `visite_medicale`).
    pub visite_duree_mois: Option<i64>,
}

impl Drop for TravailleurImporte {
    fn drop(&mut self) {
        self.nom.zeroize();
        self.prenom.zeroize();
        for v in [&mut self.date_naissance, &mut self.nss, &mut self.carte_suivi, &mut self.landauer].into_iter().flatten() {
            v.zeroize();
        }
    }
}

fn motif(col: usize, message: impl Into<String>) -> MotifLigne {
    MotifLigne { colonne: nom_colonne(col), message: message.into() }
}

/// Texte d'une cellule (un nombre entier devient son texte, sans « .0 » ni exposant).
fn lire_texte(v: &Valeur) -> Result<Option<String>, String> {
    match v {
        Valeur::Vide => Ok(None),
        Valeur::Texte(t) => Ok(Some(t.clone())),
        Valeur::Entier(n) => Ok(Some(n.to_string())),
        // Entier trop grand pour être gardé exactement par Excel (plus de 15 chiffres).
        Valeur::Decimal(f) if f.fract() == 0.0 => {
            Err("numéro trop long pour être saisi comme un nombre dans Excel (chiffres perdus) : saisissez-le comme texte.".to_string())
        }
        Valeur::Decimal(_) => Err("nombre à virgule : un texte ou un numéro entier est attendu.".to_string()),
        Valeur::TropLong => Err(format!("texte trop long ({CELLULE_MAX} caractères au maximum).")),
        Valeur::Date(_) | Valeur::DateInvalide => Err("date inattendue : un texte ou un numéro est attendu.".to_string()),
        Valeur::Booleen => Err("valeur VRAI/FAUX inattendue : un texte ou un numéro est attendu.".to_string()),
        Valeur::ErreurExcel => Err("cellule en erreur dans Excel (#N/A, #REF!…).".to_string()),
    }
}

/// Texte sur une ligne, au plus `max` caractères, sans caractère de contrôle.
fn texte_simple(v: &Valeur, max: usize) -> Result<Option<String>, String> {
    let Some(t) = lire_texte(v)? else { return Ok(None) };
    if t.chars().any(char::is_control) {
        return Err("contient un caractère non autorisé (tabulation ou retour à la ligne).".to_string());
    }
    if t.chars().count() > max {
        return Err(format!("texte trop long ({max} caractères au maximum)."));
    }
    Ok(Some(t))
}

/// Date d'une cellule : date Excel, n° de série, texte JJ/MM/AAAA (ou AAAA-MM-JJ).
fn lire_date(v: &Valeur) -> Result<Option<NaiveDate>, String> {
    const ILLISIBLE: &str = "date illisible : saisissez-la au format JJ/MM/AAAA, ex. 15/03/1985.";
    let date = match v {
        Valeur::Vide => return Ok(None),
        Valeur::Date(d) => *d,
        Valeur::Entier(n) => date_de_serie(*n as f64, false).ok_or_else(|| ILLISIBLE.to_string())?,
        Valeur::Decimal(f) => date_de_serie(*f, false).ok_or_else(|| ILLISIBLE.to_string())?,
        Valeur::Texte(t) => date_de_texte(t)?,
        Valeur::DateInvalide => return Err("date inexistante (heure seule, durée ou jour absent du calendrier).".to_string()),
        Valeur::TropLong | Valeur::Booleen => return Err(ILLISIBLE.to_string()),
        Valeur::ErreurExcel => return Err("cellule en erreur dans Excel (#N/A, #REF!…).".to_string()),
    };
    let annee = date.year();
    if !(crate::validators::ANNEE_MIN..=crate::validators::ANNEE_MAX).contains(&annee) {
        return Err(format!(
            "année non plausible (attendue entre {} et {}). Vérifiez la saisie.",
            crate::validators::ANNEE_MIN,
            crate::validators::ANNEE_MAX
        ));
    }
    Ok(Some(date))
}

fn date_de_texte(t: &str) -> Result<NaiveDate, String> {
    const ILLISIBLE: &str = "date illisible : saisissez-la au format JJ/MM/AAAA, ex. 15/03/1985.";
    const INEXISTANTE: &str = "date inexistante dans le calendrier : vérifiez le jour et le mois (JJ/MM/AAAA).";
    let t = t.trim();
    let parties: Vec<&str> = t.split(['/', '.', '-']).collect();
    if parties.len() != 3 || parties.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(ILLISIBLE.to_string());
    }
    let (a, m, j) = if parties[0].len() == 4 && parties[1].len() <= 2 && parties[2].len() <= 2 && t.contains('-') {
        (parties[0], parties[1], parties[2])
    } else if parties[0].len() <= 2 && parties[1].len() <= 2 && parties[2].len() == 4 {
        (parties[2], parties[1], parties[0])
    } else {
        return Err(ILLISIBLE.to_string());
    };
    let (a, m, j) = (a.parse::<i32>(), m.parse::<u32>(), j.parse::<u32>());
    match (a, m, j) {
        (Ok(a), Ok(m), Ok(j)) => NaiveDate::from_ymd_opt(a, m, j).ok_or_else(|| INEXISTANTE.to_string()),
        _ => Err(ILLISIBLE.to_string()),
    }
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Date de naissance : mêmes règles que la fiche (`birthDateRules`, dates.ts) : ni future, ni
/// moins de 14 ans, ni plus de 100 ans.
fn valider_naissance(v: &Valeur, aujourd_hui: NaiveDate) -> Result<Option<String>, String> {
    let Some(d) = lire_date(v)? else { return Ok(None) };
    if d > aujourd_hui {
        return Err("la date de naissance ne peut pas être dans le futur.".to_string());
    }
    let min = aujourd_hui.checked_sub_months(chrono::Months::new(100 * 12)).unwrap_or(aujourd_hui);
    let max = aujourd_hui.checked_sub_months(chrono::Months::new(14 * 12)).unwrap_or(aujourd_hui);
    if d < min {
        return Err("la date de naissance semble trop ancienne (plus de 100 ans). Vérifiez l'année.".to_string());
    }
    if d > max {
        return Err("la date de naissance indique moins de 14 ans. Vérifiez l'année.".to_string());
    }
    Ok(Some(iso(d)))
}

/// Date d'un item d'habilitation : jamais dans le futur (comme l'écran de l'habilitation), ni
/// avant la date de naissance lue sur la même ligne (colonnes décalées, année mal saisie).
fn date_passee(v: &Valeur, aujourd_hui: NaiveDate, naissance: Option<NaiveDate>) -> Result<Option<NaiveDate>, String> {
    let Some(d) = lire_date(v)? else { return Ok(None) };
    if d > aujourd_hui {
        return Err("la date ne peut pas être dans le futur.".to_string());
    }
    if naissance.is_some_and(|n| d < n) {
        return Err("la date est antérieure à la date de naissance. Vérifiez l'année et la colonne.".to_string());
    }
    Ok(Some(d))
}

/// Fonction reconnue (valeurs de la liste de la fiche), sinon `None`.
pub(crate) fn fonction_reconnue(t: &str) -> Option<&'static str> {
    let n: String = plier(t).chars().map(|c| if c == '_' || c == '-' { ' ' } else { c }).collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    match n.as_str() {
        "cardiologue" => Some("Cardiologue"),
        "cardiologue liberal" => Some("Cardiologue_liberal"),
        "merm" | "manipulateur en electroradiologie medicale" | "manipulatrice en electroradiologie medicale" => Some("MERM"),
        "infirmier" | "infirmiere" => Some("Infirmier"),
        _ => None,
    }
}

/// Catégorie reconnue (A ou B, comme la liste de la fiche), sinon `None`. « A », « cat. A »,
/// « catégorie A » sont acceptés.
pub(crate) fn categorie_reconnue(t: &str) -> Option<&'static str> {
    let n: String = plier(t).chars().filter(|c| c.is_alphanumeric()).collect();
    let n = n.strip_prefix("categorie").or_else(|| n.strip_prefix("cat")).unwrap_or(&n);
    match n {
        "a" => Some("A"),
        "b" => Some("B"),
        _ => None,
    }
}

/// Date d'un item d'habilitation : la plus récente de « MISE A JOUR FAITE LE » et de la date
/// antérieure (une mise à jour plus ancienne, restée d'un cycle précédent, ne fait jamais reculer
/// l'échéance). Les deux cellules sont contrôlées.
fn date_item(
    c: &[Valeur],
    (col_date, col_maj): (usize, usize),
    aujourd_hui: NaiveDate,
    naissance: Option<NaiveDate>,
    erreurs: &mut Vec<MotifLigne>,
) -> Option<String> {
    let anterieure = date_passee(&c[col_date], aujourd_hui, naissance).map_err(|e| erreurs.push(motif(col_date, e))).ok().flatten();
    let maj = date_passee(&c[col_maj], aujourd_hui, naissance).map_err(|e| erreurs.push(motif(col_maj, e))).ok().flatten();
    maj.max(anterieure).map(iso)
}

/// Durée de la visite médicale (décision utilisateur du 08/12/2026) : « ECHEANCE (en année) » du
/// suivi médical convertie en mois (2 → 24), de 1 à 120 mois. Vide : 12 mois. Autre valeur
/// (décimale, texte, hors bornes) : `None`, la ligne garde 12 mois avec un avertissement.
pub(crate) fn duree_visite_mois(v: &Valeur) -> Option<i64> {
    let annees = match v {
        Valeur::Vide => return Some(VISITE_DUREE_MOIS_PAR_DEFAUT),
        Valeur::Entier(n) => *n,
        Valeur::Texte(t) => {
            let n = plier(t);
            let n = n.trim();
            let n = n.strip_suffix("ans").or_else(|| n.strip_suffix("an")).unwrap_or(n).trim_end();
            if n.is_empty() || n.len() > 4 || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            n.parse::<i64>().ok()?
        }
        _ => return None,
    };
    let mois = annees.checked_mul(12)?;
    (VISITE_DUREE_MOIS_MIN..=VISITE_DUREE_MOIS_MAX).contains(&mois).then_some(mois)
}

/// Valeur d'un champ, ou erreur de la ligne pour cette colonne.
fn champ(col: usize, r: Result<Option<String>, String>, erreurs: &mut Vec<MotifLigne>) -> Option<String> {
    r.map_err(|e| erreurs.push(motif(col, e))).ok().flatten()
}

/// Analyse d'une ligne : travailleur valide (et avertissements) ou erreurs.
pub(crate) fn analyser_ligne(
    c: &[Valeur],
    aujourd_hui: NaiveDate,
) -> (Option<TravailleurImporte>, Vec<MotifLigne>, Vec<MotifLigne>) {
    let mut erreurs = Vec::new();
    let mut avertissements = Vec::new();
    let nom = champ(C_NOM, texte_simple(&c[C_NOM], NOM_MAX), &mut erreurs);
    if nom.is_none() && c[C_NOM].est_vide() {
        erreurs.push(motif(C_NOM, "le nom est obligatoire."));
    }
    let prenom = champ(C_PRENOM, texte_simple(&c[C_PRENOM], NOM_MAX), &mut erreurs);
    if prenom.is_none() && c[C_PRENOM].est_vide() {
        erreurs.push(motif(C_PRENOM, "le prénom est obligatoire."));
    }
    let fonction = match texte_simple(&c[C_FONCTION], CELLULE_MAX) {
        Ok(Some(t)) => {
            let f = fonction_reconnue(&t);
            if f.is_none() {
                avertissements.push(motif(
                    C_FONCTION,
                    "fonction non prise en charge (Cardiologue, Cardiologue libéral, MERM ou Infirmier) : laissée vide, à compléter sur la fiche.",
                ));
            }
            f.map(str::to_string)
        }
        Ok(None) => None,
        Err(e) => {
            erreurs.push(motif(C_FONCTION, e));
            None
        }
    };
    let date_naissance = champ(C_NAISSANCE, valider_naissance(&c[C_NAISSANCE], aujourd_hui), &mut erreurs);
    let nss = champ(
        C_NSS,
        lire_texte(&c[C_NSS]).and_then(crate::validators::opt_nss),
        &mut erreurs,
    );
    let categorie = match texte_simple(&c[C_CATEGORIE], CELLULE_MAX) {
        Ok(Some(t)) => {
            let cat = categorie_reconnue(&t);
            if cat.is_none() {
                avertissements.push(motif(
                    C_CATEGORIE,
                    "catégorie non prise en charge (A ou B) : laissée vide, à compléter sur la fiche.",
                ));
            }
            cat.map(str::to_string)
        }
        Ok(None) => None,
        Err(e) => {
            erreurs.push(motif(C_CATEGORIE, e));
            None
        }
    };
    let carte_suivi = champ(C_CARTE, texte_simple(&c[C_CARTE], NUMERO_MAX), &mut erreurs);
    let landauer = champ(
        C_LANDAUER,
        lire_texte(&c[C_LANDAUER]).and_then(|t| match t {
            Some(n) => crate::validators::numero_dosimetrie_valide("passive", &n, None).map(|_| Some(n)),
            None => Ok(None),
        }),
        &mut erreurs,
    );
    let naissance = date_naissance.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let formation_patients = date_item(c, (C_PAT_DATE, C_PAT_MAJ), aujourd_hui, naissance, &mut erreurs);
    let formation_travailleurs = date_item(c, (C_TRAV_DATE, C_TRAV_MAJ), aujourd_hui, naissance, &mut erreurs);
    let visite_medicale = date_item(c, (C_VISITE_DATE, C_VISITE_MAJ), aujourd_hui, naissance, &mut erreurs);
    let visite_duree_mois = visite_medicale.as_ref().map(|_| {
        duree_visite_mois(&c[C_VISITE_ECHEANCE]).unwrap_or_else(|| {
            avertissements.push(motif(
                C_VISITE_ECHEANCE,
                "échéance non reconnue (nombre entier d'années, de 1 à 10) : durée de 12 mois retenue, à vérifier sur l'habilitation.",
            ));
            VISITE_DUREE_MOIS_PAR_DEFAUT
        })
    });

    if !erreurs.is_empty() {
        return (None, erreurs, avertissements);
    }
    let (Some(nom), Some(prenom)) = (nom, prenom) else {
        return (None, erreurs, avertissements);
    };
    let t = TravailleurImporte {
        nom,
        prenom,
        fonction,
        date_naissance,
        nss,
        categorie,
        carte_suivi,
        landauer,
        formation_patients,
        formation_travailleurs,
        visite_medicale,
        visite_duree_mois,
    };
    (Some(t), erreurs, avertissements)
}

// ── Analyse du fichier ──────────────────────────────────────────────────────

pub(crate) const STATUT_A_IMPORTER: &str = "a_importer";
pub(crate) const STATUT_DEJA_PRESENT: &str = "deja_present";
pub(crate) const STATUT_ERREUR: &str = "erreur";

/// Une ligne de l'aperçu : n° de ligne Excel, nom et prénom affichés, statut et motifs.
#[derive(Debug, Clone, Serialize)]
pub struct LigneApercu {
    pub ligne: u32,
    pub nom: String,
    pub prenom: String,
    pub statut: String,
    pub erreurs: Vec<MotifLigne>,
    pub avertissements: Vec<MotifLigne>,
    /// Raison d'un travailleur ignoré (déjà présent ou en double dans le fichier).
    pub doublon: Option<String>,
}

/// Aperçu renvoyé à l'écran (rien n'est écrit).
#[derive(Debug, Clone, Serialize)]
pub struct ApercuImportTravailleurs {
    pub jeton: String,
    pub etablissement_id: i64,
    pub a_importer: usize,
    pub deja_presents: usize,
    pub erreurs: usize,
    pub lignes: Vec<LigneApercu>,
}

/// Résultat de l'analyse : aperçu et travailleurs à écrire (n° de ligne, travailleur).
pub(crate) struct Analyse {
    pub lignes: Vec<LigneApercu>,
    pub a_importer: Vec<(u32, TravailleurImporte)>,
}

/// Nom ou prénom affiché dans l'aperçu (sans caractère de contrôle, borné).
fn affiche(v: &Valeur) -> String {
    let t = match v {
        Valeur::Texte(t) => t.clone(),
        Valeur::Entier(n) => n.to_string(),
        _ => String::new(),
    };
    let propre: String = t.chars().filter(|c| !c.is_control()).collect();
    if propre.chars().count() > 60 { format!("{}…", propre.chars().take(60).collect::<String>()) } else { propre }
}

/// Date enregistrée sur une fiche (ISO, ou ancienne saisie JJ/MM/AAAA) ramenée au jour ISO.
fn jour_enregistre(d: Option<&str>) -> Option<String> {
    let d = d?.trim();
    if d.is_empty() {
        return None;
    }
    if let Some(j) = d.get(..10)
        && NaiveDate::parse_from_str(j, "%Y-%m-%d").is_ok()
    {
        return Some(j.to_string());
    }
    date_de_texte(d).ok().map(iso)
}

/// Nom, prénom (repliés) et date de naissance ISO. Sans date de naissance, pas de clé : deux
/// homonymes ne sont jamais confondus sur le seul nom.
type CleIdentite = (String, String, String);

fn cle_identite(nom: &str, prenom: &str, date: Option<&str>) -> Option<CleIdentite> {
    Some((cle_nom(nom), cle_nom(prenom), date?.to_string()))
}

/// Deux fiches de même identité désignent la même personne, sauf si elles portent toutes deux un
/// n° de sécurité sociale, différents.
fn meme_personne(a: Option<&str>, b: Option<&str>) -> bool {
    !matches!((a, b), (Some(x), Some(y)) if x != y)
}

/// Fiches déjà vues pour une identité : n° de ligne (0 pour la base) et n° de sécurité sociale.
type Vues = HashMap<CleIdentite, Vec<(u32, Option<String>)>>;

fn homonyme<'a>(vues: &'a Vues, cle: Option<&CleIdentite>, nss: Option<&str>) -> Option<&'a (u32, Option<String>)> {
    vues.get(cle?)?.iter().find(|(_, autre)| meme_personne(nss, autre.as_deref()))
}

/// Analyse toutes les lignes contre les travailleurs de l'établissement `etablissement_id`
/// (jamais ceux d'un autre établissement). Rien n'est écrit.
pub(crate) fn analyser(
    conn: &rusqlite::Connection,
    etablissement_id: i64,
    lignes: &[LigneBrute],
    aujourd_hui: NaiveDate,
) -> Result<Analyse, String> {
    let erreur_db = crate::validators::db_err("Impossible d'analyser le fichier", "conflit de données.", "conflit de données.");
    let mut nss_base: HashSet<String> = HashSet::new();
    let mut identites_base: Vues = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT nom, prenom, date_naissance, numero_securite_sociale FROM travailleur WHERE etablissement_id = ?1")
            .map_err(&erreur_db)?;
        let mut rows = stmt.query([etablissement_id]).map_err(&erreur_db)?;
        while let Some(r) = rows.next().map_err(&erreur_db)? {
            let nom: String = r.get(0).map_err(&erreur_db)?;
            let prenom: String = r.get(1).map_err(&erreur_db)?;
            let date: Option<String> = r.get(2).map_err(&erreur_db)?;
            let nss: Option<String> = r.get(3).map_err(&erreur_db)?;
            let nss = nss.as_deref().map(crate::validators::normalize_nss).filter(|n| !n.is_empty());
            if let Some(n) = &nss {
                nss_base.insert(n.clone());
            }
            if let Some(cle) = cle_identite(&nom, &prenom, jour_enregistre(date.as_deref()).as_deref()) {
                identites_base.entry(cle).or_default().push((0, nss));
            }
        }
    }
    let mut nss_fichier: HashMap<String, u32> = HashMap::new();
    let mut identites_fichier: Vues = HashMap::new();
    let mut apercu = Vec::with_capacity(lignes.len());
    let mut a_importer = Vec::new();
    for l in lignes {
        let (travailleur, erreurs, avertissements) = analyser_ligne(&l.cellules, aujourd_hui);
        let mut ligne = LigneApercu {
            ligne: l.numero,
            nom: affiche(&l.cellules[C_NOM]),
            prenom: affiche(&l.cellules[C_PRENOM]),
            statut: STATUT_ERREUR.to_string(),
            erreurs,
            avertissements,
            doublon: None,
        };
        if let Some(t) = travailleur {
            let cle = cle_identite(&t.nom, &t.prenom, t.date_naissance.as_deref());
            let doublon = if t.nss.as_ref().is_some_and(|n| nss_base.contains(n)) {
                Some("Déjà présent dans l'établissement (même n° de sécurité sociale) : la fiche existante n'est pas modifiée.".to_string())
            } else if homonyme(&identites_base, cle.as_ref(), t.nss.as_deref()).is_some() {
                Some("Déjà présent dans l'établissement (même nom, prénom et date de naissance) : la fiche existante n'est pas modifiée.".to_string())
            } else if let Some(n) = t.nss.as_ref().and_then(|n| nss_fichier.get(n)) {
                Some(format!("En double dans le fichier (même n° de sécurité sociale que la ligne {n}) : ignorée."))
            } else {
                homonyme(&identites_fichier, cle.as_ref(), t.nss.as_deref())
                    .map(|(n, _)| format!("En double dans le fichier (même nom, prénom et date de naissance que la ligne {n}) : ignorée."))
            };
            if let Some(d) = doublon {
                ligne.statut = STATUT_DEJA_PRESENT.to_string();
                ligne.doublon = Some(d);
            } else {
                if let Some(n) = &t.nss {
                    nss_fichier.insert(n.clone(), l.numero);
                }
                if let Some(cle) = cle {
                    identites_fichier.entry(cle).or_default().push((l.numero, t.nss.clone()));
                }
                ligne.statut = STATUT_A_IMPORTER.to_string();
                a_importer.push((l.numero, t));
            }
        }
        apercu.push(ligne);
    }
    Ok(Analyse { lignes: apercu, a_importer })
}

fn compter(lignes: &[LigneApercu], statut: &str) -> usize {
    lignes.iter().filter(|l| l.statut == statut).count()
}

// ── Écriture ────────────────────────────────────────────────────────────────

pub(crate) const MSG_ANALYSE_PERIMEE: &str = "Import interrompu, aucun travailleur n'a été ajouté : l'analyse du fichier n'est plus disponible (délai dépassé, autre import ou reconnexion). Relancez « Importer depuis Excel ».";
pub(crate) const MSG_ETAB_CHANGE: &str = "Import interrompu, aucun travailleur n'a été ajouté : l'établissement actif a changé depuis l'analyse du fichier. Relancez « Importer depuis Excel » dans l'établissement voulu.";
pub(crate) const MSG_DONNEES_CHANGEES: &str = "Import interrompu, aucun travailleur n'a été ajouté : la liste des travailleurs de l'établissement a changé depuis l'analyse du fichier. Relancez « Importer depuis Excel » pour voir l'aperçu à jour.";
pub(crate) const MSG_ETAB_ABSENT: &str = "L'établissement actif n'existe plus. Rechargez la page.";

fn verifier_etablissement(conn: &rusqlite::Connection, etablissement_id: i64) -> Result<(), String> {
    let existe: bool = conn
        .query_row("SELECT COUNT(*) > 0 FROM etablissement WHERE id = ?1", [etablissement_id], |r| r.get(0))
        .map_err(crate::validators::db_err("Impossible d'importer les travailleurs", "conflit de données.", "conflit de données."))?;
    if existe { Ok(()) } else { Err(MSG_ETAB_ABSENT.to_string()) }
}

/// Analyse gardée en mémoire entre l'aperçu et la confirmation (jamais sur disque).
pub(crate) struct ImportEnAttente {
    pub jeton: String,
    pub etablissement_id: i64,
    pub jour: NaiveDate,
    pub lignes: Vec<LigneBrute>,
    /// Lignes à importer vues dans l'aperçu.
    pub a_importer: Vec<u32>,
    pub cree: Instant,
}

/// Analyse en attente de confirmation (une seule à la fois).
#[derive(Default)]
pub struct ImportExcelState(pub parking_lot::Mutex<Option<ImportEnAttente>>);

/// Efface l'analyse en attente (déconnexion, réinitialisation) : ses lignes (identités, n° de
/// sécurité sociale) ne restent pas en mémoire après la session (revue sécurité, cycle 1).
pub(crate) fn oublier_analyse<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(attente) = app.try_state::<ImportExcelState>() {
        attente.oublier();
    }
}

impl ImportExcelState {
    /// Efface l'analyse en attente (ses textes sont effacés de la mémoire en la libérant).
    pub(crate) fn oublier(&self) {
        *self.0.lock() = None;
    }
}

/// Écrit les travailleurs de l'analyse en attente, en une transaction, après avoir refait
/// toute l'analyse sur la base ; refusé si l'établissement ou le résultat ont changé.
pub(crate) fn appliquer(
    conn: &mut rusqlite::Connection,
    attente: &ImportEnAttente,
    etablissement_id: i64,
    attendus: usize,
) -> Result<usize, String> {
    if etablissement_id != attente.etablissement_id {
        return Err(MSG_ETAB_CHANGE.to_string());
    }
    let erreur = crate::validators::db_err(
        "Impossible d'importer les travailleurs",
        "un travailleur identique existe déjà.",
        "l'établissement actif n'existe plus. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(&erreur)?;
    verifier_etablissement(&tx, etablissement_id)?;
    let analyse = analyser(&tx, etablissement_id, &attente.lignes, attente.jour)?;
    let lignes: Vec<u32> = analyse.a_importer.iter().map(|(n, _)| *n).collect();
    if lignes != attente.a_importer || lignes.len() != attendus {
        return Err(MSG_DONNEES_CHANGEES.to_string());
    }
    for (_, t) in &analyse.a_importer {
        tx.execute(
            "INSERT INTO travailleur (etablissement_id, nom, prenom, fonction, date_naissance, numero_securite_sociale, categorie_reglementaire, numero_suivi_medical, numero_porteur_dosimetrie_passive) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                etablissement_id,
                t.nom,
                t.prenom,
                t.fonction,
                t.date_naissance,
                t.nss,
                t.categorie,
                t.carte_suivi,
                t.landauer
            ],
        )
        .map_err(&erreur)?;
        let id = tx.last_insert_rowid();
        crate::db::journaliser(&tx, "CREATION", "travailleur", Some(id), t.nss.is_some()).map_err(&erreur)?;
        if t.formation_patients.is_some() || t.formation_travailleurs.is_some() || t.visite_medicale.is_some() {
            // Comme une saisie de la seule date à l'écran : visite valable 12 mois (durée par
            // défaut proposée), pas de péremption saisie ; délais d'alerte de l'établissement
            // (aucun délai personnalisé).
            let duree = t.visite_medicale.as_ref().and(t.visite_duree_mois);
            tx.execute(
                "INSERT INTO habilitation (travailleur_id, formation_rp_patients_date, formation_rp_travailleurs_date, visite_medicale_date, visite_medicale_duree_mois) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, t.formation_patients, t.formation_travailleurs, t.visite_medicale, duree],
            )
            .map_err(&erreur)?;
            crate::db::journaliser(&tx, "CREATION", "habilitation", Some(id), false).map_err(&erreur)?;
        }
    }
    tx.commit().map_err(&erreur)?;
    Ok(lignes.len())
}

fn aujourd_hui() -> NaiveDate {
    chrono::Local::now().date_naive()
}

fn nouveau_jeton() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Aperçu d'une analyse (compteurs et lignes).
fn apercu(jeton: String, etablissement_id: i64, lignes: Vec<LigneApercu>) -> ApercuImportTravailleurs {
    ApercuImportTravailleurs {
        jeton,
        etablissement_id,
        a_importer: compter(&lignes, STATUT_A_IMPORTER),
        deja_presents: compter(&lignes, STATUT_DEJA_PRESENT),
        erreurs: compter(&lignes, STATUT_ERREUR),
        lignes,
    }
}

/// Analyse un classeur (octets) pour l'établissement : aperçu et analyse à garder.
pub(crate) fn analyser_classeur(
    conn: &rusqlite::Connection,
    etablissement_id: i64,
    lignes: Vec<LigneBrute>,
    jour: NaiveDate,
) -> Result<(ApercuImportTravailleurs, ImportEnAttente), String> {
    verifier_etablissement(conn, etablissement_id)?;
    let analyse = analyser(conn, etablissement_id, &lignes, jour)?;
    let jeton = nouveau_jeton();
    let a_importer = analyse.a_importer.iter().map(|(n, _)| *n).collect();
    let attente = ImportEnAttente { jeton: jeton.clone(), etablissement_id, jour, lignes, a_importer, cree: Instant::now() };
    Ok((apercu(jeton, etablissement_id, analyse.lignes), attente))
}

// ── Commandes ───────────────────────────────────────────────────────────────

/// Choix du fichier (.xlsx ou .xls) puis analyse (rien n'est écrit). `None` : choix annulé.
#[tauri::command]
pub async fn travailleur_import_excel_analyser(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
    attente: tauri::State<'_, ImportExcelState>,
) -> Result<Option<ApercuImportTravailleurs>, String> {
    auth_totp::ensure_authenticated(&session)?;
    {
        let conn = state.get()?;
        verifier_etablissement(&conn, etablissement_id)?;
    }
    // Une analyse précédente non confirmée est abandonnée.
    *attente.0.lock() = None;
    let fichier = rfd::AsyncFileDialog::new().add_filter("Classeur Excel", &["xlsx", "xls"]).pick_file().await;
    let Some(fichier) = fichier else { return Ok(None) };
    // La fenêtre de choix a pu rester ouverte longtemps : session vérifiée à nouveau.
    auth_totp::ensure_authenticated(&session)?;
    let lignes = lire_fichier(fichier.path())?;
    let conn = state.get()?;
    let (apercu, en_attente) = analyser_classeur(&conn, etablissement_id, lignes, aujourd_hui())?;
    crate::db::log_acces(&conn, "LECTURE", "travailleur", None, true);
    // Déconnexion pendant la lecture (sans protection, la base reste ouverte) : l'analyse n'est
    // pas gardée en mémoire (revue sécurité, cycle 1).
    auth_totp::ensure_authenticated(&session)?;
    *attente.0.lock() = Some(en_attente);
    Ok(Some(apercu))
}

/// Écrit les travailleurs de l'analyse `jeton` dans l'établissement actif, après une nouvelle
/// analyse sur la base ; `attendus` : nombre de travailleurs annoncé dans l'aperçu.
#[tauri::command]
pub async fn travailleur_import_excel_appliquer(
    jeton: String,
    etablissement_id: i64,
    attendus: usize,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
    attente: tauri::State<'_, ImportExcelState>,
) -> Result<usize, String> {
    auth_totp::ensure_authenticated(&session)?;
    // L'analyse ne sert qu'une fois (succès ou refus).
    let en_attente = attente.0.lock().take();
    let Some(en_attente) = en_attente.filter(|a| a.jeton == jeton && a.cree.elapsed() <= ANALYSE_DUREE) else {
        return Err(MSG_ANALYSE_PERIMEE.to_string());
    };
    let mut conn = state.get()?;
    appliquer(&mut conn, &en_attente, etablissement_id, attendus)
}

/// Abandon de l'aperçu : l'analyse gardée en mémoire est effacée.
#[tauri::command]
pub async fn travailleur_import_excel_abandonner(
    session: tauri::State<'_, auth_totp::SessionState>,
    attente: tauri::State<'_, ImportExcelState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    *attente.0.lock() = None;
    Ok(())
}

/// Modèle vide (.xlsx) : lignes 1 (groupes) et 2 (en-têtes), aucune donnée.
pub(crate) fn modele_xlsx() -> Result<Vec<u8>, String> {
    let mut groupes = Vec::new();
    let mut fusions = Vec::new();
    for (g, _, _, de, a) in GROUPES {
        groupes.push((de - 1, CelluleXlsx::Texte(g.to_string(), STYLE_GRAS)));
        fusions.push(format!("{}1:{}1", lettres_colonne(de - 1), lettres_colonne(a - 1)));
    }
    let en_tetes = EN_TETES.iter().enumerate().map(|(i, t)| (i as u32, CelluleXlsx::Texte((*t).to_string(), STYLE_GRAS))).collect();
    // Colonnes de dates au format date, numéros au format texte (pas d'exposant dans Excel).
    let mut colonnes = Vec::new();
    for col in 0..NB_COLONNES as u32 {
        let c = col as usize;
        let style = match c {
            C_NAISSANCE | 7..=10 | 12..=15 | 17..=20 => STYLE_DATE,
            C_NSS | C_CARTE | C_LANDAUER => STYLE_TEXTE,
            _ => 0,
        };
        colonnes.push((col + 1, col + 1, 18.0, style));
    }
    super::xlsx_ecriture::ecrire_classeur(&[FeuilleXlsx {
        nom: "Travailleurs".to_string(),
        lignes: vec![(1, groupes), (2, en_tetes)],
        colonnes,
        fusions,
        lignes_figees: 2,
    }])
}

/// « Télécharger le modèle » : enregistre le modèle vide à l'emplacement choisi. `false` :
/// enregistrement annulé.
#[tauri::command]
pub async fn travailleur_import_excel_modele(session: tauri::State<'_, auth_totp::SessionState>) -> Result<bool, String> {
    auth_totp::ensure_authenticated(&session)?;
    let octets = modele_xlsx()?;
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name("modele-import-travailleurs.xlsx")
        .add_filter("Classeur Excel", &["xlsx"])
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(false) };
    std::fs::write(handle.path(), &octets).map_err(|e| {
        eprintln!("[import excel] modèle : {:?}", e.kind());
        "Impossible d'enregistrer le modèle à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    Ok(true)
}

#[cfg(test)]
#[path = "import_travailleurs_excel_tests.rs"]
mod tests;
