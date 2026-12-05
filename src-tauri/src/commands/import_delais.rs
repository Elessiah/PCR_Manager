//! Délais d'alerte dans la sauvegarde chiffrée (H11).
//!
//! La sauvegarde contient les délais d'alerte par défaut (`habilitation_config`) et les délais
//! personnalisés de chaque travailleur (`habilitation.delai_alerte_*`). À l'import :
//! - sauvegarde antérieure (délais absents) : les valeurs de ce poste sont gardées ;
//! - délai absent de ce poste : repris du fichier ;
//! - valeurs différentes : listées à l'étape des « conflits », comme l'établissement (valeur de
//!   ce poste gardée par défaut) ; seules les valeurs choisies par l'utilisateur, telles qu'il
//!   les a vues, sont reprises.
//!
//! Les délais de dosimétrie (sans échéance depuis le lot E) ne sont ni exportés ni importés.

use crate::commands::export_import::ExportPayload;
use serde::{Deserialize, Serialize};

/// Délais par défaut (habilitation_config) : item, libellé.
pub(crate) const ITEMS_CONFIG: [(&str, &str); 3] = [
    ("formation_rp_travailleur", "formation RP travailleurs"),
    ("formation_rp_patient", "formation RP patients"),
    ("visite_medicale", "visite médicale"),
];

/// Délais personnalisés d'un travailleur (colonnes de `habilitation`) : colonne, libellé.
pub(crate) const COLONNES_TRAVAILLEUR: [(&str, &str); 3] = [
    ("delai_alerte_formation_rp_trav", "formation RP travailleurs"),
    ("delai_alerte_formation_rp_pat", "formation RP patients"),
    ("delai_alerte_visite_med", "visite médicale"),
];

/// Bornes d'un délai d'alerte (mois), comme la saisie.
pub(crate) const DELAI_MIN: i64 = 1;
pub(crate) const DELAI_MAX: i64 = 120;

/// Délai d'un fichier d'import : `Some(None)` « délai par défaut » (null), `Some(Some(n))`
/// valide, `None` invalide ou absent (ignoré).
pub(crate) fn delai_fichier(ligne: &serde_json::Value, champ: &str) -> Option<Option<i64>> {
    match ligne.get(champ)? {
        serde_json::Value::Null => Some(None),
        v => v.as_i64().filter(|n| (DELAI_MIN..=DELAI_MAX).contains(n)).map(Some),
    }
}

/// Un délai différent entre ce poste et le fichier, tel qu'affiché à l'étape des conflits.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConflitDelai {
    /// `config:<item>` (délai par défaut) ou `travailleur:<id>:<colonne>`.
    pub cle: String,
    pub libelle: String,
    /// `None` : délai par défaut de l'établissement (aucun délai personnalisé).
    pub valeur_actuelle: Option<i64>,
    pub valeur_importee: Option<i64>,
}

/// Différence vue par l'utilisateur (renvoyée à la confirmation).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DelaiVu {
    pub cle: String,
    pub valeur_actuelle: Option<i64>,
    pub valeur_importee: Option<i64>,
}

/// Choix de l'utilisateur : clés des délais dont la valeur du fichier remplace celle du poste,
/// et différences affichées.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoixDelais {
    #[serde(default)]
    pub delais_importes: Vec<String>,
    #[serde(default)]
    pub delais_vus: Vec<DelaiVu>,
}

pub const DELAIS_MODIFIES: &str = "Import interrompu, aucune donnée n'a été modifiée : les délais d'alerte de ce poste ont été modifiés depuis l'analyse du fichier. Relancez l'import pour voir les valeurs à jour.";

fn err_db(e: rusqlite::Error) -> String {
    crate::validators::db_err(
        crate::commands::export_import::IMPORT_FAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
        crate::commands::export_import::IMPORT_FAIL_DETAIL,
    )(e)
}

/// Délais par défaut de ce poste (export).
pub(crate) fn exporter_config(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare("SELECT item_type, delai_alerte_mois FROM habilitation_config ORDER BY item_type")?;
    let lignes = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(lignes
        .into_iter()
        .filter(|(item, _)| ITEMS_CONFIG.iter().any(|(i, _)| i == item))
        .map(|(item, delai)| serde_json::json!({ "item_type": item, "delai_alerte_mois": delai }))
        .collect())
}

/// Délai par défaut du fichier pour un item (première ligne valide).
fn config_fichier(payload: &ExportPayload, item: &str) -> Option<i64> {
    payload
        .delais_alerte
        .iter()
        .find(|l| l["item_type"].as_str() == Some(item))
        .and_then(|l| delai_fichier(l, "delai_alerte_mois").flatten())
}

fn config_base(conn: &rusqlite::Connection, item: &str) -> rusqlite::Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    conn.query_row("SELECT delai_alerte_mois FROM habilitation_config WHERE item_type = ?1", [item], |r| r.get(0))
        .optional()
}

fn nom(t: &serde_json::Value) -> String {
    let n = [t["prenom"].as_str(), t["nom"].as_str()]
        .iter()
        .filter_map(|v| v.map(str::trim).filter(|v| !v.is_empty()))
        .collect::<Vec<_>>()
        .join(" ");
    if n.is_empty() { "(sans nom)".to_string() } else { n }
}

