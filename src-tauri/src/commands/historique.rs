//! Historique des contrôles des appareils (lot R) : contrôles qualité, vérifications techniques
//! (et leurs grilles) et maintenances (pannes, préventives) de tous les appareils, avec leurs
//! rapports PDF joints, en UN seul appel (lecture seule). Utilisé par la page « Historique » et
//! par l'onglet « Historique » de la fiche appareil (`appareil_id`).
//!
//! Un appareil supprimé emporte ses lignes (ON DELETE CASCADE) : son historique disparaît
//! (décision du 07/12/2026). Les requêtes passent toutes par une jointure sur `appareil` :
//! aucune ligne d'un appareil absent ne peut remonter.
//!
//! Export PDF (décision du 07/12/2026, exception confirmée à « jamais de donnée en clair hors de
//! la base ») : le PDF est construit par le frontend (données d'appareils et de contrôles
//! seulement), écrit uniquement à l'emplacement choisi par l'utilisateur, jamais journalisé.

use std::collections::HashSet;

use serde::Serialize;

use crate::auth_totp;
use crate::db::DbState;
use crate::models::{Appareil, ControleQualite, Document, MaintenancePreventive, Panne, VerificationTechnique, VtInterneGrille};

/// Taille maximale du PDF de l'historique (texte seul, compressé : des années de données
/// tiennent largement).
const PDF_HISTORIQUE_MAX: usize = 20 * 1024 * 1024;

/// Historique en un seul envoi. Chaque liste est triée par appareil, puis du plus récent au
/// plus ancien (puis id décroissant) ; les appareils par désignation.
#[derive(Debug, Clone, Serialize)]
pub struct HistoriqueControles {
    pub appareils: Vec<Appareil>,
    pub controles: Vec<ControleQualite>,
    pub verifications: Vec<VerificationTechnique>,
    pub grilles: Vec<VtInterneGrille>,
    pub pannes: Vec<Panne>,
    pub preventives: Vec<MaintenancePreventive>,
    /// Rapports PDF joints aux lignes ci-dessus (rien d'autre : ni K-bis, ni documents de
    /// travailleurs).
    pub documents: Vec<Document>,
}

fn ligne_document(row: &rusqlite::Row) -> rusqlite::Result<Document> {
    Ok(Document {
        id: row.get(0)?,
        entity_type: row.get(1)?,
        entity_id: row.get(2)?,
        type_document: row.get(3)?,
        nom_fichier: row.get(4)?,
        chemin_relatif: row.get(5)?,
        uploaded_at: row.get(6)?,
    })
}

/// Préfixe chaque colonne d'une liste « a, b, c » par l'alias `t`.
fn colonnes(alias: &str, liste: &str) -> String {
    liste.split(',').map(|c| format!("{alias}.{}", c.trim())).collect::<Vec<_>>().join(", ")
}

type Ligne<T> = fn(&rusqlite::Row) -> rusqlite::Result<T>;

fn lister<T>(conn: &rusqlite::Connection, sql: &str, filtres: [Option<i64>; 2], ligne: Ligne<T>) -> rusqlite::Result<Vec<T>> {
    conn.prepare(sql)?.query_map(filtres, ligne)?.collect()
}

