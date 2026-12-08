//! Formation aux appareils (lot G) : une date de formation par couple travailleur ↔ appareil.
//!
//! Décisions de l'utilisateur (05/12/2026), qui remplacent les anciennes compétences par
//! appareil (tables `competence_ref`, `appareil_competence_ref`, `competence_travailleur`,
//! supprimées par la migration 9) :
//! - une seule date de formation par couple, permanente : aucune péremption, aucun rappel,
//!   aucune échéance ; date du jour par défaut, obligatoire, jamais dans le futur ; une
//!   nouvelle saisie remplace la date ; date modifiable et effaçable (« À former ») ;
//! - un appareil assigné sans date de formation : « À former » (Actions, tableau de bord,
//!   compteur de la barre latérale), habilitation « partielle » (`formations_ok`) ; pas dans la
//!   cloche ; un travailleur sans appareil n'a rien d'exigé ;
//! - saisir une formation pour un appareil non assigné l'assigne ; un appareil retiré garde sa
//!   date (plus exigée, retrouvée s'il est réassigné) ; la suppression d'un appareil ou d'un
//!   travailleur supprime ses formations (`ON DELETE CASCADE`) ;
//! - création, modification et effacement tracés dans `journal_acces` (identifiants seulement) ;
//! - import : couple absent de ce poste → date importée ; date différente → étape des
//!   « conflits » (date de ce poste gardée par défaut).

use crate::auth_totp;
use crate::db::DbState;
use serde::{Deserialize, Serialize};

/// Date de formation d'un travailleur à un appareil.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FormationAppareil {
    pub travailleur_id: i64,
    pub appareil_id: i64,
    /// AAAA-MM-JJ.
    pub date_formation: String,
}

/// Travailleur affecté à un appareil, ou formé à cet appareil puis désaffecté (date gardée),
/// avec sa date de formation (fiche appareil).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AffectationFormation {
    pub travailleur_id: i64,
    /// `None` : « À former » (travailleur affecté).
    pub date_formation: Option<String>,
    /// `false` : appareil retiré au travailleur, date de formation gardée.
    pub affecte: bool,
}

/// Couple travailleur ↔ appareil assigné sans date de formation (« À former »).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AFormer {
    pub travailleur_id: i64,
    pub appareil_id: i64,
}

/// Nombre maximal de travailleurs d'une saisie groupée.
pub(crate) const MAX_SAISIE_GROUPEE: usize = 10_000;

const ENREGISTRER: &str = "Impossible d'enregistrer la formation";
const EFFACER: &str = "Impossible d'effacer la formation";

fn aujourd_hui() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Date de formation saisie : obligatoire, valide, jamais dans le futur (jour local).
pub(crate) fn valider_date(date_formation: &str, aujourd_hui: &str) -> Result<String, String> {
    let date = crate::validators::required_date_field("La date de formation", date_formation)?;
    if date.as_str() > aujourd_hui {
        return Err("La date de formation ne peut pas être dans le futur.".to_string());
    }
    Ok(date)
}

/// Formations exigées et présentes : vrai pour un travailleur sans appareil (aucune exigence) ;
/// sinon, vrai seulement si chaque appareil assigné a une date de formation.
/// Lot T : une ancienne affectation entre deux établissements ne compte pas.
pub(crate) fn formations_ok(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        &format!(
            "SELECT NOT EXISTS(
                 SELECT 1 FROM travailleur_appareil ta
                 WHERE ta.travailleur_id = ?1 AND {}
                   AND NOT EXISTS(SELECT 1 FROM formation_appareil f
                                  WHERE f.travailleur_id = ta.travailleur_id AND f.appareil_id = ta.appareil_id))",
            meme_etab("ta")
        ),
        [travailleur_id],
        |r| r.get(0),
    )
}

