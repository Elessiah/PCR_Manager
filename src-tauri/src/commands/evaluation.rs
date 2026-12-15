//! Évaluation des compétences par grille (lot F).
//!
//! Une grille fixe de 14 items (modèle « Certificat d'habilitation au poste de travail »),
//! commune à toutes les fonctions et à tous les appareils. Chaque item est coté A (acquis),
//! E (en cours), N (non acquis) ou NV (non vu). Chaque item enregistré garde son code stable et
//! une copie de son libellé et de sa section.
//!
//! Décisions de l'utilisateur (05/12/2026) :
//! - une évaluation se modifie (date et cotations) et se supprime ; les deux sont tracées dans
//!   le journal ; une seule évaluation par travailleur et par date ;
//! - une grille incomplète s'enregistre en **brouillon** : un brouillon ne compte dans aucun
//!   statut ni compteur tant qu'il n'est pas terminé, et ne s'exporte pas en PDF ;
//! - le travailleur est « habilité au poste » si tous les items de sa dernière évaluation
//!   terminée sont « A » ; pour un travailleur affecté à au moins un appareil, les compétences
//!   ne sont valides (`competences_ok`) que dans ce cas : « Non évalué » ou un item à acquérir
//!   rend l'habilitation « partielle » et crée une action (Actions, tableau de bord, barre
//!   latérale). Un travailleur sans appareil n'a que l'affichage (règle C3). Pas d'échéance.
//! - import : clé (travailleur, date) ; absente : ajoutée ; identique : ignorée ; cotations
//!   différentes : étape des « conflits » (valeur de ce poste gardée par défaut).

use crate::auth_totp;
use crate::db::DbState;
use serde::{Deserialize, Serialize};

/// Identifiant de la grille (enregistré avec chaque évaluation).
pub const GRILLE_CODE: &str = "manipulateur_ci_v1";

/// Cotations possibles, dans l'ordre des colonnes de la grille.
pub const COTATIONS: [&str; 4] = ["A", "E", "N", "NV"];

pub struct ItemGrille {
    pub code: &'static str,
    pub section: &'static str,
    pub libelle: &'static str,
}

const fn item(code: &'static str, section: &'static str, libelle: &'static str) -> ItemGrille {
    ItemGrille { code, section, libelle }
}

const SUIVIS: &str = "Suivis dosimétriques";
const SALLE: &str = "En salle d'intervention";
const QUALITE: &str = "Démarche qualité";

/// Les 14 items de la grille, dans l'ordre (même liste que `src/lib/evaluationGrille.ts`).
pub const ITEMS: [ItemGrille; 14] = [
    item("dosimetre_passif", SUIVIS, "Porter son dosimètre passif"),
    item("dosimetre_operationnel", SUIVIS, "Porter son dosimètre opérationnel"),
    item("epi", SUIVIS, "Porter les EPI"),
    item("mise_sous_tension", SALLE, "Mise sous tension et hors tension de l'appareil"),
    item("mise_en_marche", SALLE, "Mise en marche de l'appareil"),
    item("enregistrement_patient", SALLE, "Enregistrer le patient à la console après vérification de son identité"),
    item(
        "patients_a_risques",
        SALLE,
        "Détecter les patients à risques (femme enceinte, examens RX itératifs, patient en surpoids, radiosensibilité spécifique)",
    ),
    item(
        "protocole_acquisition",
        SALLE,
        "Vérifier que le protocole d'acquisition de l'appareil est adapté pendant toute la durée de l'examen",
    ),
    item("dose_patient", SALLE, "Tracer la dose patient dans HM Bloc per-opératoire et Atout cœur"),
    item(
        "depassements_dose_patients",
        SALLE,
        "Détecter les dépassements de dose patients et les tracer dans le tableau de suivi",
    ),
    item("arrets_urgence", SALLE, "Connaître les emplacements des arrêts d'urgence"),
    item(
        "evenement_significatif",
        QUALITE,
        "Savoir identifier un évènement significatif en radioprotection et le signaler en utilisant le protocole ESR",
    ),
    item(
        "protocoles_actes",
        QUALITE,
        "Savoir chercher les protocoles d'actes courants en cardiologie interventionnelle",
    ),
    item("tracer_depassements", QUALITE, "Savoir tracer les dépassements de dose dans le tableau de suivi"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluationItem {
    pub code: String,
    pub section: String,
    pub libelle: String,
    pub ordre: i64,
    pub cotation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Evaluation {
    pub id: i64,
    pub travailleur_id: i64,
    pub date_evaluation: String,
    pub grille: String,
    /// Grille incomplète enregistrée en brouillon (ne compte nulle part, pas de PDF).
    pub brouillon: bool,
    pub created_at: String,
    /// Items cotés (un brouillon peut en avoir moins de 14).
    pub items: Vec<EvaluationItem>,
}

/// Dernière évaluation terminée d'un travailleur (Actions, tableau de bord, barre latérale).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvaluationResume {
    pub travailleur_id: i64,
    pub evaluation_id: i64,
    pub date_evaluation: String,
    /// Libellés des items qui ne sont pas « A » (vide : habilité au poste).
    pub non_acquis: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CotationSaisie {
    pub code: String,
    pub cotation: String,
}

/// Vérifie une saisie : date valide et pas dans le futur (jour local), chaque item coté au plus
/// une fois avec A / E / N / NV ; tous les items cotés, sauf pour un brouillon. Renvoie la date
/// nettoyée et les cotations dans l'ordre de la grille (`None` : item non coté, brouillon).
pub(crate) fn valider_saisie(
    date_evaluation: &str,
    items: &[CotationSaisie],
    brouillon: bool,
    aujourd_hui: &str,
) -> Result<(String, Vec<Option<&'static str>>), String> {
    let date = crate::validators::required_date_field("La date de l'évaluation", date_evaluation)?;
    if date.as_str() > aujourd_hui {
        return Err("La date de l'évaluation ne peut pas être dans le futur.".to_string());
    }
    let mut cotations: Vec<Option<&'static str>> = vec![None; ITEMS.len()];
    for saisie in items {
        let Some(idx) = ITEMS.iter().position(|i| i.code == saisie.code) else {
            return Err("La grille a changé : rechargez la page puis saisissez de nouveau l'évaluation.".to_string());
        };
        let Some(cotation) = COTATIONS.iter().find(|c| **c == saisie.cotation.trim()) else {
            return Err(format!(
                "Cotation invalide pour « {} » : choisissez A, E, N ou NV.",
                ITEMS[idx].libelle
            ));
        };
        if cotations[idx].is_some() {
            return Err(format!("L'item « {} » est coté deux fois.", ITEMS[idx].libelle));
        }
        cotations[idx] = Some(cotation);
    }
    let manquants = cotations.iter().filter(|c| c.is_none()).count();
    if manquants > 0 && !brouillon {
        return Err(format!(
            "Cotez tous les items de la grille avant d'enregistrer ({manquants} item{} sans cotation), ou enregistrez l'évaluation en brouillon.",
            if manquants > 1 { "s" } else { "" }
        ));
    }
    Ok((date, cotations))
}

pub const DATE_PRISE: &str = "Une évaluation de ce travailleur existe déjà à cette date : modifiez-la dans l'historique plutôt que d'en créer une nouvelle.";
const ENREGISTRER: &str = "Impossible d'enregistrer l'évaluation";

fn err_enregistrer() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(ENREGISTRER, DATE_PRISE_COURT, "le travailleur n'existe plus. Rechargez la page.")
}
const DATE_PRISE_COURT: &str = "une évaluation de ce travailleur existe déjà à cette date ; modifiez-la plutôt que d'en créer une nouvelle.";

/// Une autre évaluation du travailleur (que `sauf`) existe-t-elle à cette date ?
fn date_prise(conn: &rusqlite::Connection, travailleur_id: i64, date: &str, sauf: Option<i64>) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM evaluation WHERE travailleur_id = ?1 AND date_evaluation = ?2 AND id IS NOT ?3)",
        rusqlite::params![travailleur_id, date, sauf],
        |r| r.get(0),
    )
}

