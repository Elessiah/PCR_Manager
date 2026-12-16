//! Lot H dans la sauvegarde chiffrée (format v4) : pannes, maintenances préventives, grilles de
//! vérification technique interne, et tous les documents (fichiers joints, contenu compris).
//!
//! Décisions de l'utilisateur (05/12/2026) :
//! - clé d'import : appareil + date (+ type de panne, sans tenir compte de la casse ni des
//!   blancs) ; absente de ce poste : ajoutée ; identique : ignorée ; différente : listée à
//!   l'étape des conflits, valeur de ce poste gardée par défaut. Plusieurs pannes par jour sont
//!   permises : une différence n'est proposée qu'entre UNE ligne de ce poste et UNE ligne du
//!   fichier de même clé ; sinon chaque ligne du fichier sans équivalent est ajoutée (rien
//!   n'est perdu) ;
//! - tous les documents vont dans la sauvegarde chiffrée et sont restaurés à l'import (un
//!   document n'est ajouté que si l'élément de ce poste n'a pas encore de document de ce type),
//!   avec des limites de taille, des noms nettoyés et un chemin choisi par l'application (aucun
//!   chemin du fichier n'est jamais utilisé).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use base64::{engine::general_purpose, Engine};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::commands::export_import::{ExportPayload, IMPORT_FAIL, IMPORT_FAIL_DETAIL};

/// Lignes au plus par liste du fichier (pannes, préventives, grilles).
pub(crate) const MAX_LIGNES: usize = 100_000;
/// Documents au plus dans un fichier (borne anti-abus : leur description est gardée en mémoire
/// pendant l'import, quelques centaines d'octets chacune ; même borne que les lignes).
pub(crate) const MAX_DOCUMENTS: usize = 100_000;
/// Taille maximale d'un document : celle de l'ajout d'un document (`document::TAILLE_MAX_DOCUMENT`),
/// donc aucun document enregistré dans l'application n'est refusé. Aucune limite de taille
/// totale (lot S).
pub(crate) const DOCUMENT_MAX: usize = 50 * 1024 * 1024;
pub(crate) const TROP_DE_LIGNES: &str = "Import refusé : le fichier contient trop de pannes, de maintenances ou de vérifications. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
pub(crate) const TROP_DE_DOCUMENTS: &str = "Import refusé : le fichier contient trop de documents. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";
pub const MAINTENANCES_MODIFIEES: &str = "Import interrompu, aucune donnée n'a été modifiée : les pannes, maintenances ou vérifications techniques internes de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

fn fail() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL)
}

/// Mêmes bornes à l'analyse et à l'import, avant toute écriture.
pub(crate) fn verifier_bornes(payload: &ExportPayload) -> Result<(), String> {
    if [payload.pannes.len(), payload.maintenances_preventives.len(), payload.grilles_vt_interne.len(), payload.verifications.len()]
        .iter()
        .any(|n| *n > MAX_LIGNES)
    {
        return Err(TROP_DE_LIGNES.to_string());
    }
    if payload.documents.len() > MAX_DOCUMENTS {
        return Err(TROP_DE_DOCUMENTS.to_string());
    }
    Ok(())
}

// ── Export ──────────────────────────────────────────────────────────────────

pub(crate) fn exporter_pannes(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    Ok(crate::commands::maintenance::lister_pannes(conn)?
        .into_iter()
        .map(|p| json!({"id": p.id, "appareil_id": p.appareil_id, "type_panne": p.type_panne, "date_panne": p.date_panne, "constat": p.constat}))
        .collect())
}

pub(crate) fn exporter_preventives(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    Ok(crate::commands::maintenance::lister_preventives(conn)?
        .into_iter()
        .map(|p| {
            json!({"id": p.id, "appareil_id": p.appareil_id, "date_maintenance": p.date_maintenance, "constat": p.constat, "intervenant": p.intervenant})
        })
        .collect())
}

pub(crate) fn exporter_grilles(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    crate::commands::vt_interne::lister_grilles(conn)?
        .into_iter()
        .map(|g| serde_json::to_value(&g).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
        .collect()
}

/// Documents à exporter (lot S) : liste prise sous le verrou de la base, sans contenu ; chaque
/// fichier est lu ensuite au fil de l'eau, directement dans la sauvegarde chiffrée
/// (`sauvegarde_flux::ecrire_sauvegarde`). Documents dont le fichier est introuvable (non
/// exportés, signalés) ou trop volumineux (signalés un par un).
#[derive(Debug, Default)]
pub(crate) struct DocumentsExportes {
    pub documents: Vec<crate::commands::sauvegarde_flux::DocumentAExporter>,
    pub manquants: usize,
    /// Documents de plus de 50 Mo (limite d'un document, comme à l'ajout) : non exportés,
    /// signalés un par un (« nom du fichier — élément (taille, raison) »), dans l'ordre.
    pub trop_volumineux: Vec<String>,
}

/// Taille lisible (« 12,3 Mo », « 40 Ko » sous 1 Mo, « 512 octets » sous 1 Ko).
fn taille_lisible(octets: usize) -> String {
    const MO: usize = 1024 * 1024;
    if octets >= MO {
        format!("{:.1} Mo", octets as f64 / MO as f64).replace('.', ",")
    } else if octets >= 1024 {
        format!("{} Ko", octets.div_ceil(1024))
    } else if octets == 1 {
        "1 octet".to_string()
    } else {
        format!("{octets} octets")
    }
}

/// Élément auquel un document est joint, tel que l'utilisateur le reconnaît (jamais écrit
/// ailleurs que dans le résultat de l'export, affiché à l'écran).
fn element_du_document(conn: &rusqlite::Connection, entity_type: &str, entity_id: i64) -> String {
    use rusqlite::OptionalExtension;
    let appareil = crate::commands::export_import::LIBELLE_APPAREIL_SQL;
    let (libelle, sql) = match entity_type {
        "etablissement" => ("Établissement", "SELECT denomination, NULL FROM etablissement WHERE id = ?1".to_string()),
        "travailleur" => ("Travailleur", "SELECT nom || ' ' || prenom, NULL FROM travailleur WHERE id = ?1".to_string()),
        "appareil" => ("Appareil", format!("SELECT {appareil}, NULL FROM appareil a WHERE a.id = ?1")),
        "controle_qualite" | "verification" | "panne" | "preventive" => {
            let (libelle, table, date) = match entity_type {
                "controle_qualite" => ("Contrôle qualité", "controle_qualite", "date_realisation"),
                "verification" => ("Vérification technique", "verification_technique", "date_realisation"),
                "panne" => ("Panne", "panne", "date_panne"),
                _ => ("Maintenance préventive", "maintenance_preventive", "date_maintenance"),
            };
            (libelle, format!("SELECT {appareil}, substr(trim(x.{date}), 1, 10) FROM {table} x LEFT JOIN appareil a ON a.id = x.appareil_id WHERE x.id = ?1"))
        }
        _ => return "élément inconnu".to_string(),
    };
    let ligne: Option<(Option<String>, Option<String>)> =
        conn.query_row(&sql, [entity_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    match ligne {
        Some((nom, Some(date))) => format!("{libelle} du {} — {}", jj_mm_aaaa(&date), nom.unwrap_or_default()),
        Some((nom, None)) => format!("{libelle} {}", nom.unwrap_or_default()),
        None => format!("{libelle} — élément supprimé"),
    }
}

/// Tous les documents (sans leur contenu), avec leur fichier dans `base` (dossier de
/// l'application). Un fichier introuvable est compté dans `manquants` ; un fichier de plus de
/// 50 Mo dans `trop_volumineux` : jamais d'échec de toute la sauvegarde (les données et les
/// autres documents restent exportés). Aucune limite de taille totale (lot S).
pub(crate) fn exporter_documents(conn: &rusqlite::Connection, base: &Path) -> Result<DocumentsExportes, String> {
    exporter_documents_bornes(conn, base, DOCUMENT_MAX)
}

/// `exporter_documents` avec sa limite par document en paramètre.
fn exporter_documents_bornes(conn: &rusqlite::Connection, base: &Path, max_document: usize) -> Result<DocumentsExportes, String> {
    #[allow(clippy::type_complexity)]
    let lignes: Vec<(i64, String, i64, String, String, String, Option<String>)> = conn
        .prepare("SELECT id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at FROM document ORDER BY id")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
                .collect::<rusqlite::Result<_>>()
        })
        .map_err(crate::validators::db_err("Impossible d'exporter les documents", "", ""))?;
    let mut bilan = DocumentsExportes::default();
    for (id, entity_type, entity_id, type_document, nom_fichier, chemin, uploaded_at) in lignes {
        let taille = crate::commands::document::resolve_safe_document_path(base, &chemin)
            .ok()
            .and_then(|abs| std::fs::metadata(abs).ok())
            .filter(|m| m.is_file())
            .map(|m| m.len());
        let Some(taille) = taille else {
            // Ni chemin ni nom de fichier dans la trace.
            eprintln!("[export] document {id} : fichier introuvable, non exporté");
            bilan.manquants += 1;
            continue;
        };
        if taille > max_document as u64 {
            eprintln!("[export] document {id} : trop volumineux, non exporté");
            let taille = usize::try_from(taille).unwrap_or(usize::MAX);
            bilan.trop_volumineux.push(format!(
                "{} — {} ({}, plus de {} à lui seul)",
                nom_fichier,
                element_du_document(conn, &entity_type, entity_id),
                taille_lisible(taille),
                taille_lisible(max_document)
            ));
            continue;
        }
        bilan.documents.push(crate::commands::sauvegarde_flux::DocumentAExporter {
            meta: json!({
                "id": id,
                "entity_type": entity_type,
                "entity_id": entity_id,
                "type_document": type_document,
                "nom_fichier": nom_fichier,
                "uploaded_at": uploaded_at,
            }),
            chemin_relatif: chemin,
        });
    }
    Ok(bilan)
}

// ── Lignes du fichier, validées ─────────────────────────────────────────────

/// Type de panne comparé sans la casse ni les blancs.
pub(crate) fn type_normalise(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Debug, Clone, PartialEq)]
struct PanneFichier {
    id: Option<i64>,
    appareil_id: i64,
    saisie: crate::commands::maintenance::SaisiePanne,
}