/// Lit l'historique de tous les appareils d'un établissement (`None`) ou d'un seul de ses
/// appareils (lot T : un appareil d'un autre établissement ne renvoie rien).
pub(crate) fn lire_historique(
    conn: &rusqlite::Connection,
    etablissement_id: i64,
    appareil_id: Option<i64>,
) -> rusqlite::Result<HistoriqueControles> {
    // `?1 IS NULL OR x = ?1` : une seule requête pour la page et pour l'onglet de la fiche ;
    // `a.etablissement_id = ?2` : jamais les appareils d'un autre établissement.
    let appareil_id = [appareil_id, Some(etablissement_id)];
    let appareils = lister(
        conn,
        &format!(
            "SELECT {} FROM appareil a WHERE (?1 IS NULL OR a.id = ?1) AND a.etablissement_id = ?2 \
             ORDER BY a.designation COLLATE NOCASE, a.id",
            colonnes("a", crate::commands::appareil::COLONNES)
        ),
        appareil_id,
        crate::commands::appareil::ligne_appareil,
    )?;
    let controles = lister(
        conn,
        &format!(
            "SELECT {} FROM controle_qualite c JOIN appareil a ON a.id = c.appareil_id \
             WHERE (?1 IS NULL OR c.appareil_id = ?1) AND a.etablissement_id = ?2 \
             ORDER BY c.appareil_id, COALESCE(NULLIF(trim(c.date_realisation), ''), c.date_echeance) DESC, c.id DESC",
            colonnes("c", crate::commands::controle_qualite::COLONNES_CQ)
        ),
        appareil_id,
        crate::commands::controle_qualite::ligne_controle,
    )?;
    let verifications = lister(
        conn,
        &format!(
            "SELECT {} FROM verification_technique v JOIN appareil a ON a.id = v.appareil_id \
             WHERE (?1 IS NULL OR v.appareil_id = ?1) AND a.etablissement_id = ?2 ORDER BY v.appareil_id, v.date_realisation DESC, v.id DESC",
            colonnes("v", crate::commands::verification::COLONNES)
        ),
        appareil_id,
        crate::commands::verification::ligne_verification,
    )?;
    let pannes = lister(
        conn,
        "SELECT p.id, p.appareil_id, p.type_panne, p.date_panne, p.constat, p.created_at FROM panne p \
         JOIN appareil a ON a.id = p.appareil_id WHERE (?1 IS NULL OR p.appareil_id = ?1) AND a.etablissement_id = ?2 \
         ORDER BY p.appareil_id, p.date_panne DESC, p.id DESC",
        appareil_id,
        crate::commands::maintenance::ligne_panne,
    )?;
    let preventives = lister(
        conn,
        "SELECT m.id, m.appareil_id, m.date_maintenance, m.constat, m.intervenant, m.created_at FROM maintenance_preventive m \
         JOIN appareil a ON a.id = m.appareil_id WHERE (?1 IS NULL OR m.appareil_id = ?1) AND a.etablissement_id = ?2 \
         ORDER BY m.appareil_id, m.date_maintenance DESC, m.id DESC",
        appareil_id,
        crate::commands::maintenance::ligne_preventive,
    )?;
    let verification_ids: HashSet<i64> = verifications.iter().map(|v| v.id).collect();
    // Une fiche ne relit que les grilles de son appareil (filtre SQL), la page les lit toutes.
    let mut grilles = match appareil_id[0] {
        Some(id) => crate::commands::vt_interne::lister_grilles_appareil(conn, id)?,
        None => crate::commands::vt_interne::lister_grilles_etablissement(conn, etablissement_id)?,
    };
    grilles.retain(|g| verification_ids.contains(&g.verification_id));
    grilles.sort_by(|a, b| {
        a.appareil_id
            .cmp(&b.appareil_id)
            .then_with(|| b.date_realisation.cmp(&a.date_realisation))
            .then_with(|| b.verification_id.cmp(&a.verification_id))
    });

    // Rapports : seulement ceux des lignes renvoyées (un document resté sans sa ligne n'est
    // jamais montré, ni aucun document d'établissement ou de travailleur).
    let entites: HashSet<(&str, i64)> = controles
        .iter()
        .map(|c| ("controle_qualite", c.id))
        .chain(verifications.iter().map(|v| ("verification", v.id)))
        .chain(pannes.iter().map(|p| ("panne", p.id)))
        .chain(preventives.iter().map(|p| ("preventive", p.id)))
        .collect();
    // Filtre SQL par appareil (ligne rattachée) : une fiche ne relit pas les documents de tout
    // le parc ; le filtre Rust garde ensuite les seules lignes renvoyées.
    let documents = conn
        .prepare(
            "SELECT d.id, d.entity_type, d.entity_id, d.type_document, d.nom_fichier, d.chemin_relatif, d.uploaded_at \
             FROM document d WHERE d.entity_type IN ('controle_qualite', 'verification', 'panne', 'preventive') AND (?1 IS NULL OR \
             (d.entity_type = 'controle_qualite' AND d.entity_id IN (SELECT id FROM controle_qualite WHERE appareil_id = ?1)) OR \
             (d.entity_type = 'verification' AND d.entity_id IN (SELECT id FROM verification_technique WHERE appareil_id = ?1)) OR \
             (d.entity_type = 'panne' AND d.entity_id IN (SELECT id FROM panne WHERE appareil_id = ?1)) OR \
             (d.entity_type = 'preventive' AND d.entity_id IN (SELECT id FROM maintenance_preventive WHERE appareil_id = ?1))) \
             ORDER BY d.id",
        )?
        .query_map([appareil_id[0]], ligne_document)?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|d| entites.contains(&(d.entity_type.as_str(), d.entity_id)))
        .collect();

    Ok(HistoriqueControles { appareils, controles, verifications, grilles, pannes, preventives, documents })
}

