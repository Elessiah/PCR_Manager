//! Évaluation des compétences par grille (lot F).
//!
//! Une grille fixe de 14 items (modèle « Certificat d'habilitation au poste de travail —
//! Manipulateur en cardiologie interventionnelle »), commune à tous les appareils. Chaque item
//! est coté A (acquis), E (en cours), N (non acquis) ou NV (non vu). Une évaluation est
//! enregistrée avec ses 14 cotations (historique conservé, jamais modifiée) ; chaque item garde
//! son code stable et une copie de son libellé et de sa section.
//!
//! Le travailleur est « habilité » si tous les items de sa dernière évaluation sont « A ».
//! Décision de l'utilisateur (05/12/2026) : pour un travailleur affecté à au moins un appareil,
//! les compétences ne sont valides (`competences_ok`) que si sa dernière évaluation est
//! entièrement « A » ; « Non évalué » ou un item non acquis rend l'habilitation « partielle »
//! et crée une action (Actions, tableau de bord). Un travailleur sans appareil n'a que
//! l'affichage (règle C3). Pas d'échéance, pas de rappel.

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
    pub created_at: String,
    pub items: Vec<EvaluationItem>,
}

/// Dernière évaluation d'un travailleur (Actions, tableau de bord, barre latérale).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvaluationResume {
    pub travailleur_id: i64,
    pub evaluation_id: i64,
    pub date_evaluation: String,
    /// Libellés des items qui ne sont pas « A » (vide : habilité).
    pub non_acquis: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CotationSaisie {
    pub code: String,
    pub cotation: String,
}

/// Vérifie une saisie : date valide et pas dans le futur (jour local), chaque item de la grille
/// coté une seule fois avec A / E / N / NV. Renvoie la date nettoyée et les cotations dans
/// l'ordre de la grille.
pub(crate) fn valider_saisie(
    date_evaluation: &str,
    items: &[CotationSaisie],
    aujourd_hui: &str,
) -> Result<(String, Vec<&'static str>), String> {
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
    if manquants > 0 {
        return Err(format!(
            "Cotez tous les items de la grille avant d'enregistrer ({manquants} item{} sans cotation).",
            if manquants > 1 { "s" } else { "" }
        ));
    }
    Ok((date, cotations.into_iter().map(|c| c.unwrap_or("NV")).collect()))
}

/// Enregistre une évaluation (une transaction : l'évaluation et ses 14 items, ou rien).
pub(crate) fn creer_evaluation(
    conn: &mut rusqlite::Connection,
    travailleur_id: i64,
    date_evaluation: &str,
    items: &[CotationSaisie],
    aujourd_hui: &str,
) -> Result<Evaluation, String> {
    let (date, cotations) = valider_saisie(date_evaluation, items, aujourd_hui)?;
    const ACTION: &str = "Impossible d'enregistrer l'évaluation";
    let err = || crate::validators::db_err(ACTION, "elle est déjà enregistrée.", "le travailleur n'existe plus. Rechargez la page.");
    let tx = conn.transaction().map_err(err())?;
    let existe: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM travailleur WHERE id = ?1)", [travailleur_id], |r| r.get(0))
        .map_err(err())?;
    if !existe {
        return Err(format!("{ACTION} : le travailleur n'existe plus. Rechargez la page."));
    }
    tx.execute(
        "INSERT INTO evaluation (travailleur_id, date_evaluation, grille) VALUES (?1, ?2, ?3)",
        rusqlite::params![travailleur_id, date, GRILLE_CODE],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    for (ordre, (item, cotation)) in ITEMS.iter().zip(&cotations).enumerate() {
        tx.execute(
            "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, item.code, item.section, item.libelle, ordre as i64 + 1, cotation],
        )
        .map_err(err())?;
    }
    crate::db::log_acces(&tx, "CREATION", "evaluation", Some(id), false);
    tx.commit().map_err(err())?;
    lire_evaluation(conn, id)
        .map_err(err())?
        .ok_or_else(|| format!("{ACTION} : rechargez la page."))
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

fn ligne_evaluation(r: &rusqlite::Row) -> rusqlite::Result<Evaluation> {
    Ok(Evaluation {
        id: r.get(0)?,
        travailleur_id: r.get(1)?,
        date_evaluation: r.get(2)?,
        grille: r.get(3)?,
        created_at: r.get(4)?,
        items: Vec::new(),
    })
}

pub(crate) fn lire_evaluation(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<Option<Evaluation>> {
    use rusqlite::OptionalExtension;
    let ev = conn
        .query_row(
            "SELECT id, travailleur_id, date_evaluation, grille, created_at FROM evaluation WHERE id = ?1",
            [id],
            ligne_evaluation,
        )
        .optional()?;
    match ev {
        Some(mut ev) => {
            ev.items = items_evaluation(conn, ev.id)?;
            Ok(Some(ev))
        }
        None => Ok(None),
    }
}

/// Ordre de l'historique : la plus récente d'abord (date, puis saisie la plus récente).
const ORDRE_RECENT: &str = "date_evaluation DESC, created_at DESC, id DESC";

/// Évaluations d'un travailleur, la plus récente d'abord.
pub(crate) fn lister_evaluations(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<Vec<Evaluation>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, travailleur_id, date_evaluation, grille, created_at FROM evaluation WHERE travailleur_id = ?1 ORDER BY {ORDRE_RECENT}"
    ))?;
    let mut evaluations = stmt.query_map([travailleur_id], ligne_evaluation)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for ev in &mut evaluations {
        ev.items = items_evaluation(conn, ev.id)?;
    }
    Ok(evaluations)
}