/// Écrit les items cotés d'une évaluation (ordre de la grille).
fn ecrire_items(tx: &rusqlite::Connection, evaluation_id: i64, cotations: &[Option<&'static str>]) -> rusqlite::Result<()> {
    for (ordre, (item, cotation)) in ITEMS.iter().zip(cotations).enumerate() {
        let Some(cotation) = cotation else { continue };
        tx.execute(
            "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![evaluation_id, item.code, item.section, item.libelle, ordre as i64 + 1, cotation],
        )?;
    }
    Ok(())
}

/// Enregistre une évaluation (une transaction : l'évaluation et ses items, ou rien).
pub(crate) fn creer_evaluation(
    conn: &mut rusqlite::Connection,
    travailleur_id: i64,
    date_evaluation: &str,
    items: &[CotationSaisie],
    brouillon: bool,
    aujourd_hui: &str,
) -> Result<Evaluation, String> {
    let (date, cotations) = valider_saisie(date_evaluation, items, brouillon, aujourd_hui)?;
    let err = err_enregistrer;
    let tx = conn.transaction().map_err(err())?;
    let avant = crate::db::compteur_suivi(&tx).map_err(err())?;
    let existe: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM travailleur WHERE id = ?1)", [travailleur_id], |r| r.get(0))
        .map_err(err())?;
    if !existe {
        return Err(format!("{ENREGISTRER} : le travailleur n'existe plus. Rechargez la page."));
    }
    if date_prise(&tx, travailleur_id, &date, None).map_err(err())? {
        return Err(DATE_PRISE.to_string());
    }
    tx.execute(
        "INSERT INTO evaluation (travailleur_id, date_evaluation, grille, brouillon) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![travailleur_id, date, GRILLE_CODE, brouillon],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    ecrire_items(&tx, id, &cotations).map_err(err())?;
    crate::db::compter_une_ecriture(&tx, avant).map_err(err())?;
    crate::db::log_acces(&tx, "CREATION", "evaluation", Some(id), false);
    tx.commit().map_err(err())?;
    lire_evaluation(conn, id).map_err(err())?.ok_or_else(|| format!("{ENREGISTRER} : rechargez la page."))
}

const N_EXISTE_PLUS: &str = "cette évaluation n'existe plus. Rechargez la page.";

/// Modifie la date, les cotations et l'état (brouillon / terminée) d'une évaluation (une
/// transaction). Tracé dans le journal.
pub(crate) fn modifier_evaluation(
    conn: &mut rusqlite::Connection,
    id: i64,
    date_evaluation: &str,
    items: &[CotationSaisie],
    brouillon: bool,
    aujourd_hui: &str,
) -> Result<Evaluation, String> {
    use rusqlite::OptionalExtension;
    let (date, cotations) = valider_saisie(date_evaluation, items, brouillon, aujourd_hui)?;
    let err = err_enregistrer;
    let tx = conn.transaction().map_err(err())?;
    let travailleur_id: Option<i64> = tx
        .query_row("SELECT travailleur_id FROM evaluation WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(err())?;
    let Some(travailleur_id) = travailleur_id else {
        return Err(format!("{ENREGISTRER} : {N_EXISTE_PLUS}"));
    };
    if date_prise(&tx, travailleur_id, &date, Some(id)).map_err(err())? {
        return Err(DATE_PRISE.to_string());
    }
    let avant = crate::db::compteur_suivi(&tx).map_err(err())?;
    // La grille de l'évaluation devient la grille actuelle (items réécrits).
    tx.execute(
        "UPDATE evaluation SET date_evaluation = ?2, grille = ?3, brouillon = ?4 WHERE id = ?1",
        rusqlite::params![id, date, GRILLE_CODE, brouillon],
    )
    .map_err(err())?;
    tx.execute("DELETE FROM evaluation_item WHERE evaluation_id = ?1", [id]).map_err(err())?;
    ecrire_items(&tx, id, &cotations).map_err(err())?;
    crate::db::compter_une_ecriture(&tx, avant).map_err(err())?;
    crate::db::log_acces(&tx, "MODIFICATION", "evaluation", Some(id), false);
    tx.commit().map_err(err())?;
    lire_evaluation(conn, id).map_err(err())?.ok_or_else(|| format!("{ENREGISTRER} : rechargez la page."))
}

/// Supprime une évaluation et ses items. Tracé dans le journal.
pub(crate) fn supprimer_evaluation(conn: &mut rusqlite::Connection, id: i64) -> Result<(), String> {
    const ACTION: &str = "Impossible de supprimer l'évaluation";
    let err = || crate::validators::db_err(ACTION, "", "");
    let tx = conn.transaction().map_err(err())?;
    let n = tx.execute("DELETE FROM evaluation WHERE id = ?1", [id]).map_err(err())?;
    if n == 0 {
        return Err(format!("{ACTION} : {N_EXISTE_PLUS}"));
    }
    crate::db::log_acces(&tx, "SUPPRESSION", "evaluation", Some(id), false);
    tx.commit().map_err(err())
}

fn items_evaluation(conn: &rusqlite::Connection, evaluation_id: i64) -> rusqlite::Result<Vec<EvaluationItem>> {
    let mut stmt = conn.prepare_cached(
        "SELECT code, section, libelle, ordre, cotation FROM evaluation_item WHERE evaluation_id = ?1 ORDER BY ordre, id",
    )?;
    stmt.query_map([evaluation_id], |r| {
        Ok(EvaluationItem {
            code: r.get(0)?,
            section: r.get(1)?,
            libelle: r.get(2)?,
            ordre: r.get(3)?,
            cotation: r.get(4)?,
        })
    })?
    .collect()
}

const COLONNES: &str = "id, travailleur_id, date_evaluation, grille, brouillon, created_at";

fn ligne_evaluation(r: &rusqlite::Row) -> rusqlite::Result<Evaluation> {
    Ok(Evaluation {
        id: r.get(0)?,
        travailleur_id: r.get(1)?,
        date_evaluation: r.get(2)?,
        grille: r.get(3)?,
        brouillon: r.get(4)?,
        created_at: r.get(5)?,
        items: Vec::new(),
    })
}

pub(crate) fn lire_evaluation(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<Option<Evaluation>> {
    use rusqlite::OptionalExtension;
    let ev = conn
        .query_row(&format!("SELECT {COLONNES} FROM evaluation WHERE id = ?1"), [id], ligne_evaluation)
        .optional()?;
    match ev {
        Some(mut ev) => {
            ev.items = items_evaluation(conn, ev.id)?;
            Ok(Some(ev))
        }
        None => Ok(None),
    }
}

/// Ordre de l'historique : la plus récente d'abord (une seule évaluation par date).
const ORDRE_RECENT: &str = "date_evaluation DESC, id DESC";

/// Évaluations d'un travailleur (brouillons compris), la plus récente d'abord.
pub(crate) fn lister_evaluations(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<Evaluation>> {
    let mut stmt =
        conn.prepare(&format!("SELECT {COLONNES} FROM evaluation WHERE travailleur_id = ?1 ORDER BY {ORDRE_RECENT}"))?;
    let mut evaluations = stmt.query_map([travailleur_id], ligne_evaluation)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for ev in &mut evaluations {
        ev.items = items_evaluation(conn, ev.id)?;
    }
    Ok(evaluations)
}

/// Dernière évaluation terminée (hors brouillons) de chaque travailleur évalué d'un
/// établissement (lot T ; `None` : tous les travailleurs).
pub(crate) fn dernieres_evaluations(conn: &rusqlite::Connection, etablissement_id: Option<i64>) -> rusqlite::Result<Vec<EvaluationResume>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, travailleur_id, date_evaluation FROM (
             SELECT id, travailleur_id, date_evaluation,
                    ROW_NUMBER() OVER (PARTITION BY travailleur_id ORDER BY {ORDRE_RECENT}) AS rang
             FROM evaluation WHERE brouillon = 0
               AND (?1 IS NULL OR travailleur_id IN (SELECT id FROM travailleur WHERE etablissement_id = ?1))
         ) WHERE rang = 1 ORDER BY travailleur_id"
    ))?;
    let lignes = stmt
        .query_map([etablissement_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(lignes.len());
    for (evaluation_id, travailleur_id, date_evaluation) in lignes {
        let non_acquis = items_evaluation(conn, evaluation_id)?
            .into_iter()
            .filter(|i| i.cotation != "A")
            .map(|i| i.libelle)
            .collect();
        out.push(EvaluationResume { travailleur_id, evaluation_id, date_evaluation, non_acquis });
    }
    Ok(out)
}

/// Évaluation exigée et valide : vrai pour un travailleur sans appareil (aucune exigence,
/// règle C3) ; sinon, vrai seulement si sa dernière évaluation terminée (hors brouillons)
/// existe et que tous ses items sont « A » (« Non évalué » ou item à acquérir : faux).
pub(crate) fn evaluation_ok(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        &format!(
            "SELECT NOT EXISTS(SELECT 1 FROM travailleur_appareil ta WHERE travailleur_id = ?1 AND {meme_etab})
                 OR COALESCE((
                     SELECT NOT EXISTS(SELECT 1 FROM evaluation_item i WHERE i.evaluation_id = e.id AND i.cotation <> 'A')
                     FROM evaluation e WHERE e.travailleur_id = ?1 AND e.brouillon = 0 ORDER BY {ORDRE_RECENT} LIMIT 1
                 ), 0)",
            // Lot T : une ancienne affectation entre deux établissements n'exige rien.
            meme_etab = crate::commands::travailleur_appareil::sql_meme_etablissement("ta.travailleur_id", "ta.appareil_id")
        ),
        [travailleur_id],
        |r| r.get(0),
    )
}

fn aujourd_hui() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[tauri::command]
pub async fn evaluation_create(
    travailleur_id: i64,
    date_evaluation: String,
    items: Vec<CotationSaisie>,
    brouillon: bool,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Evaluation, String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    creer_evaluation(&mut conn, travailleur_id, &date_evaluation, &items, brouillon, &aujourd_hui())
}

#[tauri::command]
pub async fn evaluation_update(
    id: i64,
    date_evaluation: String,
    items: Vec<CotationSaisie>,
    brouillon: bool,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Evaluation, String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    modifier_evaluation(&mut conn, id, &date_evaluation, &items, brouillon, &aujourd_hui())
}

#[tauri::command]
pub async fn evaluation_delete(
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    supprimer_evaluation(&mut conn, id)
}

#[tauri::command]
pub async fn evaluation_list_for_travailleur(
    travailleur_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<Evaluation>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_evaluations(&conn, travailleur_id).map_err(crate::validators::db_err("Impossible de lire les évaluations", "", ""))
}

#[tauri::command]
pub async fn evaluation_dernieres(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<EvaluationResume>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    dernieres_evaluations(&conn, Some(etablissement_id)).map_err(crate::validators::db_err("Impossible de lire les évaluations", "", ""))
}

/// Taille maximale d'un PDF d'évaluation reçu du frontend (une page et un logo : quelques
/// centaines de Ko au plus).
const PDF_MAX: usize = 5 * 1024 * 1024;

/// Nom de fichier proposé : lettres, chiffres, tirets et points seulement (aucun chemin).
fn nom_fichier_pdf(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .take(120)
        .collect();
    let propre = propre.trim_matches('.').to_string();
    let base = if propre.is_empty() { "evaluation".to_string() } else { propre };
    if base.to_lowercase().ends_with(".pdf") { base } else { format!("{base}.pdf") }
}

/// Le contenu reçu est-il un PDF ? (en-tête « %PDF- »)
fn est_pdf(octets: &[u8]) -> bool {
    octets.starts_with(b"%PDF-")
}

/// Décode et vérifie le PDF reçu du frontend.
fn pdf_recu(file_b64: &str) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose, Engine};
    const INVALIDE: &str = "Le PDF de l'évaluation est invalide. Relancez l'export.";
    if file_b64.len() > PDF_MAX.div_ceil(3) * 4 {
        return Err("Le PDF de l'évaluation est trop volumineux. Relancez l'export.".to_string());
    }
    let octets = general_purpose::STANDARD.decode(file_b64.as_bytes()).map_err(|_| INVALIDE.to_string())?;
    if !est_pdf(&octets) {
        return Err(INVALIDE.to_string());
    }
    Ok(octets)
}