/// Enregistre (ou remplace) la date de formation de plusieurs travailleurs à un appareil, en une
/// transaction : tout ou rien. Un appareil non assigné à un travailleur lui est assigné.
pub(crate) fn enregistrer_formations(
    conn: &mut rusqlite::Connection,
    travailleur_ids: &[i64],
    appareil_id: i64,
    date_formation: &str,
    aujourd_hui: &str,
) -> Result<(), String> {
    let date = valider_date(date_formation, aujourd_hui)?;
    crate::validators::valider_saisie_formation(travailleur_ids, appareil_id, MAX_SAISIE_GROUPEE)?;
    let err = || {
        crate::validators::db_err(ENREGISTRER, "conflit de données.", "le travailleur ou l'appareil n'existe plus. Rechargez la page.")
    };
    let tx = conn.transaction().map_err(err())?;
    let appareil_existe: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM appareil WHERE id = ?1)", [appareil_id], |r| r.get(0))
        .map_err(err())?;
    if !appareil_existe {
        return Err(format!("{ENREGISTRER} : l'appareil n'existe plus. Rechargez la page."));
    }
    let mut vus = std::collections::HashSet::new();
    for &tid in travailleur_ids {
        if !vus.insert(tid) {
            continue;
        }
        // Lot T : le travailleur doit exister et appartenir à l'établissement de l'appareil.
        let existe = crate::commands::travailleur_appareil::meme_etablissement(&tx, tid, appareil_id).map_err(err())?;
        if !existe {
            return Err(format!("{ENREGISTRER} : un travailleur sélectionné n'existe plus ou appartient à un autre établissement. Rechargez la page."));
        }
        let assigne = tx
            .execute(
                "INSERT OR IGNORE INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, ?2)",
                rusqlite::params![tid, appareil_id],
            )
            .map_err(err())?;
        if assigne == 1 {
            // Affectation créée par la saisie : tracée comme la formation (identifiants seulement).
            crate::db::journaliser(&tx, "CREATION", "travailleur_appareil", Some(tx.last_insert_rowid()), false).map_err(err())?;
        }
        ecrire_formation(&tx, tid, appareil_id, &date).map_err(err())?;
    }
    tx.commit().map_err(err())
}

/// Écrit la date d'un couple (création ou remplacement), tracée dans le journal. Renvoie vrai si
/// la ligne a été créée ou modifiée (même date : rien n'est écrit).
fn ecrire_formation(tx: &rusqlite::Connection, travailleur_id: i64, appareil_id: i64, date: &str) -> rusqlite::Result<bool> {
    use rusqlite::OptionalExtension;
    let existante: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, date_formation FROM formation_appareil WHERE travailleur_id = ?1 AND appareil_id = ?2",
            rusqlite::params![travailleur_id, appareil_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match existante {
        Some((_, actuelle)) if actuelle == date => Ok(false),
        Some((id, _)) => {
            tx.execute("UPDATE formation_appareil SET date_formation = ?2 WHERE id = ?1", rusqlite::params![id, date])?;
            crate::db::journaliser(tx, "MODIFICATION", "formation_appareil", Some(id), false)?;
            Ok(true)
        }
        None => {
            tx.execute(
                "INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (?1, ?2, ?3)",
                rusqlite::params![travailleur_id, appareil_id, date],
            )?;
            crate::db::journaliser(tx, "CREATION", "formation_appareil", Some(tx.last_insert_rowid()), false)?;
            Ok(true)
        }
    }
}

/// Efface la date de formation d'un couple (repasse « À former »). Tracé dans le journal.
pub(crate) fn effacer_formation(conn: &mut rusqlite::Connection, travailleur_id: i64, appareil_id: i64) -> Result<(), String> {
    use rusqlite::OptionalExtension;
    let err = || crate::validators::db_err(EFFACER, "", "");
    let tx = conn.transaction().map_err(err())?;
    let id: Option<i64> = tx
        .query_row(
            "SELECT id FROM formation_appareil WHERE travailleur_id = ?1 AND appareil_id = ?2",
            rusqlite::params![travailleur_id, appareil_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(err())?;
    let Some(id) = id else {
        return Err(format!("{EFFACER} : cette formation n'existe plus. Rechargez la page."));
    };
    tx.execute("DELETE FROM formation_appareil WHERE id = ?1", [id]).map_err(err())?;
    crate::db::journaliser(&tx, "SUPPRESSION", "formation_appareil", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())
}

/// Condition « travailleur et appareil de la ligne `alias` du même établissement » (lot T).
fn meme_etab(alias: &str) -> String {
    crate::commands::travailleur_appareil::sql_meme_etablissement(&format!("{alias}.travailleur_id"), &format!("{alias}.appareil_id"))
}

/// Toutes les dates de formation d'un travailleur (appareils assignés ou non), aux appareils de
/// son établissement (lot T).
pub(crate) fn lister_pour_travailleur(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<FormationAppareil>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT travailleur_id, appareil_id, date_formation FROM formation_appareil f WHERE travailleur_id = ?1 AND {} ORDER BY appareil_id",
        meme_etab("f")
    ))?;
    stmt
        .query_map([travailleur_id], |r| {
            Ok(FormationAppareil { travailleur_id: r.get(0)?, appareil_id: r.get(1)?, date_formation: r.get(2)? })
        })?
        .collect()
}

/// Travailleurs affectés à un appareil avec leur date de formation, puis travailleurs formés à
/// cet appareil mais plus affectés (date gardée au retrait de l'appareil).
pub(crate) fn affectations_appareil(conn: &rusqlite::Connection, appareil_id: i64) -> rusqlite::Result<Vec<AffectationFormation>> {
    // Lot T : seulement les travailleurs de l'établissement de l'appareil.
    let mut stmt = conn.prepare(&format!(
        "SELECT ta.travailleur_id, f.date_formation, 1 FROM travailleur_appareil ta
         LEFT JOIN formation_appareil f ON f.travailleur_id = ta.travailleur_id AND f.appareil_id = ta.appareil_id
         WHERE ta.appareil_id = ?1 AND {}
         UNION ALL
         SELECT f.travailleur_id, f.date_formation, 0 FROM formation_appareil f
         WHERE f.appareil_id = ?1 AND {} AND NOT EXISTS (
             SELECT 1 FROM travailleur_appareil ta WHERE ta.travailleur_id = f.travailleur_id AND ta.appareil_id = f.appareil_id)
         ORDER BY 1",
        meme_etab("ta"),
        meme_etab("f")
    ))?;
    stmt
        .query_map([appareil_id], |r| {
            Ok(AffectationFormation { travailleur_id: r.get(0)?, date_formation: r.get(1)?, affecte: r.get::<_, i64>(2)? == 1 })
        })?
        .collect()
}

/// Couples assignés sans date de formation, travailleur ET appareil dans l'établissement (lot T ;
/// `None` : tous établissements confondus). Une affectation entre deux établissements, antérieure
/// au lot T (impossible désormais), est gardée en base mais n'apparaît dans aucun d'eux : sa
/// formation ne pourrait pas être saisie.
pub(crate) fn a_former(conn: &rusqlite::Connection, etablissement_id: Option<i64>) -> rusqlite::Result<Vec<AFormer>> {
    let mut stmt = conn.prepare(
        "SELECT ta.travailleur_id, ta.appareil_id FROM travailleur_appareil ta
         WHERE NOT EXISTS(SELECT 1 FROM formation_appareil f
                          WHERE f.travailleur_id = ta.travailleur_id AND f.appareil_id = ta.appareil_id)
           AND (?1 IS NULL OR (ta.travailleur_id IN (SELECT id FROM travailleur WHERE etablissement_id = ?1)
                               AND ta.appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1)))
         ORDER BY ta.travailleur_id, ta.appareil_id",
    )?;
    stmt
        .query_map([etablissement_id], |r| Ok(AFormer { travailleur_id: r.get(0)?, appareil_id: r.get(1)? }))?
        .collect()
}