/// Dernière évaluation de chaque travailleur évalué.
pub(crate) fn dernieres_evaluations(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<EvaluationResume>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, travailleur_id, date_evaluation FROM (
             SELECT id, travailleur_id, date_evaluation,
                    ROW_NUMBER() OVER (PARTITION BY travailleur_id ORDER BY {ORDRE_RECENT}) AS rang
             FROM evaluation
         ) WHERE rang = 1 ORDER BY travailleur_id"
    ))?;
    let lignes = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?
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
/// règle C3) ; sinon, vrai seulement si sa dernière évaluation existe et que tous ses items
/// sont « A » (« Non évalué » ou item non acquis : faux).
pub(crate) fn evaluation_ok(conn: &rusqlite::Connection, travailleur_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        &format!(
            "SELECT NOT EXISTS(SELECT 1 FROM travailleur_appareil WHERE travailleur_id = ?1)
                 OR COALESCE((
                     SELECT NOT EXISTS(SELECT 1 FROM evaluation_item i WHERE i.evaluation_id = e.id AND i.cotation <> 'A')
                     FROM evaluation e WHERE e.travailleur_id = ?1 ORDER BY {ORDRE_RECENT} LIMIT 1
                 ), 0)"
        ),
        [travailleur_id],
        |r| r.get(0),
    )
}

#[tauri::command]
pub async fn evaluation_create(
    travailleur_id: i64,
    date_evaluation: String,
    items: Vec<CotationSaisie>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Evaluation, String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let aujourd_hui = chrono::Local::now().format("%Y-%m-%d").to_string();
    creer_evaluation(&mut conn, travailleur_id, &date_evaluation, &items, &aujourd_hui)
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
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<EvaluationResume>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    dernieres_evaluations(&conn).map_err(crate::validators::db_err("Impossible de lire les évaluations", "", ""))
}

/// Taille maximale d'un PDF d'évaluation reçu du frontend (une page : quelques dizaines de Ko).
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