pub const PDF_BROUILLON: &str = "Impossible d'exporter l'évaluation : c'est un brouillon. Terminez la grille (tous les items cotés) puis exportez-la.";

/// L'évaluation peut-elle être exportée en PDF ? (existe et terminée)
fn verifier_exportable(conn: &rusqlite::Connection, evaluation_id: i64) -> Result<(), String> {
    match lire_evaluation(conn, evaluation_id).map_err(crate::validators::db_err("Impossible d'exporter l'évaluation", "", ""))? {
        None => Err("Impossible d'exporter l'évaluation : elle n'existe plus. Rechargez la page.".to_string()),
        Some(ev) if ev.brouillon => Err(PDF_BROUILLON.to_string()),
        Some(_) => Ok(()),
    }
}

/// Enregistre le PDF d'une évaluation terminée, généré localement par le frontend, à
/// l'emplacement choisi par l'utilisateur dans la fenêtre d'enregistrement : aucune copie
/// ailleurs (pas de fichier temporaire), rien n'est écrit si l'utilisateur annule ; le PDF
/// n'est pas ouvert ensuite. Le PDF contient des données personnelles du travailleur
/// (identité, date de naissance ; jamais le n° de sécurité sociale, décision de l'utilisateur) :
/// l'export est tracé dans le journal (sans donnée). Renvoie `false` si l'utilisateur a annulé.
#[tauri::command]
pub async fn evaluation_pdf_enregistrer(
    evaluation_id: i64,
    nom_fichier: String,
    file_b64: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<bool, String> {
    auth_totp::ensure_authenticated(&session)?;
    let octets = pdf_recu(&file_b64)?;
    {
        let conn = state.get()?;
        verifier_exportable(&conn, evaluation_id)?;
    }
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(nom_fichier_pdf(&nom_fichier))
        .add_filter("PDF", &["pdf"])
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(false) };
    // La fenêtre d'enregistrement a pu rester ouverte longtemps : la session est vérifiée à
    // nouveau avant d'écrire des données personnelles sur le disque.
    auth_totp::ensure_authenticated(&session)?;
    std::fs::write(handle.path(), &octets).map_err(|e| {
        // Ni le chemin ni le contenu dans la trace (le nom de fichier contient un nom).
        eprintln!("[evaluation] écriture du PDF : {:?}", e.kind());
        "Impossible d'enregistrer le PDF à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    if let Ok(conn) = state.get() {
        journaliser_export_pdf(&conn, evaluation_id);
    }
    Ok(true)
}

/// Trace l'export PDF d'une évaluation (sans donnée) : `journal_acces.operation` n'accepte que
/// LECTURE / CREATION / MODIFICATION / SUPPRESSION, l'export est donc une lecture de l'entité
/// `evaluation_pdf`.
pub(crate) fn journaliser_export_pdf(conn: &rusqlite::Connection, evaluation_id: i64) {
    crate::db::log_acces(conn, "LECTURE", "evaluation_pdf", Some(evaluation_id), false);
}

// ─────────────────────────────────────────────────────────────────────────────
// Sauvegarde chiffrée (export / import)
// ─────────────────────────────────────────────────────────────────────────────

/// Toutes les évaluations (brouillons compris) avec leurs items (sauvegarde chiffrée uniquement).
pub(crate) fn exporter(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLONNES} FROM evaluation ORDER BY id"))?;
    let evaluations = stmt.query_map([], ligne_evaluation)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(evaluations.len());
    for mut ev in evaluations {
        ev.items = items_evaluation(conn, ev.id)?;
        out.push(serde_json::to_value(&ev).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?);
    }
    Ok(out)
}

/// Items au plus par évaluation importée (la grille en a 14 ; marge pour une grille future).
pub(crate) const MAX_ITEMS_IMPORT: usize = 100;

/// Texte d'un fichier d'import : renseigné (sauf `vide_permis`), au plus `max` caractères,
/// sans caractère de contrôle.
fn texte_fichier(v: &serde_json::Value, max: usize, vide_permis: bool) -> Option<String> {
    let t = v.as_str()?.trim();
    if (t.is_empty() && !vide_permis) || t.chars().count() > max || t.chars().any(char::is_control) {
        return None;
    }
    Some(t.to_string())
}

/// Évaluation d'un fichier d'import, validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EvaluationFichier {
    pub date: String,
    pub grille: String,
    pub brouillon: bool,
    pub items: Vec<EvaluationItem>,
}

impl EvaluationFichier {
    /// Contenu comparé à l'import (état et cotations, indépendamment de l'ordre).
    fn empreinte(&self) -> String {
        empreinte(self.brouillon, &self.items)
    }
}

fn empreinte(brouillon: bool, items: &[EvaluationItem]) -> String {
    let mut cotations: Vec<String> = items.iter().map(|i| format!("{}={}", i.code, i.cotation)).collect();
    cotations.sort_unstable();
    format!("{}|{}", if brouillon { "B" } else { "T" }, cotations.join(";"))
}