fn panne_fichier(v: &serde_json::Value, jour: &str) -> Option<PanneFichier> {
    let saisie = crate::commands::maintenance::verifier_panne(
        v["type_panne"].as_str()?,
        v["date_panne"].as_str()?,
        v["constat"].as_str()?,
        jour,
    )
    .ok()?;
    Some(PanneFichier { id: v["id"].as_i64(), appareil_id: v["appareil_id"].as_i64()?, saisie })
}

#[derive(Debug, Clone, PartialEq)]
struct PreventiveFichier {
    id: Option<i64>,
    appareil_id: i64,
    saisie: crate::commands::maintenance::SaisiePreventive,
}

fn preventive_fichier(v: &serde_json::Value, jour: &str) -> Option<PreventiveFichier> {
    let texte = |c: &str| -> Option<Option<&str>> {
        match &v[c] {
            serde_json::Value::Null => Some(None),
            serde_json::Value::String(s) => Some(Some(s.as_str())),
            _ => None,
        }
    };
    let saisie = crate::commands::maintenance::verifier_preventive(
        v["date_maintenance"].as_str()?,
        texte("constat")?,
        texte("intervenant")?,
        jour,
    )
    .ok()?;
    Some(PreventiveFichier { id: v["id"].as_i64(), appareil_id: v["appareil_id"].as_i64()?, saisie })
}

/// Item de grille du fichier : cotation et, pour un AR, « fait le » (gardé seulement s'il est
/// valide : jour existant, ni futur ni avant la vérification).
#[derive(Debug, Clone, PartialEq)]
struct ItemFichier {
    code: String,
    cotation: String,
    ar_fait_le: Option<String>,
    ar_commentaire: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct GrilleFichier {
    verification_id: Option<i64>,
    appareil_id: i64,
    grille: crate::commands::vt_interne::GrilleSaisie,
    items: Vec<ItemFichier>,
}

fn grille_fichier(v: &serde_json::Value, jour: &str) -> Option<GrilleFichier> {
    let mut brute: crate::commands::vt_interne::GrilleSaisie = serde_json::from_value(v.clone()).ok()?;
    brute.date_realisation = crate::commands::controle_qualite::jour_saisi(Some(&brute.date_realisation))?;
    let grille = crate::commands::vt_interne::verifier_grille(&brute, jour).ok()?;
    let fichier: HashMap<&str, &serde_json::Value> =
        v["items"].as_array()?.iter().filter_map(|i| Some((i["code"].as_str()?, i))).collect();
    let items = grille
        .items
        .iter()
        .map(|it| {
            let f = fichier.get(it.code.as_str());
            let fait = f
                .and_then(|f| f["ar_fait_le"].as_str())
                .filter(|_| it.cotation == "AR")
                .and_then(|d| crate::validators::required_past_date("", d, jour).ok())
                .filter(|d| d.as_str() >= grille.date_realisation.as_str());
            let commentaire = fait
                .as_ref()
                .and(f.and_then(|f| f["ar_commentaire"].as_str()))
                .and_then(|c| crate::validators::texte_saisi("", Some(c), 2000, false).ok().flatten());
            ItemFichier { code: it.code.clone(), cotation: it.cotation.clone(), ar_fait_le: fait, ar_commentaire: commentaire }
        })
        .collect();
    Some(GrilleFichier { verification_id: v["verification_id"].as_i64(), appareil_id: v["appareil_id"].as_i64()?, grille, items })
}

// ── Lignes de ce poste ──────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct PanneBase {
    id: i64,
    type_panne: String,
    constat: String,
}