/// Enregistre le PDF d'une évaluation, généré localement par le frontend, à l'emplacement
/// choisi par l'utilisateur dans la fenêtre d'enregistrement : aucune copie ailleurs (pas de
/// fichier temporaire), rien n'est écrit si l'utilisateur annule. Le PDF contient le n° de
/// sécurité sociale du travailleur : l'export est tracé dans le journal (sans donnée).
/// Renvoie le chemin choisi, ou `None` si l'utilisateur a annulé.
#[tauri::command]
pub async fn evaluation_pdf_enregistrer(
    evaluation_id: i64,
    nom_fichier: String,
    file_b64: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Option<String>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let octets = pdf_recu(&file_b64)?;
    // L'évaluation doit exister (export depuis la fiche du travailleur).
    {
        let conn = state.get()?;
        if lire_evaluation(&conn, evaluation_id)
            .map_err(crate::validators::db_err("Impossible d'exporter l'évaluation", "", ""))?
            .is_none()
        {
            return Err("Impossible d'exporter l'évaluation : elle n'existe plus. Rechargez la page.".to_string());
        }
    }
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(nom_fichier_pdf(&nom_fichier))
        .add_filter("PDF", &["pdf"])
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(None) };
    let chemin = handle.path().to_path_buf();
    std::fs::write(&chemin, &octets).map_err(|e| {
        // Ni le chemin ni le contenu dans la trace (le nom de fichier peut contenir un nom).
        eprintln!("[evaluation] écriture du PDF : {:?}", e.kind());
        "Impossible d'enregistrer le PDF à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    if let Ok(conn) = state.get() {
        crate::db::log_acces(&conn, "EXPORT_PDF", "evaluation", Some(evaluation_id), false);
    }
    Ok(Some(chemin.to_string_lossy().to_string()))
}

// ─────────────────────────────────────────────────────────────────────────────
// Sauvegarde chiffrée (export / import)
// ─────────────────────────────────────────────────────────────────────────────

