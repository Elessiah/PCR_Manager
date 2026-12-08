//! Délais d'alerte dans la sauvegarde chiffrée (H11).
//!
//! Décision de l'utilisateur (05/12/2026) : la sauvegarde contient les délais d'alerte par
//! défaut (`habilitation_config`) et les délais personnalisés de chaque travailleur
//! (`habilitation.delai_alerte_*`). À l'import :
//! - délai par défaut absent de ce poste : repris du fichier ; valeur différente : listée à
//!   l'étape des « conflits », comme l'établissement (valeur de ce poste gardée par défaut) ;
//!   seules les valeurs choisies par l'utilisateur, telles qu'il les a vues, sont reprises ;
//! - délai personnalisé d'un travailleur : repris du fichier seulement si ce poste n'en a pas
//!   pour ce travailleur, sans question ; sinon la valeur de ce poste est gardée.
//!
//! Les délais de dosimétrie (sans échéance depuis le lot E) ne sont ni exportés ni importés.
//!
//! Lot T (format v5) : les délais par défaut sont propres à chaque établissement
//! (`etablissement_delai_alerte`) ; chaque ligne du fichier porte son `etablissement_id`, rapporté
//! à l'établissement de la base apparié à l'import. Une ligne sans `etablissement_id` (sauvegarde
//! v2 à v4, un seul jeu de délais) vaut pour chaque établissement du fichier.

use crate::commands::export_import::ExportPayload;
use serde::{Deserialize, Serialize};

/// Délais par défaut (habilitation_config) : item, libellé. Lot H : délais de rappel des
/// appareils (contrôle qualité, vérifications techniques), exportés et importés de même.
pub(crate) const ITEMS_CONFIG: [(&str, &str); 6] = [
    ("formation_rp_travailleur", "formation RP travailleurs"),
    ("formation_rp_patient", "formation RP patients"),
    ("visite_medicale", "visite médicale"),
    ("controle_qualite", "contrôle qualité des appareils"),
    ("vt_interne", "vérification technique interne des appareils"),
    ("vt_externe", "vérification technique externe des appareils"),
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

/// Délai maximal d'un item : un rappel des appareils ne dépasse pas sa périodicité (lot H :
/// CQ 3 mois, VT interne 12, VT externe 36), comme dans l'écran de l'établissement.
pub(crate) fn delai_max(item_type: &str) -> i64 {
    match item_type {
        "controle_qualite" => 3,
        "vt_interne" => 12,
        "vt_externe" => 36,
        _ => DELAI_MAX,
    }
}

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

/// Délais par défaut de chaque établissement de ce poste (export, lot T : avec l'établissement).
pub(crate) fn exporter_config(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(
        "SELECT etablissement_id, item_type, delai_alerte_mois FROM etablissement_delai_alerte ORDER BY etablissement_id, item_type",
    )?;
    let lignes = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(lignes
        .into_iter()
        .filter(|(_, item, _)| ITEMS_CONFIG.iter().any(|(i, _)| i == item))
        .map(|(etab, item, delai)| serde_json::json!({ "etablissement_id": etab, "item_type": item, "delai_alerte_mois": delai }))
        .collect())
}

/// Délai par défaut du fichier pour un établissement du fichier et un item : première ligne
/// valide de cet établissement, sinon première ligne valide sans établissement (ancien format).
fn config_fichier(payload: &ExportPayload, etablissement_fichier: i64, item: &str) -> Option<i64> {
    let valide = |l: &&serde_json::Value| {
        l["item_type"].as_str() == Some(item)
            && delai_fichier(l, "delai_alerte_mois").flatten().is_some_and(|d| d <= delai_max(item))
    };
    let lignes = || payload.delais_alerte.iter().filter(valide);
    lignes()
        .find(|l| l["etablissement_id"].as_i64() == Some(etablissement_fichier))
        .or_else(|| lignes().find(|l| l.get("etablissement_id").is_none_or(|v| v.is_null())))
        .and_then(|l| delai_fichier(l, "delai_alerte_mois").flatten())
}

/// Délai par défaut enregistré pour un établissement de ce poste (`None` : aucun).
fn config_base(conn: &rusqlite::Connection, etablissement_id: i64, item: &str) -> rusqlite::Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = ?1 AND item_type = ?2",
        rusqlite::params![etablissement_id, item],
        |r| r.get(0),
    )
    .optional()
}