fn pannes_base(conn: &rusqlite::Connection, appareil_id: i64, date: &str, type_norm: &str, id_max: i64) -> rusqlite::Result<Vec<PanneBase>> {
    let toutes: Vec<PanneBase> = conn
        .prepare("SELECT id, type_panne, constat FROM panne WHERE appareil_id = ?1 AND date_panne = ?2 AND id <= ?3 ORDER BY id")?
        .query_map(rusqlite::params![appareil_id, date, id_max], |r| Ok(PanneBase { id: r.get(0)?, type_panne: r.get(1)?, constat: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(toutes.into_iter().filter(|p| type_normalise(&p.type_panne) == type_norm).collect())
}

#[derive(Debug, Clone)]
struct PreventiveBase {
    id: i64,
    constat: Option<String>,
    intervenant: Option<String>,
}

fn preventives_base(conn: &rusqlite::Connection, appareil_id: i64, date: &str, id_max: i64) -> rusqlite::Result<Vec<PreventiveBase>> {
    conn.prepare(
        "SELECT id, constat, intervenant FROM maintenance_preventive WHERE appareil_id = ?1 AND date_maintenance = ?2 AND id <= ?3 ORDER BY id",
    )?
    .query_map(rusqlite::params![appareil_id, date, id_max], |r| Ok(PreventiveBase { id: r.get(0)?, constat: r.get(1)?, intervenant: r.get(2)? }))?
    .collect()
}

/// Index des vérifications du fichier, construit une fois par analyse ou import : horodatage de
/// création par id (première ligne de cet id, comme une recherche linéaire) et nombre de
/// vérifications par appareil et horodatage. Recherche en temps constant par grille (un
/// fichier fabriqué ne peut pas rendre l'appariement quadratique).
struct IndexVerifications {
    horodatage_par_id: HashMap<i64, Option<String>>,
    par_appareil_horodatage: HashMap<(i64, String), usize>,
}

impl IndexVerifications {
    fn nouveau(payload: &ExportPayload) -> Self {
        let mut horodatage_par_id = HashMap::new();
        let mut par_appareil_horodatage = HashMap::new();
        for v in &payload.verifications {
            let h = crate::commands::export_import::horodatage(&v["created_at"]);
            if let Some(id) = v["id"].as_i64() {
                horodatage_par_id.entry(id).or_insert_with(|| h.clone());
            }
            if let (Some(a), Some(h)) = (v["appareil_id"].as_i64(), h) {
                *par_appareil_horodatage.entry((a, h)).or_insert(0) += 1;
            }
        }
        Self { horodatage_par_id, par_appareil_horodatage }
    }
}

/// Vérification de ce poste qui est celle de la grille du fichier : même appareil et même
/// horodatage de création (fiche copiée d'un poste à l'autre, comme à l'import des
/// vérifications), une seule de chaque côté. Sa date a pu être corrigée sur un poste : la
/// grille lui appartient quand même, jamais à une autre vérification du même jour.
fn verification_meme_horodatage(conn: &rusqlite::Connection, index: &IndexVerifications, f: &GrilleFichier) -> rusqlite::Result<Option<i64>> {
    let Some(creee) = f.verification_id.and_then(|id| index.horodatage_par_id.get(&id).cloned().flatten()) else {
        return Ok(None);
    };
    if index.par_appareil_horodatage.get(&(f.appareil_id, creee.clone())).copied().unwrap_or(0) != 1 {
        return Ok(None);
    }
    let ids: Vec<i64> = conn
        .prepare_cached("SELECT id FROM verification_technique WHERE appareil_id = ?1 AND created_at = ?2 ORDER BY id LIMIT 2")?
        .query_map(rusqlite::params![f.appareil_id, creee], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(match ids.as_slice() {
        [id] => Some(*id),
        _ => None,
    })
}

/// Grille de ce poste comparée à celle du fichier : celle de la même vérification (même
/// horodatage) si elle est reconnue, sinon celle de la vérification interne de cet appareil à
/// ce jour (une par jour). Recherche ciblée puis lecture de cette seule grille (jamais toute la
/// base par ligne du fichier).
fn grille_base(conn: &rusqlite::Connection, index: &IndexVerifications, f: &GrilleFichier, id_max: i64) -> rusqlite::Result<Option<(i64, GrilleFichier)>> {
    use rusqlite::OptionalExtension;
    let (appareil_id, jour) = (f.appareil_id, f.grille.date_realisation.as_str());
    let id: Option<i64> = match verification_meme_horodatage(conn, index, f)? {
        Some(v) => conn
            .query_row(
                "SELECT g.verification_id FROM vt_interne_grille g JOIN verification_technique v ON v.id = g.verification_id \
                 WHERE g.verification_id = ?1 AND v.type = 'annuelle_interne' AND g.verification_id <= ?2",
                rusqlite::params![v, id_max],
                |r| r.get(0),
            )
            .optional()?,
        None => conn
            .query_row(
                "SELECT g.verification_id FROM vt_interne_grille g JOIN verification_technique v ON v.id = g.verification_id \
                 WHERE v.appareil_id = ?1 AND g.verification_id <= ?3 AND substr(v.date_realisation, 1, 10) = ?2 \
                 ORDER BY v.date_realisation DESC, g.verification_id DESC LIMIT 1",
                rusqlite::params![appareil_id, jour, id_max],
                |r| r.get(0),
            )
            .optional()?,
    };
    let Some(id) = id else { return Ok(None) };
    Ok(crate::commands::vt_interne::lire_grille(conn, id)?
        .map(|g| {
            let items = g
                .items
                .iter()
                .map(|i| ItemFichier { code: i.code.clone(), cotation: i.cotation.clone(), ar_fait_le: i.ar_fait_le.clone(), ar_commentaire: i.ar_commentaire.clone() })
                .collect();
            let grille = crate::commands::vt_interne::GrilleSaisie {
                date_realisation: jour.to_string(),
                intervenant: g.intervenant,
                salle: g.salle,
                detecteur_marque: g.detecteur_marque,
                detecteur_type: g.detecteur_type,
                detecteur_numero: g.detecteur_numero,
                detecteur_date_etalonnage: g.detecteur_date_etalonnage,
                reglage_distance: g.reglage_distance,
                reglage_kv: g.reglage_kv,
                reglage_ma: g.reglage_ma,
                reglage_mode: g.reglage_mode,
                dose_1m: g.dose_1m,
                dose_paravent: g.dose_paravent,
                dose_poste_commande: g.dose_poste_commande,
                dose_salle_reveil: g.dose_salle_reveil,
                items: g.items.iter().map(|i| crate::commands::vt_interne::ItemSaisi { code: i.code.clone(), cotation: i.cotation.clone() }).collect(),
            };
            (g.verification_id, GrilleFichier { verification_id: Some(g.verification_id), appareil_id, grille, items })
        }))
}

/// Grilles identiques (contenu et suivi des AR) ?
fn memes_grilles(a: &GrilleFichier, b: &GrilleFichier) -> bool {
    let mut ga = a.grille.clone();
    let mut gb = b.grille.clone();
    ga.items.clear();
    gb.items.clear();
    let items = |g: &GrilleFichier| {
        let mut v: Vec<_> = g.items.iter().map(|i| (i.code.clone(), i.cotation.clone(), i.ar_fait_le.clone(), i.ar_commentaire.clone())).collect();
        v.sort();
        v
    };
    ga == gb && items(a) == items(b)
}

// ── Étape des conflits ──────────────────────────────────────────────────────

/// Une panne, une maintenance préventive ou une grille différente entre ce poste et le fichier.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConflitMaintenance {
    /// `panne:<appareil>:<date>:<type normalisé>`, `preventive:<appareil>:<date>` ou
    /// `vt_interne:<appareil>:<date>`.
    pub cle: String,
    pub appareil: String,
    pub libelle: String,
    pub actuel: String,
    pub importe: String,
}

/// Différence vue par l'utilisateur (renvoyée à la confirmation).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceVue {
    pub cle: String,
    pub actuel: String,
    pub importe: String,
}

/// Choix de l'utilisateur : lignes dont la version du fichier remplace celle de ce poste.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoixMaintenances {
    #[serde(default)]
    pub maintenances_importees: Vec<String>,
    #[serde(default)]
    pub maintenances_vues: Vec<MaintenanceVue>,
}

fn jj_mm_aaaa(iso: &str) -> String {
    match (iso.get(0..4), iso.get(5..7), iso.get(8..10)) {
        (Some(a), Some(m), Some(j)) => format!("{j}/{m}/{a}"),
        _ => iso.to_string(),
    }
}

fn ou_tiret(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("—")
}

fn decrire_panne(type_panne: &str, constat: &str) -> String {
    format!("{type_panne} — {constat}")
}

fn decrire_preventive(constat: &Option<String>, intervenant: &Option<String>) -> String {
    format!("Intervenant / société : {} · Constat : {}", ou_tiret(intervenant), ou_tiret(constat))
}

fn nombre(v: f64) -> String {
    let s = format!("{v}");
    s.replace('.', ",")
}

fn decrire_grille(g: &GrilleFichier) -> String {
    let s = &g.grille;
    let cotations: Vec<String> = g
        .items
        .iter()
        .map(|i| match &i.ar_fait_le {
            Some(d) => format!("{} (fait le {})", i.cotation, jj_mm_aaaa(d)),
            None => i.cotation.clone(),
        })
        .collect();
    format!(
        "Intervenant : {} · Salle : {} · Détecteur : {} {} n° {} (étalonné le {}) · Réglages : {}, {} kV, {} mA, {} · Débits de dose (µSv/h) : {} / {} / {} / {} · Cotations : {}",
        s.intervenant,
        s.salle,
        s.detecteur_marque,
        s.detecteur_type,
        s.detecteur_numero,
        jj_mm_aaaa(&s.detecteur_date_etalonnage),
        s.reglage_distance,
        nombre(s.reglage_kv),
        nombre(s.reglage_ma),
        s.reglage_mode,
        nombre(s.dose_1m),
        nombre(s.dose_paravent),
        nombre(s.dose_poste_commande),
        nombre(s.dose_salle_reveil),
        cotations.join(" "),
    )
}

fn designation(appareils: &HashMap<i64, &serde_json::Value>, id: i64) -> String {
    appareils
        .get(&id)
        .and_then(|a| a["designation"].as_str())
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or("(sans désignation)")
        .to_string()
}

/// Lignes du fichier regroupées par clé (ordre du fichier gardé).
fn groupes<T, K: std::hash::Hash + Eq + Clone>(lignes: Vec<T>, cle: impl Fn(&T) -> K) -> Vec<(K, Vec<T>)> {
    let mut ordre: Vec<K> = Vec::new();
    let mut par_cle: HashMap<K, Vec<T>> = HashMap::new();
    for l in lignes {
        let k = cle(&l);
        if !par_cle.contains_key(&k) {
            ordre.push(k.clone());
        }
        par_cle.entry(k).or_default().push(l);
    }
    ordre.into_iter().map(|k| {
        let v = par_cle.remove(&k).unwrap_or_default();
        (k, v)
    }).collect()
}

/// Différences entre le fichier et ce poste (n'écrit rien), pour les appareils du fichier
/// reconnus en base (même id, même appareil). `id_max` : lignes de ce poste prises en compte
/// (toutes à l'analyse ; celles d'avant l'import pendant l'import).
fn conflits(
    conn: &rusqlite::Connection,
    payload: &ExportPayload,
    jour: &str,
    reconnus: &HashSet<i64>,
    id_max: (i64, i64, i64),
) -> Result<Vec<ConflitMaintenance>, String> {
    let appareils = crate::commands::export_import::par_id(&payload.appareils);
    let mut out = Vec::new();
    let pannes: Vec<PanneFichier> =
        payload.pannes.iter().filter_map(|p| panne_fichier(p, jour)).filter(|p| reconnus.contains(&p.appareil_id)).collect();
    for ((appareil, date, type_norm), lignes) in
        groupes(pannes, |p| (p.appareil_id, p.saisie.date_panne.clone(), type_normalise(&p.saisie.type_panne)))
    {
        let base = pannes_base(conn, appareil, &date, &type_norm, id_max.0).map_err(fail())?;
        if let ([b], [f]) = (base.as_slice(), lignes.as_slice())
            && b.constat.trim() != f.saisie.constat
        {
            out.push(ConflitMaintenance {
                cle: format!("panne:{appareil}:{date}:{type_norm}"),
                appareil: designation(&appareils, appareil),
                libelle: format!("Panne du {} — {}", jj_mm_aaaa(&date), f.saisie.type_panne),
                actuel: decrire_panne(&b.type_panne, &b.constat),
                importe: decrire_panne(&f.saisie.type_panne, &f.saisie.constat),
            });
        }
    }
    let preventives: Vec<PreventiveFichier> = payload
        .maintenances_preventives
        .iter()
        .filter_map(|p| preventive_fichier(p, jour))
        .filter(|p| reconnus.contains(&p.appareil_id))
        .collect();
    for ((appareil, date), lignes) in groupes(preventives, |p| (p.appareil_id, p.saisie.date_maintenance.clone())) {
        let base = preventives_base(conn, appareil, &date, id_max.1).map_err(fail())?;
        if let ([b], [f]) = (base.as_slice(), lignes.as_slice())
            && (b.constat != f.saisie.constat || b.intervenant != f.saisie.intervenant)
        {
            out.push(ConflitMaintenance {
                cle: format!("preventive:{appareil}:{date}"),
                appareil: designation(&appareils, appareil),
                libelle: format!("Maintenance préventive du {}", jj_mm_aaaa(&date)),
                actuel: decrire_preventive(&b.constat, &b.intervenant),
                importe: decrire_preventive(&f.saisie.constat, &f.saisie.intervenant),
            });
        }
    }
    let index = IndexVerifications::nouveau(payload);
    let mut vues = HashSet::new();
    for v in &payload.grilles_vt_interne {
        let Some(f) = grille_fichier(v, jour) else { continue };
        if !reconnus.contains(&f.appareil_id) || !vues.insert((f.appareil_id, f.grille.date_realisation.clone())) {
            continue;
        }
        let Some((_, b)) = grille_base(conn, &index, &f, id_max.2).map_err(fail())? else { continue };
        if !memes_grilles(&b, &f) {
            out.push(ConflitMaintenance {
                cle: format!("vt_interne:{}:{}", f.appareil_id, f.grille.date_realisation),
                appareil: designation(&appareils, f.appareil_id),
                libelle: format!("Vérification technique interne du {}", jj_mm_aaaa(&f.grille.date_realisation)),
                actuel: decrire_grille(&b),
                importe: decrire_grille(&f),
            });
        }
    }
    Ok(out)
}

/// Étape des conflits (`data_import_analyser`) et début de l'import.
pub(crate) fn analyser(conn: &rusqlite::Connection, payload: &ExportPayload, jour: &str) -> Result<Vec<ConflitMaintenance>, String> {
    if payload.pannes.is_empty() && payload.maintenances_preventives.is_empty() && payload.grilles_vt_interne.is_empty() {
        return Ok(Vec::new());
    }
    let reconnus = crate::commands::export_import::appareils_reconnus_en_base(conn, payload)?;
    conflits(conn, payload, jour, &reconnus, (i64::MAX, i64::MAX, i64::MAX))
}

/// Les différences affichées sont encore celles de la base, et seules elles sont choisies.
pub(crate) fn verifier_choix(conflits: &[ConflitMaintenance], choix: &ChoixMaintenances) -> Result<(), String> {
    let actuels: Vec<MaintenanceVue> =
        conflits.iter().map(|c| MaintenanceVue { cle: c.cle.clone(), actuel: c.actuel.clone(), importe: c.importe.clone() }).collect();
    if actuels != choix.maintenances_vues || choix.maintenances_importees.iter().any(|k| !conflits.iter().any(|c| &c.cle == k)) {
        return Err(MAINTENANCES_MODIFIEES.to_string());
    }
    Ok(())
}

// ── Import ──────────────────────────────────────────────────────────────────

/// Bilan de l'import du lot H.
#[derive(Debug, Default)]
pub(crate) struct BilanMaintenances {
    pub pannes_ajoutees: usize,
    pub preventives_ajoutees: usize,
    pub grilles_ajoutees: usize,
    pub remplacees: usize,
    /// Lignes invalides ou rattachées à rien : non importées.
    pub non_importees: usize,
    /// Correspondances id du fichier → id de ce poste.
    pub pannes: HashMap<i64, i64>,
    pub preventives: HashMap<i64, i64>,
    /// Grilles du fichier non importées alors qu'une vérification de ce poste leur correspond
    /// (devenue externe, ou qui a déjà une grille) : « appareil — VT interne du JJ/MM/AAAA ».
    pub grilles_non_rattachees: Vec<String>,
    /// Vérifications de ce poste dont l'ancien « Réalisé par » n'a pas pu être gardé en entier
    /// dans les observations (longueur maximale atteinte) : à signaler.
    pub verifications_a_verifier: Vec<i64>,
}

/// Importe pannes, préventives et grilles. `appareil_ok` : appareil du fichier rattaché à ce
/// poste (même id). `verifications` : vérification du fichier → vérification de ce poste.
pub(crate) fn importer(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    jour: &str,
    appareil_ok: &dyn Fn(i64) -> bool,
    verifications: &HashMap<i64, i64>,
    choix: &ChoixMaintenances,
) -> Result<BilanMaintenances, String> {
    let mut bilan = BilanMaintenances::default();
    let choisi = |cle: &str| choix.maintenances_importees.iter().any(|k| k == cle);
    let id_max = |table: &str| -> Result<i64, String> {
        let sql = match table {
            "panne" => "SELECT COALESCE(MAX(id), 0) FROM panne",
            "preventive" => "SELECT COALESCE(MAX(id), 0) FROM maintenance_preventive",
            _ => "SELECT COALESCE(MAX(verification_id), 0) FROM vt_interne_grille",
        };
        tx.query_row(sql, [], |r| r.get(0)).map_err(fail())
    };

    // Pannes
    let max = id_max("panne")?;
    let mut pannes = Vec::new();
    for p in &payload.pannes {
        match panne_fichier(p, jour).filter(|p| appareil_ok(p.appareil_id)) {
            Some(p) => pannes.push(p),
            None => bilan.non_importees += 1,
        }
    }
    for ((appareil, date, type_norm), lignes) in
        groupes(pannes, |p| (p.appareil_id, p.saisie.date_panne.clone(), type_normalise(&p.saisie.type_panne)))
    {
        let base = pannes_base(tx, appareil, &date, &type_norm, max).map_err(fail())?;
        let conflit = matches!((base.as_slice(), lignes.as_slice()), ([b], [f]) if b.constat.trim() != f.saisie.constat);
        if conflit {
            let (b, f) = (&base[0], &lignes[0]);
            if choisi(&format!("panne:{appareil}:{date}:{type_norm}")) {
                tx.execute(
                    "UPDATE panne SET type_panne = ?2, constat = ?3 WHERE id = ?1",
                    rusqlite::params![b.id, f.saisie.type_panne, f.saisie.constat],
                )
                .map_err(fail())?;
                crate::db::journaliser(tx, "MODIFICATION", "panne", Some(b.id), false).map_err(fail())?;
                bilan.remplacees += 1;
            }
            if let Some(id) = f.id {
                bilan.pannes.entry(id).or_insert(b.id);
            }
            continue;
        }
        for f in lignes {
            if let Some(b) = base.iter().find(|b| b.constat.trim() == f.saisie.constat) {
                if let Some(id) = f.id {
                    bilan.pannes.entry(id).or_insert(b.id);
                }
                continue;
            }
            let id = crate::commands::maintenance::inserer_panne(tx, appareil, &f.saisie).map_err(fail())?;
            bilan.pannes_ajoutees += 1;
            if let Some(f) = f.id {
                bilan.pannes.entry(f).or_insert(id);
            }
        }
    }

    // Maintenances préventives
    let max = id_max("preventive")?;
    let mut preventives = Vec::new();
    for p in &payload.maintenances_preventives {
        match preventive_fichier(p, jour).filter(|p| appareil_ok(p.appareil_id)) {
            Some(p) => preventives.push(p),
            None => bilan.non_importees += 1,
        }
    }
    for ((appareil, date), lignes) in groupes(preventives, |p| (p.appareil_id, p.saisie.date_maintenance.clone())) {
        let base = preventives_base(tx, appareil, &date, max).map_err(fail())?;
        let meme = |b: &PreventiveBase, f: &PreventiveFichier| b.constat == f.saisie.constat && b.intervenant == f.saisie.intervenant;
        let conflit = matches!((base.as_slice(), lignes.as_slice()), ([b], [f]) if !meme(b, f));
        if conflit {
            let (b, f) = (&base[0], &lignes[0]);
            if choisi(&format!("preventive:{appareil}:{date}")) {
                tx.execute(
                    "UPDATE maintenance_preventive SET constat = ?2, intervenant = ?3 WHERE id = ?1",
                    rusqlite::params![b.id, f.saisie.constat, f.saisie.intervenant],
                )
                .map_err(fail())?;
                crate::db::journaliser(tx, "MODIFICATION", "maintenance_preventive", Some(b.id), false).map_err(fail())?;
                bilan.remplacees += 1;
            }
            if let Some(id) = f.id {
                bilan.preventives.entry(id).or_insert(b.id);
            }
            continue;
        }
        for f in lignes {
            if let Some(b) = base.iter().find(|b| meme(b, &f)) {
                if let Some(id) = f.id {
                    bilan.preventives.entry(id).or_insert(b.id);
                }
                continue;
            }
            let id = crate::commands::maintenance::inserer_preventive(tx, appareil, &f.saisie).map_err(fail())?;
            bilan.preventives_ajoutees += 1;
            if let Some(f) = f.id {
                bilan.preventives.entry(f).or_insert(id);
            }
        }
    }

    // Grilles de vérification technique interne
    let max = id_max("grille")?;
    let index = IndexVerifications::nouveau(payload);
    let mut vues = HashSet::new();
    let mut ecrites = HashSet::new();
    for v in &payload.grilles_vt_interne {
        let Some(f) = grille_fichier(v, jour).filter(|g| appareil_ok(g.appareil_id)) else {
            bilan.non_importees += 1;
            continue;
        };
        if !vues.insert((f.appareil_id, f.grille.date_realisation.clone())) {
            continue;
        }
        if let Some((id_base, b)) = grille_base(tx, &index, &f, max).map_err(fail())? {
            // Grille déjà écrite par cet import (deux grilles du fichier pour la même
            // vérification de ce poste) : la première est gardée.
            if ecrites.contains(&id_base) {
                bilan.non_importees += 1;
                continue;
            }
            if !memes_grilles(&b, &f) && choisi(&format!("vt_interne:{}:{}", f.appareil_id, f.grille.date_realisation)) {
                ecrire_grille_importee(tx, id_base, &f, true)?;
                crate::db::journaliser(tx, "MODIFICATION", "verification_technique", Some(id_base), false).map_err(fail())?;
                ecrites.insert(id_base);
                bilan.remplacees += 1;
            }
            continue;
        }
        // Vérification de ce poste correspondant à celle du fichier (importée juste avant) :
        // interne, du même appareil, encore sans grille, du même jour ; ou la même
        // vérification (même horodatage) dont la date a été gardée sur ce poste (signalée à
        // vérifier par l'import des vérifications).
        let cible = f.verification_id.and_then(|id| verifications.get(&id).copied());
        let meme = verification_meme_horodatage(tx, &index, &f).map_err(fail())?;
        let valide = match cible {
            Some(id) => tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM verification_technique v WHERE v.id = ?1 AND v.appareil_id = ?2 \
                     AND v.type = 'annuelle_interne' AND (substr(trim(v.date_realisation), 1, 10) = ?3 OR ?4) \
                     AND NOT EXISTS(SELECT 1 FROM vt_interne_grille g WHERE g.verification_id = v.id))",
                    rusqlite::params![id, f.appareil_id, f.grille.date_realisation, meme == Some(id)],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(fail())?,
            None => false,
        };
        match (cible, valide) {
            (Some(id), true) => {
                if !ecrire_grille_importee(tx, id, &f, false)? {
                    bilan.verifications_a_verifier.push(id);
                }
                // Grille ajoutée à une vérification existante (comme modifier_grille).
                crate::db::journaliser(tx, "MODIFICATION", "verification_technique", Some(id), false).map_err(fail())?;
                ecrites.insert(id);
                bilan.grilles_ajoutees += 1;
            }
            _ => {
                bilan.non_importees += 1;
                // Une vérification de ce poste correspond à cette grille mais ne peut pas la
                // recevoir (type changé ici, grille déjà saisie) : grille signalée, jamais
                // écrite sur une autre vérification. Vérification du fichier non importée
                // (date invalide, hors limites) : pas de cible, grille seulement comptée.
                if cible.is_some() {
                    let appareil: String = tx
                        .query_row(
                            &format!("SELECT {} FROM appareil a WHERE a.id = ?1", crate::commands::export_import::LIBELLE_APPAREIL_SQL),
                            [f.appareil_id],
                            |r| r.get(0),
                        )
                        .map_err(fail())?;
                    bilan
                        .grilles_non_rattachees
                        .push(format!("{appareil} — VT interne du {}", jj_mm_aaaa(&f.grille.date_realisation)));
                }
            }
        }
    }
    bilan.grilles_non_rattachees.sort();
    Ok(bilan)
}