/// Nombre de formations enregistrées pour un appareil (confirmation de suppression).
pub(crate) fn nombre_pour_appareil(conn: &rusqlite::Connection, appareil_id: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM formation_appareil WHERE appareil_id = ?1", [appareil_id], |r| r.get(0))
}

/// Côté d'une suppression qui emporte des formations par `ON DELETE CASCADE`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Cascade {
    Travailleur,
    Appareil,
}

/// Trace dans `journal_acces` (identifiants seulement) chaque formation que la suppression d'un
/// travailleur ou d'un appareil va emporter : à appeler dans la transaction de la suppression,
/// juste avant le `DELETE`. Renvoie le nombre de formations tracées.
pub(crate) fn journaliser_cascade(conn: &rusqlite::Connection, cote: Cascade, id: i64) -> rusqlite::Result<usize> {
    let sql = match cote {
        Cascade::Travailleur => "SELECT id FROM formation_appareil WHERE travailleur_id = ?1 ORDER BY id",
        Cascade::Appareil => "SELECT id FROM formation_appareil WHERE appareil_id = ?1 ORDER BY id",
    };
    let ids = conn.prepare(sql)?.query_map([id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for &f in &ids {
        crate::db::journaliser(conn, "SUPPRESSION", "formation_appareil", Some(f), false)?;
    }
    Ok(ids.len())
}

fn err_lecture() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err("Impossible de lire les formations", "", "")
}

#[tauri::command]
pub async fn formation_set(
    travailleur_ids: Vec<i64>,
    appareil_id: i64,
    date_formation: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    enregistrer_formations(&mut conn, &travailleur_ids, appareil_id, &date_formation, &aujourd_hui())
}

#[tauri::command]
pub async fn formation_delete(
    travailleur_id: i64,
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    effacer_formation(&mut conn, travailleur_id, appareil_id)
}

#[tauri::command]
pub async fn formation_list_for_travailleur(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<FormationAppareil>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_pour_travailleur(&conn, travailleur_id).map_err(err_lecture())
}

#[tauri::command]
pub async fn formation_list_for_appareil(
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<AffectationFormation>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    affectations_appareil(&conn, appareil_id).map_err(err_lecture())
}

#[tauri::command]
pub async fn formation_a_former(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<AFormer>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    a_former(&conn, Some(etablissement_id)).map_err(err_lecture())
}

#[tauri::command]
pub async fn formation_count_for_appareil(
    appareil_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    nombre_pour_appareil(&conn, appareil_id).map_err(err_lecture())
}

// ────────────────────────────────────────────────────────────────────────────
// Sauvegarde chiffrée
// ────────────────────────────────────────────────────────────────────────────

/// Formations exportées (toutes, y compris celles d'un appareil retiré).
pub(crate) fn exporter(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare("SELECT travailleur_id, appareil_id, date_formation FROM formation_appareil ORDER BY id")?;
    stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "travailleur_id": r.get::<_, i64>(0)?,
                "appareil_id": r.get::<_, i64>(1)?,
                "date_formation": r.get::<_, String>(2)?,
            }))
        })?
        .collect()
}