/// Résumé lisible d'une évaluation (étape des conflits).
pub(crate) fn resume(brouillon: bool, items: &[EvaluationItem]) -> String {
    let n = items.iter().filter(|i| i.cotation != "A").count();
    if brouillon {
        format!("Brouillon ({} item{} coté{})", items.len(), if items.len() > 1 { "s" } else { "" }, if items.len() > 1 { "s" } else { "" })
    } else if n == 0 {
        "Habilité au poste".to_string()
    } else {
        format!("Non habilité au poste : {n} item{} à acquérir", if n > 1 { "s" } else { "" })
    }
}

/// Évaluation lue d'un fichier d'import, validée : date (AAAA-MM-JJ, jour existant, pas dans
/// le futur), grille, état (brouillon : booléen ou 0 / 1, absent : terminée), items aux codes
/// uniques, tous de la grille, et cotés A / E / N / NV (1 à `MAX_ITEMS_IMPORT` ; un brouillon peut n'en avoir
/// aucun). Une évaluation terminée doit coter tous les items de la grille : sinon un item
/// jamais évalué passerait pour acquis (« Habilité au poste »). `None` : évaluation invalide
/// (non importée, comptée).
pub(crate) fn evaluation_fichier(e: &serde_json::Value, aujourd_hui: &str) -> Option<EvaluationFichier> {
    let date = crate::commands::controle_qualite::jour_saisi(e["date_evaluation"].as_str())
        .filter(|d| crate::validators::validate_date(d).is_ok() && d.as_str() <= aujourd_hui)?;
    // Une seule grille (décision 6) : une évaluation d'une autre grille ou avec un item hors
    // grille, même en brouillon, perdrait ces cotations à la première modification
    // (`modifier_evaluation` réécrit la grille courante) : refusée.
    let grille = texte_fichier(&e["grille"], 100, false).filter(|g| g == GRILLE_CODE)?;
    let brouillon = match &e["brouillon"] {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        v => match v.as_i64()? {
            0 => false,
            1 => true,
            _ => return None,
        },
    };
    let min = if brouillon { 0 } else { 1 };
    let lignes = e["items"].as_array().filter(|l| (min..=MAX_ITEMS_IMPORT).contains(&l.len()))?;
    let mut items = Vec::with_capacity(lignes.len());
    let mut codes = std::collections::HashSet::new();
    for i in lignes {
        let code = texte_fichier(&i["code"], 100, false)?;
        // Section, libellé et ordre repris de la grille par le code, jamais du fichier : un
        // fichier modifié ne peut pas associer une cotation au libellé d'un autre item.
        let (ordre, item) = ITEMS.iter().enumerate().find(|(_, g)| g.code == code)?;
        if !codes.insert(code.clone()) {
            return None;
        }
        let cotation = i["cotation"].as_str().map(str::trim).filter(|c| COTATIONS.contains(c))?.to_string();
        items.push(EvaluationItem {
            code,
            section: item.section.to_string(),
            libelle: item.libelle.to_string(),
            ordre: ordre as i64 + 1,
            cotation,
        });
    }
    if !brouillon && ITEMS.iter().any(|i| !codes.contains(i.code)) {
        return None;
    }
    Some(EvaluationFichier { date, grille, brouillon, items })
}

/// Évaluation de la base à la même date pour le travailleur : (id, empreinte, résumé).
fn evaluation_en_base(conn: &rusqlite::Connection, travailleur_id: i64, date: &str) -> rusqlite::Result<Option<(i64, String, String)>> {
    use rusqlite::OptionalExtension;
    let ligne: Option<(i64, bool)> = conn
        .query_row(
            "SELECT id, brouillon FROM evaluation WHERE travailleur_id = ?1 AND date_evaluation = ?2",
            rusqlite::params![travailleur_id, date],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, brouillon)) = ligne else { return Ok(None) };
    let items = items_evaluation(conn, id)?;
    Ok(Some((id, empreinte(brouillon, &items), resume(brouillon, &items))))
}

/// Évaluation dont les cotations diffèrent entre ce poste et le fichier (même travailleur,
/// même date), telle qu'affichée à l'étape des conflits.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConflitEvaluation {
    /// `evaluation:<travailleur_id>:<date>`.
    pub cle: String,
    pub travailleur: String,
    pub date_evaluation: String,
    pub resume_actuel: String,
    pub resume_importe: String,
    /// Contenus comparés, renvoyés tels quels à la confirmation (`EvaluationVue`).
    pub empreinte_actuelle: String,
    pub empreinte_importee: String,
}

/// Différence vue par l'utilisateur (renvoyée à la confirmation).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationVue {
    pub cle: String,
    pub empreinte_actuelle: String,
    pub empreinte_importee: String,
}

/// Choix de l'utilisateur : évaluations dont la version du fichier remplace celle de ce poste,
/// et différences affichées.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoixEvaluations {
    #[serde(default)]
    pub evaluations_importees: Vec<String>,
    #[serde(default)]
    pub evaluations_vues: Vec<EvaluationVue>,
}

pub const EVALUATIONS_MODIFIEES: &str = "Import interrompu, aucune donnée n'a été modifiée : les évaluations de ce poste ont été modifiées depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

fn cle(travailleur_id: i64, date: &str) -> String {
    format!("evaluation:{travailleur_id}:{date}")
}

/// Différences entre les évaluations du fichier et celles de ce poste (n'écrit rien) :
/// seulement pour un travailleur du fichier reconnu en base (même id, même personne).
pub(crate) fn analyser(
    conn: &rusqlite::Connection,
    payload: &crate::commands::export_import::ExportPayload,
    aujourd_hui: &str,
) -> Result<Vec<ConflitEvaluation>, String> {
    let err = crate::validators::db_err(
        crate::commands::export_import::IMPORT_FAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
    );
    let mut conflits: Vec<ConflitEvaluation> = Vec::new();
    let mut reconnus: std::collections::HashMap<i64, Option<String>> = std::collections::HashMap::new();
    // Index par id construit une fois (jamais de recherche linéaire par évaluation).
    let travailleurs_fichier = crate::commands::export_import::par_id(&payload.travailleurs);
    // Lot T : une fiche d'un autre établissement n'est jamais reconnue (comme l'import).
    let etablissements = crate::commands::export_import::EtablissementsImport::apparier(conn, payload)?;
    // Une évaluation par travailleur et par date : la première valide du fichier, comme
    // l'import (`cles_traitees`), qu'elle soit en conflit ou non.
    let mut cles_vues: std::collections::HashSet<String> = std::collections::HashSet::new();
    for e in &payload.evaluations {
        let Some(tid) = e["travailleur_id"].as_i64() else { continue };
        let Some(f) = evaluation_fichier(e, aujourd_hui) else { continue };
        if !cles_vues.insert(cle(tid, &f.date)) {
            continue;
        }
        let nom = match reconnus.entry(tid) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(match travailleurs_fichier.get(&tid).copied() {
                    Some(t) if crate::commands::export_import::travailleur_reconnu_en_base(conn, t, &etablissements)? => {
                        Some(crate::commands::import_delais::nom(t))
                    }
                    _ => None,
                })
            }
        };
        let Some(nom) = nom.clone() else { continue };
        let k = cle(tid, &f.date);
        let Some((_, empreinte_actuelle, resume_actuel)) = evaluation_en_base(conn, tid, &f.date).map_err(&err)? else { continue };
        let empreinte_importee = f.empreinte();
        if empreinte_actuelle != empreinte_importee {
            conflits.push(ConflitEvaluation {
                cle: k,
                travailleur: nom,
                date_evaluation: f.date.clone(),
                resume_actuel,
                resume_importe: resume(f.brouillon, &f.items),
                empreinte_actuelle,
                empreinte_importee,
            });
        }
    }
    Ok(conflits)
}

/// Vérifie les choix avant toute écriture de l'import : les différences affichées sont encore
/// celles de la base (`conflits` : analyse refaite au début de l'import), même quand aucune
/// version du fichier n'est choisie — une évaluation gardée puis supprimée ou modifiée sur ce
/// poste depuis l'analyse ne laisse pas passer la version du fichier sans question (H13).
pub(crate) fn verifier_choix(conflits: &[ConflitEvaluation], choix: &ChoixEvaluations) -> Result<(), String> {
    let actuels: Vec<EvaluationVue> = conflits
        .iter()
        .map(|c| EvaluationVue {
            cle: c.cle.clone(),
            empreinte_actuelle: c.empreinte_actuelle.clone(),
            empreinte_importee: c.empreinte_importee.clone(),
        })
        .collect();
    if actuels != choix.evaluations_vues || choix.evaluations_importees.iter().any(|k| !conflits.iter().any(|c| &c.cle == k)) {
        return Err(EVALUATIONS_MODIFIEES.to_string());
    }
    Ok(())
}