/// Écrit la grille du fichier sur la vérification `id` (remplace la grille et ses items si
/// `remplacer`). `false` : l'ancien « Réalisé par » n'a pas pu être gardé en entier dans les
/// observations (vérification à signaler).
fn ecrire_grille_importee(tx: &rusqlite::Connection, id: i64, f: &GrilleFichier, remplacer: bool) -> Result<bool, String> {
    let g = &f.grille;
    let avant = crate::db::compteur_suivi(tx).map_err(fail())?;
    if remplacer {
        tx.execute("DELETE FROM vt_interne_item WHERE verification_id = ?1", [id]).map_err(fail())?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, \
         detecteur_numero, detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, \
         dose_paravent, dose_poste_commande, dose_salle_reveil) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        rusqlite::params![
            id,
            g.intervenant,
            g.salle,
            g.detecteur_marque,
            g.detecteur_type,
            g.detecteur_numero,
            g.detecteur_date_etalonnage,
            g.reglage_distance,
            g.reglage_kv,
            g.reglage_ma,
            g.reglage_mode,
            g.dose_1m,
            g.dose_paravent,
            g.dose_poste_commande,
            g.dose_salle_reveil,
        ],
    )
    .map_err(fail())?;
    for it in &f.items {
        tx.execute(
            "INSERT INTO vt_interne_item (verification_id, code, cotation, ar_fait_le, ar_commentaire) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, it.code, it.cotation, it.ar_fait_le, it.ar_commentaire],
        )
        .map_err(fail())?;
    }
    // « Réalisé par » de la vérification = intervenant de la grille (comme creer_grille /
    // modifier_grille). Grille ajoutée à une vérification de ce poste dont le « Réalisé par »
    // était autre : l'ancien nom est gardé à la suite des observations (rien n'est perdu).
    let mut complete = true;
    if !remplacer {
        let (realise_par, observations): (Option<String>, Option<String>) = tx
            .query_row("SELECT realise_par, observations FROM verification_technique WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(fail())?;
        let blancs = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if let Some(ancien) = realise_par.as_deref().map(str::trim).filter(|r| !r.is_empty() && blancs(r) != blancs(&g.intervenant)) {
            let note = format!("{} : {ancien}", crate::commands::export_import::NOTE_ANCIEN_REALISE_PAR);
            // Une seule fois, dans la longueur permise à la saisie (sinon non ajoutée, signalée).
            let (nouvelles, entiere) = crate::commands::export_import::ajouter_note(observations.as_deref(), &note);
            complete = entiere;
            if nouvelles != observations {
                tx.execute("UPDATE verification_technique SET observations = ?2 WHERE id = ?1", rusqlite::params![id, nouvelles])
                    .map_err(fail())?;
            }
        }
    }
    tx.execute("UPDATE verification_technique SET realise_par = ?2 WHERE id = ?1", rusqlite::params![id, g.intervenant])
        .map_err(fail())?;
    // Grille, items et vérification mise à jour : une seule écriture pour le rappel de sauvegarde.
    crate::db::compter_une_ecriture(tx, avant).map_err(fail())?;
    Ok(complete)
}