/// Garde d'authentification puis lecture (séparé de la commande pour être testé).
pub(crate) fn historique_controles_pour(
    session: &auth_totp::SessionState,
    state: &DbState,
    etablissement_id: i64,
    appareil_id: Option<i64>,
) -> Result<HistoriqueControles, String> {
    auth_totp::ensure_authenticated(session)?;
    let conn = state.get()?;
    lire_historique(&conn, etablissement_id, appareil_id).map_err(crate::validators::db_err("Impossible de charger l'historique des contrôles", "", ""))
}

/// Historique des contrôles (lecture seule) : tous les appareils, ou seulement `appareil_id`.
#[tauri::command]
pub async fn historique_controles(
    etablissement_id: i64,
    appareil_id: Option<i64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<HistoriqueControles, String> {
    auth_totp::ensure_authenticated(&session)?;
    historique_controles_pour(&session, &state, etablissement_id, appareil_id)
}

/// Nom de fichier du PDF de l'historique (mêmes caractères permis que la grille VT).
pub(crate) fn nom_fichier_historique(nom: &str) -> String {
    if nom.trim().trim_matches('.').is_empty() {
        return "Historique_controles.pdf".to_string();
    }
    crate::commands::vt_interne::nom_fichier_pdf(nom)
}

/// Décode et vérifie le PDF reçu (en-tête « %PDF- », 20 Mo au plus).
pub(crate) fn pdf_historique_recu(file_b64: &str) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose, Engine};
    const INVALIDE: &str = "Le PDF de l'historique est invalide. Relancez l'export.";
    if file_b64.len() > PDF_HISTORIQUE_MAX.div_ceil(3) * 4 {
        return Err("Le PDF de l'historique est trop volumineux. Réduisez la période ou le type de contrôles, puis relancez l'export.".to_string());
    }
    let octets = general_purpose::STANDARD.decode(file_b64.as_bytes()).map_err(|_| INVALIDE.to_string())?;
    if !octets.starts_with(b"%PDF-") {
        return Err(INVALIDE.to_string());
    }
    Ok(octets)
}