/// Formation d'un fichier d'import, validée : ids présents, date AAAA-MM-JJ existante, pas dans
/// le futur. `None` : ligne invalide (non importée, comptée).
pub(crate) fn formation_fichier(f: &serde_json::Value, aujourd_hui: &str) -> Option<FormationAppareil> {
    let travailleur_id = f["travailleur_id"].as_i64()?;
    let appareil_id = f["appareil_id"].as_i64()?;
    let date = crate::commands::controle_qualite::jour_saisi(f["date_formation"].as_str())
        .filter(|d| crate::validators::validate_date(d).is_ok() && d.as_str() <= aujourd_hui)?;
    Some(FormationAppareil { travailleur_id, appareil_id, date_formation: date })
}

fn date_en_base(conn: &rusqlite::Connection, travailleur_id: i64, appareil_id: i64) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT date_formation FROM formation_appareil WHERE travailleur_id = ?1 AND appareil_id = ?2",
        rusqlite::params![travailleur_id, appareil_id],
        |r| r.get(0),
    )
    .optional()
}

/// Formation dont la date diffère entre ce poste et le fichier, telle qu'affichée à l'étape des
/// conflits.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConflitFormation {
    /// `formation:<travailleur_id>:<appareil_id>`.
    pub cle: String,
    pub travailleur: String,
    pub appareil: String,
    pub date_actuelle: String,
    pub date_importee: String,
}

/// Différence vue par l'utilisateur (renvoyée à la confirmation).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FormationVue {
    pub cle: String,
    pub date_actuelle: String,
    pub date_importee: String,
}

/// Choix de l'utilisateur : formations dont la date du fichier remplace celle de ce poste, et
/// différences affichées.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoixFormations {
    #[serde(default)]
    pub formations_importees: Vec<String>,
    #[serde(default)]
    pub formations_vues: Vec<FormationVue>,
}

pub const FORMATIONS_MODIFIEES: &str = "Import interrompu, aucune donnée n'a été modifiée : les formations aux appareils de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

pub(crate) fn cle(travailleur_id: i64, appareil_id: i64) -> String {
    format!("formation:{travailleur_id}:{appareil_id}")
}

/// Désignation d'un appareil du fichier (étape des conflits), d'après l'index des appareils du
/// fichier par id (`export_import::par_id`).
fn designation_fichier(appareils: &std::collections::HashMap<i64, &serde_json::Value>, appareil_id: i64) -> String {
    appareils
        .get(&appareil_id)
        .and_then(|a| a["designation"].as_str())
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or("(sans désignation)")
        .to_string()
}

/// Différences entre les formations du fichier et celles de ce poste (n'écrit rien) : seulement
/// pour un travailleur et un appareil du fichier reconnus en base (même id, même personne,
/// même appareil). Une seule formation par couple : la première valide du fichier, comme
/// l'import.
pub(crate) fn analyser(
    conn: &rusqlite::Connection,
    payload: &crate::commands::export_import::ExportPayload,
    aujourd_hui: &str,
) -> Result<Vec<ConflitFormation>, String> {
    let err = crate::validators::db_err(
        crate::commands::export_import::IMPORT_FAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
    );
    if payload.formations_appareils.is_empty() {
        return Ok(Vec::new());
    }
    let appareils_reconnus = crate::commands::export_import::appareils_reconnus_en_base(conn, payload)?;
    // Index par id construits une fois : un fichier modifié (beaucoup de travailleurs et de
    // formations) ne fait jamais de recherche linéaire par formation.
    let travailleurs_fichier = crate::commands::export_import::par_id(&payload.travailleurs);
    // Lot T : une fiche d'un autre établissement n'est jamais reconnue (comme l'import).
    let etablissements = crate::commands::export_import::EtablissementsImport::apparier(conn, payload)?;
    let appareils_fichier = crate::commands::export_import::par_id(&payload.appareils);
    let mut conflits = Vec::new();
    let mut travailleurs: std::collections::HashMap<i64, Option<String>> = std::collections::HashMap::new();
    let mut vus = std::collections::HashSet::new();
    for l in &payload.formations_appareils {
        let Some(f) = formation_fichier(l, aujourd_hui) else { continue };
        if !vus.insert((f.travailleur_id, f.appareil_id)) {
            continue;
        }
        if !appareils_reconnus.contains(&f.appareil_id) {
            continue;
        }
        let nom = match travailleurs.entry(f.travailleur_id) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(match travailleurs_fichier.get(&f.travailleur_id).copied() {
                    Some(t) if crate::commands::export_import::travailleur_reconnu_en_base(conn, t, &etablissements)? => {
                        Some(crate::commands::import_delais::nom(t))
                    }
                    _ => None,
                })
            }
        };
        let Some(nom) = nom.clone() else { continue };
        let Some(actuelle) = date_en_base(conn, f.travailleur_id, f.appareil_id).map_err(&err)? else { continue };
        if actuelle != f.date_formation {
            conflits.push(ConflitFormation {
                cle: cle(f.travailleur_id, f.appareil_id),
                travailleur: nom,
                appareil: designation_fichier(&appareils_fichier, f.appareil_id),
                date_actuelle: actuelle,
                date_importee: f.date_formation,
            });
        }
    }
    Ok(conflits)
}

