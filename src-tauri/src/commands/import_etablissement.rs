//! Import de l'établissement : résolution des conflits champ par champ (« comme git »).
//!
//! Chaque établissement du fichier est d'abord apparié à la base (`apparier_etablissements`,
//! règles de l'import : un seul de chaque côté = le même sauf SIRET contradictoires, sinon même
//! SIRET, sinon même dénomination avec SIRET non contradictoire). L'analyse et l'import
//! utilisent cet appariement, sur le même fichier : ce que l'utilisateur a vu est ce qui est
//! appliqué. Un établissement sans correspondant est créé avec les valeurs valides du fichier
//! (sous son id s'il est libre, sinon sous un nouvel id). Pour un établissement déjà présent
//! (typiquement l'établissement n°1 créé au premier lancement), l'import ne remplace jamais une
//! valeur en silence :
//! - une valeur identique, absente ou invalide dans le fichier (validateurs de la fiche) n'est
//!   pas concernée ;
//! - un champ vide sur ce poste reprend la valeur importée sans question ;
//! - sinon le champ est un conflit : `data_import_analyser` le liste (valeur actuelle / valeur
//!   importée) et l'utilisateur choisit ; sans choix explicite, la valeur actuelle est gardée.
//!
//! Le numéro d'enregistrement + son échéance, et l'inventaire IRSN (envoi + échéance), sont
//! traités en bloc : le groupe importé est validé entier (échéance IRSN par défaut : envoi
//! plus 1 an), repris seulement si le groupe local est entièrement vide, et sinon choisi en bloc.
//! Un numéro n'est donc jamais associé à l'échéance d'un autre, et un groupe local que
//! l'import ne remplace pas reste intact (ni revalidé ni normalisé).
//!
//! Les documents joints (K-bis, PDF) ne sont jamais modifiés ni supprimés par l'import.

use crate::auth_totp;
use crate::commands::etablissement::{valider_echeances, NUMERO_ENREGISTREMENT_MAX};
use crate::commands::export_import::{lire_sauvegarde_hors_verrou, reprendre_base_apres_lecture, verifier_bornes, IMPORT_FAIL, IMPORT_FAIL_DETAIL};
use crate::db::DbState;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Groupe {
    Identite,
    Enregistrement,
    Irsn,
}

impl Groupe {
    fn nom(self) -> Option<&'static str> {
        match self {
            Groupe::Identite => None,
            Groupe::Enregistrement => Some("enregistrement"),
            Groupe::Irsn => Some("irsn"),
        }
    }
}

const GROUPES_ECHEANCES: [Groupe; 2] = [Groupe::Enregistrement, Groupe::Irsn];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    Texte,
    Statut,
    Siret,
    Email,
    CodePostal,
    Telephone,
    Site,
    Numero,
    Date,
}

struct Champ {
    colonne: &'static str,
    libelle: &'static str,
    groupe: Groupe,
    format: Format,
}

const fn champ(colonne: &'static str, libelle: &'static str, groupe: Groupe, format: Format) -> Champ {
    Champ { colonne, libelle, groupe, format }
}

/// Champs comparés à l'import (le K-bis et les documents joints n'en font pas partie).
/// Les noms de colonne sont des constantes : ils peuvent être placés dans le SQL.
const CHAMPS: [Champ; 13] = [
    champ("denomination", "Dénomination", Groupe::Identite, Format::Texte),
    champ("statut_juridique", "Statut juridique", Groupe::Identite, Format::Statut),
    champ("siret", "SIRET", Groupe::Identite, Format::Siret),
    champ("adresse", "Adresse", Groupe::Identite, Format::Texte),
    champ("code_postal", "Code postal", Groupe::Identite, Format::CodePostal),
    champ("ville", "Ville", Groupe::Identite, Format::Texte),
    champ("telephone", "Téléphone", Groupe::Identite, Format::Telephone),
    champ("email", "E-mail", Groupe::Identite, Format::Email),
    champ("site_internet", "Site internet", Groupe::Identite, Format::Site),
    champ("numero_enregistrement", "Numéro d'enregistrement", Groupe::Enregistrement, Format::Numero),
    champ("enregistrement_date_echeance", "Date d'échéance du numéro d'enregistrement", Groupe::Enregistrement, Format::Date),
    champ("irsn_date_envoi", "Date d'envoi de l'inventaire IRSN", Groupe::Irsn, Format::Date),
    champ("irsn_date_echeance", "Date d'échéance de l'inventaire IRSN", Groupe::Irsn, Format::Date),
];

/// Indices des 4 champs d'échéances dans `CHAMPS` (ordre de `valider_echeances`).
const ECHEANCES: [usize; 4] = [9, 10, 11, 12];

type Valeurs = [Option<String>; CHAMPS.len()];

// ────────────────────────────────────────────────────────────────────────────
// Types échangés avec le front
// ────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ChampConflit {
    pub champ: String,
    pub libelle: String,
    pub est_date: bool,
    /// `enregistrement` / `irsn` : champs choisis ensemble ; `None` : champ indépendant.
    pub groupe: Option<String>,
    /// `None` : champ vide sur ce poste.
    pub valeur_actuelle: Option<String>,
    /// `None` : le groupe importé n'a pas cette valeur (elle serait effacée).
    pub valeur_importee: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ConflitEtablissement {
    pub etablissement_id: i64,
    pub denomination: String,
    pub champs: Vec<ChampConflit>,
}

#[derive(Debug, Serialize)]
pub struct AnalyseImport {
    /// Un établissement du fichier attend le choix de l'utilisateur (fusion ou création) :
    /// l'interface affiche l'étape « Établissements » puis relance l'analyse avec les choix.
    pub rattachements_requis: bool,
    /// Établissements du fichier sans correspondant par leur nom (décision du 08/12/2026).
    pub etablissements_a_rattacher: Vec<EtablissementARattacher>,
    /// Établissements de ce poste, proposés dans « Fusionner dans ».
    pub etablissements_poste: Vec<EtablissementPoste>,
    pub conflits_etablissement: Vec<ConflitEtablissement>,
    /// Appariement vu à l'analyse (voir `appariement_vu`) : renvoyé à la confirmation, l'import
    /// est refusé s'il a changé depuis.
    pub appariement_etablissements: Vec<String>,
    /// Délais d'alerte différents entre ce poste et le fichier (H11) : valeur de ce poste gardée
    /// par défaut, comme les champs de l'établissement.
    pub conflits_delais: Vec<crate::commands::import_delais::ConflitDelai>,
    /// Évaluations des compétences dont les cotations diffèrent (même travailleur, même date).
    pub conflits_evaluations: Vec<crate::commands::evaluation::ConflitEvaluation>,
    /// Formations aux appareils dont la date diffère (même travailleur, même appareil, lot G) :
    /// date de ce poste gardée par défaut.
    pub conflits_formations: Vec<crate::commands::formation::ConflitFormation>,
    /// Pannes, maintenances préventives et grilles de vérification technique interne
    /// différentes (même appareil, même date ; lot H) : version de ce poste gardée par défaut.
    pub conflits_maintenances: Vec<crate::commands::import_maintenance::ConflitMaintenance>,
    /// Jour de l'analyse (AAAA-MM-JJ), renvoyé à la confirmation : l'import écarte les dates
    /// futures par rapport au même jour (voir `export_import::jour_reference`).
    pub jour_analyse: String,
}

/// Choix de l'utilisateur : champs (noms de colonne) pour lesquels la valeur importée remplace
/// la valeur actuelle. Tout autre champ en conflit garde la valeur actuelle. Un champ d'un
/// groupe d'échéances choisi entraîne tout son groupe.
#[derive(Debug, Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ChoixEtablissement {
    pub etablissement_id: i64,
    pub champs_importes: Vec<String>,
    /// Différences affichées à l'utilisateur (`data_import_analyser`). Si l'établissement a
    /// changé depuis (autre fenêtre), l'import est refusé au lieu d'écrire des valeurs non vues.
    #[serde(default)]
    pub conflits_vus: Option<Vec<ChampVu>>,
}

/// Une différence telle qu'affichée : champ, valeur actuelle, valeur importée.
#[derive(Debug, Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChampVu {
    pub champ: String,
    pub valeur_actuelle: Option<String>,
    pub valeur_importee: Option<String>,
}

/// Établissement modifié entre l'affichage des différences et la confirmation.
pub const ETABLISSEMENT_MODIFIE: &str = "Import interrompu, aucune donnée n'a été modifiée : les établissements de ce poste ont été modifiés depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

/// Dénomination d'un établissement du fichier dont le nom est vide : il est créé (ses
/// travailleurs et appareils sont importés, règle de l'import) sans écrire de valeur invalide.
pub const DENOMINATION_PAR_DEFAUT: &str = "Établissement importé (sans dénomination)";

// ────────────────────────────────────────────────────────────────────────────
// Validation des valeurs importées (mêmes règles que la fiche établissement)
// ────────────────────────────────────────────────────────────────────────────

fn non_vide(v: Option<&str>) -> Option<String> {
    v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

// Validateurs de la fiche (partagés avec etablissement_create / etablissement_update).
use crate::validators::{
    normaliser_code_postal as code_postal, normaliser_telephone as telephone, site_internet_valide as site_valide,
    texte_importe, STATUTS_JURIDIQUES,
};

/// Valeur importée normalisée avec les validateurs de la fiche ; `None` si absente ou invalide
/// (une valeur invalide n'est jamais proposée ni écrite ; pas de valeur dans la trace).
fn valeur_importee(c: &Champ, brute: Option<&str>) -> Option<String> {
    let v = non_vide(brute)?;
    let r = normaliser(c, v);
    if r.is_none() {
        eprintln!("[import] établissement : « {} » ignoré (valeur invalide)", c.libelle);
    }
    r
}

/// Forme enregistrée par la fiche (`None` si la valeur est invalide) : SIRET et code postal
/// sans espaces, téléphone français « 06 12 34 56 78 », e-mail en minuscules.
fn normaliser(c: &Champ, v: String) -> Option<String> {
    match c.format {
        Format::Texte => texte_importe(&v),
        Format::Statut => STATUTS_JURIDIQUES.contains(&v.as_str()).then_some(v),
        Format::Siret => crate::validators::validate_siret(&v).ok(),
        Format::Email => crate::validators::validate_email(&v).ok().map(|_| v.to_lowercase()),
        Format::CodePostal => code_postal(&v),
        Format::Telephone => telephone(&v),
        Format::Site => site_valide(&v).then_some(v),
        Format::Numero => (v.chars().count() <= NUMERO_ENREGISTREMENT_MAX).then_some(v),
        Format::Date => crate::validators::validate_date_field(c.libelle, &v).ok().map(|_| v),
    }
}

/// La valeur importée (normalisée) est-elle la valeur actuelle, à la forme près ? Une valeur
/// actuelle saisie avant la normalisation de la fiche (« 0123456789 », majuscules) n'est pas
/// un conflit.
fn meme_valeur(c: &Champ, actuelle: &str, importee: &str) -> bool {
    actuelle == importee || normaliser(c, actuelle.to_string()).as_deref() == Some(importee)
}

/// Groupe d'échéances du fichier validé en bloc (échéance IRSN par défaut, cohérence des
/// dates) : `(indice dans CHAMPS, valeur)` ; `None` s'il est vide ou incohérent.
fn groupe_importe(e: &serde_json::Value, g: Groupe) -> Option<Vec<(usize, Option<String>)>> {
    let t = |k: usize| -> Option<String> {
        let c = &CHAMPS[ECHEANCES[k]];
        if c.groupe == g { e[c.colonne].as_str().map(str::to_string) } else { None }
    };
    let v = valider_echeances(t(0), t(1), t(2), t(3))
        .map_err(|_| eprintln!("[import] échéances de l'établissement ignorées : valeur invalide"))
        .ok()?;
    let v = [v.numero_enregistrement, v.enregistrement_date_echeance, v.irsn_date_envoi, v.irsn_date_echeance];
    let groupe: Vec<(usize, Option<String>)> = ECHEANCES
        .into_iter()
        .zip(v)
        .filter(|(i, _)| CHAMPS[*i].groupe == g)
        .collect();
    groupe.iter().any(|(_, v)| v.is_some()).then_some(groupe)
}

// ────────────────────────────────────────────────────────────────────────────
// Comparaison et fusion
// ────────────────────────────────────────────────────────────────────────────

fn colonnes() -> String {
    CHAMPS.iter().map(|c| c.colonne).collect::<Vec<_>>().join(", ")
}

fn db_err() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL)
}

