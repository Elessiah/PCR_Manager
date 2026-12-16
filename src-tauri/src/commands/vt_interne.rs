//! Vérification technique interne saisie avec la grille (lot H). La grille complète une ligne
//! `verification_technique` (type `annuelle_interne`) : intervenant, salle, détecteur, réglages,
//! 4 débits de dose (µSv/h) et 8 items cotés C (conforme) / NC (non concerné) / AR (à réaliser).
//! Tout est obligatoire, pas de brouillon. Un item AR reste « à réaliser » tant qu'il n'est pas
//! marqué fait et que la grille est la dernière vérification interne de l'appareil.
//! Export PDF : construit par le frontend, écrit uniquement là où l'utilisateur le choisit.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::auth_totp;
use crate::db::DbState;
use crate::models::{VtInterneGrille, VtInterneItem};

/// Codes des 8 items de la grille, dans l'ordre d'affichage (libellés : src/lib/vtInterne.ts).
pub(crate) const CODES_ITEMS: [&str; 8] = [
    "voyants_lumineux",
    "etat_installation",
    "affichages",
    "declencheurs",
    "generateurs",
    "arret_urgence",
    "marquage_ce",
    "porte_adjacente",
];

pub(crate) const COTATIONS: [&str; 3] = ["C", "NC", "AR"];

const TEXTE_MAX: usize = 200;
const COMMENTAIRE_MAX: usize = 2000;
/// Taille maximale du PDF exporté.
const PDF_MAX: usize = 5 * 1024 * 1024;

/// Item saisi : code et cotation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ItemSaisi {
    pub code: String,
    pub cotation: String,
}

/// Grille saisie par le formulaire.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GrilleSaisie {
    pub date_realisation: String,
    pub intervenant: String,
    pub salle: String,
    pub detecteur_marque: String,
    pub detecteur_type: String,
    pub detecteur_numero: String,
    pub detecteur_date_etalonnage: String,
    pub reglage_distance: String,
    pub reglage_kv: f64,
    pub reglage_ma: f64,
    pub reglage_mode: String,
    pub dose_1m: f64,
    pub dose_paravent: f64,
    pub dose_poste_commande: f64,
    pub dose_salle_reveil: f64,
    pub items: Vec<ItemSaisi>,
}

fn texte(label: &str, v: &str) -> Result<String, String> {
    let t = crate::validators::texte_saisi(label, Some(v), TEXTE_MAX, true)?.unwrap_or_default();
    if t.contains(['\n', '\r', '\t']) {
        return Err(format!("{label} tient sur une ligne."));
    }
    Ok(t)
}

fn positif(label: &str, v: f64) -> Result<f64, String> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("{label} doit être un nombre positif."));
    }
    Ok(v)
}

fn dose(label: &str, v: f64) -> Result<f64, String> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("{label} doit être un nombre positif ou nul, en µSv/h."));
    }
    Ok(v)
}

/// Valide et nettoie une grille : tout obligatoire, dates jamais dans le futur, les 8 items
/// cotés une fois chacun.
pub(crate) fn verifier_grille(g: &GrilleSaisie, aujourd_hui: &str) -> Result<GrilleSaisie, String> {
    let mut vus: HashMap<&str, &str> = HashMap::new();
    for it in &g.items {
        if !CODES_ITEMS.contains(&it.code.as_str()) {
            return Err("La grille contient un item inconnu. Rechargez la page.".to_string());
        }
        if !COTATIONS.contains(&it.cotation.as_str()) {
            return Err("Chaque item se cote C, NC ou AR.".to_string());
        }
        if vus.insert(it.code.as_str(), it.cotation.as_str()).is_some() {
            return Err("Un item de la grille est coté deux fois. Rechargez la page.".to_string());
        }
    }
    if vus.len() != CODES_ITEMS.len() {
        return Err("Cotez tous les items de la grille (C, NC ou AR).".to_string());
    }
    let items = CODES_ITEMS.iter().map(|c| ItemSaisi { code: (*c).to_string(), cotation: vus[c].to_string() }).collect();
    Ok(GrilleSaisie {
        date_realisation: crate::validators::required_past_date("La date de la vérification", &g.date_realisation, aujourd_hui)?,
        intervenant: texte("L'intervenant", &g.intervenant)?,
        salle: texte("La salle", &g.salle)?,
        detecteur_marque: texte("La marque du détecteur", &g.detecteur_marque)?,
        detecteur_type: texte("Le type du détecteur", &g.detecteur_type)?,
        detecteur_numero: texte("Le numéro du détecteur", &g.detecteur_numero)?,
        detecteur_date_etalonnage: crate::validators::required_past_date(
            "La date d'étalonnage du détecteur",
            &g.detecteur_date_etalonnage,
            aujourd_hui,
        )?,
        reglage_distance: texte("La distance", &g.reglage_distance)?,
        reglage_kv: positif("La tension (kV)", g.reglage_kv)?,
        reglage_ma: positif("L'intensité (mA)", g.reglage_ma)?,
        reglage_mode: texte("Le mode", &g.reglage_mode)?,
        dose_1m: dose("Le débit de dose à 1 m", g.dose_1m)?,
        dose_paravent: dose("Le débit de dose derrière le paravent", g.dose_paravent)?,
        dose_poste_commande: dose("Le débit de dose au poste de commande", g.dose_poste_commande)?,
        dose_salle_reveil: dose("Le débit de dose en salle de réveil", g.dose_salle_reveil)?,
        items,
    })
}