/// Enregistre le PDF de l'historique là où l'utilisateur le choisit (jamais ailleurs, aucun
/// fichier temporaire, contenu jamais journalisé). `false` si l'utilisateur annule.
#[tauri::command]
pub async fn historique_pdf_enregistrer(
    nom_fichier: String,
    file_b64: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<bool, String> {
    auth_totp::ensure_authenticated(&session)?;
    let octets = pdf_historique_recu(&file_b64)?;
    // Base ouverte : sans elle, aucun historique n'a pu être lu.
    drop(state.get()?);
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(nom_fichier_historique(&nom_fichier))
        .add_filter("PDF", &["pdf"])
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(false) };
    // La fenêtre a pu rester ouverte longtemps : session vérifiée à nouveau avant d'écrire.
    auth_totp::ensure_authenticated(&session)?;
    std::fs::write(handle.path(), &octets).map_err(|e| {
        eprintln!("[historique] écriture du PDF : {:?}", e.kind());
        "Impossible d'enregistrer le PDF à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    if let Ok(conn) = state.get() {
        crate::db::log_acces(&conn, "LECTURE", "historique_pdf", None, false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose, Engine};

    fn base() -> rusqlite::Connection {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (10, 1, 'Salle B');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (20, 1, 'arceau A');
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES
                 (1000, 10, 'externe', '2020-03-01', '2020-03-01', 'realise');
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES
                 (2000, 10, 'externe', '2024-05-10', '2024-05-10', 'realise');
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut) VALUES
                 (3000, 20, 'externe', ' ', '2023-01-01', 'planifie');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES
                 (5, 10, 'annuelle_interne', '2021-02-02'),
                 (6, 10, 'triennale_externe', '2025-06-06'),
                 (7, 20, 'annuelle_interne', '2022-02-02');
             INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES
                 (8, 10, 'Générateur', '2019-01-01', 'HS'),
                 (9, 10, 'Écran', '2023-07-07', 'Noir');
             INSERT INTO maintenance_preventive (id, appareil_id, date_maintenance) VALUES (11, 20, '2024-04-04');
             INSERT INTO document (id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES
                 (100, 'controle_qualite', 2000, 'rapport', 'cq.pdf', 'x/cq.pdf'),
                 (101, 'panne', 8, 'bon_intervention', 'bon.pdf', 'x/bon.pdf'),
                 (102, 'travailleur', 1, 'autre', 'secret.pdf', 'x/s.pdf'),
                 (103, 'verification', 999, 'rapport', 'orphelin.pdf', 'x/o.pdf'),
                 (104, 'etablissement', 1, 'kbis', 'kbis.pdf', 'x/k.pdf'),
                 (105, 'appareil', 10, 'autre', 'appareil.pdf', 'x/a.pdf');",
        )
        .unwrap();
        crate::commands::vt_interne::creer_grille(&mut conn, 20, &crate::commands::vt_interne::tests_support::grille("2026-01-15", "C"), None)
            .unwrap();
        conn
    }

    fn ids<T>(v: &[T], id: impl Fn(&T) -> i64) -> Vec<i64> {
        v.iter().map(id).collect()
    }

    #[test]
    fn tous_les_types_tries_par_appareil_puis_du_plus_recent() {
        let conn = base();
        let h = lire_historique(&conn, 1, None).unwrap();
        // Appareils par désignation, sans tenir compte de la casse.
        assert_eq!(ids(&h.appareils, |a| a.id), vec![20, 10]);
        // CQ : par appareil, puis date de réalisation, à défaut échéance (date blanche ignorée),
        // la plus récente d'abord (les internes générés par le déclencheur compris).
        let externes: Vec<i64> = h.controles.iter().filter(|c| c.type_ == "externe").map(|c| c.id).collect();
        assert_eq!(externes, vec![2000, 1000, 3000]);
        let cle = |c: &ControleQualite| {
            let r = c.date_realisation.as_deref().map(str::trim).filter(|d| !d.is_empty());
            (c.appareil_id, std::cmp::Reverse(r.unwrap_or(&c.date_echeance).to_string()), std::cmp::Reverse(c.id))
        };
        assert!(h.controles.windows(2).all(|w| cle(&w[0]) <= cle(&w[1])));
        assert!(h.controles.iter().any(|c| c.type_ != "externe"), "internes générés présents");
        let grille = h.grilles[0].verification_id;
        assert_eq!(ids(&h.verifications, |v| v.id), vec![6, 5, grille, 7]);
        assert_eq!(ids(&h.grilles, |g| g.verification_id), vec![grille]);
        assert_eq!(h.grilles[0].items.len(), 8);
        assert_eq!(ids(&h.pannes, |p| p.id), vec![9, 8]);
        assert_eq!(ids(&h.preventives, |p| p.id), vec![11]);
    }

    #[test]
    fn seuls_les_rapports_des_lignes_renvoyees() {
        let conn = base();
        let h = lire_historique(&conn, 1, None).unwrap();
        assert_eq!(ids(&h.documents, |d| d.id), vec![100, 101]);
    }

    #[test]
    fn filtre_sur_un_appareil() {
        let conn = base();
        let h = lire_historique(&conn, 1, Some(20)).unwrap();
        assert_eq!(ids(&h.appareils, |a| a.id), vec![20]);
        assert!(h.controles.iter().all(|c| c.appareil_id == 20));
        assert!(h.controles.iter().any(|c| c.id == 3000));
        assert_eq!(h.verifications.len(), 2);
        assert!(h.verifications.iter().all(|v| v.appareil_id == 20));
        assert_eq!(h.grilles.len(), 1);
        assert!(h.pannes.is_empty());
        assert_eq!(ids(&h.preventives, |p| p.id), vec![11]);
        assert!(h.documents.is_empty());
        // Appareil 10 : ses seuls rapports (filtre SQL), et ses grilles seulement.
        let dix = lire_historique(&conn, 1, Some(10)).unwrap();
        assert_eq!(ids(&dix.documents, |d| d.id), vec![100, 101]);
        assert!(dix.grilles.is_empty());
        let vide = lire_historique(&conn, 1, Some(999)).unwrap();
        assert!(vide.appareils.is_empty() && vide.controles.is_empty() && vide.verifications.is_empty());
    }

    #[test]
    fn appareil_supprime_historique_absent() {
        let mut conn = base();
        crate::commands::appareil::supprimer_appareil(&mut conn, 10).unwrap();
        let h = lire_historique(&conn, 1, None).unwrap();
        assert_eq!(ids(&h.appareils, |a| a.id), vec![20]);
        assert!(h.controles.iter().all(|c| c.appareil_id == 20));
        assert!(h.verifications.iter().all(|v| v.appareil_id == 20));
        assert!(h.pannes.is_empty());
        assert!(h.documents.is_empty());
        assert!(lire_historique(&conn, 1, Some(10)).unwrap().appareils.is_empty());
    }

    #[test]
    fn lignes_sans_appareil_jamais_renvoyees() {
        // Base héritée sans clés étrangères appliquées : une ligne qui pointe vers un appareil
        // disparu ne remonte pas.
        let conn = base();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES (50, 777, 'X', '2020-01-01', 'Y');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (51, 777, 'annuelle_interne', '2020-01-01');",
        )
        .unwrap();
        let h = lire_historique(&conn, 1, None).unwrap();
        assert!(h.pannes.iter().all(|p| p.id != 50));
        assert!(h.verifications.iter().all(|v| v.id != 51));
    }

    #[test]
    fn garde_d_authentification() {
        let session = auth_totp::SessionState::new();
        let state = DbState { conn: parking_lot::Mutex::new(Some(base())) };
        assert_eq!(historique_controles_pour(&session, &state, 1, None).unwrap_err(), "Non authentifié");
        *session.authenticated.lock() = true;
        assert_eq!(historique_controles_pour(&session, &state, 1, None).unwrap().appareils.len(), 2);
        let ferme = DbState { conn: parking_lot::Mutex::new(None) };
        assert!(historique_controles_pour(&session, &ferme, 1, None).is_err());
    }

    #[test]
    fn nom_et_contenu_du_pdf() {
        assert_eq!(nom_fichier_historique("Historique_controles_2020-2026"), "Historique_controles_2020-2026.pdf");
        assert_eq!(nom_fichier_historique("../x y.pdf"), "_x_y.pdf");
        assert_eq!(nom_fichier_historique(""), "Historique_controles.pdf");
        assert!(pdf_historique_recu(&general_purpose::STANDARD.encode(b"%PDF-1.4 x")).is_ok());
        assert!(pdf_historique_recu(&general_purpose::STANDARD.encode(b"<html>")).is_err());
        assert!(pdf_historique_recu("***").is_err());
        assert!(pdf_historique_recu(&"A".repeat(PDF_HISTORIQUE_MAX.div_ceil(3) * 4 + 4)).unwrap_err().contains("volumineux"));
    }
}