/// Valeurs actuelles (espaces retirés, vide → `None`) ; `None` si l'établissement n'existe pas.
fn valeurs_actuelles(conn: &rusqlite::Connection, id: i64) -> Result<Option<Valeurs>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        &format!("SELECT {} FROM etablissement WHERE id = ?1", colonnes()),
        [id],
        |r| {
            let mut v: Valeurs = Default::default();
            for (i, slot) in v.iter_mut().enumerate() {
                *slot = non_vide(r.get::<_, Option<String>>(i)?.as_deref());
            }
            Ok(v)
        },
    )
    .optional()
    .map_err(db_err())
}

fn groupe_vide(actuelles: &Valeurs, g: Groupe) -> bool {
    CHAMPS.iter().zip(actuelles).all(|(c, v)| c.groupe != g || v.is_none())
}

/// Ce que le fichier apporte à un établissement existant.
struct Apport {
    /// Champs repris sans question (vides sur ce poste) : `(indice, valeur)`.
    automatiques: Vec<(usize, Option<String>)>,
    /// Champs en conflit : `(indice, valeur importée)`.
    conflits: Vec<(usize, Option<String>)>,
}

fn apport(actuelles: &Valeurs, e: &serde_json::Value) -> Apport {
    let mut a = Apport { automatiques: Vec::new(), conflits: Vec::new() };
    for (i, c) in CHAMPS.iter().enumerate().filter(|(_, c)| c.groupe == Groupe::Identite) {
        let Some(v) = valeur_importee(c, e[c.colonne].as_str()) else { continue };
        // Nom par défaut d'un import précédent (fichier réexporté) : établissement sans nom,
        // jamais proposé à la place du nom de ce poste.
        if c.colonne == "denomination" && norme_texte(Some(&v)) == Some(DENOMINATION_PAR_DEFAUT.to_lowercase()) {
            continue;
        }
        match &actuelles[i] {
            None => a.automatiques.push((i, Some(v))),
            Some(actuelle) if !meme_valeur(c, actuelle, &v) => a.conflits.push((i, Some(v))),
            Some(_) => {}
        }
    }
    for g in GROUPES_ECHEANCES {
        let Some(groupe) = groupe_importe(e, g) else { continue };
        if groupe_vide(actuelles, g) {
            a.automatiques.extend(groupe);
        } else if groupe.iter().any(|(i, v)| *v != actuelles[*i]) {
            // Tout le groupe est remplacé en bloc : chaque valeur qui changerait est montrée,
            // y compris une valeur locale que le groupe importé effacerait.
            a.conflits.extend(groupe.into_iter().filter(|(i, v)| *v != actuelles[*i]));
        }
    }
    a
}

/// Valeurs à enregistrer pour un établissement existant.
fn fusionner(actuelles: &Valeurs, e: &serde_json::Value, champs_importes: &[String]) -> Valeurs {
    let a = apport(actuelles, e);
    let choisi = |i: usize| champs_importes.iter().any(|c| c == CHAMPS[i].colonne);
    // Un groupe d'échéances est choisi dès qu'un de ses champs l'est.
    let groupes_choisis: Vec<Groupe> = a
        .conflits
        .iter()
        .filter(|(i, _)| CHAMPS[*i].groupe != Groupe::Identite && choisi(*i))
        .map(|(i, _)| CHAMPS[*i].groupe)
        .collect();
    let mut v = actuelles.clone();
    for (i, val) in a.automatiques {
        v[i] = val;
    }
    for (i, val) in a.conflits {
        let g = CHAMPS[i].groupe;
        if (g == Groupe::Identite && choisi(i)) || groupes_choisis.contains(&g) {
            v[i] = val;
        }
    }
    v
}

/// Conflits de l'établissement `e` du fichier avec la base (`None` s'il est nouveau ou sans conflit).
fn conflit(conn: &rusqlite::Connection, e: &serde_json::Value, id: i64) -> Result<Option<ConflitEtablissement>, String> {
    let Some(actuelles) = valeurs_actuelles(conn, id)? else { return Ok(None) };
    let mut conflits = apport(&actuelles, e).conflits;
    conflits.sort_by_key(|(i, _)| *i);
    let champs: Vec<ChampConflit> = conflits
        .into_iter()
        .map(|(i, valeur_importee)| ChampConflit {
            champ: CHAMPS[i].colonne.to_string(),
            libelle: CHAMPS[i].libelle.to_string(),
            est_date: CHAMPS[i].format == Format::Date,
            groupe: CHAMPS[i].groupe.nom().map(str::to_string),
            // Dénomination de ce poste telle qu'affichée (`denomination_affichable`).
            valeur_actuelle: if i == 0 {
                actuelles[i].as_deref().map(crate::validators::denomination_affichable)
            } else {
                actuelles[i].clone()
            },
            valeur_importee,
        })
        .collect();
    Ok((!champs.is_empty()).then(|| ConflitEtablissement {
        etablissement_id: id,
        denomination: crate::validators::denomination_affichable(actuelles[0].as_deref().unwrap_or_default()),
        champs,
    }))
}

/// Ne garde que la première occurrence de chaque id (comme l'analyse : ce que l'utilisateur a
/// vu est ce qui est appliqué) ; les lignes sans id sont toutes gardées.
fn sans_doublons(etablissements: &[serde_json::Value]) -> Vec<&serde_json::Value> {
    let mut vus = std::collections::HashSet::new();
    etablissements
        .iter()
        .filter(|e| e["id"].as_i64().is_none_or(|id| vus.insert(id)))
        .collect()
}

/// Établissement de la base auquel correspond une ligne du fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cible {
    /// Établissement présent en base avant l'import : champs vides repris, conflits choisis.
    /// Une seule ligne du fichier par établissement de la base (la première).
    Existant(i64),
    /// Même établissement qu'une ligne précédente du fichier (déjà traité) : rattachement seul.
    Rattache(i64),
    /// Établissement à créer sous cet id.
    Nouveau(i64),
    /// Ligne refusée (dénomination absente, comme l'ancien `INSERT OR IGNORE` sur une colonne
    /// NOT NULL) : rien n'est créé, ses lignes liées sont refusées.
    Refuse,
    /// Aucun établissement de ce poste ne porte ce nom et l'utilisateur n'a pas encore choisi
    /// (fusion ou création, décision du 08/12/2026) : l'import est refusé, rien n'est écrit.
    ADecider,
}

fn norme_texte(v: Option<&str>) -> Option<String> {
    v.map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()).filter(|s| !s.is_empty())
}

/// Nom servant à l'appariement : une dénomination vide (fichier ou base) vaut
/// `DENOMINATION_PAR_DEFAUT`, le nom sous lequel l'import la crée ; réimporter le même fichier
/// retrouve donc l'établissement créé au lieu d'en ajouter un autre. Absente : `None`.
fn nom_appariement(v: Option<&str>) -> Option<String> {
    v.map(|d| norme_texte(Some(d)).unwrap_or_else(|| DENOMINATION_PAR_DEFAUT.to_lowercase()))
}

fn norme_siret(v: Option<&str>) -> Option<String> {
    v.map(|s| s.split_whitespace().collect::<String>()).filter(|s| !s.is_empty())
}

/// Choix de l'utilisateur pour un établissement du fichier qu'aucun établissement de ce poste ne
/// porte sous le même nom (décision utilisateur du 08/12/2026) : le fusionner dans un
/// établissement de ce poste (`fusionner_dans`), ou créer une nouvelle entreprise sous la
/// dénomination choisie (`denomination`). Exactement l'un des deux.
#[derive(Debug, Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rattachement {
    /// Rang de l'établissement dans le fichier (`EtablissementARattacher::ligne`).
    pub ligne: usize,
    #[serde(default)]
    pub fusionner_dans: Option<i64>,
    #[serde(default)]
    pub denomination: Option<String>,
}

/// Établissement du fichier sans correspondant par son nom : l'utilisateur choisit où le placer.
#[derive(Debug, Serialize, PartialEq, Eq, Clone)]
pub struct EtablissementARattacher {
    /// Rang dans le fichier (doublons d'id retirés), repris dans `Rattachement::ligne`.
    pub ligne: usize,
    /// Dénomination du fichier (`DENOMINATION_PAR_DEFAUT` si elle est vide ou absente).
    pub denomination: String,
    pub siret: Option<String>,
    /// Établissement de ce poste de même SIRET (sous un autre nom) : simple indication.
    pub meme_siret: Option<i64>,
    /// Établissement de ce poste de même nom mais d'un autre SIRET : simple indication.
    pub meme_nom: Option<i64>,
}

/// Établissement de ce poste, proposé dans « Fusionner dans ».
#[derive(Debug, Serialize, PartialEq, Eq, Clone)]
pub struct EtablissementPoste {
    pub id: i64,
    pub denomination: String,
}

/// Import confirmé sans le choix de l'utilisateur pour un établissement sans correspondant.
pub const RATTACHEMENT_REQUIS: &str = "Import interrompu, aucune donnée n'a été modifiée : choisissez, pour chaque établissement de la sauvegarde qui n'existe pas sur ce poste, s'il faut le fusionner dans un établissement existant ou créer une nouvelle entreprise.";
/// Choix reçus incohérents (établissement inconnu, choisi deux fois, ou ni fusion ni création).
pub const RATTACHEMENT_INVALIDE: &str = "Import interrompu, aucune donnée n'a été modifiée : les choix des établissements ne correspondent plus au fichier ou à ce poste. Relancez l'import.";

/// Dénomination d'un établissement du fichier montrée à l'étape « Fusionner dans » / « Créer » :
/// sans caractère interdit (`denomination_affichable`), bornée à `TEXTE_IMPORT_MAX` caractères
/// (fichier modifié), `DENOMINATION_PAR_DEFAUT` si elle est vide. Revue sécurité du lot T, cycle 2.
fn nom_fichier_affichable(denomination: Option<&str>) -> String {
    let d = crate::validators::denomination_affichable(denomination.unwrap_or_default());
    let d: String = d.trim().chars().take(crate::validators::TEXTE_IMPORT_MAX).collect();
    let d = d.trim();
    if d.is_empty() { DENOMINATION_PAR_DEFAUT.to_string() } else { d.to_string() }
}

/// Établissements de ce poste (id, dénomination), pour la liste « Fusionner dans ».
pub fn etablissements_poste(conn: &rusqlite::Connection) -> Result<Vec<EtablissementPoste>, String> {
    conn.prepare("SELECT id, denomination FROM etablissement ORDER BY denomination COLLATE NOCASE, id")
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok(EtablissementPoste {
                    id: r.get(0)?,
                    denomination: crate::validators::denomination_affichable(&r.get::<_, Option<String>>(1)?.unwrap_or_default()),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(db_err())
}

/// Apparie les établissements du fichier (première occurrence de chaque id) à la base, en
/// lecture seule. Décision utilisateur du 08/12/2026 : un établissement du fichier est celui de
/// la base de même dénomination (casse et blancs ignorés, SIRET non contradictoire ; une
/// dénomination vide vaut `DENOMINATION_PAR_DEFAUT`) ; jamais de fusion silencieuse entre deux
/// noms différents, même avec un seul établissement de chaque côté ou le même SIRET.
///
/// Sans correspondant : avec `rattachements` (import de l'application), c'est le choix de
/// l'utilisateur qui s'applique (fusion dans un établissement de ce poste, ou création sous la
/// dénomination choisie, unique, casse ignorée) ; sans choix pour cette ligne : `ADecider`
/// (l'import est refusé). Les choix sont validés : ligne inconnue ou déjà appariée par son nom,
/// ligne choisie deux fois, établissement inconnu, dénomination vide ou déjà prise, plus de
/// `MAX_ETABLISSEMENTS` : refus. Sans `rattachements` (tests) : ajouté sous son id s'il est
/// libre, sinon sous un nouvel id. Un établissement ajouté par une ligne précédente du fichier
/// (sous le nom du fichier) compte comme présent pour les lignes suivantes ; un établissement
/// créé sous un nom choisi n'est jamais retrouvé par une autre ligne.
pub fn apparier_etablissements<'a>(
    conn: &rusqlite::Connection,
    etablissements: &'a [serde_json::Value],
    rattachements: Option<&[Rattachement]>,
) -> Result<Vec<(&'a serde_json::Value, Cible)>, String> {
    Ok(apparier_detail(conn, etablissements, rattachements)?.0)
}

type Appariement<'a> = (Vec<(&'a serde_json::Value, Cible)>, Vec<EtablissementARattacher>);