/// Clé d'un délai par défaut à l'étape des conflits (établissement de la base, item).
fn cle_config(etablissement_base: i64, item: &str) -> String {
    format!("config:{etablissement_base}:{item}")
}

/// Établissements du fichier (id) appariés à un établissement déjà en base (id), sans rien
/// écrire (`import_etablissement::apparier_etablissements`, comme l'import). Un établissement à
/// créer n'a aucun délai ici : ses délais seront repris du fichier sans question.
fn etablissements_existants(conn: &rusqlite::Connection, payload: &ExportPayload) -> Result<Vec<(i64, i64)>, String> {
    use crate::commands::import_etablissement::Cible;
    let appariement = crate::commands::import_etablissement::apparier_etablissements(conn, &payload.etablissements, payload.rattachements.as_deref())?;
    let mut vus = std::collections::HashSet::new();
    let mut paires = Vec::new();
    for (e, cible) in &appariement {
        let (Some(fichier), Cible::Existant(base) | Cible::Rattache(base)) = (e["id"].as_i64(), cible) else { continue };
        if vus.insert(fichier) {
            paires.push((fichier, *base));
        }
    }
    // Ordre du fichier, comme `appliquer` : deux établissements du fichier appariés au même
    // établissement, c'est le premier du fichier qui est montré puis écrit.
    let rang: std::collections::HashMap<i64, usize> = payload
        .etablissements
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e["id"].as_i64().map(|id| (id, i)))
        .collect();
    paires.sort_by_key(|(fichier, _)| rang.get(fichier).copied().unwrap_or(usize::MAX));
    Ok(paires)
}

pub(crate) fn nom(t: &serde_json::Value) -> String {
    let n = [t["prenom"].as_str(), t["nom"].as_str()]
        .iter()
        .filter_map(|v| v.map(str::trim).filter(|v| !v.is_empty()))
        .collect::<Vec<_>>()
        .join(" ");
    if n.is_empty() { "(sans nom)".to_string() } else { n }
}

/// Délais par défaut différents entre le fichier et ce poste, établissement par établissement
/// (n'écrit rien). Les délais personnalisés des travailleurs ne sont jamais en conflit (repris
/// seulement s'ils manquent ici).
pub(crate) fn analyser(conn: &rusqlite::Connection, payload: &ExportPayload) -> Result<Vec<ConflitDelai>, String> {
    let mut conflits = Vec::new();
    let mut cles = std::collections::HashSet::new();
    for (fichier, base) in etablissements_existants(conn, payload)? {
        let denomination: String = conn
            .query_row("SELECT denomination FROM etablissement WHERE id = ?1", [base], |r| r.get(0))
            .map_err(err_db)?;
        for (item, libelle) in ITEMS_CONFIG {
            let Some(importee) = config_fichier(payload, fichier, item) else { continue };
            let cle = cle_config(base, item);
            if let Some(actuelle) = config_base(conn, base, item).map_err(err_db)?
                && actuelle != importee
                && cles.insert(cle.clone())
            {
                let etab = denomination.trim();
                let etab = if etab.is_empty() { "établissement sans nom" } else { etab };
                conflits.push(ConflitDelai {
                    cle,
                    libelle: format!("Délai d'alerte par défaut ({etab}) — {libelle}"),
                    valeur_actuelle: Some(actuelle),
                    valeur_importee: Some(importee),
                });
            }
        }
    }
    Ok(conflits)
}