const COLONNES: &str = "g.verification_id, v.appareil_id, v.date_realisation, g.intervenant, g.salle, g.detecteur_marque, \
    g.detecteur_type, g.detecteur_numero, g.detecteur_date_etalonnage, g.reglage_distance, g.reglage_kv, g.reglage_ma, \
    g.reglage_mode, g.dose_1m, g.dose_paravent, g.dose_poste_commande, g.dose_salle_reveil";

fn ligne_grille(r: &rusqlite::Row) -> rusqlite::Result<VtInterneGrille> {
    Ok(VtInterneGrille {
        verification_id: r.get(0)?,
        appareil_id: r.get(1)?,
        date_realisation: r.get(2)?,
        intervenant: r.get(3)?,
        salle: r.get(4)?,
        detecteur_marque: r.get(5)?,
        detecteur_type: r.get(6)?,
        detecteur_numero: r.get(7)?,
        detecteur_date_etalonnage: r.get(8)?,
        reglage_distance: r.get(9)?,
        reglage_kv: r.get(10)?,
        reglage_ma: r.get(11)?,
        reglage_mode: r.get(12)?,
        dose_1m: r.get(13)?,
        dose_paravent: r.get(14)?,
        dose_poste_commande: r.get(15)?,
        dose_salle_reveil: r.get(16)?,
        items: Vec::new(),
    })
}

/// Toutes les grilles avec leurs items (ordre de la grille), la plus récente d'abord.
pub(crate) fn lister_grilles(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<VtInterneGrille>> {
    grilles_ou(conn, None, None, None)
}

/// Les grilles des appareils d'un établissement (lot T : jamais celles d'un autre).
pub(crate) fn lister_grilles_etablissement(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<VtInterneGrille>> {
    grilles_ou(conn, None, None, Some(etablissement_id))
}

/// Une seule grille (celle de la vérification `verification_id`), ou `None`.
pub(crate) fn lire_grille(conn: &rusqlite::Connection, verification_id: i64) -> rusqlite::Result<Option<VtInterneGrille>> {
    Ok(grilles_ou(conn, Some(verification_id), None, None)?.pop())
}

/// Les grilles d'un seul appareil (historique de la fiche, sans relire toute la base).
pub(crate) fn lister_grilles_appareil(conn: &rusqlite::Connection, appareil_id: i64) -> rusqlite::Result<Vec<VtInterneGrille>> {
    grilles_ou(conn, None, Some(appareil_id), None)
}

/// Toutes les grilles, ou seulement celle d'une vérification, celles d'un appareil ou celles
/// des appareils d'un établissement.
fn grilles_ou(
    conn: &rusqlite::Connection,
    verification_id: Option<i64>,
    appareil_id: Option<i64>,
    etablissement_id: Option<i64>,
) -> rusqlite::Result<Vec<VtInterneGrille>> {
    let filtres = [verification_id, appareil_id, etablissement_id];
    let mut grilles = conn
        .prepare(&format!(
            "SELECT {COLONNES} FROM vt_interne_grille g JOIN verification_technique v ON v.id = g.verification_id \
             WHERE (?1 IS NULL OR g.verification_id = ?1) AND (?2 IS NULL OR v.appareil_id = ?2) \
             AND (?3 IS NULL OR v.appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?3)) \
             ORDER BY v.date_realisation DESC, g.verification_id DESC"
        ))?
        .query_map(filtres, ligne_grille)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut items: HashMap<i64, Vec<VtInterneItem>> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT i.verification_id, i.id, i.code, i.cotation, i.ar_fait_le, i.ar_commentaire FROM vt_interne_item i \
         JOIN verification_technique v ON v.id = i.verification_id \
         WHERE (?1 IS NULL OR i.verification_id = ?1) AND (?2 IS NULL OR v.appareil_id = ?2) \
         AND (?3 IS NULL OR v.appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?3))",
    )?;
    let lignes = stmt.query_map(filtres, |r| {
        Ok((
            r.get::<_, i64>(0)?,
            VtInterneItem { id: r.get(1)?, code: r.get(2)?, cotation: r.get(3)?, ar_fait_le: r.get(4)?, ar_commentaire: r.get(5)? },
        ))
    })?;
    for l in lignes {
        let (v, it) = l?;
        items.entry(v).or_default().push(it);
    }
    let rang = |code: &str| CODES_ITEMS.iter().position(|c| *c == code).unwrap_or(usize::MAX);
    for g in &mut grilles {
        let mut its = items.remove(&g.verification_id).unwrap_or_default();
        its.sort_by_key(|i| (rang(&i.code), i.id));
        g.items = its;
    }
    Ok(grilles)
}