/// `apparier_etablissements`, avec la liste des établissements du fichier sans correspondant
/// (remplie seulement avec `rattachements`).
pub fn apparier_detail<'a>(
    conn: &rusqlite::Connection,
    etablissements: &'a [serde_json::Value],
    rattachements: Option<&[Rattachement]>,
) -> Result<Appariement<'a>, String> {
    let fichier = sans_doublons(etablissements);
    // (id, dénomination, SIRET, présent en base avant l'import)
    let mut base: Vec<(i64, Option<String>, Option<String>, bool)> = conn
        .prepare("SELECT id, denomination, siret FROM etablissement")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)))?
                .collect::<rusqlite::Result<Vec<(i64, Option<String>, Option<String>)>>>()
        })
        .map_err(db_err())?
        .into_iter()
        .map(|(id, d, s)| (id, nom_appariement(d.as_deref()), norme_siret(s.as_deref()), true))
        .collect();
    let nombre_base = base.len();
    let mut prochain = base
        .iter()
        .map(|e| e.0)
        .chain(fichier.iter().filter_map(|e| e["id"].as_i64()))
        .fold(0, i64::max)
        + 1;
    // Choix de l'utilisateur par ligne : une ligne choisie deux fois est refusée.
    let mut par_ligne = std::collections::HashMap::new();
    for r in rattachements.unwrap_or(&[]) {
        if par_ligne.insert(r.ligne, r).is_some() {
            return Err(RATTACHEMENT_INVALIDE.to_string());
        }
    }
    let mut utilises = std::collections::HashSet::new();
    // Noms déjà pris (casse et blancs ignorés) : ceux de ce poste, puis ceux choisis.
    let mut noms_pris: std::collections::HashSet<String> = base.iter().filter_map(|b| b.1.clone()).collect();
    let mut crees = 0usize;
    let nom_par_defaut = Some(DENOMINATION_PAR_DEFAUT.to_lowercase());
    let mut fusionnes = std::collections::HashSet::new();
    // SIRET du fichier : un établissement de la base portant l'un d'eux revient à cette ligne,
    // jamais à une ligne sans nom et sans SIRET placée avant elle.
    let sirets_fichier: std::collections::HashSet<String> =
        fichier.iter().filter_map(|e| norme_siret(e["siret"].as_str())).collect();
    let mut resultat = Vec::with_capacity(fichier.len());
    let mut a_rattacher = Vec::new();
    for (k, e) in fichier.into_iter().enumerate() {
        let (denomination, siret) = (nom_appariement(e["denomination"].as_str()), norme_siret(e["siret"].as_str()));
        // Sans nom : dénomination vide, ou nom par défaut qu'un import précédent lui a donné
        // (fichier réexporté depuis un autre poste).
        let nom_vide = denomination == nom_par_defaut;
        let siret_contradictoire = |s: &Option<String>| siret.is_some() && s.is_some() && *s != siret;
        let correspondant = base.iter().find(|(id, d, s, existant)| {
            denomination.is_some()
                && *d == denomination
                && !siret_contradictoire(s)
                // Nom vide : seulement un établissement présent avant l'import et pas
                // encore apparié (deux établissements sans nom du fichier restent deux).
                // Un établissement de la base dont le SIRET est porté par une autre ligne du
                // fichier lui est réservé.
                && (!nom_vide
                    || (*existant
                        && !fusionnes.contains(id)
                        && !s.as_ref().is_some_and(|s| sirets_fichier.contains(s) && Some(s) != siret.as_ref())))
        });
        let cible = match correspondant {
            Some(&(id, _, _, true)) if fusionnes.insert(id) => Cible::Existant(id),
            Some(&(id, _, _, _)) => Cible::Rattache(id),
            None if rattachements.is_some() => {
                a_rattacher.push(EtablissementARattacher {
                    ligne: k,
                    denomination: nom_fichier_affichable(e["denomination"].as_str()),
                    siret: siret.clone(),
                    meme_siret: base.iter().find(|b| b.3 && siret.is_some() && b.2 == siret).map(|b| b.0),
                    meme_nom: base.iter().find(|b| b.3 && denomination.is_some() && b.1 == denomination).map(|b| b.0),
                });
                match par_ligne.get(&k) {
                    None => Cible::ADecider,
                    Some(r) => {
                        utilises.insert(k);
                        match (r.fusionner_dans, r.denomination.as_deref()) {
                            (Some(id), None) => {
                                if !base.iter().any(|b| b.0 == id && b.3) {
                                    return Err(RATTACHEMENT_INVALIDE.to_string());
                                }
                                if fusionnes.insert(id) {
                                    Cible::Existant(id)
                                } else {
                                    Cible::Rattache(id)
                                }
                            }
                            (None, Some(nom)) => {
                                let Some(norme) = norme_texte(Some(nom)) else {
                                    return Err(RATTACHEMENT_INVALIDE.to_string());
                                };
                                // Revue sécurité du lot T : comme une dénomination saisie sur la
                                // fiche (longueur bornée, aucun caractère interdit).
                                let nom = crate::validators::valider_denomination(nom)
                                    .map_err(|e| format!("Import interrompu, aucune donnée n'a été modifiée. {e}"))?;
                                let nom = nom.as_str();
                                if !noms_pris.insert(norme) {
                                    return Err(format!(
                                        "Import interrompu, aucune donnée n'a été modifiée : un autre établissement s'appelle déjà « {} ». Choisissez une dénomination différente (ex. ajoutez la ville).",
                                        nom.trim()
                                    ));
                                }
                                crees += 1;
                                if nombre_base + crees > crate::commands::export_import::MAX_ETABLISSEMENTS {
                                    return Err(crate::commands::export_import::TROP_D_ETABLISSEMENTS_APRES_IMPORT.to_string());
                                }
                                let id = match e["id"].as_i64() {
                                    Some(id) if !base.iter().any(|b| b.0 == id) => id,
                                    _ => {
                                        prochain += 1;
                                        prochain - 1
                                    }
                                };
                                // Nom choisi : jamais retrouvé par une autre ligne du fichier.
                                base.push((id, None, siret, false));
                                Cible::Nouveau(id)
                            }
                            _ => return Err(RATTACHEMENT_INVALIDE.to_string()),
                        }
                    }
                }
            }
            // Dénomination absente : refusé. Vide : créé sous `DENOMINATION_PAR_DEFAUT`.
            None if e["denomination"].as_str().is_none() => Cible::Refuse,
            None => {
                let id = match e["id"].as_i64() {
                    Some(id) if !base.iter().any(|b| b.0 == id) => id,
                    _ => {
                        prochain += 1;
                        prochain - 1
                    }
                };
                // Créé sans nom : jamais retrouvé par son nom par une ligne suivante du fichier.
                base.push((id, if nom_vide { None } else { denomination }, siret, false));
                Cible::Nouveau(id)
            }
        };
        resultat.push((e, cible));
    }
    // Choix pour une ligne inconnue ou déjà appariée par son nom : refus.
    if par_ligne.keys().any(|k| !utilises.contains(k)) {
        return Err(RATTACHEMENT_INVALIDE.to_string());
    }
    Ok((resultat, a_rattacher))
}

/// Appariement tel que vu à l'analyse, une entrée par ligne retenue du fichier (dans l'ordre) :
/// `existant:<id>:<valeurs actuelles>:<valeurs du fichier>` (établissement de la base complété
/// par cette ligne, avec ses valeurs et celles de la ligne : tout changement depuis l'analyse,
/// ou un autre fichier, est détecté), `rattache:<id>` (établissement
/// de la base déjà complété par une ligne précédente), `rattache-ligne:<k>` (créé par la ligne
/// `k` du fichier), `nouveau` (créé) ou `refuse`. Lecture seule.
fn signature_appariement(conn: &rusqlite::Connection, appariement: &[(&serde_json::Value, Cible)]) -> Result<Vec<String>, String> {
    let mut crees = std::collections::HashMap::new();
    let mut signature = Vec::with_capacity(appariement.len());
    for (k, (e, cible)) in appariement.iter().enumerate() {
        signature.push(match *cible {
            Cible::Existant(id) => {
                let valeurs = serde_json::to_string(&valeurs_actuelles(conn, id)?).unwrap_or_default();
                // Valeurs du fichier : un autre fichier (même appariement) est refusé à la confirmation.
                let importees: Vec<Option<&str>> = CHAMPS.iter().map(|c| e[c.colonne].as_str()).collect();
                let importees = serde_json::to_string(&importees).unwrap_or_default();
                format!("existant:{id}:{valeurs}:{importees}")
            }
            Cible::Rattache(id) => match crees.get(&id) {
                Some(ligne) => format!("rattache-ligne:{ligne}"),
                None => format!("rattache:{id}"),
            },
            Cible::Nouveau(id) => {
                crees.insert(id, k);
                "nouveau".to_string()
            }
            Cible::Refuse => "refuse".to_string(),
            Cible::ADecider => "a-decider".to_string(),
        });
    }
    Ok(signature)
}

/// Appariement des établissements du fichier à la base (lecture seule), pour `AnalyseImport`.
pub fn appariement_vu(
    conn: &rusqlite::Connection,
    etablissements: &[serde_json::Value],
    rattachements: Option<&[Rattachement]>,
) -> Result<Vec<String>, String> {
    signature_appariement(conn, &apparier_etablissements(conn, etablissements, rattachements)?)
}

/// Liste les conflits de tous les établissements du fichier (lecture seule).
pub fn analyser_etablissements(
    conn: &rusqlite::Connection,
    etablissements: &[serde_json::Value],
    rattachements: Option<&[Rattachement]>,
) -> Result<Vec<ConflitEtablissement>, String> {
    let mut conflits = Vec::new();
    for (e, cible) in apparier_etablissements(conn, etablissements, rattachements)? {
        let Cible::Existant(id) = cible else { continue };
        if let Some(c) = conflit(conn, e, id)? {
            conflits.push(c);
        }
    }
    Ok(conflits)
}

// ────────────────────────────────────────────────────────────────────────────
// Application (dans la transaction d'import)
// ────────────────────────────────────────────────────────────────────────────

/// Écrit les seuls champs modifiés ; renvoie leur nombre.
fn mettre_a_jour(tx: &rusqlite::Connection, id: i64, actuelles: &Valeurs, v: &Valeurs) -> Result<usize, String> {
    let modifies: Vec<usize> = (0..CHAMPS.len()).filter(|&i| v[i] != actuelles[i]).collect();
    if modifies.is_empty() {
        return Ok(0);
    }
    let set = modifies
        .iter()
        .enumerate()
        .map(|(k, &i)| format!("{} = ?{}", CHAMPS[i].colonne, k + 1))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "UPDATE etablissement SET {set}, updated_at = datetime('now') WHERE id = ?{}",
        modifies.len() + 1
    );
    let mut params: Vec<&dyn rusqlite::ToSql> = modifies.iter().map(|&i| &v[i] as &dyn rusqlite::ToSql).collect();
    params.push(&id);
    tx.execute(&sql, params.as_slice()).map_err(db_err())?;
    Ok(modifies.len())
}

/// Établissement absent de la base : créé sous `id` avec les valeurs valides du fichier (une
/// valeur invalide est laissée vide ; dénomination vide : `DENOMINATION_PAR_DEFAUT`). Chaque
/// groupe d'échéances est repris s'il est cohérent. Aucun document : le chemin du K-bis de
/// l'autre poste n'est pas repris (les documents ne sont pas exportés).
fn creer(tx: &rusqlite::Connection, e: &serde_json::Value, id: i64, denomination: Option<&str>) -> Result<usize, String> {
    let mut v: Valeurs = Default::default();
    for (i, c) in CHAMPS.iter().enumerate().filter(|(_, c)| c.groupe == Groupe::Identite) {
        v[i] = valeur_importee(c, e[c.colonne].as_str());
    }
    for g in GROUPES_ECHEANCES {
        for (i, val) in groupe_importe(e, g).unwrap_or_default() {
            v[i] = val;
        }
    }
    // Dénomination choisie par l'utilisateur (« Créer une nouvelle entreprise »).
    if let Some(d) = denomination {
        v[0] = Some(d.trim().to_string());
    }
    if v[0].is_none() {
        v[0] = Some(DENOMINATION_PAR_DEFAUT.to_string());
    }
    let marques = (2..=CHAMPS.len() + 1).map(|k| format!("?{k}")).collect::<Vec<_>>().join(", ");
    let sql = format!("INSERT OR IGNORE INTO etablissement (id, {}) VALUES (?1, {marques})", colonnes());
    let mut params: Vec<&dyn rusqlite::ToSql> = vec![&id];
    params.extend(v.iter().map(|x| x as &dyn rusqlite::ToSql));
    tx.execute(&sql, params.as_slice()).map_err(db_err())
}