/// Différences entre les délais du fichier et ceux de ce poste (n'écrit rien). Délais
/// personnalisés : seulement pour un travailleur du fichier reconnu en base (même id, même
/// personne) qui a déjà une habilitation ici ; un nouveau travailleur reçoit ceux du fichier.
pub(crate) fn analyser(conn: &rusqlite::Connection, payload: &ExportPayload) -> Result<Vec<ConflitDelai>, String> {
    let mut conflits = Vec::new();
    for (item, libelle) in ITEMS_CONFIG {
        let Some(importee) = config_fichier(payload, item) else { continue };
        if let Some(actuelle) = config_base(conn, item).map_err(err_db)?
            && actuelle != importee
        {
            conflits.push(ConflitDelai {
                cle: format!("config:{item}"),
                libelle: format!("Délai d'alerte par défaut — {libelle}"),
                valeur_actuelle: Some(actuelle),
                valeur_importee: Some(importee),
            });
        }
    }
    let mut vus = std::collections::HashSet::new();
    for h in &payload.habilitations {
        let Some(tid) = h["travailleur_id"].as_i64() else { continue };
        if !vus.insert(tid) {
            continue; // Une habilitation par travailleur : la première du fichier.
        }
        let Some(t) = payload.travailleurs.iter().find(|t| t["id"].as_i64() == Some(tid)) else { continue };
        if !crate::commands::export_import::travailleur_reconnu_en_base(conn, t)? {
            continue;
        }
        let actuels: Option<[Option<i64>; 3]> = {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT delai_alerte_formation_rp_trav, delai_alerte_formation_rp_pat, delai_alerte_visite_med FROM habilitation WHERE travailleur_id = ?1",
                [tid],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]),
            )
            .optional()
            .map_err(err_db)?
        };
        let Some(actuels) = actuels else { continue };
        for ((col, libelle), actuelle) in COLONNES_TRAVAILLEUR.into_iter().zip(actuels) {
            let Some(importee) = delai_fichier(h, col) else { continue };
            if importee != actuelle {
                conflits.push(ConflitDelai {
                    cle: format!("travailleur:{tid}:{col}"),
                    libelle: format!("{} — délai d'alerte {libelle}", nom(t)),
                    valeur_actuelle: actuelle,
                    valeur_importee: importee,
                });
            }
        }
    }
    Ok(conflits)
}

/// Vérifie les choix avant toute écriture de l'import : chaque délai choisi a été vu tel qu'il
/// est encore (`conflits` : analyse refaite au début de l'import).
pub(crate) fn verifier_choix(conflits: &[ConflitDelai], choix: &ChoixDelais) -> Result<(), String> {
    if choix.delais_importes.is_empty() {
        return Ok(());
    }
    let actuels: Vec<DelaiVu> = conflits
        .iter()
        .map(|c| DelaiVu { cle: c.cle.clone(), valeur_actuelle: c.valeur_actuelle, valeur_importee: c.valeur_importee })
        .collect();
    if actuels != choix.delais_vus || choix.delais_importes.iter().any(|k| !conflits.iter().any(|c| &c.cle == k)) {
        return Err(DELAIS_MODIFIES.to_string());
    }
    Ok(())
}

/// Applique les délais du fichier (dans la transaction d'import, après les habilitations) :
/// délais par défaut absents de ce poste, puis valeurs choisies parmi `conflits`. Renvoie le
/// nombre de délais modifiés.
pub(crate) fn appliquer(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    conflits: &[ConflitDelai],
    choix: &ChoixDelais,
) -> Result<usize, String> {
    let mut modifies = 0;
    for (item, _) in ITEMS_CONFIG {
        let Some(importee) = config_fichier(payload, item) else { continue };
        let choisi = choix.delais_importes.iter().any(|k| *k == format!("config:{item}"));
        let n = if choisi {
            tx.execute("UPDATE habilitation_config SET delai_alerte_mois = ?2 WHERE item_type = ?1", rusqlite::params![item, importee])
        } else {
            tx.execute(
                "INSERT OR IGNORE INTO habilitation_config (item_type, delai_alerte_mois) VALUES (?1, ?2)",
                rusqlite::params![item, importee],
            )
        }
        .map_err(err_db)?;
        modifies += n;
    }
    for c in conflits {
        if !choix.delais_importes.contains(&c.cle) {
            continue;
        }
        let mut parts = c.cle.splitn(3, ':');
        let (Some("travailleur"), Some(tid), Some(col)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Ok(tid) = tid.parse::<i64>() else { continue };
        // Requête constante par colonne (jamais construite à partir du fichier).
        let sql = match col {
            "delai_alerte_formation_rp_trav" => "UPDATE habilitation SET delai_alerte_formation_rp_trav = ?2 WHERE travailleur_id = ?1",
            "delai_alerte_formation_rp_pat" => "UPDATE habilitation SET delai_alerte_formation_rp_pat = ?2 WHERE travailleur_id = ?1",
            "delai_alerte_visite_med" => "UPDATE habilitation SET delai_alerte_visite_med = ?2 WHERE travailleur_id = ?1",
            _ => continue,
        };
        modifies += tx.execute(sql, rusqlite::params![tid, c.valeur_importee]).map_err(err_db)?;
    }
    Ok(modifies)
}