#[tauri::command]
pub async fn vt_interne_grille_list(
    etablissement_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<VtInterneGrille>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_grilles_etablissement(&conn, etablissement_id).map_err(crate::validators::db_err("Impossible de charger les vérifications techniques internes", "", ""))
}

fn err_grille() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(
        "Impossible d'enregistrer la vérification technique interne",
        "cette vérification existe déjà.",
        "l'appareil n'existe plus. Rechargez la page.",
    )
}

fn ecrire_grille(tx: &rusqlite::Transaction, verification_id: i64, g: &GrilleSaisie) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, \
         detecteur_numero, detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, \
         dose_paravent, dose_poste_commande, dose_salle_reveil) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        rusqlite::params![
            verification_id,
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
    )?;
    Ok(())
}

/// Observations d'une VT interne à grille (facultatives, comme à la saisie simple) : seul
/// endroit où corriger ou retirer les notes qu'un import y a ajoutées.
pub(crate) fn verifier_observations(observations: Option<&str>) -> Result<Option<String>, String> {
    crate::validators::texte_saisi("Les observations", observations, crate::commands::export_import::OBSERVATIONS_MAX, false)
}

/// Crée la vérification interne et sa grille en une transaction (une par appareil et par jour).
pub(crate) fn creer_grille(
    conn: &mut rusqlite::Connection,
    appareil_id: i64,
    g: &GrilleSaisie,
    observations: Option<&str>,
) -> Result<i64, String> {
    let err = err_grille;
    let tx = conn.transaction().map_err(err())?;
    let avant = crate::db::compteur_suivi(&tx).map_err(err())?;
    crate::commands::verification::verifier_interne_unique(&tx, appareil_id, "annuelle_interne", &g.date_realisation, None)?;
    tx.execute(
        "INSERT INTO verification_technique (appareil_id, type, date_realisation, realise_par, observations) VALUES (?1, 'annuelle_interne', ?2, ?3, ?4)",
        rusqlite::params![appareil_id, g.date_realisation, g.intervenant, observations],
    )
    .map_err(err())?;
    let id = tx.last_insert_rowid();
    ecrire_grille(&tx, id, g).map_err(err())?;
    for it in &g.items {
        tx.execute(
            "INSERT INTO vt_interne_item (verification_id, code, cotation) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, it.code, it.cotation],
        )
        .map_err(err())?;
    }
    crate::db::compter_une_ecriture(&tx, avant).map_err(err())?;
    crate::db::journaliser(&tx, "CREATION", "verification_technique", Some(id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(id)
}

/// Modifie une grille existante. Un item toujours AR garde son « fait le » ; un item qui
/// n'est plus AR le perd. Refusée si la nouvelle date suit un « fait le » conservé.
pub(crate) fn modifier_grille(
    conn: &mut rusqlite::Connection,
    verification_id: i64,
    g: &GrilleSaisie,
    observations: Option<&str>,
) -> Result<(), String> {
    let err = err_grille;
    let tx = conn.transaction().map_err(err())?;
    let avant = crate::db::compteur_suivi(&tx).map_err(err())?;
    let appareil_id: Option<i64> = tx
        .query_row(
            "SELECT v.appareil_id FROM verification_technique v JOIN vt_interne_grille g ON g.verification_id = v.id WHERE v.id = ?1",
            [verification_id],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
        .map_err(err())?;
    let Some(appareil_id) = appareil_id else {
        return Err("Impossible d'enregistrer la vérification technique interne : elle n'existe plus. Rechargez la page.".to_string());
    };
    crate::commands::verification::verifier_interne_unique(&tx, appareil_id, "annuelle_interne", &g.date_realisation, Some(verification_id))?;
    tx.execute(
        "UPDATE verification_technique SET date_realisation = ?2, realise_par = ?3, observations = ?4 WHERE id = ?1",
        rusqlite::params![verification_id, g.date_realisation, g.intervenant, observations],
    )
    .map_err(err())?;
    ecrire_grille(&tx, verification_id, g).map_err(err())?;
    for it in &g.items {
        let n = tx
            .execute(
                "UPDATE vt_interne_item SET cotation = ?3, \
                   ar_fait_le = CASE WHEN ?3 = 'AR' THEN ar_fait_le END, \
                   ar_commentaire = CASE WHEN ?3 = 'AR' THEN ar_commentaire END \
                 WHERE verification_id = ?1 AND code = ?2",
                rusqlite::params![verification_id, it.code, it.cotation],
            )
            .map_err(err())?;
        if n == 0 {
            tx.execute(
                "INSERT INTO vt_interne_item (verification_id, code, cotation) VALUES (?1, ?2, ?3)",
                rusqlite::params![verification_id, it.code, it.cotation],
            )
            .map_err(err())?;
        }
    }
    let fait_avant: Option<String> = tx
        .query_row(
            "SELECT MIN(ar_fait_le) FROM vt_interne_item WHERE verification_id = ?1 AND ar_fait_le IS NOT NULL AND ar_fait_le < ?2",
            rusqlite::params![verification_id, g.date_realisation],
            |r| r.get(0),
        )
        .map_err(err())?;
    if let Some(fait) = fait_avant {
        // La transaction est annulée (drop) : rien n'est modifié.
        return Err(format!(
            "Impossible d'enregistrer la vérification technique interne : un élément « À réaliser » est marqué fait le {}, avant la nouvelle date. Choisissez une date antérieure ou égale.",
            date_fr(&fait)
        ));
    }
    crate::db::compter_une_ecriture(&tx, avant).map_err(err())?;
    crate::db::journaliser(&tx, "MODIFICATION", "verification_technique", Some(verification_id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn vt_interne_grille_create(
    appareil_id: i64,
    grille: GrilleSaisie,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let g = verifier_grille(&grille, &crate::commands::controle_qualite::aujourd_hui())?;
    let observations = verifier_observations(observations.as_deref())?;
    let mut conn = state.get()?;
    creer_grille(&mut conn, appareil_id, &g, observations.as_deref())
}

#[tauri::command]
pub async fn vt_interne_grille_update(
    verification_id: i64,
    grille: GrilleSaisie,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let g = verifier_grille(&grille, &crate::commands::controle_qualite::aujourd_hui())?;
    let observations = verifier_observations(observations.as_deref())?;
    let mut conn = state.get()?;
    modifier_grille(&mut conn, verification_id, &g, observations.as_deref())
}

/// AAAA-MM-JJ → JJ/MM/AAAA (messages d'erreur).
fn date_fr(iso: &str) -> String {
    match (iso.get(0..4), iso.get(5..7), iso.get(8..10)) {
        (Some(a), Some(m), Some(j)) => format!("{j}/{m}/{a}"),
        _ => iso.to_string(),
    }
}

/// « Marquer comme fait » un item AR encore ouvert : date jamais dans le futur ni avant la
/// vérification, commentaire facultatif.
pub(crate) fn marquer_ar_fait(
    conn: &mut rusqlite::Connection,
    item_id: i64,
    date: &str,
    commentaire: Option<&str>,
    aujourd_hui: &str,
) -> Result<(), String> {
    const ACTION: &str = "Impossible de marquer l'action comme faite";
    let date = crate::validators::required_past_date("La date de réalisation", date, aujourd_hui)?;
    let commentaire = crate::validators::texte_saisi("Le commentaire", commentaire, COMMENTAIRE_MAX, false)?;
    let err = || crate::validators::db_err(ACTION, "", "");
    let tx = conn.transaction().map_err(err())?;
    // `close` : une VT interne plus récente du même appareil a clos les éléments AR de celle-ci.
    let ligne: Option<(String, Option<String>, String, bool)> = tx
        .query_row(
            "SELECT i.cotation, i.ar_fait_le, substr(trim(v.date_realisation), 1, 10), \
               EXISTS(SELECT 1 FROM verification_technique w WHERE w.appareil_id = v.appareil_id AND w.type = 'annuelle_interne' \
                      AND substr(trim(w.date_realisation), 1, 10) > substr(trim(v.date_realisation), 1, 10)) \
             FROM vt_interne_item i JOIN verification_technique v ON v.id = i.verification_id WHERE i.id = ?1",
            [item_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map(Some)
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
        .map_err(err())?;
    let Some((cotation, fait_le, date_vt, close)) = ligne else {
        return Err(format!("{ACTION} : elle n'existe plus. Rechargez la page."));
    };
    if close {
        return Err(format!("{ACTION} : une vérification technique interne plus récente l'a close. Rechargez la page."));
    }
    if cotation != "AR" {
        return Err(format!("{ACTION} : cet item n'est pas « à réaliser ». Rechargez la page."));
    }
    if fait_le.is_some() {
        return Err(format!("{ACTION} : elle est déjà marquée comme faite. Rechargez la page."));
    }
    if date < date_vt {
        return Err(format!("{ACTION} : la date de réalisation ne peut pas précéder celle de la vérification."));
    }
    tx.execute(
        "UPDATE vt_interne_item SET ar_fait_le = ?2, ar_commentaire = ?3 WHERE id = ?1",
        rusqlite::params![item_id, date, commentaire],
    )
    .map_err(err())?;
    crate::db::journaliser(&tx, "MODIFICATION", "vt_interne_item", Some(item_id), false).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(())
}

#[tauri::command]
pub async fn vt_interne_ar_fait(
    item_id: i64,
    date: String,
    commentaire: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    marquer_ar_fait(&mut conn, item_id, &date, commentaire.as_deref(), &crate::commands::controle_qualite::aujourd_hui())
}

/// Nom de fichier du PDF : seulement lettres, chiffres, « - », « _ » et « . », extension .pdf.
pub(crate) fn nom_fichier_pdf(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .take(120)
        .collect();
    let propre = propre.trim_matches('.').to_string();
    let base = if propre.is_empty() { "VT_interne".to_string() } else { propre };
    if base.to_lowercase().ends_with(".pdf") { base } else { format!("{base}.pdf") }
}

/// Décode et vérifie le PDF reçu du frontend (en-tête « %PDF- », 5 Mo au plus).
pub(crate) fn pdf_recu(file_b64: &str) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose, Engine};
    const INVALIDE: &str = "Le PDF de la vérification est invalide. Relancez l'export.";
    if file_b64.len() > PDF_MAX.div_ceil(3) * 4 {
        return Err("Le PDF de la vérification est trop volumineux. Relancez l'export.".to_string());
    }
    let octets = general_purpose::STANDARD.decode(file_b64.as_bytes()).map_err(|_| INVALIDE.to_string())?;
    if !octets.starts_with(b"%PDF-") {
        return Err(INVALIDE.to_string());
    }
    Ok(octets)
}

fn grille_existe(conn: &rusqlite::Connection, verification_id: i64) -> Result<(), String> {
    let existe = crate::commands::verification::a_une_grille(conn, verification_id)
        .map_err(crate::validators::db_err("Impossible d'exporter la vérification", "", ""))?;
    if !existe {
        return Err("Impossible d'exporter la vérification : elle n'existe plus. Rechargez la page.".to_string());
    }
    Ok(())
}

/// Enregistre le PDF de la grille là où l'utilisateur le choisit (jamais ailleurs). `false` si
/// l'utilisateur annule.
#[tauri::command]
pub async fn vt_interne_pdf_enregistrer(
    verification_id: i64,
    nom_fichier: String,
    file_b64: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<bool, String> {
    auth_totp::ensure_authenticated(&session)?;
    let octets = pdf_recu(&file_b64)?;
    {
        let conn = state.get()?;
        grille_existe(&conn, verification_id)?;
    }
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(nom_fichier_pdf(&nom_fichier))
        .add_filter("PDF", &["pdf"])
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(false) };
    // La fenêtre a pu rester ouverte longtemps : session vérifiée à nouveau avant d'écrire.
    auth_totp::ensure_authenticated(&session)?;
    std::fs::write(handle.path(), &octets).map_err(|e| {
        eprintln!("[vt_interne] écriture du PDF : {:?}", e.kind());
        "Impossible d'enregistrer le PDF à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    if let Ok(conn) = state.get() {
        crate::db::log_acces(&conn, "LECTURE", "vt_interne_pdf", Some(verification_id), false);
    }
    Ok(true)
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub(crate) fn grille(date: &str, cotation: &str) -> GrilleSaisie {
        GrilleSaisie {
            date_realisation: date.into(),
            intervenant: " M. Martin ".into(),
            salle: "Bloc 2".into(),
            detecteur_marque: "RaySafe".into(),
            detecteur_type: "X2".into(),
            detecteur_numero: "123".into(),
            detecteur_date_etalonnage: "2026-01-15".into(),
            reglage_distance: "1 m".into(),
            reglage_kv: 70.0,
            reglage_ma: 2.5,
            reglage_mode: "Scopie".into(),
            dose_1m: 12.5,
            dose_paravent: 0.0,
            dose_poste_commande: 0.3,
            dose_salle_reveil: 0.1,
            items: CODES_ITEMS.iter().rev().map(|c| ItemSaisi { code: (*c).into(), cotation: cotation.into() }).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::tests_support::grille;

    const JOUR: &str = "2026-12-05";

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (10, 1, 'Arceau');",
        )
        .unwrap();
        conn
    }

    #[test]
    fn verifier_grille_nettoie_et_ordonne_les_items() {
        let g = verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap();
        assert_eq!(g.intervenant, "M. Martin");
        assert_eq!(g.items.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), CODES_ITEMS);
    }

    #[test]
    fn verifier_grille_tout_est_obligatoire() {
        let mut g = grille("2026-11-02", "C");
        g.salle = "  ".into();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("salle"));
        let mut g = grille("2026-12-06", "C");
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("futur"));
        g = grille("2026-11-02", "C");
        g.detecteur_date_etalonnage = "".into();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("étalonnage"));
        g = grille("2026-11-02", "C");
        g.reglage_kv = 0.0;
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("kV"));
        g = grille("2026-11-02", "C");
        g.dose_1m = -1.0;
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("µSv/h"));
        g = grille("2026-11-02", "C");
        g.dose_paravent = f64::NAN;
        assert!(verifier_grille(&g, JOUR).is_err());
        g = grille("2026-11-02", "C");
        g.reglage_mode = "a\nb".into();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("une ligne"));
    }

    #[test]
    fn verifier_grille_items_complets_uniques_et_cotes() {
        let mut g = grille("2026-11-02", "C");
        g.items.pop();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("Cotez tous"));
        let mut g = grille("2026-11-02", "C");
        g.items[0].cotation = "X".into();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("C, NC ou AR"));
        let mut g = grille("2026-11-02", "C");
        g.items[1].code = g.items[0].code.clone();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("deux fois"));
        let mut g = grille("2026-11-02", "C");
        g.items[0].code = "inconnu".into();
        assert!(verifier_grille(&g, JOUR).unwrap_err().contains("inconnu"));
    }

    #[test]
    fn creation_liste_et_une_par_jour() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "AR"), JOUR).unwrap();
        let id = creer_grille(&mut conn, 10, &g, None).unwrap();
        let liste = lister_grilles(&conn).unwrap();
        assert_eq!(liste.len(), 1);
        assert_eq!(liste[0].verification_id, id);
        assert_eq!(liste[0].appareil_id, 10);
        assert_eq!(liste[0].items.len(), 8);
        assert_eq!(liste[0].items[0].code, CODES_ITEMS[0]);
        let (type_, par): (String, String) = conn
            .query_row("SELECT type, realise_par FROM verification_technique WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((type_.as_str(), par.as_str()), ("annuelle_interne", "M. Martin"));
        assert_eq!(creer_grille(&mut conn, 10, &g, None).unwrap_err(), crate::commands::verification::VT_INTERNE_MEME_JOUR);
        assert!(creer_grille(&mut conn, 99, &verifier_grille(&grille("2026-11-03", "C"), JOUR).unwrap(), None).is_err());
    }

    #[test]
    fn grilles_d_un_seul_appareil() {
        let mut conn = db();
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation) VALUES (20, 1, 'Mobile')", []).unwrap();
        let a = creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap(), None).unwrap();
        let b = creer_grille(&mut conn, 20, &verifier_grille(&grille("2026-11-03", "NC"), JOUR).unwrap(), None).unwrap();
        let dix = lister_grilles_appareil(&conn, 10).unwrap();
        assert_eq!(dix.iter().map(|g| g.verification_id).collect::<Vec<_>>(), vec![a]);
        assert_eq!(dix[0].items.len(), 8);
        let vingt = lister_grilles_appareil(&conn, 20).unwrap();
        assert_eq!(vingt.iter().map(|g| g.verification_id).collect::<Vec<_>>(), vec![b]);
        assert_eq!(vingt[0].items.len(), 8);
        assert!(lister_grilles_appareil(&conn, 99).unwrap().is_empty());
        assert_eq!(lister_grilles(&conn).unwrap().len(), 2);
        assert_eq!(lire_grille(&conn, b).unwrap().unwrap().items.len(), 8);
    }

    #[test]
    fn modification_garde_le_fait_des_items_toujours_ar() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "AR"), JOUR).unwrap();
        let id = creer_grille(&mut conn, 10, &g, None).unwrap();
        let items = lister_grilles(&conn).unwrap()[0].items.clone();
        marquer_ar_fait(&mut conn, items[0].id, "2026-11-10", Some("ok"), JOUR).unwrap();
        marquer_ar_fait(&mut conn, items[1].id, "2026-11-10", None, JOUR).unwrap();
        let mut g2 = g.clone();
        g2.items[1].cotation = "C".into();
        g2.date_realisation = "2026-11-03".into();
        modifier_grille(&mut conn, id, &g2, None).unwrap();
        let apres = &lister_grilles(&conn).unwrap()[0];
        assert_eq!(apres.date_realisation, "2026-11-03");
        assert_eq!(apres.items[0].ar_fait_le.as_deref(), Some("2026-11-10"));
        assert_eq!(apres.items[0].ar_commentaire.as_deref(), Some("ok"));
        assert_eq!(apres.items[1].cotation, "C");
        assert_eq!(apres.items[1].ar_fait_le, None);
        assert!(modifier_grille(&mut conn, 999, &g2, None).unwrap_err().contains("n'existe plus"));
    }

    #[test]
    fn modification_refuse_un_jour_deja_pris() {
        let mut conn = db();
        creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap(), None).unwrap();
        let id = creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-11-05", "C"), JOUR).unwrap(), None).unwrap();
        let g = verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap();
        assert_eq!(modifier_grille(&mut conn, id, &g, None).unwrap_err(), crate::commands::verification::VT_INTERNE_MEME_JOUR);
    }

    #[test]
    fn marquer_ar_fait_regles() {
        let mut conn = db();
        let mut g = verifier_grille(&grille("2026-11-02", "AR"), JOUR).unwrap();
        g.items[0].cotation = "C".into();
        creer_grille(&mut conn, 10, &g, None).unwrap();
        let items = lister_grilles(&conn).unwrap()[0].items.clone();
        assert!(marquer_ar_fait(&mut conn, items[0].id, "2026-11-10", None, JOUR).unwrap_err().contains("pas « à réaliser »"));
        assert!(marquer_ar_fait(&mut conn, items[1].id, "2026-11-01", None, JOUR).unwrap_err().contains("précéder"));
        assert!(marquer_ar_fait(&mut conn, items[1].id, "2026-12-06", None, JOUR).unwrap_err().contains("futur"));
        marquer_ar_fait(&mut conn, items[1].id, "2026-11-02", Some("  "), JOUR).unwrap();
        assert!(marquer_ar_fait(&mut conn, items[1].id, "2026-11-03", None, JOUR).unwrap_err().contains("déjà"));
        assert!(marquer_ar_fait(&mut conn, 9999, "2026-11-03", None, JOUR).unwrap_err().contains("n'existe plus"));
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE entite = 'vt_interne_item' AND operation = 'MODIFICATION'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn modification_refuse_une_date_apres_un_fait_le_conserve() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "AR"), JOUR).unwrap();
        let id = creer_grille(&mut conn, 10, &g, None).unwrap();
        let item = lister_grilles(&conn).unwrap()[0].items[0].clone();
        marquer_ar_fait(&mut conn, item.id, "2026-11-10", None, JOUR).unwrap();
        let mut g2 = g.clone();
        g2.date_realisation = "2026-11-20".into();
        let e = modifier_grille(&mut conn, id, &g2, None).unwrap_err();
        assert!(e.contains("10/11/2026"), "{e}");
        assert_eq!(lister_grilles(&conn).unwrap()[0].date_realisation, "2026-11-02");
        // Le même jour que le « fait le » reste accepté.
        g2.date_realisation = "2026-11-10".into();
        modifier_grille(&mut conn, id, &g2, None).unwrap();
    }

    #[test]
    fn marquer_ar_fait_refuse_un_item_clos_par_une_vt_plus_recente() {
        let mut conn = db();
        creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-10-01", "AR"), JOUR).unwrap(), None).unwrap();
        let ancien = lister_grilles(&conn).unwrap()[0].items[0].clone();
        creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap(), None).unwrap();
        let e = marquer_ar_fait(&mut conn, ancien.id, "2026-11-10", None, JOUR).unwrap_err();
        assert!(e.contains("plus récente"), "{e}");
    }

    #[test]
    fn suppression_de_la_verification_retire_grille_et_items() {
        let mut conn = db();
        let id = creer_grille(&mut conn, 10, &verifier_grille(&grille("2026-11-02", "AR"), JOUR).unwrap(), None).unwrap();
        crate::commands::verification::supprimer_verification(&mut conn, id).unwrap();
        let n: i64 = conn.query_row("SELECT (SELECT COUNT(*) FROM vt_interne_grille) + (SELECT COUNT(*) FROM vt_interne_item)", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn nom_et_contenu_du_pdf() {
        use base64::{engine::general_purpose, Engine};
        assert_eq!(nom_fichier_pdf("VT_interne_Arceau/Bloc 2_2026-11-02.pdf"), "VT_interne_Arceau_Bloc_2_2026-11-02.pdf");
        assert_eq!(nom_fichier_pdf("../x"), "_x.pdf");
        assert_eq!(nom_fichier_pdf(""), "VT_interne.pdf");
        assert!(pdf_recu(&general_purpose::STANDARD.encode(b"%PDF-1.4 x")).is_ok());
        assert!(pdf_recu(&general_purpose::STANDARD.encode(b"<html>")).is_err());
        assert!(pdf_recu("***").is_err());
        assert!(pdf_recu(&"A".repeat(PDF_MAX.div_ceil(3) * 4 + 4)).unwrap_err().contains("volumineux"));
    }

    fn observations(conn: &rusqlite::Connection, id: i64) -> Option<String> {
        conn.query_row("SELECT observations FROM verification_technique WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn creer_grille_avec_observations_enregistrees() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap();

        let id = creer_grille(&mut conn, 10, &g, Some("RAS")).unwrap();

        assert_eq!(observations(&conn, id).as_deref(), Some("RAS"));
    }

    #[test]
    fn modifier_grille_observations_remplacees() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap();
        let id = creer_grille(&mut conn, 10, &g, Some("RAS\n\nAutre saisie de cette vérification (import d'une sauvegarde) — Organisme : X")).unwrap();

        modifier_grille(&mut conn, id, &g, Some("RAS")).unwrap();

        assert_eq!(observations(&conn, id).as_deref(), Some("RAS"));
    }

    #[test]
    fn modifier_grille_observations_absentes_effacees() {
        let mut conn = db();
        let g = verifier_grille(&grille("2026-11-02", "C"), JOUR).unwrap();
        let id = creer_grille(&mut conn, 10, &g, Some("RAS")).unwrap();

        modifier_grille(&mut conn, id, &g, None).unwrap();

        assert_eq!(observations(&conn, id), None);
    }

    #[test]
    fn verifier_observations_2000_caracteres_acceptees() {
        assert!(verifier_observations(Some(&"é".repeat(2000))).is_ok());
    }

    #[test]
    fn verifier_observations_2001_caracteres_refusees() {
        assert!(verifier_observations(Some(&"é".repeat(2001))).unwrap_err().contains("2000 caractères"));
    }

}