/// Vérifie les choix avant toute écriture de l'import : les différences affichées sont encore
/// celles de la base (`conflits` : analyse refaite au début de l'import), même quand aucune date
/// du fichier n'est choisie — une date gardée puis effacée ou modifiée sur ce poste depuis
/// l'analyse ne laisse pas passer la date du fichier (revue de correction du lot G).
pub(crate) fn verifier_choix(conflits: &[ConflitFormation], choix: &ChoixFormations) -> Result<(), String> {
    let actuels: Vec<FormationVue> = conflits
        .iter()
        .map(|c| FormationVue { cle: c.cle.clone(), date_actuelle: c.date_actuelle.clone(), date_importee: c.date_importee.clone() })
        .collect();
    if actuels != choix.formations_vues || choix.formations_importees.iter().any(|k| !conflits.iter().any(|c| &c.cle == k)) {
        return Err(FORMATIONS_MODIFIEES.to_string());
    }
    Ok(())
}

/// Résultat de l'import d'une formation.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ImportFormation {
    Ajoutee,
    /// Même date : rien à faire.
    Identique,
    /// Date différente, date du fichier choisie à l'étape des conflits.
    Remplacee,
    /// Date différente, date de ce poste gardée.
    Gardee,
}

/// Importe une formation validée (`formation_fichier`) pour un travailleur et un appareil de la
/// base. `remplacer` : date du fichier choisie à l'étape des conflits. N'assigne jamais
/// l'appareil (les affectations sont importées à part).
pub(crate) fn importer_formation(tx: &rusqlite::Connection, f: &FormationAppareil, remplacer: bool) -> rusqlite::Result<ImportFormation> {
    match date_en_base(tx, f.travailleur_id, f.appareil_id)? {
        None => {
            tx.execute(
                "INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (?1, ?2, ?3)",
                rusqlite::params![f.travailleur_id, f.appareil_id, f.date_formation],
            )?;
            crate::db::journaliser(tx, "CREATION", "formation_appareil", Some(tx.last_insert_rowid()), false)?;
            Ok(ImportFormation::Ajoutee)
        }
        Some(d) if d == f.date_formation => Ok(ImportFormation::Identique),
        Some(_) if remplacer => {
            ecrire_formation(tx, f.travailleur_id, f.appareil_id, &f.date_formation)?;
            Ok(ImportFormation::Remplacee)
        }
        Some(_) => Ok(ImportFormation::Gardee),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUJ: &str = "2026-12-05";

    fn base() -> rusqlite::Connection {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut conn).unwrap();
        conn.execute("INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E')", []).unwrap();
        conn.execute("DELETE FROM travailleur", []).unwrap();
        conn.execute("DELETE FROM appareil", []).unwrap();
        conn.execute("INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (1, 1, 'Dupont', 'Jean')", []).unwrap();
        conn.execute("INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (2, 1, 'Martin', 'Léa')", []).unwrap();
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation) VALUES (50, 1, 'Arceau')", []).unwrap();
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation) VALUES (51, 1, 'Scanner')", []).unwrap();
        conn
    }

    fn compte(conn: &rusqlite::Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn date(conn: &rusqlite::Connection, t: i64, a: i64) -> Option<String> {
        date_en_base(conn, t, a).unwrap()
    }

    #[test]
    fn valider_date_obligatoire_valide_et_pas_dans_le_futur() {
        assert_eq!(valider_date(" 2026-12-05 ", AUJ).unwrap(), "2026-12-05");
        assert!(valider_date("", AUJ).unwrap_err().contains("La date de formation"));
        assert!(valider_date("2026-02-30", AUJ).is_err());
        assert_eq!(valider_date("2026-12-06", AUJ).unwrap_err(), "La date de formation ne peut pas être dans le futur.");
    }

    #[test]
    fn formations_ok_sans_appareil_vrai_puis_exige_chaque_appareil_assigne() {
        let mut conn = base();
        assert!(formations_ok(&conn, 1).unwrap(), "sans appareil : rien d'exigé");
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (1, 50), (1, 51)", []).unwrap();
        assert!(!formations_ok(&conn, 1).unwrap());
        enregistrer_formations(&mut conn, &[1], 50, "2026-01-10", AUJ).unwrap();
        assert!(!formations_ok(&conn, 1).unwrap(), "un appareil reste à former");
        enregistrer_formations(&mut conn, &[1], 51, "2026-01-11", AUJ).unwrap();
        assert!(formations_ok(&conn, 1).unwrap());
        // Formation d'un appareil retiré : gardée, plus exigée ; retrouvée s'il est réassigné.
        conn.execute("DELETE FROM travailleur_appareil WHERE travailleur_id = 1 AND appareil_id = 51", []).unwrap();
        assert!(formations_ok(&conn, 1).unwrap());
        assert_eq!(date(&conn, 1, 51).as_deref(), Some("2026-01-11"), "date conservée après le retrait");
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (1, 51)", []).unwrap();
        assert!(formations_ok(&conn, 1).unwrap(), "réassigné : la date compte de nouveau");
    }

    #[test]
    fn saisie_groupee_assigne_l_appareil_et_remplace_la_date_en_une_transaction() {
        let mut conn = base();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (1, 50)", []).unwrap();
        enregistrer_formations(&mut conn, &[1, 2, 2], 50, "2026-03-01", AUJ).unwrap();
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE appareil_id = 50"), 2, "travailleur 2 assigné");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 2, "doublon ignoré");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'formation_appareil' AND operation = 'CREATION'"), 2);
        enregistrer_formations(&mut conn, &[1], 50, "2026-04-01", AUJ).unwrap();
        assert_eq!(date(&conn, 1, 50).as_deref(), Some("2026-04-01"), "nouvelle saisie : remplace");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'formation_appareil' AND operation = 'MODIFICATION'"), 1);
        enregistrer_formations(&mut conn, &[1], 50, "2026-04-01", AUJ).unwrap();
        assert_eq!(
            compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'formation_appareil' AND operation = 'MODIFICATION'"),
            1,
            "même date : rien"
        );
        // Travailleur inexistant : rien n'est écrit (tout ou rien).
        let err = enregistrer_formations(&mut conn, &[2, 99], 51, "2026-04-01", AUJ).unwrap_err();
        assert!(err.contains("n'existe plus"), "{err}");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil WHERE appareil_id = 51"), 0);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE appareil_id = 51"), 0);
        assert!(enregistrer_formations(&mut conn, &[1], 99, "2026-04-01", AUJ).unwrap_err().contains("l'appareil n'existe plus"));
        assert!(enregistrer_formations(&mut conn, &[], 50, "2026-04-01", AUJ).unwrap_err().contains("au moins un travailleur"));
        assert!(enregistrer_formations(&mut conn, &[1], 50, "2026-12-06", AUJ).unwrap_err().contains("futur"));
    }

    #[test]
    fn effacer_repasse_a_former_et_journalise() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        effacer_formation(&mut conn, 1, 50).unwrap();
        assert_eq!(date(&conn, 1, 50), None);
        assert!(!formations_ok(&conn, 1).unwrap(), "appareil toujours assigné : à former");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'formation_appareil' AND operation = 'SUPPRESSION'"), 1);
        assert!(effacer_formation(&mut conn, 1, 50).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn listes_a_former_affectations_et_cascade_a_la_suppression() {
        let mut conn = base();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (1, 50), (2, 50), (2, 51)", []).unwrap();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        assert_eq!(
            a_former(&conn, None).unwrap(),
            vec![AFormer { travailleur_id: 2, appareil_id: 50 }, AFormer { travailleur_id: 2, appareil_id: 51 }]
        );
        assert_eq!(
            affectations_appareil(&conn, 50).unwrap(),
            vec![
                AffectationFormation { travailleur_id: 1, date_formation: Some("2026-03-01".into()), affecte: true },
                AffectationFormation { travailleur_id: 2, date_formation: None, affecte: true },
            ]
        );
        conn.execute("DELETE FROM travailleur_appareil WHERE travailleur_id = 1 AND appareil_id = 50", []).unwrap();
        assert_eq!(
            affectations_appareil(&conn, 50).unwrap(),
            vec![
                AffectationFormation { travailleur_id: 1, date_formation: Some("2026-03-01".into()), affecte: false },
                AffectationFormation { travailleur_id: 2, date_formation: None, affecte: true },
            ],
            "appareil retiré : date gardée, travailleur non affecté"
        );
        assert_eq!(lister_pour_travailleur(&conn, 1).unwrap().len(), 1);
        assert_eq!(nombre_pour_appareil(&conn, 50).unwrap(), 1);
        conn.execute("DELETE FROM appareil WHERE id = 50", []).unwrap();
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 0, "cascade appareil");
        enregistrer_formations(&mut conn, &[1], 51, "2026-03-01", AUJ).unwrap();
        conn.execute("DELETE FROM travailleur WHERE id = 1", []).unwrap();
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 0, "cascade travailleur");
    }

    #[test]
    fn formation_fichier_refuse_ids_absents_date_invalide_ou_future() {
        let ok = serde_json::json!({"travailleur_id": 1, "appareil_id": 50, "date_formation": " 2026-03-01 "});
        assert_eq!(formation_fichier(&ok, AUJ).unwrap().date_formation, "2026-03-01");
        for l in [
            serde_json::json!({"appareil_id": 50, "date_formation": "2026-03-01"}),
            serde_json::json!({"travailleur_id": 1, "date_formation": "2026-03-01"}),
            serde_json::json!({"travailleur_id": 1, "appareil_id": 50}),
            serde_json::json!({"travailleur_id": 1, "appareil_id": 50, "date_formation": "2026-02-30"}),
            serde_json::json!({"travailleur_id": 1, "appareil_id": 50, "date_formation": "2027-01-01"}),
        ] {
            assert!(formation_fichier(&l, AUJ).is_none(), "{l}");
        }
    }

    #[test]
    fn importer_formation_ajoute_ignore_identique_garde_ou_remplace() {
        let conn = base();
        let f = |d: &str| FormationAppareil { travailleur_id: 1, appareil_id: 50, date_formation: d.into() };
        assert_eq!(importer_formation(&conn, &f("2026-03-01"), false).unwrap(), ImportFormation::Ajoutee);
        assert_eq!(importer_formation(&conn, &f("2026-03-01"), false).unwrap(), ImportFormation::Identique);
        assert_eq!(importer_formation(&conn, &f("2026-04-01"), false).unwrap(), ImportFormation::Gardee);
        assert_eq!(date(&conn, 1, 50).as_deref(), Some("2026-03-01"));
        assert_eq!(importer_formation(&conn, &f("2026-04-01"), true).unwrap(), ImportFormation::Remplacee);
        assert_eq!(date(&conn, 1, 50).as_deref(), Some("2026-04-01"));
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil"), 0, "l'import d'une formation n'assigne pas");
    }

    #[test]
    fn verifier_choix_refuse_une_formation_modifiee_depuis_l_analyse() {
        let c = ConflitFormation {
            cle: cle(1, 50),
            travailleur: "Jean Dupont".into(),
            appareil: "Arceau".into(),
            date_actuelle: "2026-03-01".into(),
            date_importee: "2026-04-01".into(),
        };
        let vue = FormationVue { cle: c.cle.clone(), date_actuelle: c.date_actuelle.clone(), date_importee: c.date_importee.clone() };
        let gardee = ChoixFormations { formations_importees: vec![], formations_vues: vec![vue.clone()] };
        assert!(verifier_choix(std::slice::from_ref(&c), &gardee).is_ok(), "date du poste gardée, rien de modifié");
        assert_eq!(
            verifier_choix(std::slice::from_ref(&c), &ChoixFormations::default()).unwrap_err(),
            FORMATIONS_MODIFIEES,
            "conflit apparu depuis l'analyse : refusé même sans date importée choisie"
        );
        assert_eq!(verifier_choix(&[], &gardee).unwrap_err(), FORMATIONS_MODIFIEES, "date gardée puis effacée depuis l'analyse");
        let choix = ChoixFormations { formations_importees: vec![c.cle.clone()], formations_vues: vec![vue] };
        assert!(verifier_choix(std::slice::from_ref(&c), &choix).is_ok());
        let autre = ConflitFormation { date_actuelle: "2026-02-01".into(), ..c.clone() };
        assert_eq!(verifier_choix(&[autre], &choix).unwrap_err(), FORMATIONS_MODIFIEES);
        assert_eq!(verifier_choix(&[], &choix).unwrap_err(), FORMATIONS_MODIFIEES);
    }

    const SUPPRESSIONS_FORMATION: &str =
        "SELECT COUNT(*) FROM journal_acces WHERE entite = 'formation_appareil' AND operation = 'SUPPRESSION'";

    #[test]
    fn supprimer_appareil_avec_formations_une_entree_de_journal_par_formation_emportee() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1, 2], 50, "2026-03-01", AUJ).unwrap();
        enregistrer_formations(&mut conn, &[1], 51, "2026-03-01", AUJ).unwrap();

        crate::commands::appareil::supprimer_appareil(&mut conn, 50).unwrap();

        assert_eq!(compte(&conn, SUPPRESSIONS_FORMATION), 2);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 1, "seules celles de l'appareil 50 sont emportées");
    }

    #[test]
    fn supprimer_appareil_sans_formation_aucune_entree_de_formation() {
        let mut conn = base();

        crate::commands::appareil::supprimer_appareil(&mut conn, 51).unwrap();

        assert_eq!(compte(&conn, SUPPRESSIONS_FORMATION), 0);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM appareil WHERE id = 51"), 0);
    }

    #[test]
    fn supprimer_travailleur_avec_formations_journal_du_travailleur_et_de_ses_formations() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        enregistrer_formations(&mut conn, &[1, 2], 51, "2026-03-01", AUJ).unwrap();

        crate::commands::travailleur::supprimer_travailleur(&mut conn, 1).unwrap();

        assert_eq!(compte(&conn, SUPPRESSIONS_FORMATION), 2);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'travailleur' AND operation = 'SUPPRESSION' AND entite_id = 1"), 1);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 1);
    }

    /// Fait échouer toute écriture dans `journal_acces` (journal plein, verrouillé…).
    fn journal_en_echec(conn: &rusqlite::Connection) {
        conn.execute_batch(
            "CREATE TEMP TRIGGER journal_refuse BEFORE INSERT ON journal_acces BEGIN SELECT RAISE(ABORT, 'journal'); END;",
        )
        .unwrap();
    }

    #[test]
    fn journaliser_insertion_refusee_renvoie_l_erreur() {
        let conn = base();
        journal_en_echec(&conn);

        assert!(crate::db::journaliser(&conn, "CREATION", "formation_appareil", Some(1), false).is_err());
    }

    #[test]
    fn supprimer_appareil_trace_la_suppression_de_l_appareil() {
        let mut conn = base();

        crate::commands::appareil::supprimer_appareil(&mut conn, 51).unwrap();

        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'appareil' AND operation = 'SUPPRESSION' AND entite_id = 51"), 1);
    }

    #[test]
    fn supprimer_appareil_inexistant_refuse_sans_trace() {
        let mut conn = base();

        let err = crate::commands::appareil::supprimer_appareil(&mut conn, 99).unwrap_err();

        assert!(err.contains("n'existe plus"), "{err}");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces"), 0);
    }

    #[test]
    fn supprimer_appareil_journal_en_echec_rien_n_est_supprime() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        journal_en_echec(&conn);

        assert!(crate::commands::appareil::supprimer_appareil(&mut conn, 50).is_err());

        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM appareil WHERE id = 50"), 1);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 1);
    }

    #[test]
    fn supprimer_travailleur_inexistant_refuse_sans_trace() {
        let mut conn = base();

        let err = crate::commands::travailleur::supprimer_travailleur(&mut conn, 99).unwrap_err();

        assert!(err.contains("n'existe plus"), "{err}");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces"), 0);
    }

    #[test]
    fn supprimer_travailleur_journal_en_echec_rien_n_est_supprime() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        journal_en_echec(&conn);

        assert!(crate::commands::travailleur::supprimer_travailleur(&mut conn, 1).is_err());

        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur WHERE id = 1"), 1);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 1);
    }

    #[test]
    fn enregistrer_formations_affectation_creee_tracee_seulement_si_nouvelle() {
        let mut conn = base();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (1, 50)", []).unwrap();

        enregistrer_formations(&mut conn, &[1, 2], 50, "2026-03-01", AUJ).unwrap();

        assert_eq!(
            compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'travailleur_appareil' AND operation = 'CREATION'"),
            1,
            "seul le travailleur 2, assigné par la saisie"
        );
    }

    #[test]
    fn enregistrer_formations_journal_en_echec_rien_n_est_ecrit() {
        let mut conn = base();
        journal_en_echec(&conn);

        assert!(enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).is_err());

        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 0);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil"), 0);
    }

    #[test]
    fn enregistrer_formations_ids_non_positifs_refuses() {
        let mut conn = base();

        assert!(enregistrer_formations(&mut conn, &[0], 50, "2026-03-01", AUJ).unwrap_err().contains("n'existe plus"));
        assert!(enregistrer_formations(&mut conn, &[1], -1, "2026-03-01", AUJ).unwrap_err().contains("l'appareil n'existe plus"));
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil"), 0);
    }

    #[test]
    fn effacer_formation_journal_en_echec_date_gardee() {
        let mut conn = base();
        enregistrer_formations(&mut conn, &[1], 50, "2026-03-01", AUJ).unwrap();
        journal_en_echec(&conn);

        assert!(effacer_formation(&mut conn, 1, 50).is_err());

        assert_eq!(date(&conn, 1, 50).as_deref(), Some("2026-03-01"));
    }

    #[test]
    fn supprimer_travailleur_purge_ses_documents() {
        let mut conn = base();
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('travailleur', 1, 'aptitude', 'a.pdf', 'documents/a.pdf')",
            [],
        )
        .unwrap();

        let fichiers = crate::commands::travailleur::supprimer_travailleur(&mut conn, 1).unwrap();

        assert_eq!(fichiers, vec!["documents/a.pdf".to_string()]);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM document"), 0);
    }
}