/// Résultat de l'import d'une évaluation.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ImportEvaluation {
    Ajoutee,
    /// Même travailleur, même date, mêmes cotations : rien à faire.
    Identique,
    /// Cotations différentes, version du fichier choisie à l'étape des conflits.
    Remplacee,
    /// Cotations différentes, version de ce poste gardée.
    Gardee,
}

/// Importe une évaluation validée (`evaluation_fichier`) pour un travailleur de la base. Clé :
/// (travailleur, date). `remplacer` : version du fichier choisie à l'étape des conflits.
pub(crate) fn importer_evaluation(
    tx: &rusqlite::Connection,
    travailleur_id: i64,
    f: &EvaluationFichier,
    created_at: Option<&str>,
    remplacer: bool,
) -> rusqlite::Result<ImportEvaluation> {
    let avant = crate::db::compteur_suivi(tx)?;
    let ecrire = |id: i64| -> rusqlite::Result<()> {
        for i in &f.items {
            tx.execute(
                "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, i.code, i.section, i.libelle, i.ordre, i.cotation],
            )?;
        }
        crate::db::compter_une_ecriture(tx, avant)
    };
    match evaluation_en_base(tx, travailleur_id, &f.date)? {
        None => {
            tx.execute(
                "INSERT INTO evaluation (travailleur_id, date_evaluation, grille, brouillon, created_at) VALUES (?1, ?2, ?3, ?4, COALESCE(?5, datetime('now')))",
                rusqlite::params![travailleur_id, f.date, f.grille, f.brouillon, created_at],
            )?;
            let id = tx.last_insert_rowid();
            ecrire(id)?;
            crate::db::log_acces(tx, "CREATION", "evaluation", Some(id), false);
            Ok(ImportEvaluation::Ajoutee)
        }
        Some((_, empreinte_base, _)) if empreinte_base == f.empreinte() => Ok(ImportEvaluation::Identique),
        Some((id, _, _)) if remplacer => {
            tx.execute(
                "UPDATE evaluation SET grille = ?2, brouillon = ?3 WHERE id = ?1",
                rusqlite::params![id, f.grille, f.brouillon],
            )?;
            tx.execute("DELETE FROM evaluation_item WHERE evaluation_id = ?1", [id])?;
            ecrire(id)?;
            crate::db::log_acces(tx, "MODIFICATION", "evaluation", Some(id), false);
            Ok(ImportEvaluation::Remplacee)
        }
        Some(_) => Ok(ImportEvaluation::Gardee),
    }
}