/// Toutes les évaluations avec leurs items (sauvegarde chiffrée uniquement).
pub(crate) fn exporter(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare("SELECT id, travailleur_id, date_evaluation, grille, created_at FROM evaluation ORDER BY id")?;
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

/// Évaluation lue d'un fichier d'import, validée : date (AAAA-MM-JJ, jour existant, pas dans
/// le futur), grille, 1 à `MAX_ITEMS_IMPORT` items aux codes uniques et cotés A / E / N / NV.
/// `None` : évaluation invalide (non importée, comptée).
pub(crate) fn evaluation_fichier(e: &serde_json::Value, aujourd_hui: &str) -> Option<(String, String, Vec<EvaluationItem>)> {
    let date = crate::commands::controle_qualite::jour_saisi(e["date_evaluation"].as_str())
        .filter(|d| crate::validators::validate_date(d).is_ok() && d.as_str() <= aujourd_hui)?;
    let grille = texte_fichier(&e["grille"], 100, false)?;
    let lignes = e["items"].as_array().filter(|l| !l.is_empty() && l.len() <= MAX_ITEMS_IMPORT)?;
    let mut items = Vec::with_capacity(lignes.len());
    let mut codes = std::collections::HashSet::new();
    for i in lignes {
        let code = texte_fichier(&i["code"], 100, false)?;
        if !codes.insert(code.clone()) {
            return None;
        }
        let cotation = i["cotation"].as_str().map(str::trim).filter(|c| COTATIONS.contains(c))?.to_string();
        items.push(EvaluationItem {
            code,
            section: texte_fichier(&i["section"], 200, true)?,
            libelle: texte_fichier(&i["libelle"], 1000, false)?,
            ordre: i["ordre"].as_i64().filter(|o| (0..=10_000).contains(o))?,
            cotation,
        });
    }
    Some((date, grille, items))
}

/// Importe une évaluation validée (`evaluation_fichier`) pour un travailleur de la base.
/// Déjà présente (même travailleur, même date, même grille, mêmes cotations et même
/// horodatage de saisie, ou horodatage absent du fichier) : ignorée, `false`.
pub(crate) fn importer_evaluation(
    tx: &rusqlite::Connection,
    travailleur_id: i64,
    date: &str,
    grille: &str,
    created_at: Option<&str>,
    items: &[EvaluationItem],
) -> rusqlite::Result<bool> {
    let mut cotations: Vec<(&str, &str)> = items.iter().map(|i| (i.code.as_str(), i.cotation.as_str())).collect();
    cotations.sort_unstable();
    let mut stmt = tx.prepare_cached(
        "SELECT id FROM evaluation WHERE travailleur_id = ?1 AND date_evaluation = ?2 AND grille = ?3          AND (?4 IS NULL OR created_at = ?4)",
    )?;
    let candidates = stmt
        .query_map(rusqlite::params![travailleur_id, date, grille, created_at], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in candidates {
        let existants = items_evaluation(tx, id)?;
        let mut existantes: Vec<(&str, &str)> = existants.iter().map(|i| (i.code.as_str(), i.cotation.as_str())).collect();
        existantes.sort_unstable();
        if existantes == cotations {
            return Ok(false);
        }
    }
    tx.execute(
        "INSERT INTO evaluation (travailleur_id, date_evaluation, grille, created_at) VALUES (?1, ?2, ?3, COALESCE(?4, datetime('now')))",
        rusqlite::params![travailleur_id, date, grille, created_at],
    )?;
    let id = tx.last_insert_rowid();
    for i in items {
        tx.execute(
            "INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, i.code, i.section, i.libelle, i.ordre, i.cotation],
        )?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> (rusqlite::Connection, i64) {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&mut conn).unwrap();
        conn.execute("INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E')", []).unwrap();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'Dupont', 'Jean')", []).unwrap();
        let t = conn.last_insert_rowid();
        (conn, t)
    }

    pub(crate) fn saisie(cotation: &str) -> Vec<CotationSaisie> {
        ITEMS.iter().map(|i| CotationSaisie { code: i.code.to_string(), cotation: cotation.to_string() }).collect()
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
    fn valider_saisie_exige_tous_les_items() {
        let mut s = saisie("A");
        s.pop();
        let err = valider_saisie("2026-12-05", &s, "2026-12-05").unwrap_err();
        assert!(err.contains("1 item sans cotation"), "{err}");
        s.truncate(10);
        let err = valider_saisie("2026-12-05", &s, "2026-12-05").unwrap_err();
        assert!(err.contains("4 items sans cotation"), "{err}");
    }

    #[test]
    fn valider_saisie_refuse_cotation_inconnue_doublon_code_inconnu() {
        let mut s = saisie("A");
        s[0].cotation = "B".into();
        assert!(valider_saisie("2026-12-05", &s, "2026-12-05").unwrap_err().contains("Cotation invalide"));
        let mut s = saisie("A");
        s[1].code = s[0].code.clone();
        assert!(valider_saisie("2026-12-05", &s, "2026-12-05").unwrap_err().contains("coté deux fois"));
        let mut s = saisie("A");
        s[0].code = "inconnu".into();
        assert!(valider_saisie("2026-12-05", &s, "2026-12-05").unwrap_err().contains("La grille a changé"));
    }

    #[test]
    fn valider_saisie_date_obligatoire_valide_et_pas_future() {
        let s = saisie("NV");
        assert!(valider_saisie("", &s, "2026-12-05").unwrap_err().contains("obligatoire"));
        assert!(valider_saisie("05/12/2026", &s, "2026-12-05").is_err(), "format ISO attendu");
        assert!(valider_saisie("2026-02-30", &s, "2026-12-05").is_err());
        assert!(valider_saisie("2026-12-06", &s, "2026-12-05").unwrap_err().contains("futur"));
        let (date, cot) = valider_saisie(" 2026-12-05 ", &s, "2026-12-05").unwrap();
        assert_eq!(date, "2026-12-05");
        assert_eq!(cot, vec!["NV"; 14]);
    }

    #[test]
    fn valider_saisie_accepte_l_ordre_quelconque_et_rend_l_ordre_de_la_grille() {
        let mut s = saisie("A");
        s.reverse();
        s[0].cotation = "N".into(); // dernier item de la grille
        let (_, cot) = valider_saisie("2026-12-05", &s, "2026-12-05").unwrap();
        assert_eq!(cot[13], "N");
        assert!(cot[..13].iter().all(|c| *c == "A"));
    }

    #[test]
    fn creer_puis_lister_conserve_l_historique_et_les_libelles() {
        let (mut conn, t) = base();
        let ev1 = creer_evaluation(&mut conn, t, "2026-01-10", &saisie("E"), "2026-12-05").unwrap();
        assert_eq!(ev1.items.len(), 14);
        assert_eq!(ev1.grille, GRILLE_CODE);
        assert_eq!(ev1.items[0].libelle, "Porter son dosimètre passif");
        assert_eq!(ev1.items[0].ordre, 1);
        let ev2 = creer_evaluation(&mut conn, t, "2026-06-01", &saisie("A"), "2026-12-05").unwrap();
        let liste = lister_evaluations(&conn, t).unwrap();
        assert_eq!(liste.iter().map(|e| e.id).collect::<Vec<_>>(), vec![ev2.id, ev1.id], "plus récente d'abord");
        let journal: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE entite = 'evaluation' AND operation = 'CREATION'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(journal, 2);
    }

    #[test]
    fn creer_refuse_un_travailleur_inexistant_sans_ecriture() {
        let (mut conn, t) = base();
        let err = creer_evaluation(&mut conn, t + 99, "2026-01-10", &saisie("A"), "2026-12-05").unwrap_err();
        assert!(err.contains("n'existe plus"), "{err}");
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM evaluation", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn creer_saisie_invalide_n_ecrit_rien() {
        let (mut conn, t) = base();
        let mut s = saisie("A");
        s.pop();
        assert!(creer_evaluation(&mut conn, t, "2026-01-10", &s, "2026-12-05").is_err());
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM evaluation_item", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn evaluation_ok_et_dernieres_suivent_la_derniere_evaluation() {
        let (mut conn, t) = base();
        assert!(evaluation_ok(&conn, t).unwrap(), "sans appareil : l'évaluation n'est pas exigée");
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation) VALUES (50, 1, 'Arceau')", []).unwrap();
        conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (?1, 50)", [t]).unwrap();
        assert!(!evaluation_ok(&conn, t).unwrap(), "avec un appareil, non évalué : à réaliser");
        assert!(dernieres_evaluations(&conn).unwrap().is_empty());

        let mut s = saisie("A");
        s[2].cotation = "N".into();
        s[5].cotation = "NV".into();
        creer_evaluation(&mut conn, t, "2026-03-01", &s, "2026-12-05").unwrap();
        assert!(!evaluation_ok(&conn, t).unwrap(), "items non acquis : à compléter");
        let d = dernieres_evaluations(&conn).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].date_evaluation, "2026-03-01");
        assert_eq!(d[0].non_acquis, vec![ITEMS[2].libelle.to_string(), ITEMS[5].libelle.to_string()]);

        // Une évaluation plus ancienne saisie ensuite ne remplace pas la dernière.
        creer_evaluation(&mut conn, t, "2026-01-01", &saisie("A"), "2026-12-05").unwrap();
        assert!(!evaluation_ok(&conn, t).unwrap());
        // Une évaluation plus récente, entièrement « A » : habilité.
        let ev = creer_evaluation(&mut conn, t, "2026-04-01", &saisie("A"), "2026-12-05").unwrap();
        assert!(evaluation_ok(&conn, t).unwrap());
        let d = dernieres_evaluations(&conn).unwrap();
        assert_eq!(d[0].evaluation_id, ev.id);
        assert!(d[0].non_acquis.is_empty());
    }

    #[test]
    fn meme_jour_la_derniere_saisie_l_emporte() {
        let (mut conn, t) = base();
        creer_evaluation(&mut conn, t, "2026-03-01", &saisie("E"), "2026-12-05").unwrap();
        let ev = creer_evaluation(&mut conn, t, "2026-03-01", &saisie("A"), "2026-12-05").unwrap();
        assert_eq!(dernieres_evaluations(&conn).unwrap()[0].evaluation_id, ev.id);
        assert!(evaluation_ok(&conn, t).unwrap());
    }

    #[test]
    fn nom_fichier_pdf_sans_chemin() {
        assert_eq!(nom_fichier_pdf("../../etc/passwd"), "_.._etc_passwd.pdf");
        assert_eq!(nom_fichier_pdf("Evaluation_Dupont_2026-12-05.pdf"), "Evaluation_Dupont_2026-12-05.pdf");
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
}