/// Résultat de l'import des établissements.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BilanEtablissements {
    pub ajoutes: usize,
    pub champs_modifies: usize,
    /// Établissement du fichier (id) → établissement de la base (id). Un établissement refusé
    /// n'y figure pas.
    pub correspondances: std::collections::HashMap<i64, i64>,
}

/// Importe les établissements (à appeler dans la transaction d'import) : création des
/// absents ; pour les existants, reprise des champs vides et des seuls conflits choisis
/// (`choix`, par id de la base, tels que listés par `analyser_etablissements`).
pub fn importer_etablissements(
    tx: &rusqlite::Connection,
    etablissements: &[serde_json::Value],
    choix: &[ChoixEtablissement],
    appariement_analyse: Option<&[String]>,
    rattachements: Option<&[Rattachement]>,
) -> Result<BilanEtablissements, String> {
    let mut bilan = BilanEtablissements::default();
    let appariement = apparier_etablissements(tx, etablissements, rattachements)?;
    // Établissement sans correspondant que l'utilisateur n'a pas placé : refus avant toute écriture.
    if appariement.iter().any(|(_, c)| *c == Cible::ADecider) {
        return Err(RATTACHEMENT_REQUIS.to_string());
    }
    // Appariement différent de celui de l'analyse (établissement renommé, ajouté, supprimé ou
    // modifié depuis) : une ligne vue comme nouvelle serait fusionnée, ou rattachée ailleurs,
    // sans que l'utilisateur l'ait vu, ou l'inverse. Refus avant toute écriture.
    let signature = appariement_analyse.map(|_| signature_appariement(tx, &appariement)).transpose()?;
    if appariement_analyse.is_some_and(|vu| Some(vu) != signature.as_deref()) {
        return Err(ETABLISSEMENT_MODIFIE.to_string());
    }
    // Différences vues pour un établissement que le fichier ne désigne plus comme existant
    // (SIRET ou nom modifié, établissement supprimé ou ajouté depuis l'analyse) : refus avant
    // toute écriture, les choix de l'utilisateur ne s'appliqueraient plus.
    let existants: std::collections::HashSet<i64> =
        appariement.iter().filter_map(|(_, c)| if let Cible::Existant(id) = c { Some(*id) } else { None }).collect();
    if choix.iter().any(|c| c.conflits_vus.is_some() && !existants.contains(&c.etablissement_id)) {
        return Err(ETABLISSEMENT_MODIFIE.to_string());
    }
    // Valeur importée choisie sans les différences vues : rien ne prouve que l'utilisateur les
    // a vues (appel hors de l'étape des conflits). Refus avant toute écriture.
    if choix
        .iter()
        .any(|c| c.conflits_vus.is_none() && !c.champs_importes.is_empty() && existants.contains(&c.etablissement_id))
    {
        return Err(ETABLISSEMENT_MODIFIE.to_string());
    }
    // Établissements que l'import n'a pas pu créer : les lignes qui s'y rattachent sont refusées.
    let mut non_crees = std::collections::HashSet::new();
    for (k, (e, cible)) in appariement.into_iter().enumerate() {
        let id_base = match cible {
            Cible::Refuse | Cible::ADecider => continue,
            Cible::Rattache(id) if non_crees.contains(&id) => continue,
            Cible::Rattache(id) => id,
            Cible::Nouveau(id) => {
                let nom = rattachements.and_then(|r| r.iter().find(|r| r.ligne == k)).and_then(|r| r.denomination.as_deref());
                let n = creer(tx, e, id, nom)?;
                if n == 0 {
                    non_crees.insert(id);
                    continue;
                }
                bilan.ajoutes += n;
                id
            }
            Cible::Existant(id) => {
                let Some(actuelles) = valeurs_actuelles(tx, id)? else { continue };
                let choix_etab = choix.iter().find(|c| c.etablissement_id == id);
                if let Some(vus) = choix_etab.and_then(|c| c.conflits_vus.as_ref()) {
                    let actuels: Vec<ChampVu> = conflit(tx, e, id)?
                        .map(|c| c.champs)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|c| ChampVu { champ: c.champ, valeur_actuelle: c.valeur_actuelle, valeur_importee: c.valeur_importee })
                        .collect();
                    if actuels != *vus {
                        return Err(ETABLISSEMENT_MODIFIE.to_string());
                    }
                }
                let champs_importes: &[String] = choix_etab.map(|c| c.champs_importes.as_slice()).unwrap_or(&[]);
                let v = fusionner(&actuelles, e, champs_importes);
                bilan.champs_modifies += mettre_a_jour(tx, id, &actuelles, &v)?;
                id
            }
        };
        if let Some(id_fichier) = e["id"].as_i64() {
            bilan.correspondances.insert(id_fichier, id_base);
        }
    }
    Ok(bilan)
}

// ────────────────────────────────────────────────────────────────────────────
// Commande
// ────────────────────────────────────────────────────────────────────────────