/// Clé d'une évaluation du fichier (pour les choix de l'étape des conflits).
pub(crate) fn cle_fichier(travailleur_id: i64, f: &EvaluationFichier) -> String {
    cle(travailleur_id, &f.date)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUJ: &str = "2026-12-05";

    fn base() -> (rusqlite::Connection, i64) {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut conn).unwrap();
        conn.execute("INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E')", []).unwrap();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'Dupont', 'Jean')", []).unwrap();
        let t = conn.last_insert_rowid();
        (conn, t)
    }

    fn affecter(conn: &rusqlite::Connection, t: i64) {
        conn.execute("INSERT OR IGNORE INTO appareil (id, etablissement_id, designation) VALUES (50, 1, 'Arceau')", []).unwrap();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, 50)", [t]).unwrap();
    }

    pub(crate) fn saisie(cotation: &str) -> Vec<CotationSaisie> {
        ITEMS.iter().map(|i| CotationSaisie { code: i.code.to_string(), cotation: cotation.to_string() }).collect()
    }

    fn creer(conn: &mut rusqlite::Connection, t: i64, date: &str, s: &[CotationSaisie]) -> Evaluation {
        creer_evaluation(conn, t, date, s, false, AUJ).unwrap()
    }

    fn compte(conn: &rusqlite::Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn grille_de_14_items_aux_codes_uniques_en_3_sections() {
        assert_eq!(ITEMS.len(), 14);
        let codes: std::collections::HashSet<_> = ITEMS.iter().map(|i| i.code).collect();
        assert_eq!(codes.len(), 14);
        assert_eq!(ITEMS.iter().filter(|i| i.section == SUIVIS).count(), 3);
        assert_eq!(ITEMS.iter().filter(|i| i.section == SALLE).count(), 8);
        assert_eq!(ITEMS.iter().filter(|i| i.section == QUALITE).count(), 3);
    }

    #[test]
    fn valider_saisie_exige_tous_les_items_sauf_en_brouillon() {
        let mut s = saisie("A");
        s.pop();
        let err = valider_saisie(AUJ, &s, false, AUJ).unwrap_err();
        assert!(err.contains("1 item sans cotation"), "{err}");
        assert!(err.contains("brouillon"), "{err}");
        s.truncate(10);
        let err = valider_saisie(AUJ, &s, false, AUJ).unwrap_err();
        assert!(err.contains("4 items sans cotation"), "{err}");
        let (_, cot) = valider_saisie(AUJ, &s, true, AUJ).unwrap();
        assert_eq!(cot.iter().filter(|c| c.is_none()).count(), 4);
        let (_, cot) = valider_saisie(AUJ, &[], true, AUJ).unwrap();
        assert!(cot.iter().all(Option::is_none), "brouillon vide accepté");
    }

    #[test]
    fn valider_saisie_refuse_cotation_inconnue_doublon_code_inconnu_meme_en_brouillon() {
        for brouillon in [false, true] {
            let mut s = saisie("A");
            s[0].cotation = "B".into();
            assert!(valider_saisie(AUJ, &s, brouillon, AUJ).unwrap_err().contains("Cotation invalide"));
            let mut s = saisie("A");
            s[1].code = s[0].code.clone();
            assert!(valider_saisie(AUJ, &s, brouillon, AUJ).unwrap_err().contains("coté deux fois"));
            let mut s = saisie("A");
            s[0].code = "inconnu".into();
            assert!(valider_saisie(AUJ, &s, brouillon, AUJ).unwrap_err().contains("La grille a changé"));
        }
    }

    #[test]
    fn valider_saisie_date_obligatoire_valide_et_pas_future() {
        let s = saisie("NV");
        assert!(valider_saisie("", &s, false, AUJ).unwrap_err().contains("obligatoire"));
        assert!(valider_saisie("05/12/2026", &s, false, AUJ).is_err(), "format ISO attendu");
        assert!(valider_saisie("2026-02-30", &s, false, AUJ).is_err());
        assert!(valider_saisie("2026-12-06", &s, true, AUJ).unwrap_err().contains("futur"));
        let (date, cot) = valider_saisie(" 2026-12-05 ", &s, false, AUJ).unwrap();
        assert_eq!(date, "2026-12-05");
        assert_eq!(cot, vec![Some("NV"); 14]);
    }

    #[test]
    fn valider_saisie_accepte_l_ordre_quelconque_et_rend_l_ordre_de_la_grille() {
        let mut s = saisie("A");
        s.reverse();
        s[0].cotation = "N".into(); // dernier item de la grille
        let (_, cot) = valider_saisie(AUJ, &s, false, AUJ).unwrap();
        assert_eq!(cot[13], Some("N"));
        assert!(cot[..13].iter().all(|c| *c == Some("A")));
    }

    #[test]
    fn creer_puis_lister_conserve_l_historique_et_les_libelles() {
        let (mut conn, t) = base();
        let ev1 = creer(&mut conn, t, "2026-01-10", &saisie("E"));
        assert_eq!(ev1.items.len(), 14);
        assert_eq!(ev1.grille, GRILLE_CODE);
        assert!(!ev1.brouillon);
        assert_eq!(ev1.items[0].libelle, "Porter son dosimètre passif");
        assert_eq!(ev1.items[0].ordre, 1);
        let ev2 = creer(&mut conn, t, "2026-06-01", &saisie("A"));
        let liste = lister_evaluations(&conn, t).unwrap();
        assert_eq!(liste.iter().map(|e| e.id).collect::<Vec<_>>(), vec![ev2.id, ev1.id], "plus récente d'abord");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'evaluation' AND operation = 'CREATION'"), 2);
    }

    #[test]
    fn creer_refuse_une_seconde_evaluation_a_la_meme_date() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("E"));
        assert_eq!(creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A"), false, AUJ).unwrap_err(), DATE_PRISE);
        assert_eq!(creer_evaluation(&mut conn, t, "2026-03-01", &[], true, AUJ).unwrap_err(), DATE_PRISE, "brouillon compris");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation"), 1);
        // Un autre travailleur peut être évalué le même jour.
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'Martin', 'Anne')", []).unwrap();
        let autre = conn.last_insert_rowid();
        creer(&mut conn, autre, "2026-03-01", &saisie("A"));
    }

    #[test]
    fn la_base_refuse_deux_evaluations_du_meme_travailleur_a_la_meme_date() {
        let (conn, t) = base();
        conn.execute("INSERT INTO evaluation (travailleur_id, date_evaluation, grille) VALUES (?1, '2026-03-01', 'g')", [t]).unwrap();
        assert!(conn.execute("INSERT INTO evaluation (travailleur_id, date_evaluation, grille) VALUES (?1, '2026-03-01', 'g')", [t]).is_err());
    }

    #[test]
    fn creer_refuse_un_travailleur_inexistant_sans_ecriture() {
        let (mut conn, t) = base();
        let err = creer_evaluation(&mut conn, t + 99, "2026-01-10", &saisie("A"), false, AUJ).unwrap_err();
        assert!(err.contains("n'existe plus"), "{err}");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation"), 0);
    }

    #[test]
    fn creer_saisie_invalide_n_ecrit_rien() {
        let (mut conn, t) = base();
        let mut s = saisie("A");
        s.pop();
        assert!(creer_evaluation(&mut conn, t, "2026-01-10", &s, false, AUJ).is_err());
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation"), 0);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation_item"), 0);
    }

    #[test]
    fn brouillon_enregistre_seulement_les_items_cotes() {
        let (mut conn, t) = base();
        let mut s = saisie("A");
        s.truncate(3);
        let ev = creer_evaluation(&mut conn, t, "2026-01-10", &s, true, AUJ).unwrap();
        assert!(ev.brouillon);
        assert_eq!(ev.items.len(), 3);
        assert!(lister_evaluations(&conn, t).unwrap()[0].brouillon);
    }

    #[test]
    fn evaluation_ok_et_dernieres_suivent_la_derniere_evaluation_terminee() {
        let (mut conn, t) = base();
        assert!(evaluation_ok(&conn, t).unwrap(), "sans appareil : l'évaluation n'est pas exigée");
        affecter(&conn, t);
        assert!(!evaluation_ok(&conn, t).unwrap(), "avec un appareil, non évalué");
        assert!(dernieres_evaluations(&conn, None).unwrap().is_empty());

        let mut s = saisie("A");
        s[2].cotation = "N".into();
        s[5].cotation = "NV".into();
        creer(&mut conn, t, "2026-03-01", &s);
        assert!(!evaluation_ok(&conn, t).unwrap(), "items à acquérir");
        let d = dernieres_evaluations(&conn, None).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].date_evaluation, "2026-03-01");
        assert_eq!(d[0].non_acquis, vec![ITEMS[2].libelle.to_string(), ITEMS[5].libelle.to_string()]);

        // Une évaluation plus ancienne saisie ensuite ne remplace pas la dernière.
        creer(&mut conn, t, "2026-01-01", &saisie("A"));
        assert!(!evaluation_ok(&conn, t).unwrap());
        // Un brouillon plus récent, même entièrement « A », ne compte pas.
        creer_evaluation(&mut conn, t, "2026-05-01", &saisie("A"), true, AUJ).unwrap();
        assert!(!evaluation_ok(&conn, t).unwrap(), "brouillon ignoré");
        assert_eq!(dernieres_evaluations(&conn, None).unwrap()[0].date_evaluation, "2026-03-01");
        // Une évaluation terminée plus récente, entièrement « A » : habilité.
        let ev = creer(&mut conn, t, "2026-04-01", &saisie("A"));
        assert!(evaluation_ok(&conn, t).unwrap());
        let d = dernieres_evaluations(&conn, None).unwrap();
        assert_eq!(d[0].evaluation_id, ev.id);
        assert!(d[0].non_acquis.is_empty());
    }

    #[test]
    fn un_brouillon_seul_laisse_le_travailleur_non_evalue() {
        let (mut conn, t) = base();
        affecter(&conn, t);
        creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A"), true, AUJ).unwrap();
        assert!(!evaluation_ok(&conn, t).unwrap());
        assert!(dernieres_evaluations(&conn, None).unwrap().is_empty());
    }

    #[test]
    fn modifier_change_date_cotations_et_etat_et_trace() {
        let (mut conn, t) = base();
        affecter(&conn, t);
        let mut s = saisie("A");
        s.truncate(5);
        let ev = creer_evaluation(&mut conn, t, "2026-03-01", &s, true, AUJ).unwrap();
        let modifiee = modifier_evaluation(&mut conn, ev.id, "2026-03-02", &saisie("A"), false, AUJ).unwrap();
        assert_eq!(modifiee.id, ev.id);
        assert_eq!(modifiee.date_evaluation, "2026-03-02");
        assert!(!modifiee.brouillon);
        assert_eq!(modifiee.items.len(), 14);
        assert!(evaluation_ok(&conn, t).unwrap(), "brouillon terminé : compte");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'evaluation' AND operation = 'MODIFICATION'"), 1);
    }

    #[test]
    fn creer_puis_enregistrer_sans_changement_comptent_une_ecriture_chacun() {
        let (mut conn, t) = base();
        let compteur = |c: &rusqlite::Connection| crate::db::compteur_suivi(c).unwrap();
        let avant = compteur(&conn);
        let ev = creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A"), false, AUJ).unwrap();
        assert_eq!(compteur(&conn), avant + 1, "évaluation et ses 14 items : une écriture");
        modifier_evaluation(&mut conn, ev.id, "2026-03-01", &saisie("A"), false, AUJ).unwrap();
        assert_eq!(compteur(&conn), avant + 2, "enregistrée sans changement : une écriture, pas 2 × 14");
    }

    #[test]
    fn modifier_refuse_une_date_deja_prise_et_n_ecrit_rien() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("A"));
        let ev = creer(&mut conn, t, "2026-04-01", &saisie("E"));
        assert_eq!(modifier_evaluation(&mut conn, ev.id, "2026-03-01", &saisie("N"), false, AUJ).unwrap_err(), DATE_PRISE);
        let relue = lire_evaluation(&conn, ev.id).unwrap().unwrap();
        assert_eq!(relue.date_evaluation, "2026-04-01");
        assert!(relue.items.iter().all(|i| i.cotation == "E"));
        // Garder sa propre date est permis.
        modifier_evaluation(&mut conn, ev.id, "2026-04-01", &saisie("N"), false, AUJ).unwrap();
    }

    #[test]
    fn modifier_saisie_incomplete_non_brouillon_refusee_sans_ecriture() {
        let (mut conn, t) = base();
        let ev = creer(&mut conn, t, "2026-03-01", &saisie("A"));
        let mut s = saisie("N");
        s.pop();
        assert!(modifier_evaluation(&mut conn, ev.id, "2026-03-01", &s, false, AUJ).is_err());
        assert!(lire_evaluation(&conn, ev.id).unwrap().unwrap().items.iter().all(|i| i.cotation == "A"));
    }

    #[test]
    fn modifier_ou_supprimer_une_evaluation_inexistante() {
        let (mut conn, _) = base();
        assert!(modifier_evaluation(&mut conn, 999, AUJ, &saisie("A"), false, AUJ).unwrap_err().contains("n'existe plus"));
        assert!(supprimer_evaluation(&mut conn, 999).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn supprimer_efface_l_evaluation_et_ses_items_et_trace() {
        let (mut conn, t) = base();
        affecter(&conn, t);
        let ev = creer(&mut conn, t, "2026-03-01", &saisie("A"));
        assert!(evaluation_ok(&conn, t).unwrap());
        supprimer_evaluation(&mut conn, ev.id).unwrap();
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation"), 0);
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM evaluation_item"), 0);
        assert!(!evaluation_ok(&conn, t).unwrap(), "redevenu non évalué");
        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'evaluation' AND operation = 'SUPPRESSION'"), 1);
    }

    #[test]
    fn export_pdf_refuse_un_brouillon_ou_une_evaluation_absente() {
        let (mut conn, t) = base();
        let b = creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A"), true, AUJ).unwrap();
        assert_eq!(verifier_exportable(&conn, b.id).unwrap_err(), PDF_BROUILLON);
        assert!(verifier_exportable(&conn, 999).unwrap_err().contains("n'existe plus"));
        let ev = creer(&mut conn, t, "2026-03-02", &saisie("A"));
        assert!(verifier_exportable(&conn, ev.id).is_ok());
    }

    #[test]
    fn nom_fichier_pdf_sans_chemin() {
        assert_eq!(nom_fichier_pdf("../../etc/passwd"), "_.._etc_passwd.pdf");
        assert_eq!(nom_fichier_pdf("Evaluation_DUPONT_Jean_2026-12-05.pdf"), "Evaluation_DUPONT_Jean_2026-12-05.pdf");
        assert_eq!(nom_fichier_pdf(""), "evaluation.pdf");
        assert_eq!(nom_fichier_pdf("a/b\\c"), "a_b_c.pdf");
        assert!(nom_fichier_pdf(&"x".repeat(500)).len() <= 124);
    }

    #[test]
    fn pdf_recu_verifie_l_en_tete_et_l_encodage() {
        use base64::{engine::general_purpose, Engine};
        assert!(est_pdf(b"%PDF-1.3\n..."));
        assert!(!est_pdf(b"<html>"));
        assert_eq!(pdf_recu(&general_purpose::STANDARD.encode(b"%PDF-1.3 x")).unwrap(), b"%PDF-1.3 x");
        assert!(pdf_recu(&general_purpose::STANDARD.encode(b"<html>")).is_err());
        assert!(pdf_recu("pas du base64 !").is_err());
        assert!(pdf_recu(&"A".repeat(8 * 1024 * 1024)).unwrap_err().contains("trop volumineux"));
    }

    // ── Sauvegarde : export / import ──

    fn fichier(date: &str, brouillon: serde_json::Value, cotation: &str) -> serde_json::Value {
        let items: Vec<serde_json::Value> = ITEMS
            .iter()
            .enumerate()
            .map(|(k, i)| serde_json::json!({"code": i.code, "section": i.section, "libelle": i.libelle, "ordre": k + 1, "cotation": cotation}))
            .collect();
        serde_json::json!({"id": 1, "travailleur_id": 1, "date_evaluation": date, "grille": GRILLE_CODE, "brouillon": brouillon, "items": items})
    }

    #[test]
    fn export_contient_brouillon_et_items() {
        let (mut conn, t) = base();
        creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A")[..2], true, AUJ).unwrap();
        let e = exporter(&conn).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0]["brouillon"], true);
        assert_eq!(e[0]["items"].as_array().unwrap().len(), 2);
        // Relu tel quel par l'import.
        let f = evaluation_fichier(&e[0], AUJ).unwrap();
        assert!(f.brouillon);
        assert_eq!(f.items.len(), 2);
    }

    #[test]
    fn evaluation_fichier_valide_l_etat_et_les_items() {
        assert!(!evaluation_fichier(&fichier("2026-03-01", serde_json::Value::Null, "A"), AUJ).unwrap().brouillon, "absent : terminée");
        assert!(evaluation_fichier(&fichier("2026-03-01", serde_json::json!(1), "A"), AUJ).unwrap().brouillon);
        assert!(!evaluation_fichier(&fichier("2026-03-01", serde_json::json!(false), "A"), AUJ).unwrap().brouillon);
        assert!(evaluation_fichier(&fichier("2026-03-01", serde_json::json!(2), "A"), AUJ).is_none());
        assert!(evaluation_fichier(&fichier("2026-03-01", serde_json::json!("oui"), "A"), AUJ).is_none());
        assert!(evaluation_fichier(&fichier("2026-03-01", serde_json::json!(false), "X"), AUJ).is_none(), "cotation invalide");
        assert!(evaluation_fichier(&fichier("2026-12-06", serde_json::json!(false), "A"), AUJ).is_none(), "date future");
        let mut vide = fichier("2026-03-01", serde_json::json!(false), "A");
        vide["items"] = serde_json::json!([]);
        assert!(evaluation_fichier(&vide, AUJ).is_none(), "terminée sans item");
        vide["brouillon"] = serde_json::json!(true);
        assert!(evaluation_fichier(&vide, AUJ).is_some(), "brouillon vide");
        let mut doublon = fichier("2026-03-01", serde_json::json!(false), "A");
        doublon["items"][1]["code"] = doublon["items"][0]["code"].clone();
        assert!(evaluation_fichier(&doublon, AUJ).is_none());
    }

    #[test]
    fn evaluation_fichier_terminee_sans_tous_les_items_de_la_grille_refusee() {
        // Revue de correction : un seul item « A » ne doit pas donner « Habilité au poste ».
        let mut partielle = fichier("2026-03-01", serde_json::json!(false), "A");
        partielle["items"].as_array_mut().unwrap().truncate(1);
        assert!(evaluation_fichier(&partielle, AUJ).is_none());
        let mut inconnu = fichier("2026-03-01", serde_json::json!(false), "A");
        inconnu["items"][13]["code"] = serde_json::json!("autre_grille");
        assert!(evaluation_fichier(&inconnu, AUJ).is_none(), "un item de la grille manque");
    }

    #[test]
    fn evaluation_fichier_terminee_avec_un_item_hors_grille_refusee() {
        // Revue données cycle 1 : un item hors grille serait perdu à la première modification.
        let mut f = fichier("2026-03-01", serde_json::json!(false), "A");
        f["items"].as_array_mut().unwrap().push(serde_json::json!({"code": "x", "section": "s", "libelle": "X", "ordre": 15, "cotation": "N"}));
        assert!(evaluation_fichier(&f, AUJ).is_none());
    }

    #[test]
    fn evaluation_fichier_brouillon_avec_un_item_hors_grille_refuse() {
        let mut f = fichier("2026-03-01", serde_json::json!(true), "A");
        f["items"] = serde_json::json!([{"code": "x", "section": "s", "libelle": "X", "ordre": 1, "cotation": "N"}]);
        assert!(evaluation_fichier(&f, AUJ).is_none());
    }

    #[test]
    fn evaluation_fichier_reprend_section_libelle_et_ordre_de_la_grille() {
        // Revue sécurité cycle 1 : un fichier modifié ne peut pas associer une cotation au
        // libellé d'un autre item.
        let mut f = fichier("2026-03-01", serde_json::json!(false), "A");
        f["items"][2]["libelle"] = serde_json::json!("Porter son dosimètre passif");
        f["items"][2]["section"] = serde_json::json!("Autre");
        f["items"][2]["ordre"] = serde_json::json!(1);
        f["items"][2]["cotation"] = serde_json::json!("N");
        let e = evaluation_fichier(&f, AUJ).unwrap();
        let epi = e.items.iter().find(|i| i.code == "epi").unwrap();
        assert_eq!((epi.libelle.as_str(), epi.section.as_str(), epi.ordre), (ITEMS[2].libelle, ITEMS[2].section, 3));
        assert_eq!(epi.cotation, "N");
    }

    #[test]
    fn evaluation_fichier_sans_libelle_ni_ordre_accepte_avec_ceux_de_la_grille() {
        let mut f = fichier("2026-03-01", serde_json::json!(true), "A");
        f["items"] = serde_json::json!([{"code": "mise_en_marche", "cotation": "E"}]);
        let e = evaluation_fichier(&f, AUJ).unwrap();
        assert_eq!(e.items[0].libelle, ITEMS[4].libelle);
        assert_eq!(e.items[0].ordre, 5);
    }

    #[test]
    fn journaliser_export_pdf_ecrit_une_ligne_sans_donnee() {
        // Revue sécurité cycle 1 : l'opération « EXPORT_PDF » était refusée par la contrainte
        // CHECK de journal_acces, et l'erreur ignorée.
        let (conn, _) = base();
        journaliser_export_pdf(&conn, 42);
        assert_eq!(
            compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'LECTURE' AND entite = 'evaluation_pdf' AND entite_id = 42 AND champ_nir = 0"),
            1
        );
    }

    #[test]
    fn evaluation_fichier_d_une_autre_grille_refusee() {
        let mut f = fichier("2026-03-01", serde_json::json!(false), "A");
        f["grille"] = serde_json::json!("autre_grille_v2");
        assert!(evaluation_fichier(&f, AUJ).is_none());
    }

    #[test]
    fn importer_evaluation_ajoutee_journalise_une_creation() {
        let (conn, t) = base();
        let f = evaluation_fichier(&fichier("2026-03-01", serde_json::json!(false), "A"), AUJ).unwrap();

        importer_evaluation(&conn, t, &f, None, false).unwrap();
        importer_evaluation(&conn, t, &f, None, false).unwrap();

        assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'CREATION' AND entite = 'evaluation'"), 1);
    }

    #[test]
    fn analyser_doublon_dont_le_premier_est_identique_a_la_base_aucun_conflit() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("A"));
        let p = payload(t, vec![
            fichier("2026-03-01", serde_json::json!(false), "A"),
            fichier("2026-03-01", serde_json::json!(false), "E"),
        ]);
        assert!(analyser(&conn, &p, AUJ).unwrap().is_empty());
    }

    #[test]
    fn evaluation_fichier_brouillon_sans_tous_les_items_accepte() {
        let mut partielle = fichier("2026-03-01", serde_json::json!(true), "A");
        partielle["items"].as_array_mut().unwrap().truncate(1);
        assert_eq!(evaluation_fichier(&partielle, AUJ).unwrap().items.len(), 1);
    }

    #[test]
    fn importer_ajoute_ignore_l_identique_garde_ou_remplace_le_different() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("A"));
        let identique = evaluation_fichier(&fichier("2026-03-01", serde_json::json!(false), "A"), AUJ).unwrap();
        let differente = evaluation_fichier(&fichier("2026-03-01", serde_json::json!(false), "E"), AUJ).unwrap();
        let nouvelle = evaluation_fichier(&fichier("2026-04-01", serde_json::json!(false), "N"), AUJ).unwrap();

        assert_eq!(importer_evaluation(&conn, t, &identique, None, false).unwrap(), ImportEvaluation::Identique);
        assert_eq!(importer_evaluation(&conn, t, &differente, None, false).unwrap(), ImportEvaluation::Gardee);
        assert!(lister_evaluations(&conn, t).unwrap()[0].items.iter().all(|i| i.cotation == "A"), "valeur du poste gardée");
        assert_eq!(importer_evaluation(&conn, t, &nouvelle, Some("2026-04-01 10:00:00"), false).unwrap(), ImportEvaluation::Ajoutee);
        assert_eq!(importer_evaluation(&conn, t, &differente, None, true).unwrap(), ImportEvaluation::Remplacee);
        let liste = lister_evaluations(&conn, t).unwrap();
        assert_eq!(liste.len(), 2);
        assert_eq!(liste[0].created_at, "2026-04-01 10:00:00");
        assert!(liste[1].items.iter().all(|i| i.cotation == "E"), "version du fichier choisie");
    }

    #[test]
    fn importer_un_brouillon_different_d_une_evaluation_terminee_n_est_pas_identique() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("A"));
        let brouillon = evaluation_fichier(&fichier("2026-03-01", serde_json::json!(true), "A"), AUJ).unwrap();
        assert_eq!(importer_evaluation(&conn, t, &brouillon, None, false).unwrap(), ImportEvaluation::Gardee);
    }

    fn payload(t: i64, mut evaluations: Vec<serde_json::Value>) -> crate::commands::export_import::ExportPayload {
        for e in &mut evaluations {
            e["travailleur_id"] = serde_json::json!(t);
        }
        crate::commands::export_import::ExportPayload {
            travailleurs: vec![serde_json::json!({"id": t, "etablissement_id": 1, "nom": "Dupont", "prenom": "Jean"})],
            evaluations,
            ..Default::default()
        }
    }

    #[test]
    fn analyser_liste_seulement_les_cotations_differentes_d_un_travailleur_reconnu() {
        let (mut conn, t) = base();
        creer(&mut conn, t, "2026-03-01", &saisie("A"));
        creer(&mut conn, t, "2026-03-02", &saisie("A"));
        let p = payload(t, vec![
            fichier("2026-03-01", serde_json::json!(false), "E"),
            fichier("2026-03-01", serde_json::json!(false), "N"), // même clé : la première seulement
            fichier("2026-03-02", serde_json::json!(false), "A"), // identique
            fichier("2026-04-01", serde_json::json!(false), "A"), // absente : ajoutée sans conflit
        ]);
        let c = analyser(&conn, &p, AUJ).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].cle, format!("evaluation:{t}:2026-03-01"));
        assert_eq!(c[0].travailleur, "Jean Dupont");
        assert_eq!(c[0].resume_actuel, "Habilité au poste");
        assert_eq!(c[0].resume_importe, "Non habilité au poste : 14 items à acquérir");

        // Travailleur du fichier différent de celui de la base (autre personne) : aucun conflit.
        let mut autre = p.clone();
        autre.travailleurs[0]["nom"] = serde_json::json!("Autre");
        autre.travailleurs[0]["date_naissance"] = serde_json::json!("1970-01-01");
        conn.execute("UPDATE travailleur SET date_naissance = '1980-05-05' WHERE id = ?1", [t]).unwrap();
        assert!(analyser(&conn, &autre, AUJ).unwrap().is_empty());
    }

    #[test]
    fn verifier_choix_refuse_une_evaluation_modifiee_depuis_l_analyse() {
        let conflit = ConflitEvaluation {
            cle: "evaluation:1:2026-03-01".into(),
            travailleur: "Jean Dupont".into(),
            date_evaluation: "2026-03-01".into(),
            resume_actuel: String::new(),
            resume_importe: String::new(),
            empreinte_actuelle: "T|a=A".into(),
            empreinte_importee: "T|a=E".into(),
        };
        let vue = EvaluationVue { cle: conflit.cle.clone(), empreinte_actuelle: "T|a=A".into(), empreinte_importee: "T|a=E".into() };
        let ok = ChoixEvaluations { evaluations_importees: vec![conflit.cle.clone()], evaluations_vues: vec![vue.clone()] };
        assert!(verifier_choix(std::slice::from_ref(&conflit), &ok).is_ok());
        assert!(verifier_choix(&[], &ChoixEvaluations::default()).is_ok(), "aucune différence, aucun choix");
        let change = ConflitEvaluation { empreinte_actuelle: "T|a=N".into(), ..conflit.clone() };
        assert_eq!(verifier_choix(&[change], &ok).unwrap_err(), EVALUATIONS_MODIFIEES);
        let inconnue = ChoixEvaluations { evaluations_importees: vec!["evaluation:9:2026-01-01".into()], evaluations_vues: vec![vue] };
        assert_eq!(verifier_choix(&[conflit], &inconnue).unwrap_err(), EVALUATIONS_MODIFIEES);
    }

    fn conflit_et_vue() -> (ConflitEvaluation, EvaluationVue) {
        let conflit = ConflitEvaluation {
            cle: "evaluation:1:2026-03-01".into(),
            travailleur: "Jean Dupont".into(),
            date_evaluation: "2026-03-01".into(),
            resume_actuel: String::new(),
            resume_importe: String::new(),
            empreinte_actuelle: "T|a=A".into(),
            empreinte_importee: "T|a=E".into(),
        };
        let vue = EvaluationVue { cle: conflit.cle.clone(), empreinte_actuelle: "T|a=A".into(), empreinte_importee: "T|a=E".into() };
        (conflit, vue)
    }

    #[test]
    fn verifier_choix_gardee_sans_changement_ok() {
        let (conflit, vue) = conflit_et_vue();
        let gardee = ChoixEvaluations { evaluations_importees: vec![], evaluations_vues: vec![vue] };

        assert!(verifier_choix(&[conflit], &gardee).is_ok());
    }

    #[test]
    fn verifier_choix_gardee_puis_supprimee_refuse() {
        let (_, vue) = conflit_et_vue();
        let gardee = ChoixEvaluations { evaluations_importees: vec![], evaluations_vues: vec![vue] };

        assert_eq!(verifier_choix(&[], &gardee).unwrap_err(), EVALUATIONS_MODIFIEES);
    }

    #[test]
    fn verifier_choix_conflit_apparu_non_vu_refuse() {
        let (conflit, _) = conflit_et_vue();

        assert_eq!(verifier_choix(&[conflit], &ChoixEvaluations::default()).unwrap_err(), EVALUATIONS_MODIFIEES);
    }

    #[test]
    fn resume_des_trois_etats() {
        let items = |c: &[&str]| -> Vec<EvaluationItem> {
            c.iter().enumerate().map(|(k, c)| EvaluationItem { code: k.to_string(), section: String::new(), libelle: String::new(), ordre: k as i64, cotation: (*c).into() }).collect()
        };
        assert_eq!(resume(false, &items(&["A", "A"])), "Habilité au poste");
        assert_eq!(resume(false, &items(&["A", "E"])), "Non habilité au poste : 1 item à acquérir");
        assert_eq!(resume(true, &items(&["A"])), "Brouillon (1 item coté)");
        assert_eq!(resume(true, &items(&[])), "Brouillon (0 item coté)");
    }
}