// ── Documents ───────────────────────────────────────────────────────────────

/// Correspondances id du fichier → id de ce poste, par type d'élément.
pub(crate) struct Correspondances<'a> {
    pub etablissements: &'a HashMap<i64, i64>,
    /// Établissements du fichier : seuls ceux appariés (`etablissements`) reçoivent un document.
    pub etablissements_fichier: &'a HashSet<i64>,
    pub travailleurs: &'a HashSet<i64>,
    pub appareil_ok: &'a dyn Fn(i64) -> bool,
    pub controles: &'a HashMap<i64, i64>,
    pub verifications: &'a HashMap<i64, i64>,
    pub pannes: &'a HashMap<i64, i64>,
    pub preventives: &'a HashMap<i64, i64>,
}

/// Document du fichier à écrire dans `documents/` (après les écritures en base, avant la
/// validation de la transaction) : chemin relatif choisi par l'application, rang du document
/// dans le fichier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocumentAEcrire {
    pub chemin_relatif: String,
    pub index: usize,
}

/// Contenu décodé d'un document du fichier (`None` : invalide, vide ou trop volumineux).
pub(crate) fn contenu_document(v: &serde_json::Value) -> Option<Vec<u8>> {
    let b64 = v["contenu"].as_str()?;
    if b64.is_empty() || b64.len() > DOCUMENT_MAX.div_ceil(3) * 4 {
        return None;
    }
    let octets = general_purpose::STANDARD.decode(b64.as_bytes()).ok()?;
    (!octets.is_empty() && octets.len() <= DOCUMENT_MAX).then_some(octets)
}

/// Enregistre en base les documents du fichier rattachés à un élément de ce poste qui n'a pas
/// encore de document de ce type ; renvoie les fichiers à écrire et le nombre de documents non
/// importés (invalides ou rattachés à rien). Aucun nom ni chemin du fichier n'est utilisé pour
/// écrire sur le disque : nom aléatoire, extension parmi celles acceptées.
pub(crate) fn importer_documents(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    c: &Correspondances,
) -> Result<(Vec<DocumentAEcrire>, usize, usize), String> {
    let mut a_ecrire = Vec::new();
    let mut non_importes = 0;
    let mut deja = 0;
    for (index, d) in payload.documents.iter().enumerate() {
        let (Some(entity_type), Some(entity_id), Some(type_document)) =
            (d["entity_type"].as_str(), d["entity_id"].as_i64(), d["type_document"].as_str())
        else {
            non_importes += 1;
            continue;
        };
        let cible = match entity_type {
            // Documents : format 4, qui liste toujours ses établissements. Seul un établissement
            // du fichier apparié à ce poste reçoit un document (jamais un établissement local
            // de même id absent du fichier).
            "etablissement" => {
                if c.etablissements_fichier.contains(&entity_id) { c.etablissements.get(&entity_id).copied() } else { None }
            }
            "travailleur" => c.travailleurs.contains(&entity_id).then_some(entity_id),
            "appareil" => (c.appareil_ok)(entity_id).then_some(entity_id),
            "controle_qualite" => c.controles.get(&entity_id).copied(),
            "verification" => c.verifications.get(&entity_id).copied(),
            "panne" => c.pannes.get(&entity_id).copied(),
            "preventive" => c.preventives.get(&entity_id).copied(),
            _ => None,
        };
        let Some(cible) = cible else {
            non_importes += 1;
            continue;
        };
        if crate::validators::valider_cible_document(tx, entity_type, cible, type_document).is_err() {
            non_importes += 1;
            continue;
        }
        let present: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM document WHERE entity_type = ?1 AND entity_id = ?2 AND type_document = ?3)",
                rusqlite::params![entity_type, cible, type_document],
                |r| r.get(0),
            )
            .map_err(fail())?;
        if present {
            deja += 1;
            continue;
        }
        let nom = crate::commands::document::nom_fichier_sur(d["nom_fichier"].as_str().unwrap_or(""), "document.pdf");
        let ext = Path::new(&nom).extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
        // Extension acceptée, contenu décodable et conforme à son format (rapport : PDF).
        // Sauvegarde par morceaux (`PCREXP03`) : contenu déjà écrit dans `documents/` pendant la
        // lecture du flux authentifié (`sauvegarde_flux::DocumentsPrepares`), sous un nom
        // aléatoire et la même extension ; ce fichier devient celui du document.
        let chemin = match &payload.documents_prepares {
            Some(prepares) => match prepares.get(index).and_then(Option::as_ref) {
                Some(p)
                    if p.taille > 0
                        && p.taille <= DOCUMENT_MAX as u64
                        && p.chemin_relatif.ends_with(&format!(".{ext}"))
                        && crate::validators::valider_contenu_document(entity_type, &ext, &p.debut).is_ok() =>
                {
                    p.chemin_relatif.clone()
                }
                _ => {
                    non_importes += 1;
                    continue;
                }
            },
            None => {
                let conforme = contenu_document(d)
                    .is_some_and(|octets| crate::validators::valider_contenu_document(entity_type, &ext, &octets).is_ok());
                if !conforme {
                    non_importes += 1;
                    continue;
                }
                format!("documents/{}.{}", uuid::Uuid::new_v4(), ext)
            }
        };
        tx.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![entity_type, cible, type_document, nom, chemin],
        )
        .map_err(fail())?;
        crate::db::journaliser(tx, "CREATION", "document", Some(tx.last_insert_rowid()), false).map_err(fail())?;
        a_ecrire.push(DocumentAEcrire { chemin_relatif: chemin, index });
    }
    Ok((a_ecrire, non_importes, deja))
}