/// Vérifie les choix avant toute écriture de l'import : les différences affichées sont encore
/// celles de la base (`conflits` : analyse refaite au début de l'import), même quand aucune
/// valeur du fichier n'est choisie — un délai modifié sur ce poste depuis l'analyse est
/// refusé comme un délai choisi (H13).
pub(crate) fn verifier_choix(conflits: &[ConflitDelai], choix: &ChoixDelais) -> Result<(), String> {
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
/// délais par défaut absents de ce poste ou choisis parmi `conflits`, puis délais personnalisés
/// d'un travailleur reconnu (même id, même personne) absents de ce poste. Renvoie le nombre de
/// délais modifiés.
pub(crate) fn appliquer(
    tx: &rusqlite::Connection,
    payload: &ExportPayload,
    etablissements: &std::collections::HashMap<i64, i64>,
    // `export_import::etablissement_absent_du_fichier`, lu avant l'import des établissements.
    etablissement_absent: Option<i64>,
    conflits: &[ConflitDelai],
    choix: &ChoixDelais,
) -> Result<usize, String> {
    let mut modifies = 0;
    let mut traites = std::collections::HashSet::new();
    for e in &payload.etablissements {
        let Some(fichier) = e["id"].as_i64() else { continue };
        let Some(&base) = etablissements.get(&fichier) else { continue };
        for (item, _) in ITEMS_CONFIG {
            let Some(importee) = config_fichier(payload, fichier, item) else { continue };
            let cle = cle_config(base, item);
            // Deux établissements du fichier appariés au même établissement : le premier.
            if !traites.insert(cle.clone()) {
                continue;
            }
            // Valeur choisie : exactement celle montrée à l'étape des conflits.
            let choisi = if choix.delais_importes.contains(&cle) {
                conflits.iter().find(|c| c.cle == cle).and_then(|c| c.valeur_importee)
            } else {
                None
            };
            let n = if let Some(valeur) = choisi {
                tx.execute(
                    "UPDATE etablissement_delai_alerte SET delai_alerte_mois = ?3 WHERE etablissement_id = ?1 AND item_type = ?2",
                    rusqlite::params![base, item, valeur],
                )
            } else {
                tx.execute(
                    "INSERT OR IGNORE INTO etablissement_delai_alerte (etablissement_id, item_type, delai_alerte_mois) VALUES (?1, ?2, ?3)",
                    rusqlite::params![base, item, importee],
                )
            }
            .map_err(err_db)?;
            modifies += n;
        }
    }
    let mut vus = std::collections::HashSet::new();
    // Index par id construit une fois (jamais de recherche linéaire par habilitation).
    let travailleurs_fichier = crate::commands::export_import::par_id(&payload.travailleurs);
    let etablissements_import = crate::commands::export_import::EtablissementsImport::depuis_correspondances(payload, etablissements, etablissement_absent);
    for h in &payload.habilitations {
        let Some(tid) = h["travailleur_id"].as_i64() else { continue };
        if !vus.insert(tid) {
            continue; // Une habilitation par travailleur : la première du fichier.
        }
        let Some(&t) = travailleurs_fichier.get(&tid) else { continue };
        if !crate::commands::export_import::travailleur_reconnu_en_base(tx, t, &etablissements_import)? {
            continue;
        }
        for (col, _) in COLONNES_TRAVAILLEUR {
            let Some(Some(importee)) = delai_fichier(h, col) else { continue };
            // Requête constante par colonne (jamais construite à partir du fichier) ; seulement
            // si ce poste n'a pas de délai personnalisé pour ce travailleur.
            let sql = match col {
                "delai_alerte_formation_rp_trav" => "UPDATE habilitation SET delai_alerte_formation_rp_trav = ?2 WHERE travailleur_id = ?1 AND delai_alerte_formation_rp_trav IS NULL",
                "delai_alerte_formation_rp_pat" => "UPDATE habilitation SET delai_alerte_formation_rp_pat = ?2 WHERE travailleur_id = ?1 AND delai_alerte_formation_rp_pat IS NULL",
                "delai_alerte_visite_med" => "UPDATE habilitation SET delai_alerte_visite_med = ?2 WHERE travailleur_id = ?1 AND delai_alerte_visite_med IS NULL",
                _ => continue,
            };
            modifies += tx.execute(sql, rusqlite::params![tid, importee]).map_err(err_db)?;
        }
    }
    Ok(modifies)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflit() -> ConflitDelai {
        ConflitDelai {
            cle: "config:1:formation_rp_travailleur".into(),
            libelle: "Délai d'alerte par défaut — Formation RP".into(),
            valeur_actuelle: Some(4),
            valeur_importee: Some(7),
        }
    }

    fn vu(valeur_actuelle: i64) -> DelaiVu {
        DelaiVu { cle: "config:1:formation_rp_travailleur".into(), valeur_actuelle: Some(valeur_actuelle), valeur_importee: Some(7) }
    }

    #[test]
    fn delai_max_bornes_par_periodicite() {
        assert_eq!(delai_max("controle_qualite"), 3);
        assert_eq!(delai_max("vt_interne"), 12);
        assert_eq!(delai_max("vt_externe"), 36);
        assert_eq!(delai_max("visite_medicale"), DELAI_MAX);
    }

    #[test]
    fn config_fichier_ignore_un_delai_appareil_superieur_a_la_periodicite() {
        let payload = ExportPayload {
            delais_alerte: vec![
                serde_json::json!({"item_type": "controle_qualite", "delai_alerte_mois": 6}),
                serde_json::json!({"item_type": "vt_interne", "delai_alerte_mois": 12}),
            ],
            ..Default::default()
        };
        assert_eq!(config_fichier(&payload, 1, "controle_qualite"), None);
        assert_eq!(config_fichier(&payload, 1, "vt_interne"), Some(12));
    }

    #[test]
    fn config_fichier_par_etablissement_puis_ancien_format() {
        let payload = ExportPayload {
            delais_alerte: vec![
                serde_json::json!({"item_type": "visite_medicale", "delai_alerte_mois": 4}),
                serde_json::json!({"etablissement_id": 2, "item_type": "visite_medicale", "delai_alerte_mois": 7}),
                serde_json::json!({"etablissement_id": 3, "item_type": "visite_medicale", "delai_alerte_mois": 0}),
            ],
            ..Default::default()
        };
        assert_eq!(config_fichier(&payload, 2, "visite_medicale"), Some(7), "ligne de l'établissement");
        assert_eq!(config_fichier(&payload, 1, "visite_medicale"), Some(4), "ancien format : pour chaque établissement");
        assert_eq!(config_fichier(&payload, 3, "visite_medicale"), Some(4), "ligne invalide ignorée");
        assert_eq!(config_fichier(&payload, 2, "formation_rp_patient"), None);
    }

    #[test]
    fn verifier_choix_aucun_conflit_aucun_choix_ok() {
        assert!(verifier_choix(&[], &ChoixDelais::default()).is_ok());
    }

    #[test]
    fn verifier_choix_delai_garde_sans_changement_ok() {
        let garde = ChoixDelais { delais_importes: vec![], delais_vus: vec![vu(4)] };

        assert!(verifier_choix(&[conflit()], &garde).is_ok());
    }

    #[test]
    fn verifier_choix_delai_garde_puis_modifie_refuse() {
        let garde = ChoixDelais { delais_importes: vec![], delais_vus: vec![vu(3)] };

        assert_eq!(verifier_choix(&[conflit()], &garde).unwrap_err(), DELAIS_MODIFIES);
    }

    #[test]
    fn verifier_choix_conflit_apparu_non_vu_refuse() {
        assert_eq!(verifier_choix(&[conflit()], &ChoixDelais::default()).unwrap_err(), DELAIS_MODIFIES);
    }
}