/// Première étape de l'import : déchiffre le fichier et liste les conflits avec les
/// établissements existants. N'écrit rien.
#[tauri::command]
pub async fn data_import_analyser(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
    // Sauvegarde transmise par la fenêtre (`data_import_fichier_debut`), jamais un chemin.
    fichier: String,
    code: String,
    // Choix de l'utilisateur pour les établissements sans correspondant (deuxième analyse) ;
    // absent : première analyse, les établissements à placer sont listés.
    rattachements: Option<Vec<Rattachement>>,
) -> Result<AnalyseImport, String> {
    auth_totp::ensure_authenticated(&session)?;
    let dossier = crate::commands::document::dossier_application(&app_handle)?;
    // Base ouverte avant de lire le fichier (déchiffrement, décompression) ; verrou de la base
    // rendu pendant la lecture (Argon2id, flux entier authentifié), repris pour l'analyse. Les
    // documents sont vérifiés puis oubliés : rien n'est écrit.
    drop(state.get()?);
    let (mut payload, _) = lire_sauvegarde_hors_verrou(app_handle, dossier, fichier, zeroize::Zeroizing::new(code), false).await?;
    payload.rattachements = Some(rattachements.unwrap_or_default());
    let conn = reprendre_base_apres_lecture(&state, &session)?;
    // Mêmes bornes que l'import : un fichier qui serait refusé l'est dès l'analyse.
    verifier_bornes(&payload)?;
    crate::commands::import_maintenance::verifier_bornes(&payload)?;
    let jour = crate::commands::controle_qualite::aujourd_hui();
    let rattachements = payload.rattachements.as_deref();
    let (appariement, etablissements_a_rattacher) = apparier_detail(&conn, &payload.etablissements, rattachements)?;
    Ok(AnalyseImport {
        rattachements_requis: appariement.iter().any(|(_, c)| *c == Cible::ADecider),
        etablissements_a_rattacher,
        etablissements_poste: etablissements_poste(&conn)?,
        conflits_etablissement: analyser_etablissements(&conn, &payload.etablissements, rattachements)?,
        appariement_etablissements: appariement_vu(&conn, &payload.etablissements, rattachements)?,
        conflits_delais: crate::commands::import_delais::analyser(&conn, &payload)?,
        conflits_evaluations: crate::commands::evaluation::analyser(&conn, &payload, &jour)?,
        conflits_formations: crate::commands::formation::analyser(&conn, &payload, &jour)?,
        conflits_maintenances: crate::commands::import_maintenance::analyser(&conn, &payload, &jour)?,
        jour_analyse: jour,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SIRET_A: &str = "73282932000074";
    const SIRET_B: &str = "44332108900007";

    fn db_vide() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn
    }

    /// Établissement n°1 existant : « Clinique Locale », SIRET A, sans ville ni échéances.
    fn db_avec_etab() -> rusqlite::Connection {
        let conn = db_vide();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, siret, kbis_chemin) VALUES (1, 'Clinique Locale', ?1, 'documents/kbis.pdf')",
            [SIRET_A],
        )
        .unwrap();
        conn
    }

    /// Décision du 08/12/2026 : l'utilisateur choisit « Fusionner dans » l'établissement n°1 pour
    /// la première ligne du fichier, dont le nom diffère de celui de ce poste.
    fn dans_1() -> Vec<Rattachement> {
        vec![Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: None }]
    }

    fn importer(conn: &mut rusqlite::Connection, etabs: &[serde_json::Value], choix: &[ChoixEtablissement]) -> Result<BilanEtablissements, String> {
        importer_r(conn, etabs, choix, None)
    }

    fn importer_r(
        conn: &mut rusqlite::Connection,
        etabs: &[serde_json::Value],
        choix: &[ChoixEtablissement],
        r: Option<&[Rattachement]>,
    ) -> Result<BilanEtablissements, String> {
        // Comme l'étape des conflits : les différences affichées accompagnent les choix.
        let analyse = analyser_etablissements(conn, etabs, r).unwrap();
        let existants: Vec<i64> = apparier_etablissements(conn, etabs, r)
            .unwrap()
            .into_iter()
            .filter_map(|(_, c)| if let Cible::Existant(id) = c { Some(id) } else { None })
            .collect();
        let choix: Vec<ChoixEtablissement> = choix
            .iter()
            .cloned()
            .map(|mut c| {
                if c.conflits_vus.is_none() && existants.contains(&c.etablissement_id) {
                    c.conflits_vus = Some(
                        analyse.iter().find(|a| a.etablissement_id == c.etablissement_id).map(vus_de).unwrap_or_default(),
                    );
                }
                c
            })
            .collect();
        let tx = conn.transaction().unwrap();
        let bilan = importer_etablissements(&tx, etabs, &choix, None, r)?;
        tx.commit().unwrap();
        Ok(bilan)
    }

    fn vus_de(c: &ConflitEtablissement) -> Vec<ChampVu> {
        c.champs
            .iter()
            .map(|ch| ChampVu { champ: ch.champ.clone(), valeur_actuelle: ch.valeur_actuelle.clone(), valeur_importee: ch.valeur_importee.clone() })
            .collect()
    }

    fn choix(champs: &[&str]) -> Vec<ChoixEtablissement> {
        vec![ChoixEtablissement { etablissement_id: 1, champs_importes: champs.iter().map(|c| c.to_string()).collect(), ..Default::default() }]
    }

    fn texte(conn: &rusqlite::Connection, colonne: &str) -> Option<String> {
        conn.query_row(&format!("SELECT {colonne} FROM etablissement WHERE id = 1"), [], |r| r.get(0)).unwrap()
    }

    type Echeances = (Option<String>, Option<String>, Option<String>, Option<String>);

    fn echeances_etab(conn: &rusqlite::Connection, id: i64) -> Echeances {
        conn.query_row(
            "SELECT numero_enregistrement, enregistrement_date_echeance, irsn_date_envoi, irsn_date_echeance \
             FROM etablissement WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    }

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    fn noms_conflits(conn: &rusqlite::Connection, etabs: &[serde_json::Value]) -> Vec<String> {
        noms_conflits_r(conn, etabs, None)
    }

    fn noms_conflits_r(conn: &rusqlite::Connection, etabs: &[serde_json::Value], r: Option<&[Rattachement]>) -> Vec<String> {
        let c = analyser_etablissements(conn, etabs, r).unwrap();
        c.first().map(|c| c.champs.iter().map(|ch| ch.champ.clone()).collect()).unwrap_or_default()
    }

    fn etab_export_complet() -> serde_json::Value {
        json!({
            "id": 1, "denomination": "Clinique",
            "numero_enregistrement": "CODEP-LYO-2024-012345",
            "enregistrement_date_echeance": "2029-03-31",
            "irsn_date_envoi": "2026-01-15",
            "irsn_date_echeance": "2027-01-15",
        })
    }

    // ── Analyse ──────────────────────────────────────────────────────────────

    #[test]
    fn analyser_etablissement_nouveau_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 2, "denomination": "Autre"}), json!({"denomination": "Sans id"})];
        assert!(analyser_etablissements(&conn, &etabs, None).unwrap().is_empty());
    }

    #[test]
    fn analyser_valeurs_identiques_aux_espaces_pres_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "  Clinique Locale ", "siret": "732 829 320 00074"})];
        assert!(analyser_etablissements(&conn, &etabs, None).unwrap().is_empty());
    }

    #[test]
    fn analyser_champ_vide_sur_ce_poste_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Locale", "ville": "Lyon"})];
        assert!(analyser_etablissements(&conn, &etabs, None).unwrap().is_empty());
    }

    #[test]
    fn analyser_valeurs_differentes_liste_actuelle_et_importee() {
        let conn = db_avec_etab();
        conn.execute("UPDATE etablissement SET adresse = '1 rue A' WHERE id = 1", []).unwrap();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "siret": SIRET_A, "adresse": "2 rue B"})];
        let conflits = analyser_etablissements(&conn, &etabs, Some(&dans_1())).unwrap();
        assert_eq!(
            conflits,
            vec![ConflitEtablissement {
                etablissement_id: 1,
                denomination: "Clinique Locale".into(),
                champs: vec![
                    ChampConflit {
                        champ: "denomination".into(),
                        libelle: "Dénomination".into(),
                        est_date: false,
                        groupe: None,
                        valeur_actuelle: s("Clinique Locale"),
                        valeur_importee: s("Clinique Importée"),
                    },
                    ChampConflit {
                        champ: "adresse".into(),
                        libelle: "Adresse".into(),
                        est_date: false,
                        groupe: None,
                        valeur_actuelle: s("1 rue A"),
                        valeur_importee: s("2 rue B"),
                    },
                ],
            }]
        );
    }

    #[test]
    fn analyser_siret_importe_invalide_non_propose() {
        let conn = db_avec_etab();
        assert!(noms_conflits(&conn, &[json!({"id": 1, "siret": "12345678900000"})]).is_empty());
    }

    #[test]
    fn analyser_email_importe_invalide_non_propose() {
        let conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination, email) VALUES (1, 'C', 'a@b.fr')", []).unwrap();
        assert!(noms_conflits(&conn, &[json!({"id": 1, "email": "pas un email"})]).is_empty());
    }

    #[test]
    fn analyser_date_importee_invalide_non_proposee() {
        let conn = db_vide();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, numero_enregistrement, enregistrement_date_echeance) VALUES (1, 'C', 'N-1', '2029-03-31')",
            [],
        )
        .unwrap();
        assert!(noms_conflits(&conn, &[json!({"id": 1, "enregistrement_date_echeance": "2029-02-30"})]).is_empty());
    }

    #[test]
    fn analyser_numero_de_100_caracteres_propose() {
        let conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination, numero_enregistrement) VALUES (1, 'C', 'N-1')", []).unwrap();
        let etabs = [json!({"id": 1, "numero_enregistrement": "é".repeat(100)})];
        assert_eq!(noms_conflits_r(&conn, &etabs, Some(&dans_1())), vec!["numero_enregistrement"]);
    }

    #[test]
    fn analyser_numero_de_101_caracteres_non_propose() {
        let conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination, numero_enregistrement) VALUES (1, 'C', 'N-1')", []).unwrap();
        let etabs = [json!({"id": 1, "numero_enregistrement": "A".repeat(101)})];
        assert!(noms_conflits(&conn, &etabs).is_empty());
    }

    #[test]
    fn analyser_groupe_echeances_partiel_champ_vide_liste_en_conflit() {
        let conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination, numero_enregistrement) VALUES (1, 'C', 'N-1')", []).unwrap();
        let etabs = [json!({"id": 1, "numero_enregistrement": "N-1", "enregistrement_date_echeance": "2029-03-31"})];
        let champs = &analyser_etablissements(&conn, &etabs, Some(&dans_1())).unwrap()[0].champs;
        assert_eq!(
            champs,
            &vec![ChampConflit {
                champ: "enregistrement_date_echeance".into(),
                libelle: "Date d'échéance du numéro d'enregistrement".into(),
                est_date: true,
                groupe: s("enregistrement"),
                valeur_actuelle: None,
                valeur_importee: s("2029-03-31"),
            }]
        );
    }

    #[test]
    fn analyser_id_en_double_un_seul_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "X"}), json!({"id": 1, "denomination": "Y"})];
        assert_eq!(analyser_etablissements(&conn, &etabs, Some(&dans_1())).unwrap().len(), 1);
    }

    #[test]
    fn telephone_formats_de_la_fiche() {
        assert!(telephone("04 72 12 34 56").is_some());
        assert!(telephone("0033 4 72 12 34 56").is_some());
        assert!(telephone("+1 202 555 0100").is_some());
        assert_eq!(telephone("04 72 12 34"), None);
        assert_eq!(telephone("04-72-12-34-5a"), None);
    }

    #[test]
    fn site_valide_formats_de_la_fiche() {
        assert!(site_valide("www.clinique.fr"));
        assert!(site_valide("HTTP://clinique.com/contact"));
        assert!(!site_valide("clinique"));
        assert!(!site_valide("www.clinique.f"));
        assert!(!site_valide("https://.fr"));
    }

    // ── Application ──────────────────────────────────────────────────────────

    #[test]
    fn importer_sans_choix_garde_les_conflits_et_complete_les_vides() {
        let mut conn = db_avec_etab();
        conn.execute("UPDATE etablissement SET adresse = '1 rue A' WHERE id = 1", []).unwrap();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "adresse": "2 rue B", "ville": "Lyon"})];
        let bilan = importer_r(&mut conn, &etabs, &[], Some(&dans_1())).unwrap();
        assert_eq!((bilan.ajoutes, bilan.champs_modifies), (0, 1));
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "adresse"), s("1 rue A"));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
    }

    #[test]
    fn importer_champ_choisi_seul_ce_champ_remplace() {
        let mut conn = db_avec_etab();
        conn.execute("UPDATE etablissement SET adresse = '1 rue A' WHERE id = 1", []).unwrap();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "adresse": "2 rue B"})];
        let bilan = importer_r(&mut conn, &etabs, &choix(&["denomination"]), Some(&dans_1())).unwrap();
        assert_eq!(bilan.champs_modifies, 1);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Importée"));
        assert_eq!(texte(&conn, "adresse"), s("1 rue A"));
    }

    #[test]
    fn importer_champ_inconnu_dans_les_choix_ignore() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Locale"})];
        let bilan = importer(&mut conn, &etabs, &choix(&["kbis_chemin", "id; DROP TABLE etablissement"])).unwrap();
        assert_eq!(bilan.champs_modifies, 0);
        assert_eq!(texte(&conn, "kbis_chemin"), s("documents/kbis.pdf"));
    }

    #[test]
    fn importer_groupes_echeances_vides_repris_en_bloc() {
        let mut conn = db_avec_etab();
        importer_r(&mut conn, &[etab_export_complet()], &[], Some(&dans_1())).unwrap();
        assert_eq!(
            echeances_etab(&conn, 1),
            (s("CODEP-LYO-2024-012345"), s("2029-03-31"), s("2026-01-15"), s("2027-01-15"))
        );
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"), "conflit sans choix : valeur actuelle gardée");
    }

    #[test]
    fn importer_irsn_sans_echeance_sur_groupe_vide_envoi_plus_un_an() {
        let mut conn = db_avec_etab();
        importer_r(&mut conn, &[json!({"id": 1, "irsn_date_envoi": "2024-02-29"})], &[], Some(&dans_1())).unwrap();
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2024-02-29"), s("2025-02-28")));
    }

    #[test]
    fn importer_groupes_partiels_pas_de_melange_sans_choix() {
        let mut conn = db_vide();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination, numero_enregistrement, irsn_date_echeance)
             VALUES (1, 'Existant', 'LOCAL-1', '2026-12-01');",
        )
        .unwrap();
        importer(&mut conn, &[etab_export_complet()], &[]).unwrap();
        assert_eq!(echeances_etab(&conn, 1), (s("LOCAL-1"), None, None, s("2026-12-01")));
    }

    #[test]
    fn importer_choix_envoi_irsn_seul_groupe_entier_avec_echeance_par_defaut() {
        let mut conn = db_vide();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination, irsn_date_envoi, irsn_date_echeance)
             VALUES (1, 'Existant', '2025-01-10', '2026-01-10');",
        )
        .unwrap();
        let etabs = [json!({"id": 1, "ville": "Lyon", "irsn_date_envoi": "2026-06-01"})];
        importer_r(&mut conn, &etabs, &choix(&["irsn_date_envoi"]), Some(&dans_1())).unwrap();
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2026-06-01"), s("2027-06-01")));
    }

    #[test]
    fn analyser_envoi_irsn_seul_liste_aussi_l_echeance_par_defaut() {
        let conn = db_vide();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, irsn_date_envoi, irsn_date_echeance) VALUES (1, 'C', '2025-01-10', '2026-01-10')",
            [],
        )
        .unwrap();
        let etabs = [json!({"id": 1, "irsn_date_envoi": "2026-06-01"})];
        assert_eq!(noms_conflits_r(&conn, &etabs, Some(&dans_1())), vec!["irsn_date_envoi", "irsn_date_echeance"]);
    }

    #[test]
    fn analyser_groupe_importe_sans_echeance_liste_l_effacement() {
        let conn = db_vide();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, numero_enregistrement, enregistrement_date_echeance) VALUES (1, 'C', 'N-1', '2027-01-01')",
            [],
        )
        .unwrap();
        let champs = &analyser_etablissements(&conn, &[json!({"id": 1, "numero_enregistrement": "N-2"})], Some(&dans_1())).unwrap()[0].champs;
        assert_eq!(champs[1].champ, "enregistrement_date_echeance");
        assert_eq!(champs[1].valeur_importee, None);
    }

    #[test]
    fn importer_choix_numero_seul_reprend_aussi_son_echeance() {
        let mut conn = db_vide();
        conn.execute(
            "INSERT INTO etablissement (id, denomination, numero_enregistrement, enregistrement_date_echeance) VALUES (1, 'C', 'N-1', '2027-01-01')",
            [],
        )
        .unwrap();
        let etabs = [json!({"id": 1, "numero_enregistrement": "N-2", "enregistrement_date_echeance": "2029-03-31"})];
        importer_r(&mut conn, &etabs, &choix(&["numero_enregistrement"]), Some(&dans_1())).unwrap();
        assert_eq!(echeances_etab(&conn, 1), (s("N-2"), s("2029-03-31"), None, None));
    }

    #[test]
    fn importer_groupe_local_incoherent_non_choisi_intact_et_import_reussi() {
        // Donnée locale ancienne que la fiche refuserait : l'import ne la revalide pas.
        let mut conn = db_vide();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination, irsn_date_envoi, irsn_date_echeance)
             VALUES (1, 'C', '2026-05-01', '2026-04-01');",
        )
        .unwrap();
        let etabs = [json!({"id": 1, "denomination": "X", "ville": "Lyon", "irsn_date_envoi": "2026-06-01"})];
        importer_r(&mut conn, &etabs, &[], Some(&dans_1())).unwrap();
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2026-05-01"), s("2026-04-01")));
    }

    #[test]
    fn importer_envoi_local_sans_echeance_non_normalise() {
        let mut conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination, irsn_date_envoi) VALUES (1, 'C', '2025-01-10')", []).unwrap();
        let bilan = importer(&mut conn, &[json!({"id": 1, "denomination": "C"})], &[]).unwrap();
        assert_eq!(bilan.champs_modifies, 0);
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2025-01-10"), None));
    }

    #[test]
    fn importer_champs_vides_valeurs_invalides_non_reprises() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "code_postal": "ABCDE", "telephone": "pas un numéro", "site_internet": "site sans point"})];
        let bilan = importer(&mut conn, &etabs, &[]).unwrap();
        assert_eq!(bilan.champs_modifies, 0);
        assert_eq!(texte(&conn, "code_postal"), None);
    }

    #[test]
    fn importer_champs_vides_valeurs_valides_normalisees() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "code_postal": "69 003", "telephone": "+33 4 72 12 34 56", "site_internet": "https://www.a.fr/x"})];
        importer_r(&mut conn, &etabs, &[], Some(&dans_1())).unwrap();
        assert_eq!(texte(&conn, "code_postal"), s("69003"));
        assert_eq!(texte(&conn, "telephone"), s("04 72 12 34 56"), "normalisé comme la fiche");
        assert_eq!(texte(&conn, "site_internet"), s("https://www.a.fr/x"));
    }

    #[test]
    fn importer_id_en_double_seule_la_premiere_ligne_appliquee() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "X"}), json!({"id": 1, "denomination": "Y"})];
        importer_r(&mut conn, &etabs, &choix(&["denomination"]), Some(&dans_1())).unwrap();
        assert_eq!(texte(&conn, "denomination"), s("X"));
    }

    #[test]
    fn importer_nouveau_siret_avec_espaces_normalise() {
        let mut conn = db_vide();
        let etabs = [json!({"id": 1, "denomination": "C", "siret": "732 829 320 00074", "email": "pas un email"})];
        assert_eq!(importer(&mut conn, &etabs, &[]).unwrap().ajoutes, 1);
        assert_eq!(texte(&conn, "siret"), s(SIRET_A));
        assert_eq!(texte(&conn, "email"), None);
    }

    #[test]
    fn importer_nouveau_denomination_vide_cree_sous_nom_par_defaut() {
        let mut conn = db_vide();

        let bilan = importer(&mut conn, &[json!({"id": 1, "denomination": "  "})], &[]).unwrap();

        assert_eq!(bilan.ajoutes, 1);
        assert_eq!(bilan.correspondances, std::collections::HashMap::from([(1, 1)]));
        assert_eq!(texte(&conn, "denomination"), s(DENOMINATION_PAR_DEFAUT));
    }

    #[test]
    fn importer_nouveau_denomination_absente_refuse() {
        let mut conn = db_vide();

        let bilan = importer(&mut conn, &[json!({"id": 1, "ville": "Lyon"})], &[]).unwrap();

        assert_eq!(bilan.ajoutes, 0);
        assert!(bilan.correspondances.is_empty());
    }

    #[test]
    fn importer_documents_joints_inchanges() {
        let mut conn = db_avec_etab();
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) \
             VALUES ('etablissement', 1, 'kbis', 'kbis.pdf', 'documents/kbis.pdf')",
            [],
        )
        .unwrap();
        let etabs = [json!({"id": 1, "denomination": "X", "kbis_chemin": "/ailleurs/kbis.pdf"})];
        importer(&mut conn, &etabs, &choix(&["denomination"])).unwrap();
        assert_eq!(texte(&conn, "kbis_chemin"), s("documents/kbis.pdf"));
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM document", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn importer_ancien_export_sans_echeances_rien_a_modifier() {
        let mut conn = db_avec_etab();
        let bilan = importer(&mut conn, &[json!({"id": 1, "denomination": "Clinique Locale"})], &[]).unwrap();
        assert_eq!(bilan.champs_modifies, 0);
        assert_eq!(echeances_etab(&conn, 1), (None, None, None, None));
    }

    // ── Établissement absent de la base (repris des tests du lot D) ──────────

    #[test]
    fn importer_nouveau_avec_echeances_cree() {
        let mut conn = db_vide();
        assert_eq!(importer(&mut conn, &[etab_export_complet()], &[]).unwrap().ajoutes, 1);
        assert_eq!(
            echeances_etab(&conn, 1),
            (s("CODEP-LYO-2024-012345"), s("2029-03-31"), s("2026-01-15"), s("2027-01-15"))
        );
    }

    #[test]
    fn importer_nouveau_sans_id_echeances_sur_la_ligne_creee() {
        let mut conn = db_vide();
        let etab = json!({"denomination": "C", "numero_enregistrement": "N-1", "irsn_date_envoi": "2026-01-15"});
        assert_eq!(importer(&mut conn, &[etab], &[]).unwrap().ajoutes, 1);
        let id = conn.last_insert_rowid();
        assert_eq!(echeances_etab(&conn, id), (s("N-1"), None, s("2026-01-15"), s("2027-01-15")));
    }

    #[test]
    fn importer_nouveau_ne_modifie_pas_un_autre_etablissement() {
        // Deux établissements en base : la ligne sans correspondant (dénomination, SIRET) est
        // créée, aucun établissement existant n'est complété.
        let mut conn = db_vide();
        conn.execute_batch("INSERT INTO etablissement (id, denomination) VALUES (2, 'Autre'), (3, 'Troisième')").unwrap();
        let bilan = importer(&mut conn, &[json!({"denomination": "D", "irsn_date_envoi": "2026-01-15"})], &[]).unwrap();
        assert_eq!(bilan.ajoutes, 1);
        assert_eq!(echeances_etab(&conn, 2), (None, None, None, None));
        assert_eq!(echeances_etab(&conn, 3), (None, None, None, None));
    }

    #[test]
    fn importer_nouveau_irsn_incoherent_ignore_numero_conserve() {
        let mut conn = db_vide();
        let n = importer(&mut conn, &[json!({
            "id": 1, "denomination": "C",
            "numero_enregistrement": "N-1", "enregistrement_date_echeance": "2029-03-31",
            "irsn_date_envoi": "2026-05-01", "irsn_date_echeance": "2026-04-01",
        })], &[]).unwrap();
        assert_eq!(n.ajoutes, 1);
        assert_eq!(echeances_etab(&conn, 1), (s("N-1"), s("2029-03-31"), None, None));
    }

    #[test]
    fn importer_nouveau_numero_invalide_ignore_irsn_conserve() {
        let mut conn = db_vide();
        importer(&mut conn, &[json!({
            "id": 1, "denomination": "C",
            "numero_enregistrement": "A".repeat(101), "enregistrement_date_echeance": "2029-03-31",
            "irsn_date_envoi": "2026-01-15", "irsn_date_echeance": "2027-01-15",
        })], &[]).unwrap();
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2026-01-15"), s("2027-01-15")));
    }

    // ── Merge lot A : appariement commun à l'analyse et à l'import ───────────

    fn deux_etabs_en_base() -> rusqlite::Connection {
        let conn = db_avec_etab();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Cabinet Voisin')", []).unwrap();
        conn
    }

    #[test]
    fn apparier_un_de_chaque_cote_siret_contradictoire_nouveau_sous_nouvel_id() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Locale", "siret": SIRET_B, "ville": "Lyon"})];

        assert!(analyser_etablissements(&conn, &etabs, None).unwrap().is_empty());
        let bilan = importer(&mut conn, &etabs, &choix(&["ville"])).unwrap();

        assert_eq!((bilan.ajoutes, bilan.champs_modifies), (1, 0));
        assert_eq!(bilan.correspondances, std::collections::HashMap::from([(1, 2)]));
        assert_eq!(texte(&conn, "siret"), s(SIRET_A));
        assert_eq!(texte(&conn, "ville"), None);
    }

    #[test]
    fn importer_id_fichier_different_meme_siret_conflits_sur_id_base() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 7, "denomination": "Clinique Renommée", "siret": SIRET_A})];

        let conflits = analyser_etablissements(&conn, &etabs, Some(&dans_1())).unwrap();
        let bilan = importer_r(&mut conn, &etabs, &choix(&["denomination"]), Some(&dans_1())).unwrap();

        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].etablissement_id, 1);
        assert_eq!(bilan.correspondances, std::collections::HashMap::from([(7, 1)]));
        assert_eq!(texte(&conn, "denomination"), s("Clinique Renommée"));
    }

    #[test]
    fn importer_deux_lignes_meme_etablissement_seconde_rattachee_sans_fusion() {
        let mut conn = deux_etabs_en_base();
        let etabs = [
            json!({"id": 7, "denomination": "Clinique Locale", "siret": SIRET_A, "ville": "Lyon"}),
            json!({"id": 8, "denomination": "clinique  locale", "ville": "Paris", "adresse": "1 rue A"}),
        ];

        let conflits = analyser_etablissements(&conn, &etabs, None).unwrap();
        let bilan = importer(&mut conn, &etabs, &[]).unwrap();

        assert!(conflits.is_empty());
        assert_eq!(bilan.correspondances, std::collections::HashMap::from([(7, 1), (8, 1)]));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
        assert_eq!(texte(&conn, "adresse"), None, "seconde ligne : rattachement seul");
    }

    #[test]
    fn importer_ligne_sans_denomination_refusee_sans_correspondance() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 9, "ville": "Lyon"})];

        let bilan = importer(&mut conn, &etabs, &[]).unwrap();

        assert_eq!(bilan.ajoutes, 0);
        assert!(bilan.correspondances.is_empty());
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn importer_ligne_apres_creation_rattachee_a_la_ligne_creee() {
        let mut conn = db_vide();
        let etabs = [
            json!({"id": 3, "denomination": "Nouvelle", "siret": SIRET_B}),
            json!({"id": 4, "denomination": "NOUVELLE", "siret": SIRET_B}),
        ];

        let bilan = importer(&mut conn, &etabs, &[]).unwrap();

        assert_eq!(bilan.ajoutes, 1);
        assert_eq!(bilan.correspondances, std::collections::HashMap::from([(3, 3), (4, 3)]));
    }

    // ── Revue data-integrity cycle 2 ─────────────────────────────────────────

    fn choix_vus(champs: &[&str], vus: Vec<ChampVu>) -> Vec<ChoixEtablissement> {
        vec![ChoixEtablissement {
            etablissement_id: 1,
            champs_importes: champs.iter().map(|c| c.to_string()).collect(),
            conflits_vus: Some(vus),
        }]
    }

    fn vu(champ: &str, actuelle: &str, importee: &str) -> ChampVu {
        ChampVu { champ: champ.into(), valeur_actuelle: s(actuelle), valeur_importee: s(importee) }
    }

    #[test]
    fn importer_conflits_vus_differents_refuse_sans_ecrire() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "ville": "Lyon"})];
        let vus = vec![vu("denomination", "Clinique Ancienne", "Clinique Importée")];

        let resultat = importer(&mut conn, &etabs, &choix_vus(&["denomination"], vus));

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "ville"), None);
    }

    #[test]
    fn importer_conflits_vus_identiques_choix_applique() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée"})];
        let vus = vec![vu("denomination", "Clinique Locale", "Clinique Importée")];

        let bilan = importer_r(&mut conn, &etabs, &choix_vus(&["denomination"], vus), Some(&dans_1())).unwrap();

        assert_eq!(bilan.champs_modifies, 1);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Importée"));
    }

    #[test]
    fn importer_statut_hors_liste_non_repris() {
        let mut conn = db_avec_etab();

        importer(&mut conn, &[json!({"id": 1, "statut_juridique": "SNC"})], &[]).unwrap();

        assert_eq!(texte(&conn, "statut_juridique"), None);
    }

    #[test]
    fn importer_statut_de_la_liste_complete() {
        let mut conn = db_avec_etab();

        importer_r(&mut conn, &[json!({"id": 1, "statut_juridique": "SARL"})], &[], Some(&dans_1())).unwrap();

        assert_eq!(texte(&conn, "statut_juridique"), s("SARL"));
    }

    #[test]
    fn analyser_telephone_meme_numero_autre_forme_aucun_conflit() {
        let conn = db_avec_etab();
        conn.execute("UPDATE etablissement SET telephone = '0123456789', email = 'A@B.FR' WHERE id = 1", []).unwrap();

        let conflits = noms_conflits(&conn, &[json!({"id": 1, "telephone": "01 23 45 67 89", "email": "a@b.fr"})]);

        assert!(conflits.is_empty());
    }

    #[test]
    fn importer_email_vide_complete_en_minuscules() {
        let mut conn = db_avec_etab();

        importer_r(&mut conn, &[json!({"id": 1, "email": "Contact@Clinique.FR"})], &[], Some(&dans_1())).unwrap();

        assert_eq!(texte(&conn, "email"), s("contact@clinique.fr"));
    }

    #[test]
    fn importer_nouveau_kbis_chemin_non_repris() {
        let mut conn = db_vide();

        importer(&mut conn, &[json!({"id": 1, "denomination": "C", "kbis_chemin": "documents/kbis-autre-poste.pdf"})], &[]).unwrap();

        assert_eq!(texte(&conn, "kbis_chemin"), None);
    }

    // ── Revue data-integrity cycle 3 ─────────────────────────────────────────

    fn nb_etabs(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn importer_denomination_vide_reimport_aucun_doublon() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 2, "denomination": ""})];

        let premier = importer(&mut conn, &etabs, &[]).unwrap();
        let second = importer(&mut conn, &etabs, &[]).unwrap();

        assert_eq!(premier.ajoutes, 1);
        assert_eq!(second.ajoutes, 0);
        assert_eq!(second.correspondances, premier.correspondances);
        assert_eq!(nb_etabs(&conn), 3);
    }

    #[test]
    fn apparier_nom_vide_en_base_nom_par_defaut_dans_le_fichier_existant() {
        let conn = deux_etabs_en_base();
        conn.execute("UPDATE etablissement SET denomination = '' WHERE id = 2", []).unwrap();
        let etabs = [json!({"id": 5, "denomination": DENOMINATION_PAR_DEFAUT})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Existant(2));
    }

    #[test]
    fn importer_conflits_vus_etablissement_plus_apparie_refuse_sans_ecrire() {
        let mut conn = deux_etabs_en_base();
        conn.execute("UPDATE etablissement SET ville = 'Paris' WHERE id = 2", []).unwrap();
        let etabs = [json!({"id": 5, "denomination": "Cabinet Voisin", "siret": SIRET_B, "ville": "Lyon"})];
        assert_eq!(analyser_etablissements(&conn, &etabs, None).unwrap()[0].etablissement_id, 2);
        // Modifié dans une autre fenêtre après l'analyse : le SIRET contredit désormais le fichier.
        conn.execute("UPDATE etablissement SET siret = '11111111111111' WHERE id = 2", []).unwrap();
        let choix = [ChoixEtablissement {
            etablissement_id: 2,
            champs_importes: vec!["ville".into()],
            conflits_vus: Some(vec![vu("ville", "Paris", "Lyon")]),
        }];

        let resultat = importer(&mut conn, &etabs, &choix);

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        assert_eq!(nb_etabs(&conn), 2);
        let ville: Option<String> = conn.query_row("SELECT ville FROM etablissement WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(ville, s("Paris"));
    }

    #[test]
    fn importer_choix_sans_conflits_vus_id_non_apparie_importe() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 5, "denomination": "Nouvelle", "siret": SIRET_B})];
        let choix = [ChoixEtablissement { etablissement_id: 2, champs_importes: vec!["ville".into()], conflits_vus: None }];

        let bilan = importer(&mut conn, &etabs, &choix).unwrap();

        assert_eq!(bilan.ajoutes, 1);
    }

    #[test]
    fn statuts_juridiques_identiques_a_la_liste_du_formulaire() {
        let ts = include_str!("../../../src/modules/etablissement/validation.ts");
        let debut = ts.find("export const STATUTS_JURIDIQUES = [").expect("liste TS introuvable");
        let bloc = &ts[debut..debut + ts[debut..].find("];").unwrap()];
        let liste_ts: Vec<&str> = bloc.split('\'').skip(1).step_by(2).collect();

        assert_eq!(liste_ts, STATUTS_JURIDIQUES);
    }

    // ── Revue data-integrity cycle 4 ─────────────────────────────────────────

    #[test]
    fn apparier_deux_lignes_nom_vide_sans_siret_deux_etablissements_crees() {
        let conn = deux_etabs_en_base();
        let etabs = [json!({"id": 5, "denomination": ""}), json!({"id": 6, "denomination": " "})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Nouveau(5));
        assert_eq!(appariement[1].1, Cible::Nouveau(6));
    }

    #[test]
    fn apparier_nom_vide_avec_siret_puis_nom_vide_sans_siret_pas_fusionnes() {
        let conn = deux_etabs_en_base();
        let etabs = [json!({"id": 5, "denomination": "", "siret": SIRET_B}), json!({"id": 6, "denomination": ""})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Nouveau(5));
        assert_eq!(appariement[1].1, Cible::Nouveau(6));
    }

    #[test]
    fn importer_deux_noms_vides_reimport_aucun_doublon_ni_fusion() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 5, "denomination": ""}), json!({"id": 6, "denomination": ""})];
        importer(&mut conn, &etabs, &[]).unwrap();

        let second = importer(&mut conn, &etabs, &[]).unwrap();

        assert_eq!(second.ajoutes, 0);
        assert_eq!(second.correspondances.get(&5), Some(&5));
        assert_eq!(second.correspondances.get(&6), Some(&6));
        assert_eq!(nb_etabs(&conn), 4);
    }

    #[test]
    fn importer_appariement_change_nouveau_devenu_existant_refuse_sans_ecrire() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 7, "denomination": "Cabinet Nouveau", "ville": "Lyon"})];
        let vu = appariement_vu(&conn, &etabs, None).unwrap();
        assert_eq!(vu, vec!["nouveau".to_string()]);
        // Renommé dans une autre fenêtre après l'analyse : la ligne serait fusionnée sans avoir été vue.
        conn.execute("UPDATE etablissement SET denomination = 'Cabinet Nouveau' WHERE id = 2", []).unwrap();

        let tx = conn.transaction().unwrap();
        let resultat = importer_etablissements(&tx, &etabs, &[], Some(&vu), None);
        drop(tx);

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        assert_eq!(nb_etabs(&conn), 2);
        let ville: Option<String> = conn.query_row("SELECT ville FROM etablissement WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(ville, None);
    }

    #[test]
    fn importer_appariement_identique_a_l_analyse_importe() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 2, "denomination": "Cabinet Voisin", "ville": "Lyon"}), json!({"id": 7, "denomination": "Autre"})];
        let vu = appariement_vu(&conn, &etabs, None).unwrap();
        assert!(vu[0].starts_with("existant:2:"));
        assert_eq!(vu[1], "nouveau");

        let tx = conn.transaction().unwrap();
        let bilan = importer_etablissements(&tx, &etabs, &[], Some(&vu), None).unwrap();
        tx.commit().unwrap();

        assert_eq!(bilan.ajoutes, 1);
        assert_eq!(bilan.champs_modifies, 1);
    }

    #[test]
    fn etablissement_modifie_identique_au_message_du_front() {
        let ts = include_str!("../../../src/modules/dashboard/dataTransfer.ts");
        let prefixe = "export const ETABLISSEMENT_MODIFIE = \"";
        let debut = ts.find(prefixe).expect("constante TS introuvable") + prefixe.len();
        let fin = debut + ts[debut..].find("\";").unwrap();

        assert_eq!(&ts[debut..fin], ETABLISSEMENT_MODIFIE);
    }

    // ── Revue data-integrity cycle 5 ─────────────────────────────────────────

    #[test]
    fn apparier_deux_lignes_nom_par_defaut_sans_siret_deux_nouveaux() {
        let conn = deux_etabs_en_base();
        let etabs = [
            json!({"id": 5, "denomination": DENOMINATION_PAR_DEFAUT}),
            json!({"id": 6, "denomination": DENOMINATION_PAR_DEFAUT}),
        ];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Nouveau(5));
        assert_eq!(appariement[1].1, Cible::Nouveau(6));
    }

    #[test]
    fn apparier_nom_vide_puis_nom_par_defaut_pas_fusionnes() {
        let conn = deux_etabs_en_base();
        let etabs = [json!({"id": 5, "denomination": ""}), json!({"id": 6, "denomination": DENOMINATION_PAR_DEFAUT})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Nouveau(5));
        assert_eq!(appariement[1].1, Cible::Nouveau(6));
    }

    #[test]
    fn apparier_nom_par_defaut_etablissement_par_defaut_en_base_existant() {
        let conn = deux_etabs_en_base();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (3, ?1)", [DENOMINATION_PAR_DEFAUT]).unwrap();
        let etabs = [json!({"id": 9, "denomination": DENOMINATION_PAR_DEFAUT})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Existant(3));
    }

    #[test]
    fn importer_rattache_devenu_existant_refuse_sans_ecrire() {
        let mut conn = deux_etabs_en_base();
        let etabs = [
            json!({"id": 7, "denomination": "Nouveau Cabinet", "siret": SIRET_B}),
            json!({"id": 8, "denomination": "Nouveau Cabinet", "ville": "Lyon"}),
        ];
        let vu = appariement_vu(&conn, &etabs, None).unwrap();
        assert_eq!(vu, vec!["nouveau".to_string(), "rattache-ligne:0".to_string()]);
        // Ajouté après l'analyse, même nom, SIRET contredisant la 1re ligne seule : la 1re ligne
        // reste « nouveau », seule la 2e serait fusionnée avec cet établissement sans avoir été vue.
        conn.execute("INSERT INTO etablissement (id, denomination, siret) VALUES (3, 'Nouveau Cabinet', ?1)", [SIRET_A]).unwrap();
        assert_eq!(appariement_vu(&conn, &etabs, None).unwrap()[0], "nouveau");

        let tx = conn.transaction().unwrap();
        let resultat = importer_etablissements(&tx, &etabs, &[], Some(&vu), None);
        drop(tx);

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        assert_eq!(nb_etabs(&conn), 3);
        let ville: Option<String> = conn.query_row("SELECT ville FROM etablissement WHERE id = 3", [], |r| r.get(0)).unwrap();
        assert_eq!(ville, None);
    }

    #[test]
    fn importer_existant_sans_conflit_modifie_depuis_analyse_refuse() {
        let mut conn = deux_etabs_en_base();
        let etabs = [json!({"id": 2, "denomination": "Cabinet Voisin", "telephone": "0612345678"})];
        let vu = appariement_vu(&conn, &etabs, None).unwrap();
        conn.execute("UPDATE etablissement SET ville = 'Lyon' WHERE id = 2", []).unwrap();

        let tx = conn.transaction().unwrap();
        let resultat = importer_etablissements(&tx, &etabs, &[], Some(&vu), None);
        drop(tx);

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        let telephone: Option<String> = conn.query_row("SELECT telephone FROM etablissement WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(telephone, None);
    }

    // Revue data-integrity 6

    #[test]
    fn apparier_ligne_sans_nom_sans_siret_avant_ligne_siret_base_reservee_a_la_ligne_siret() {
        let conn = deux_etabs_en_base();
        conn.execute("INSERT INTO etablissement (id, denomination, siret) VALUES (3, ?1, ?2)", [DENOMINATION_PAR_DEFAUT, SIRET_B]).unwrap();
        let etabs = [json!({"id": 5, "denomination": ""}), json!({"id": 6, "denomination": "", "siret": SIRET_B})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Nouveau(5));
        assert_eq!(appariement[1].1, Cible::Existant(3));
    }

    #[test]
    fn apparier_ligne_sans_nom_sans_siret_siret_de_la_base_absent_du_fichier_existant() {
        let conn = deux_etabs_en_base();
        conn.execute("INSERT INTO etablissement (id, denomination, siret) VALUES (3, ?1, ?2)", [DENOMINATION_PAR_DEFAUT, SIRET_B]).unwrap();
        let etabs = [json!({"id": 5, "denomination": ""}), json!({"id": 6, "denomination": "Autre"})];

        let appariement = apparier_etablissements(&conn, &etabs, None).unwrap();

        assert_eq!(appariement[0].1, Cible::Existant(3));
    }

    #[test]
    fn analyser_denomination_importee_nom_par_defaut_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 4, "denomination": "  établissement IMPORTÉ  (sans dénomination) "})];

        assert!(analyser_etablissements(&conn, &etabs, None).unwrap().is_empty());
    }

    #[test]
    fn importer_denomination_importee_nom_par_defaut_choisie_nom_local_conserve() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 4, "denomination": DENOMINATION_PAR_DEFAUT, "ville": "Lyon"})];

        importer_r(&mut conn, &etabs, &choix(&["denomination"]), Some(&dans_1())).unwrap();

        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
    }

    #[test]
    fn appariement_vu_rattache_a_une_ligne_creee_signature_rattache_ligne() {
        let conn = deux_etabs_en_base();
        let etabs = [
            json!({"id": 7, "denomination": "Nouveau Cabinet", "siret": SIRET_B}),
            json!({"id": 8, "denomination": "nouveau  cabinet", "siret": SIRET_B}),
        ];

        // Décision du 08/12/2026 : rattachée à la ligne créée par son nom (même SIRET ne suffit plus).
        let vu = appariement_vu(&conn, &etabs, None).unwrap();

        assert_eq!(vu, vec!["nouveau".to_string(), "rattache-ligne:0".to_string()]);
    }

    #[test]
    fn appariement_vu_denomination_absente_refuse() {
        let conn = deux_etabs_en_base();
        let etabs = [json!({"id": 7, "ville": "Lyon"})];

        let vu = appariement_vu(&conn, &etabs, None).unwrap();

        assert_eq!(vu, vec!["refuse".to_string()]);
    }

    // ── Revue sécurité 2 ─────────────────────────────────────────────────────

    #[test]
    fn importer_autre_fichier_meme_appariement_refuse_sans_ecrire() {
        let conn = db_avec_etab();
        let fichier_a = [json!({"id": 1, "denomination": "Clinique Locale", "ville": "Lyon"})];
        let fichier_b = [json!({"id": 1, "denomination": "Clinique Locale", "ville": "Nice"})];
        let vu = appariement_vu(&conn, &fichier_a, None).unwrap();
        let mut conn = conn;
        let tx = conn.transaction().unwrap();

        let resultat = importer_etablissements(&tx, &fichier_b, &[], Some(&vu), None);

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        drop(tx);
        assert_eq!(texte(&conn, "ville"), None);
    }

    #[test]
    fn importer_choix_sans_conflits_vus_etablissement_apparie_refuse_sans_ecrire() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée"})];
        let choix = [ChoixEtablissement { etablissement_id: 1, champs_importes: vec!["denomination".into()], conflits_vus: None }];
        let tx = conn.transaction().unwrap();

        let resultat = importer_etablissements(&tx, &etabs, &choix, None, Some(&dans_1()));

        assert_eq!(resultat.unwrap_err(), ETABLISSEMENT_MODIFIE);
        drop(tx);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
    }

    #[test]
    fn importer_choix_vide_sans_conflits_vus_importe() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "ville": "Lyon"})];
        let choix = [ChoixEtablissement { etablissement_id: 1, champs_importes: vec![], conflits_vus: None }];
        let tx = conn.transaction().unwrap();

        importer_etablissements(&tx, &etabs, &choix, None, Some(&dans_1())).unwrap();
        tx.commit().unwrap();

        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
    }

    #[test]
    fn importer_texte_de_501_caracteres_non_repris() {
        let mut conn = db_avec_etab();

        importer(&mut conn, &[json!({"id": 1, "ville": "a".repeat(501)})], &[]).unwrap();

        assert_eq!(texte(&conn, "ville"), None);
    }

    #[test]
    fn importer_texte_de_500_caracteres_repris() {
        let mut conn = db_avec_etab();

        importer_r(&mut conn, &[json!({"id": 1, "ville": "a".repeat(500)})], &[], Some(&dans_1())).unwrap();

        assert_eq!(texte(&conn, "ville"), Some("a".repeat(500)));
    }

    #[test]
    fn importer_texte_avec_caractere_de_controle_non_repris() {
        let mut conn = db_avec_etab();

        importer(&mut conn, &[json!({"id": 1, "adresse": "12 rue\u{0007}de Paris"})], &[]).unwrap();

        assert_eq!(texte(&conn, "adresse"), None);
    }

    // ── Décision utilisateur du 08/12/2026 : rattachement des établissements sans correspondant ──

    fn fusion(ligne: usize, id: i64) -> Rattachement {
        Rattachement { ligne, fusionner_dans: Some(id), denomination: None }
    }

    fn creation(ligne: usize, nom: &str) -> Rattachement {
        Rattachement { ligne, fusionner_dans: None, denomination: Some(nom.to_string()) }
    }

    fn nombre_etabs(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn rattachement_meme_nom_casse_et_espaces_ignores_fusion_sans_question() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 7, "denomination": "  CLINIQUE   locale "})];
        let (appariement, a_rattacher) = apparier_detail(&conn, &etabs, Some(&[])).unwrap();
        assert_eq!(appariement[0].1, Cible::Existant(1));
        assert!(a_rattacher.is_empty());
    }

    #[test]
    fn rattachement_un_seul_de_chaque_cote_noms_differents_demande_a_l_utilisateur() {
        // Cas signalé par la revue data-1 : plus aucune fusion silencieuse entre deux noms.
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre Société", "siret": SIRET_A})];
        let (appariement, a_rattacher) = apparier_detail(&conn, &etabs, Some(&[])).unwrap();
        assert_eq!(appariement[0].1, Cible::ADecider);
        assert_eq!(
            a_rattacher,
            vec![EtablissementARattacher {
                ligne: 0,
                denomination: "Autre Société".into(),
                siret: s(SIRET_A),
                meme_siret: Some(1),
                meme_nom: None,
            }]
        );
    }

    #[test]
    fn rattachement_meme_nom_siret_contradictoire_demande_avec_indication() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Locale", "siret": SIRET_B})];
        let (appariement, a_rattacher) = apparier_detail(&conn, &etabs, Some(&[])).unwrap();
        assert_eq!(appariement[0].1, Cible::ADecider);
        assert_eq!((a_rattacher[0].meme_siret, a_rattacher[0].meme_nom), (None, Some(1)));
    }

    #[test]
    fn rattachement_sans_choix_import_refuse_rien_n_est_ecrit() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre Société", "ville": "Lyon"})];
        let err = importer_r(&mut conn, &etabs, &[], Some(&[])).unwrap_err();
        assert_eq!(err, RATTACHEMENT_REQUIS);
        assert_eq!(nombre_etabs(&conn), 1);
        assert_eq!(texte(&conn, "ville"), None);
    }

    #[test]
    fn rattachement_analyse_n_ecrit_rien() {
        // « Annuler l'import » après l'analyse : la base est inchangée (lecture seule).
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre Société", "ville": "Lyon"})];
        for r in [vec![], vec![fusion(0, 1)], vec![creation(0, "Autre Société")]] {
            apparier_detail(&conn, &etabs, Some(&r)).unwrap();
            analyser_etablissements(&conn, &etabs, Some(&r)).unwrap();
            appariement_vu(&conn, &etabs, Some(&r)).unwrap();
        }
        assert_eq!(nombre_etabs(&conn), 1);
        assert_eq!(texte(&conn, "ville"), None);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
    }

    #[test]
    fn rattachement_fusion_choisie_nom_en_conflit_valeur_actuelle_gardee() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 9, "denomination": "Autre Société", "ville": "Lyon"})];
        let r = [fusion(0, 1)];
        assert_eq!(noms_conflits_r(&conn, &etabs, Some(&r)), vec!["denomination"]);
        let bilan = importer_r(&mut conn, &etabs, &[], Some(&r)).unwrap();
        assert_eq!(bilan.ajoutes, 0);
        assert_eq!(bilan.correspondances.get(&9), Some(&1));
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
    }

    #[test]
    fn rattachement_creation_sous_le_nom_choisi() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre Société", "ville": "Lyon"})];
        let bilan = importer_r(&mut conn, &etabs, &[], Some(&[creation(0, "  Autre Société (Lyon) ")])).unwrap();
        assert_eq!(bilan.ajoutes, 1);
        let nouveau = *bilan.correspondances.get(&1).unwrap();
        assert_ne!(nouveau, 1, "jamais fusionné dans l'établissement n°1");
        let (nom, ville): (String, String) = conn
            .query_row("SELECT denomination, ville FROM etablissement WHERE id = ?1", [nouveau], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((nom.as_str(), ville.as_str()), ("Autre Société (Lyon)", "Lyon"));
        assert_eq!(texte(&conn, "ville"), None, "établissement n°1 intact");
    }

    #[test]
    fn rattachement_creation_nom_pris_casse_ignoree_refusee() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre Société"})];
        let err = apparier_etablissements(&conn, &etabs, Some(&[creation(0, "clinique  LOCALE")])).unwrap_err();
        assert!(err.contains("s'appelle déjà"), "{err}");
        // Deux créations sous le même nom.
        let etabs = [json!({"id": 1, "denomination": "A"}), json!({"id": 2, "denomination": "B"})];
        let err = apparier_etablissements(&conn, &etabs, Some(&[creation(0, "Nouvelle"), creation(1, "NOUVELLE")])).unwrap_err();
        assert!(err.contains("s'appelle déjà"), "{err}");
    }

    #[test]
    fn rattachement_choix_invalides_refuses() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre"}), json!({"id": 2, "denomination": "Clinique Locale"})];
        let cas: Vec<Vec<Rattachement>> = vec![
            // Établissement inconnu.
            vec![fusion(0, 42)],
            // Ligne choisie deux fois.
            vec![fusion(0, 1), creation(0, "X")],
            // Ligne appariée par son nom (pas de choix à faire).
            vec![fusion(0, 1), fusion(1, 1)],
            // Ligne absente du fichier.
            vec![fusion(0, 1), fusion(5, 1)],
            // Ni fusion ni création, ou les deux.
            vec![Rattachement { ligne: 0, fusionner_dans: None, denomination: None }],
            vec![Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: Some("X".into()) }],
            // Dénomination vide.
            vec![creation(0, "   ")],
        ];
        for r in cas {
            assert_eq!(apparier_etablissements(&conn, &etabs, Some(&r)).unwrap_err(), RATTACHEMENT_INVALIDE, "{r:?}");
        }
        // Fusion dans un établissement créé par une ligne précédente du fichier : inconnu de ce poste.
        let etabs = [json!({"id": 5, "denomination": "A"}), json!({"id": 6, "denomination": "B"})];
        let r = [creation(0, "A"), fusion(1, 5)];
        assert_eq!(apparier_etablissements(&conn, &etabs, Some(&r)).unwrap_err(), RATTACHEMENT_INVALIDE);
    }

    #[test]
    fn rattachement_creation_nom_avec_caractere_interdit_ou_trop_long_refuse_sans_ecrire() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre"})];
        for nom in ["Clinique\u{202E}kraP".to_string(), "Cli\nnique".to_string(), "x".repeat(crate::validators::TEXTE_IMPORT_MAX + 1)] {
            let r = [creation(0, &nom)];
            let e = apparier_etablissements(&conn, &etabs, Some(&r)).unwrap_err();
            assert!(e.starts_with("Import interrompu, aucune donnée n'a été modifiée"), "{e}");
            assert!(!e.contains(&nom), "nom refusé jamais recopié : {e}");
            assert!(importer_etablissements(&conn, &etabs, &[], None, Some(&r)).is_err());
            assert_eq!(nombre_etabs(&conn), 1);
        }
        // Espaces autour retirés à la création.
        let r = [creation(0, "  Cabinet Nord  ")];
        importer_r(&mut conn, &etabs, &[], Some(&r)).unwrap();
        let nom: String = conn.query_row("SELECT denomination FROM etablissement WHERE id <> 1", [], |r| r.get(0)).unwrap();
        assert_eq!(nom, "Cabinet Nord");
    }

    #[test]
    fn noms_affiches_a_l_import_sans_caractere_interdit_ni_longueur_excessive() {
        let conn = db_avec_etab();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Cabinet \u{202E}droN')", []).unwrap();
        let etabs = [
            json!({"id": 5, "denomination": "Clinique\u{202E}kraP\nB"}),
            json!({"id": 6, "denomination": "x".repeat(2000)}),
            json!({"id": 7, "denomination": "\u{202E}\u{2066}"}),
        ];
        let (_, a_rattacher) = apparier_detail(&conn, &etabs, Some(&[])).unwrap();
        let noms: Vec<&str> = a_rattacher.iter().map(|a| a.denomination.as_str()).collect();
        assert_eq!(noms[0], "CliniquekraP B");
        assert_eq!(noms[1].chars().count(), crate::validators::TEXTE_IMPORT_MAX);
        assert_eq!(noms[2], DENOMINATION_PAR_DEFAUT);
        let poste = etablissements_poste(&conn).unwrap();
        assert!(poste.iter().any(|e| e.denomination == "Cabinet droN"), "{poste:?}");
    }

    #[test]
    fn rattachement_deux_lignes_fusionnees_dans_le_meme_etablissement_volontairement() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "A"}), json!({"id": 2, "denomination": "B"})];
        let r = [fusion(0, 1), fusion(1, 1)];
        let appariement = apparier_etablissements(&conn, &etabs, Some(&r)).unwrap();
        assert_eq!(appariement.iter().map(|a| a.1).collect::<Vec<_>>(), [Cible::Existant(1), Cible::Rattache(1)]);
        let bilan = importer_r(&mut conn, &etabs, &[], Some(&r)).unwrap();
        assert_eq!((bilan.correspondances.get(&1), bilan.correspondances.get(&2)), (Some(&1), Some(&1)));
        assert_eq!(nombre_etabs(&conn), 1);
    }

    #[test]
    fn rattachement_creation_au_dela_de_la_limite_refusee() {
        let conn = db_vide();
        for i in 1..=crate::commands::export_import::MAX_ETABLISSEMENTS as i64 {
            conn.execute("INSERT INTO etablissement (id, denomination) VALUES (?1, ?2)", rusqlite::params![i, format!("E{i}")]).unwrap();
        }
        let etabs = [json!({"id": 1, "denomination": "Nouveau"})];
        let err = apparier_etablissements(&conn, &etabs, Some(&[creation(0, "Nouveau")])).unwrap_err();
        assert_eq!(err, crate::commands::export_import::TROP_D_ETABLISSEMENTS_APRES_IMPORT);
        // Fusion : aucun établissement ajouté, accepté.
        assert!(apparier_etablissements(&conn, &etabs, Some(&[fusion(0, 3)])).is_ok());
    }

    #[test]
    fn rattachement_signature_change_avec_le_choix_import_refuse() {
        // Choix différent entre l'analyse et la confirmation : l'appariement vu ne correspond plus.
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Autre"})];
        let vu = appariement_vu(&conn, &etabs, Some(&[creation(0, "Autre")])).unwrap();
        let tx = conn.transaction().unwrap();
        let err = importer_etablissements(&tx, &etabs, &[], Some(&vu), Some(&[fusion(0, 1)])).unwrap_err();
        assert_eq!(err, ETABLISSEMENT_MODIFIE);
    }

    #[test]
    fn rattachement_etablissements_poste_listes_par_nom() {
        let conn = db_avec_etab();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'cabinet')", []).unwrap();
        let poste = etablissements_poste(&conn).unwrap();
        assert_eq!(poste.iter().map(|p| p.id).collect::<Vec<_>>(), [2, 1]);
    }
}