pub(crate) const ECHEC_ECRITURE_DOCUMENTS: &str = "Import interrompu, aucune donnée n'a été modifiée : impossible d'enregistrer les documents joints dans l'application. Vérifiez l'espace disque disponible puis recommencez.";

/// Écrit les fichiers des documents importés dans `base` (dossier de l'application). En cas
/// d'échec, les fichiers déjà écrits sont supprimés et l'erreur est renvoyée (l'appelant
/// annule la transaction).
/// Sauvegarde par morceaux : fichiers déjà écrits pendant la lecture du flux ; seule leur
/// présence est vérifiée (leur suppression en cas d'échec revient à `DocumentsPrepares`).
pub(crate) fn ecrire_documents(base: &Path, payload: &ExportPayload, a_ecrire: &[DocumentAEcrire]) -> Result<Vec<String>, String> {
    const ECHEC: &str = ECHEC_ECRITURE_DOCUMENTS;
    let mut ecrits: Vec<String> = Vec::new();
    if a_ecrire.is_empty() {
        return Ok(ecrits);
    }
    if let Some(prepares) = &payload.documents_prepares {
        for d in a_ecrire {
            let present = prepares
                .get(d.index)
                .and_then(Option::as_ref)
                .filter(|p| p.chemin_relatif == d.chemin_relatif)
                .and_then(|p| {
                    let abs = crate::commands::document::resolve_safe_document_path(base, &p.chemin_relatif).ok()?;
                    let m = std::fs::symlink_metadata(abs).ok()?;
                    (m.is_file() && m.len() == p.taille).then_some(())
                })
                .is_some();
            if !present {
                eprintln!("[import] document préparé introuvable");
                return Err(ECHEC.to_string());
            }
            ecrits.push(d.chemin_relatif.clone());
        }
        return Ok(ecrits);
    }
    if std::fs::create_dir_all(base.join("documents")).is_err() {
        return Err(ECHEC.to_string());
    }
    for d in a_ecrire {
        let ok = payload
            .documents
            .get(d.index)
            .and_then(contenu_document)
            .and_then(|octets| {
                let abs = crate::commands::document::resolve_safe_document_path(base, &d.chemin_relatif).ok()?;
                // Document en clair : privé dès sa création, sans suivre un lien à son nom, durable
                // avant la validation de l'import.
                crate::fichiers_prives::ecrire_fichier_prive(&abs, &octets).ok()
            })
            .is_some();
        if !ok {
            eprintln!("[import] écriture d'un document impossible");
            crate::commands::document::supprimer_fichiers_dans(base, &ecrits);
            // Fichier peut-être partiellement écrit.
            crate::commands::document::supprimer_fichiers_dans(base, std::slice::from_ref(&d.chemin_relatif));
            return Err(ECHEC.to_string());
        }
        ecrits.push(d.chemin_relatif.clone());
    }
    Ok(ecrits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOUR: &str = "2026-12-05";

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation, lieu_utilisation) VALUES (10, 1, 'Arceau', 'Bloc 2');",
        )
        .unwrap();
        conn
    }

    fn payload() -> ExportPayload {
        ExportPayload {
            version: 4,
            etablissements: vec![json!({"id": 1, "denomination": "Clinique"})],
            appareils: vec![json!({"id": 10, "etablissement_id": 1, "designation": "Arceau", "lieu_utilisation": "Bloc 2"})],
            ..Default::default()
        }
    }

    fn panne(id: i64, type_: &str, date: &str, constat: &str) -> serde_json::Value {
        json!({"id": id, "appareil_id": 10, "type_panne": type_, "date_panne": date, "constat": constat})
    }

    fn tous(_: i64) -> bool {
        true
    }

    fn importer_simple(conn: &rusqlite::Connection, p: &ExportPayload, choix: &ChoixMaintenances) -> BilanMaintenances {
        importer(conn, p, JOUR, &tous, &HashMap::new(), choix).unwrap()
    }

    fn compter(conn: &rusqlite::Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn type_normalise_sans_casse_ni_blancs() {
        assert_eq!(type_normalise("  Tube   RX "), "tube rx");
        assert_eq!(type_normalise("TUBE rx"), type_normalise("tube Rx"));
    }

    #[test]
    fn panne_absente_ajoutee_identique_ignoree() {
        let conn = db();
        let mut p = payload();
        p.pannes = vec![panne(1, "Tube", "2026-11-02", "c"), panne(2, "Tube", "2026-11-02", "autre")];
        let b = importer_simple(&conn, &p, &Default::default());
        assert_eq!(b.pannes_ajoutees, 2, "plusieurs pannes le même jour");
        assert_eq!(b.pannes.len(), 2);
        let b = importer_simple(&conn, &p, &Default::default());
        assert_eq!(b.pannes_ajoutees, 0, "réimport : identiques ignorées");
        assert_eq!(compter(&conn, "panne"), 2);
        assert!(analyser(&conn, &p, JOUR).unwrap().is_empty());
    }

    #[test]
    fn panne_differente_en_conflit_gardee_par_defaut_remplacee_si_choisie() {
        let conn = db();
        let mut p = payload();
        p.pannes = vec![panne(1, "Tube", "2026-11-02", "c")];
        importer_simple(&conn, &p, &Default::default());
        p.pannes = vec![panne(1, " TUBE ", "2026-11-02", "constat complété")];
        let conflits = analyser(&conn, &p, JOUR).unwrap();
        assert_eq!(conflits.len(), 1);
        assert_eq!(conflits[0].cle, "panne:10:2026-11-02:tube");
        assert_eq!(conflits[0].actuel, "Tube — c");
        assert_eq!(conflits[0].appareil, "Arceau");
        let vues: Vec<MaintenanceVue> =
            conflits.iter().map(|c| MaintenanceVue { cle: c.cle.clone(), actuel: c.actuel.clone(), importe: c.importe.clone() }).collect();
        let garde = ChoixMaintenances { maintenances_importees: vec![], maintenances_vues: vues.clone() };
        verifier_choix(&conflits, &garde).unwrap();
        let b = importer_simple(&conn, &p, &garde);
        assert_eq!((b.pannes_ajoutees, b.remplacees), (0, 0));
        let constat: String = conn.query_row("SELECT constat FROM panne", [], |r| r.get(0)).unwrap();
        assert_eq!(constat, "c");
        let choix = ChoixMaintenances { maintenances_importees: vec![conflits[0].cle.clone()], maintenances_vues: vues };
        let b = importer_simple(&conn, &p, &choix);
        assert_eq!(b.remplacees, 1);
        let constat: String = conn.query_row("SELECT constat FROM panne", [], |r| r.get(0)).unwrap();
        assert_eq!(constat, "constat complété");
        assert_eq!(compter(&conn, "panne"), 1);
    }

    #[test]
    fn verifier_choix_refuse_une_difference_non_vue_ou_inconnue() {
        let c = ConflitMaintenance { cle: "preventive:10:2026-01-01".into(), appareil: "A".into(), libelle: "L".into(), actuel: "a".into(), importe: "b".into() };
        assert_eq!(verifier_choix(std::slice::from_ref(&c), &Default::default()).unwrap_err(), MAINTENANCES_MODIFIEES);
        let vue = MaintenanceVue { cle: c.cle.clone(), actuel: "a".into(), importe: "b".into() };
        let choix = ChoixMaintenances { maintenances_importees: vec!["autre".into()], maintenances_vues: vec![vue] };
        assert!(verifier_choix(&[c], &choix).is_err());
        assert!(verifier_choix(&[], &Default::default()).is_ok());
    }

    #[test]
    fn preventive_conflit_et_lignes_invalides_non_importees() {
        let conn = db();
        let mut p = payload();
        p.maintenances_preventives = vec![
            json!({"id": 1, "appareil_id": 10, "date_maintenance": "2026-01-10", "constat": "RAS", "intervenant": null}),
            json!({"id": 2, "appareil_id": 10, "date_maintenance": "2030-01-10"}),
            json!({"id": 3, "appareil_id": 10, "date_maintenance": "2026-01-11", "constat": 5}),
        ];
        let b = importer_simple(&conn, &p, &Default::default());
        assert_eq!((b.preventives_ajoutees, b.non_importees), (1, 2));
        p.maintenances_preventives = vec![json!({"id": 1, "appareil_id": 10, "date_maintenance": "2026-01-10", "constat": "RAS", "intervenant": "Société X"})];
        let conflits = analyser(&conn, &p, JOUR).unwrap();
        assert_eq!(conflits[0].cle, "preventive:10:2026-01-10");
        assert!(conflits[0].importe.contains("Société X"));
    }

    #[test]
    fn appareil_non_rattache_rien_importe() {
        let conn = db();
        let mut p = payload();
        p.pannes = vec![panne(1, "Tube", "2026-11-02", "c")];
        let b = importer(&conn, &p, JOUR, &|_| false, &HashMap::new(), &Default::default()).unwrap();
        assert_eq!((b.pannes_ajoutees, b.non_importees), (0, 1));
    }

    fn grille_json(verification_id: i64, date: &str, intervenant: &str) -> serde_json::Value {
        let mut g = serde_json::to_value(crate::commands::vt_interne::tests_support::grille(date, "AR")).unwrap();
        g["verification_id"] = json!(verification_id);
        g["appareil_id"] = json!(10);
        g["intervenant"] = json!(intervenant);
        let items: Vec<_> = crate::commands::vt_interne::CODES_ITEMS
            .iter()
            .map(|c| json!({"id": 1, "code": c, "cotation": "AR", "ar_fait_le": "2026-11-20", "ar_commentaire": "ok"}))
            .collect();
        g["items"] = json!(items);
        g
    }

    #[test]
    fn grille_ajoutee_a_la_verification_importee_puis_conflit() {
        let conn = db();
        conn.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (50, 10, 'annuelle_interne', '2026-11-02')", []).unwrap();
        let mut p = payload();
        p.grilles_vt_interne = vec![grille_json(7, "2026-11-02", "M. Martin")];
        let verifs = HashMap::from([(7, 50)]);
        let b = importer(&conn, &p, JOUR, &tous, &verifs, &Default::default()).unwrap();
        assert_eq!(b.grilles_ajoutees, 1);
        let g = &crate::commands::vt_interne::lister_grilles(&conn).unwrap()[0];
        assert_eq!(g.verification_id, 50);
        assert_eq!(g.items[0].ar_fait_le.as_deref(), Some("2026-11-20"));
        assert!(analyser(&conn, &p, JOUR).unwrap().is_empty(), "identique");
        p.grilles_vt_interne = vec![grille_json(7, "2026-11-02", "Mme Durand")];
        let conflits = analyser(&conn, &p, JOUR).unwrap();
        assert_eq!(conflits[0].cle, "vt_interne:10:2026-11-02");
        assert!(conflits[0].importe.contains("Mme Durand"));
        let vues = conflits.iter().map(|c| MaintenanceVue { cle: c.cle.clone(), actuel: c.actuel.clone(), importe: c.importe.clone() }).collect();
        let choix = ChoixMaintenances { maintenances_importees: vec![conflits[0].cle.clone()], maintenances_vues: vues };
        let b = importer(&conn, &p, JOUR, &tous, &verifs, &choix).unwrap();
        assert_eq!(b.remplacees, 1);
        let g = &crate::commands::vt_interne::lister_grilles(&conn).unwrap()[0];
        assert_eq!(g.intervenant, "Mme Durand");
        assert_eq!(g.items.len(), 8);
    }

    #[test]
    fn grille_sans_verification_correspondante_non_importee() {
        let conn = db();
        let mut p = payload();
        p.grilles_vt_interne = vec![grille_json(7, "2026-11-02", "M. Martin")];
        let b = importer_simple(&conn, &p, &Default::default());
        assert_eq!((b.grilles_ajoutees, b.non_importees), (0, 1));
    }

    #[test]
    fn grille_fichier_fait_le_invalide_ignore() {
        let mut g = grille_json(7, "2026-11-02", "M. Martin");
        g["items"][0]["ar_fait_le"] = json!("2026-11-01");
        g["items"][1]["ar_fait_le"] = json!("2027-01-01");
        let f = grille_fichier(&g, JOUR).unwrap();
        assert_eq!(f.items[0].ar_fait_le, None, "avant la vérification");
        assert_eq!(f.items[0].ar_commentaire, None);
        assert_eq!(f.items[1].ar_fait_le, None, "futur");
        assert_eq!(f.items[2].ar_fait_le.as_deref(), Some("2026-11-20"));
        g["reglage_kv"] = json!(-1);
        assert!(grille_fichier(&g, JOUR).is_none());
    }

    #[test]
    fn export_des_documents_lit_les_fichiers_et_compte_les_manquants() {
        let conn = db();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("documents")).unwrap();
        std::fs::write(dir.path().join("documents/a.pdf"), b"%PDF-1.4 a").unwrap();
        conn.execute_batch(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES
               ('appareil', 10, 'notice', 'n.pdf', 'documents/a.pdf'),
               ('appareil', 10, 'autre', 'x.pdf', 'documents/absent.pdf'),
               ('appareil', 10, 'autre2', 'y.pdf', '../hors.pdf');",
        )
        .unwrap();
        let bilan = exporter_documents(&conn, dir.path()).unwrap();
        assert_eq!(bilan.documents.len(), 1);
        assert_eq!(bilan.manquants, 2);
        // Liste seule : le contenu est lu au fil de l'eau par l'écriture de la sauvegarde.
        assert_eq!(bilan.documents[0].chemin_relatif, "documents/a.pdf");
        assert_eq!(bilan.documents[0].meta["nom_fichier"], "n.pdf");
        assert_eq!(bilan.documents[0].meta["type_document"], "notice");
        assert!(bilan.documents[0].meta.get("contenu").is_none());
    }

    #[test]
    fn taille_lisible_octets_ko_et_mo() {
        assert_eq!(taille_lisible(1), "1 octet");
        assert_eq!(taille_lisible(512), "512 octets");
        assert_eq!(taille_lisible(40 * 1024), "40 Ko");
        assert_eq!(taille_lisible(1024 * 1024 + 1024 * 1024 / 2), "1,5 Mo");
    }

    #[test]
    fn export_des_documents_trop_volumineux_ignores_sans_echec() {
        let conn = db();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("documents")).unwrap();
        for (nom, taille) in [("a.pdf", 4), ("gros.pdf", 11), ("b.pdf", 5), ("c.pdf", 3), ("d.pdf", 1)] {
            std::fs::write(dir.path().join("documents").join(nom), vec![b'x'; taille]).unwrap();
            conn.execute(
                "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('appareil', 10, ?1, ?1, ?2)",
                rusqlite::params![nom, format!("documents/{nom}")],
            )
            .unwrap();
        }
        // 10 octets par document : « gros » (11) dépasse la limite par document ; aucune limite
        // totale (lot S) : a, b, c et d sont tous exportés.
        let bilan = exporter_documents_bornes(&conn, dir.path(), 10).unwrap();
        let noms: Vec<&str> = bilan.documents.iter().map(|d| d.meta["nom_fichier"].as_str().unwrap()).collect();
        assert_eq!(noms, vec!["a.pdf", "b.pdf", "c.pdf", "d.pdf"]);
        assert_eq!(
            bilan.trop_volumineux,
            vec!["gros.pdf — Appareil Arceau (Bloc 2) (11 octets, plus de 10 octets à lui seul)"]
        );
        assert_eq!(bilan.manquants, 0);
    }

    #[test]
    fn element_du_document_libelles_lisibles_par_type() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (3, 1, 'DUPONT', 'Léa');
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES (40, 10, 'externe', '2026-03-31', '2026-03-31', 'realise');",
        )
        .unwrap();

        assert_eq!(element_du_document(&conn, "controle_qualite", 40), "Contrôle qualité du 31/03/2026 — Arceau (Bloc 2)");
        assert_eq!(element_du_document(&conn, "travailleur", 3), "Travailleur DUPONT Léa");
        assert_eq!(element_du_document(&conn, "etablissement", 1), "Établissement Clinique");
        assert_eq!(element_du_document(&conn, "preventive", 99), "Maintenance préventive — élément supprimé");
    }

    #[test]
    fn import_des_documents_rattaches_noms_nettoyes_et_chemins_choisis() {
        let conn = db();
        let dir = tempfile::tempdir().unwrap();
        let contenu = general_purpose::STANDARD.encode(b"%PDF-1.4 x");
        let mut p = payload();
        p.documents = vec![
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "notice", "nom_fichier": "../../etc/x.pdf", "contenu": contenu}),
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "notice", "nom_fichier": "doublon.pdf", "contenu": contenu}),
            json!({"entity_type": "appareil", "entity_id": 99, "type_document": "notice", "nom_fichier": "a.pdf", "contenu": contenu}),
            json!({"entity_type": "panne", "entity_id": 1, "type_document": "bon_intervention", "nom_fichier": "b.exe", "contenu": contenu}),
            json!({"entity_type": "panne", "entity_id": 1, "type_document": "bon_intervention", "nom_fichier": "b.pdf", "contenu": "!!"}),
            json!({"entity_type": "panne", "entity_id": 1, "type_document": "rapport", "nom_fichier": "b.pdf", "contenu": contenu}),
            json!({"entity_type": "etablissement", "entity_id": 1, "type_document": "kbis", "nom_fichier": "k.pdf", "contenu": contenu}),
        ];
        let panne_id = crate::commands::maintenance::inserer_panne(
            &conn,
            10,
            &crate::commands::maintenance::verifier_panne("T", "2026-11-02", "c", JOUR).unwrap(),
        )
        .unwrap();
        let etabs = HashMap::from([(1, 1)]);
        let etabs_fichier = HashSet::from([1]);
        let travailleurs = HashSet::new();
        let vide = HashMap::new();
        let pannes = HashMap::from([(1, panne_id)]);
        let ok = |id: i64| id == 10;
        let c = Correspondances {
            etablissements: &etabs,
            etablissements_fichier: &etabs_fichier,
            travailleurs: &travailleurs,
            appareil_ok: &ok,
            controles: &vide,
            verifications: &vide,
            pannes: &pannes,
            preventives: &vide,
        };
        let (a_ecrire, non_importes, deja) = importer_documents(&conn, &p, &c).unwrap();
        assert_eq!(a_ecrire.len(), 2, "notice de l'appareil et K-bis");
        assert_eq!(deja, 1, "même type déjà présent : ignoré");
        assert_eq!(non_importes, 4);
        let noms: Vec<(String, String)> = conn
            .prepare("SELECT nom_fichier, chemin_relatif FROM document ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(noms[0].0, "_.._etc_x.pdf");
        assert!(noms.iter().all(|(_, ch)| ch.starts_with("documents/") && !ch.contains("..") && ch.ends_with(".pdf")));
        let ecrits = ecrire_documents(dir.path(), &p, &a_ecrire).unwrap();
        assert_eq!(std::fs::read(dir.path().join(&ecrits[0])).unwrap(), b"%PDF-1.4 x");
        // Document en clair : privé dès sa création (Unix 0600, Windows DACL protégée).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(dir.path().join(&ecrits[0])).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        #[cfg(target_os = "windows")]
        assert!(crate::fichiers_prives::fichier_prive_pour_test(&dir.path().join(&ecrits[0])));
    }

    /// Sauvegarde par morceaux (lot S) : documents déjà écrits pendant la lecture du flux ; le
    /// fichier préparé devient celui du document, après les mêmes contrôles (extension,
    /// signature, taille), et doit encore être présent au moment de la validation.
    #[test]
    fn import_des_documents_prepares_pendant_la_lecture_du_flux() {
        use crate::commands::sauvegarde_flux::DocumentPrepare;
        let conn = db();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("documents")).unwrap();
        std::fs::write(dir.path().join("documents/p1.pdf"), b"%PDF-1.4 x").unwrap();
        std::fs::write(dir.path().join("documents/p2.pdf"), b"pas un pdf").unwrap();
        let mut p = payload();
        p.documents = vec![
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "notice", "nom_fichier": "n.pdf"}),
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "autre", "nom_fichier": "x.pdf"}),
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "photo", "nom_fichier": "y.pdf"}),
            json!({"entity_type": "appareil", "entity_id": 10, "type_document": "plan", "nom_fichier": "z.png"}),
        ];
        let prep = |chemin: &str, taille: u64, debut: &[u8]| Some(DocumentPrepare { chemin_relatif: chemin.to_string(), taille, debut: debut.to_vec() });
        p.documents_prepares = Some(vec![
            prep("documents/p1.pdf", 10, b"%PDF-1.4"),
            // Fichier « .pdf » dont le contenu n'est pas un PDF : non importé.
            prep("documents/p2.pdf", 10, b"pas un p"),
            // Extension refusée ou document trop gros à la lecture : rien de préparé.
            None,
            // Extension du fichier préparé différente de celle du nom : non importé.
            prep("documents/p1.pdf", 10, b"%PDF-1.4"),
        ]);
        let ok = |id: i64| id == 10;
        let (vide, vide_set, etabs) = (HashMap::new(), HashSet::new(), HashMap::new());
        let c = Correspondances {
            etablissements: &etabs,
            etablissements_fichier: &vide_set,
            travailleurs: &vide_set,
            appareil_ok: &ok,
            controles: &vide,
            verifications: &vide,
            pannes: &vide,
            preventives: &vide,
        };
        let (a_ecrire, non_importes, _) = importer_documents(&conn, &p, &c).unwrap();
        assert_eq!(a_ecrire, vec![DocumentAEcrire { chemin_relatif: "documents/p1.pdf".to_string(), index: 0 }]);
        assert_eq!(non_importes, 3);
        let chemin: String = conn.query_row("SELECT chemin_relatif FROM document", [], |r| r.get(0)).unwrap();
        assert_eq!(chemin, "documents/p1.pdf");
        assert_eq!(ecrire_documents(dir.path(), &p, &a_ecrire).unwrap(), vec!["documents/p1.pdf".to_string()]);
        // Fichier préparé modifié ou disparu avant la validation : import refusé.
        std::fs::write(dir.path().join("documents/p1.pdf"), b"%PDF-1.4 x plus long").unwrap();
        assert_eq!(ecrire_documents(dir.path(), &p, &a_ecrire).unwrap_err(), ECHEC_ECRITURE_DOCUMENTS);
        std::fs::remove_file(dir.path().join("documents/p1.pdf")).unwrap();
        assert_eq!(ecrire_documents(dir.path(), &p, &a_ecrire).unwrap_err(), ECHEC_ECRITURE_DOCUMENTS);
    }

    #[test]
    fn ecriture_echouee_supprime_les_fichiers_deja_ecrits() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = payload();
        p.documents = vec![json!({"contenu": general_purpose::STANDARD.encode(b"abc")}), json!({"contenu": ""})];
        let a_ecrire = vec![
            DocumentAEcrire { chemin_relatif: "documents/1.pdf".into(), index: 0 },
            DocumentAEcrire { chemin_relatif: "documents/2.pdf".into(), index: 1 },
        ];
        assert!(ecrire_documents(dir.path(), &p, &a_ecrire).is_err());
        assert!(!dir.path().join("documents/1.pdf").exists());
    }

    #[test]
    fn bornes() {
        let mut p = payload();
        assert!(verifier_bornes(&p).is_ok());
        p.documents = vec![json!({}); MAX_DOCUMENTS + 1];
        assert_eq!(verifier_bornes(&p).unwrap_err(), TROP_DE_DOCUMENTS);
        p.documents.clear();
        p.pannes = vec![json!({}); MAX_LIGNES + 1];
        assert_eq!(verifier_bornes(&p).unwrap_err(), TROP_DE_LIGNES);
    }

    #[test]
    fn contenu_document_borne() {
        assert!(contenu_document(&json!({"contenu": ""})).is_none());
        assert!(contenu_document(&json!({})).is_none());
        assert!(contenu_document(&json!({"contenu": "A".repeat(DOCUMENT_MAX.div_ceil(3) * 4 + 4)})).is_none());
        assert_eq!(contenu_document(&json!({"contenu": "YWJj"})).unwrap(), b"abc");
    }

    fn correspondances_vides<'a>(
        etabs: &'a HashMap<i64, i64>,
        etabs_fichier: &'a HashSet<i64>,
        vide: &'a HashMap<i64, i64>,
        verifications: &'a HashMap<i64, i64>,
        travailleurs: &'a HashSet<i64>,
        ok: &'a dyn Fn(i64) -> bool,
    ) -> Correspondances<'a> {
        Correspondances {
            etablissements: etabs,
            etablissements_fichier: etabs_fichier,
            travailleurs,
            appareil_ok: ok,
            controles: vide,
            verifications,
            pannes: vide,
            preventives: vide,
        }
    }

    #[test]
    fn importer_documents_rapport_non_pdf_non_importe() {
        let conn = db();
        conn.execute("INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (5, 10, 'triennale_externe', '2026-01-01')", []).unwrap();
        let mut p = payload();
        p.documents = vec![
            json!({"entity_type": "verification", "entity_id": 7, "type_document": "rapport", "nom_fichier": "r.docx", "contenu": general_purpose::STANDARD.encode(b"PK\x03\x04")}),
            json!({"entity_type": "verification", "entity_id": 7, "type_document": "rapport", "nom_fichier": "r.pdf", "contenu": general_purpose::STANDARD.encode(b"PK\x03\x04")}),
        ];
        let (etabs, etabs_fichier, vide, travailleurs) = (HashMap::new(), HashSet::new(), HashMap::new(), HashSet::new());
        let verifications = HashMap::from([(7, 5)]);
        let ok = |_: i64| true;
        let c = correspondances_vides(&etabs, &etabs_fichier, &vide, &verifications, &travailleurs, &ok);

        let (a_ecrire, non_importes, _) = importer_documents(&conn, &p, &c).unwrap();

        assert!(a_ecrire.is_empty());
        assert_eq!(non_importes, 2);
        assert_eq!(compter(&conn, "document"), 0);
    }

    #[test]
    fn importer_documents_etablissement_absent_du_fichier_non_importe() {
        let conn = db();
        let mut p = payload();
        p.etablissements = vec![];
        p.documents = vec![json!({"entity_type": "etablissement", "entity_id": 1, "type_document": "kbis", "nom_fichier": "k.pdf", "contenu": general_purpose::STANDARD.encode(b"%PDF-1.4")})];
        let (etabs, etabs_fichier, vide, travailleurs) = (HashMap::new(), HashSet::new(), HashMap::new(), HashSet::new());
        let ok = |_: i64| true;
        let c = correspondances_vides(&etabs, &etabs_fichier, &vide, &vide, &travailleurs, &ok);

        let (a_ecrire, non_importes, _) = importer_documents(&conn, &p, &c).unwrap();

        assert!(a_ecrire.is_empty());
        assert_eq!(non_importes, 1);
        assert_eq!(compter(&conn, "document"), 0, "le K-bis local de même id n'est jamais pris");
    }

    #[test]
    fn verifier_bornes_trop_de_verifications_refuse() {
        let mut p = payload();
        p.verifications = vec![json!({}); MAX_LIGNES + 1];
        assert_eq!(verifier_bornes(&p).unwrap_err(), TROP_DE_LIGNES);
        p.verifications.truncate(MAX_LIGNES);
        assert!(verifier_bornes(&p).is_ok());
    }
}
