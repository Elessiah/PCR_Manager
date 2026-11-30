//! Import de l'établissement : résolution des conflits champ par champ (« comme git »).
//!
//! Un établissement absent de la base est créé tel quel. Pour un établissement déjà présent
//! (même id, typiquement l'établissement n°1 créé au premier lancement), l'import ne remplace
//! jamais une valeur en silence :
//! - un champ identique, ou absent / invalide dans le fichier, n'est pas concerné ;
//! - un champ vide sur ce poste reprend la valeur importée sans question (pour le numéro
//!   d'enregistrement et l'inventaire IRSN : seulement si tout le groupe est vide, pour ne pas
//!   associer un numéro à l'échéance d'un autre) ;
//! - sinon le champ est un conflit : `data_import_analyser` le liste (valeur actuelle / valeur
//!   importée) et l'utilisateur choisit ; sans choix explicite, la valeur actuelle est gardée.
//!
//! Les documents joints (K-bis, PDF) ne sont jamais modifiés ni supprimés par l'import.

use crate::auth_totp;
use crate::commands::etablissement::{valider_echeances, NUMERO_ENREGISTREMENT_MAX};
use crate::commands::export_import::{lire_fichier_import, IMPORT_FAIL, IMPORT_FAIL_DETAIL};
use crate::db::DbState;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Groupe {
    Identite,
    Enregistrement,
    Irsn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    Texte,
    Siret,
    Email,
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
    champ("statut_juridique", "Statut juridique", Groupe::Identite, Format::Texte),
    champ("siret", "SIRET", Groupe::Identite, Format::Siret),
    champ("adresse", "Adresse", Groupe::Identite, Format::Texte),
    champ("code_postal", "Code postal", Groupe::Identite, Format::Texte),
    champ("ville", "Ville", Groupe::Identite, Format::Texte),
    champ("telephone", "Téléphone", Groupe::Identite, Format::Texte),
    champ("email", "E-mail", Groupe::Identite, Format::Email),
    champ("site_internet", "Site internet", Groupe::Identite, Format::Texte),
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
    /// `None` : champ vide sur ce poste (groupe d'échéances partiellement rempli).
    pub valeur_actuelle: Option<String>,
    pub valeur_importee: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ConflitEtablissement {
    pub etablissement_id: i64,
    pub denomination: String,
    pub champs: Vec<ChampConflit>,
}

#[derive(Debug, Serialize)]
pub struct AnalyseImport {
    pub conflits_etablissement: Vec<ConflitEtablissement>,
}

/// Choix de l'utilisateur : champs (noms de colonne) pour lesquels la valeur importée remplace
/// la valeur actuelle. Tout autre champ en conflit garde la valeur actuelle.
#[derive(Debug, Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ChoixEtablissement {
    pub etablissement_id: i64,
    pub champs_importes: Vec<String>,
}

// ────────────────────────────────────────────────────────────────────────────
// Lecture et comparaison
// ────────────────────────────────────────────────────────────────────────────

fn non_vide(v: Option<&str>) -> Option<String> {
    v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Valeur importée normalisée avec les validateurs de la fiche ; `None` si absente ou invalide
/// (une valeur invalide n'est jamais proposée ni écrite ; pas de valeur dans la trace).
fn valeur_importee(c: &Champ, brute: Option<&str>) -> Option<String> {
    let v = non_vide(brute)?;
    let r = match c.format {
        Format::Texte => Ok(v),
        Format::Siret => crate::validators::validate_siret(&v),
        Format::Email => crate::validators::validate_email(&v).map(|_| v),
        Format::Numero if v.chars().count() > NUMERO_ENREGISTREMENT_MAX => Err(String::new()),
        Format::Numero => Ok(v),
        Format::Date => crate::validators::validate_date_field(c.libelle, &v).map(|_| v),
    };
    r.map_err(|_| eprintln!("[import] établissement : « {} » ignoré (valeur invalide)", c.libelle)).ok()
}

fn valeurs_importees(e: &serde_json::Value) -> Valeurs {
    std::array::from_fn(|i| valeur_importee(&CHAMPS[i], e[CHAMPS[i].colonne].as_str()))
}

fn colonnes() -> String {
    CHAMPS.iter().map(|c| c.colonne).collect::<Vec<_>>().join(", ")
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

fn db_err() -> impl Fn(rusqlite::Error) -> String {
    crate::validators::db_err(IMPORT_FAIL, IMPORT_FAIL_DETAIL, IMPORT_FAIL_DETAIL)
}

fn groupe_vide(actuelles: &Valeurs, g: Groupe) -> bool {
    CHAMPS.iter().zip(actuelles).all(|(c, v)| c.groupe != g || v.is_none())
}

/// Le champ vide sur ce poste reprend-il la valeur importée sans question ?
fn repris_sans_question(actuelles: &Valeurs, i: usize) -> bool {
    actuelles[i].is_none()
        && (CHAMPS[i].groupe == Groupe::Identite || groupe_vide(actuelles, CHAMPS[i].groupe))
}

/// Indices des champs en conflit (valeurs différentes, sans reprise automatique).
fn indices_conflits(actuelles: &Valeurs, importees: &Valeurs) -> Vec<usize> {
    (0..CHAMPS.len())
        .filter(|&i| {
            importees[i].is_some() && importees[i] != actuelles[i] && !repris_sans_question(actuelles, i)
        })
        .collect()
}

/// Groupe d'échéances importé, validé en bloc (échéance IRSN par défaut, cohérence des dates),
/// dans l'ordre de `ECHEANCES` ; `None` s'il est vide ou incohérent.
fn groupe_echeances_importe(e: &serde_json::Value, g: Groupe) -> Option<[Option<String>; 4]> {
    let t = |k: usize| -> Option<String> {
        let c = &CHAMPS[ECHEANCES[k]];
        if c.groupe == g { e[c.colonne].as_str().map(str::to_string) } else { None }
    };
    let v = valider_echeances(t(0), t(1), t(2), t(3))
        .map_err(|_| eprintln!("[import] échéances de l'établissement ignorées : valeur invalide"))
        .ok()?;
    let v = [v.numero_enregistrement, v.enregistrement_date_echeance, v.irsn_date_envoi, v.irsn_date_echeance];
    v.iter().any(Option::is_some).then_some(v)
}

/// Valeurs à enregistrer pour un établissement existant.
/// Erreur (rien n'est écrit) si les choix aboutissent à des échéances incohérentes.
fn fusionner(actuelles: &Valeurs, e: &serde_json::Value, champs_importes: &[String]) -> Result<Valeurs, String> {
    let importees = valeurs_importees(e);
    let mut v = actuelles.clone();
    // Champs administratifs vides : repris.
    for i in 0..CHAMPS.len() {
        if CHAMPS[i].groupe == Groupe::Identite && actuelles[i].is_none() {
            v[i] = importees[i].clone();
        }
    }
    // Groupe d'échéances entièrement vide : repris en bloc s'il est cohérent.
    for g in [Groupe::Enregistrement, Groupe::Irsn] {
        if groupe_vide(actuelles, g)
            && let Some(groupe) = groupe_echeances_importe(e, g)
        {
            for (k, &i) in ECHEANCES.iter().enumerate() {
                if CHAMPS[i].groupe == g {
                    v[i] = groupe[k].clone();
                }
            }
        }
    }
    // Conflits : valeur importée seulement si l'utilisateur l'a choisie.
    for i in indices_conflits(actuelles, &importees) {
        if champs_importes.iter().any(|c| c == CHAMPS[i].colonne) {
            v[i] = importees[i].clone();
        }
    }
    // Mêmes règles que la fiche pour le résultat (échéance IRSN postérieure à l'envoi…).
    let [a, b, c, d] = ECHEANCES.map(|i| v[i].clone());
    let ech = valider_echeances(a, b, c, d).map_err(|msg| {
        let nom = actuelles[0].as_deref().unwrap_or_default();
        format!("{IMPORT_FAIL} : établissement « {nom} » — {msg} Modifiez vos choix puis confirmez à nouveau.")
    })?;
    let [a, b, c, d] = ECHEANCES;
    v[a] = ech.numero_enregistrement;
    v[b] = ech.enregistrement_date_echeance;
    v[c] = ech.irsn_date_envoi;
    v[d] = ech.irsn_date_echeance;
    Ok(v)
}

/// Conflits de l'établissement `e` du fichier avec la base (`None` s'il est nouveau ou identique).
fn conflit(conn: &rusqlite::Connection, e: &serde_json::Value) -> Result<Option<ConflitEtablissement>, String> {
    let Some(id) = e["id"].as_i64() else { return Ok(None) };
    let Some(actuelles) = valeurs_actuelles(conn, id)? else { return Ok(None) };
    let importees = valeurs_importees(e);
    let champs: Vec<ChampConflit> = indices_conflits(&actuelles, &importees)
        .into_iter()
        .map(|i| ChampConflit {
            champ: CHAMPS[i].colonne.to_string(),
            libelle: CHAMPS[i].libelle.to_string(),
            est_date: CHAMPS[i].format == Format::Date,
            valeur_actuelle: actuelles[i].clone(),
            valeur_importee: importees[i].clone().unwrap_or_default(),
        })
        .collect();
    Ok((!champs.is_empty()).then(|| ConflitEtablissement {
        etablissement_id: id,
        denomination: actuelles[0].clone().unwrap_or_default(),
        champs,
    }))
}

/// Liste les conflits de tous les établissements du fichier (lecture seule).
pub fn analyser_etablissements(
    conn: &rusqlite::Connection,
    etablissements: &[serde_json::Value],
) -> Result<Vec<ConflitEtablissement>, String> {
    let mut conflits: Vec<ConflitEtablissement> = Vec::new();
    for e in etablissements {
        if let Some(c) = conflit(conn, e)?
            && !conflits.iter().any(|x| x.etablissement_id == c.etablissement_id)
        {
            conflits.push(c);
        }
    }
    Ok(conflits)
}

// ────────────────────────────────────────────────────────────────────────────
// Application (dans la transaction d'import)
// ────────────────────────────────────────────────────────────────────────────

/// Écrit les seuls champs modifiés ; renvoie leur nombre.
fn mettre_a_jour(tx: &rusqlite::Transaction, id: i64, actuelles: &Valeurs, v: &Valeurs) -> Result<usize, String> {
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

/// Établissement absent de la base : créé avec les valeurs du fichier ; chaque groupe
/// d'échéances est repris s'il est cohérent (un groupe invalide est ignoré).
fn creer(tx: &rusqlite::Transaction, e: &serde_json::Value) -> Result<usize, String> {
    let rows = tx
        .execute(
            "INSERT OR IGNORE INTO etablissement \
             (id, denomination, statut_juridique, siret, adresse, code_postal, \
              ville, telephone, email, site_internet, kbis_chemin) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            rusqlite::params![
                e["id"].as_i64(),
                e["denomination"].as_str(),
                e["statut_juridique"].as_str(),
                e["siret"].as_str(),
                e["adresse"].as_str(),
                e["code_postal"].as_str(),
                e["ville"].as_str(),
                e["telephone"].as_str(),
                e["email"].as_str(),
                e["site_internet"].as_str(),
                e["kbis_chemin"].as_str(),
            ],
        )
        .map_err(db_err())?;
    if rows == 0 {
        return Ok(0);
    }
    // Ligne créée sans id dans le fichier : les échéances visent l'id attribué par SQLite.
    let id = tx.last_insert_rowid();
    for g in [Groupe::Enregistrement, Groupe::Irsn] {
        if let Some(groupe) = groupe_echeances_importe(e, g) {
            for (k, &i) in ECHEANCES.iter().enumerate() {
                if CHAMPS[i].groupe == g {
                    tx.execute(
                        &format!("UPDATE etablissement SET {} = ?1 WHERE id = ?2", CHAMPS[i].colonne),
                        rusqlite::params![groupe[k], id],
                    )
                    .map_err(db_err())?;
                }
            }
        }
    }
    Ok(rows)
}

/// Résultat de l'import des établissements.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BilanEtablissements {
    pub ajoutes: usize,
    pub champs_modifies: usize,
}

/// Importe les établissements (à appeler dans la transaction d'import) : création des
/// absents ; pour les existants, reprise des champs vides et des seuls conflits choisis.
pub fn importer_etablissements(
    tx: &rusqlite::Transaction,
    etablissements: &[serde_json::Value],
    choix: &[ChoixEtablissement],
) -> Result<BilanEtablissements, String> {
    let mut bilan = BilanEtablissements::default();
    for e in etablissements {
        let existant = match e["id"].as_i64() {
            Some(id) => valeurs_actuelles(tx, id)?.map(|v| (id, v)),
            None => None,
        };
        match existant {
            None => bilan.ajoutes += creer(tx, e)?,
            Some((id, actuelles)) => {
                let champs_importes: &[String] = choix
                    .iter()
                    .find(|c| c.etablissement_id == id)
                    .map(|c| c.champs_importes.as_slice())
                    .unwrap_or(&[]);
                let v = fusionner(&actuelles, e, champs_importes)?;
                bilan.champs_modifies += mettre_a_jour(tx, id, &actuelles, &v)?;
            }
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
    state: tauri::State<'_, DbState>,
    session: tauri::State<'_, auth_totp::SessionState>,
    file_b64: String,
    code: String,
) -> Result<AnalyseImport, String> {
    auth_totp::ensure_authenticated(&session)?;
    let payload = lire_fichier_import(&file_b64, &code)?;
    let conn = state.get()?;
    Ok(AnalyseImport {
        conflits_etablissement: analyser_etablissements(&conn, &payload.etablissements)?,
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

    fn importer(conn: &mut rusqlite::Connection, etabs: &[serde_json::Value], choix: &[ChoixEtablissement]) -> Result<BilanEtablissements, String> {
        let tx = conn.transaction().unwrap();
        let r = importer_etablissements(&tx, etabs, choix)?;
        tx.commit().unwrap();
        Ok(r)
    }

    fn choix(champs: &[&str]) -> Vec<ChoixEtablissement> {
        vec![ChoixEtablissement { etablissement_id: 1, champs_importes: champs.iter().map(|c| c.to_string()).collect() }]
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
        let c = analyser_etablissements(conn, etabs).unwrap();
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
        assert!(analyser_etablissements(&conn, &etabs).unwrap().is_empty());
    }

    #[test]
    fn analyser_valeurs_identiques_aux_espaces_pres_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "  Clinique Locale ", "siret": "732 829 320 00074"})];
        assert!(analyser_etablissements(&conn, &etabs).unwrap().is_empty());
    }

    #[test]
    fn analyser_champ_vide_sur_ce_poste_aucun_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Locale", "ville": "Lyon"})];
        assert!(analyser_etablissements(&conn, &etabs).unwrap().is_empty());
    }

    #[test]
    fn analyser_valeurs_differentes_liste_actuelle_et_importee() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "siret": SIRET_B})];
        let conflits = analyser_etablissements(&conn, &etabs).unwrap();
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
                        valeur_actuelle: s("Clinique Locale"),
                        valeur_importee: "Clinique Importée".into(),
                    },
                    ChampConflit {
                        champ: "siret".into(),
                        libelle: "SIRET".into(),
                        est_date: false,
                        valeur_actuelle: s(SIRET_A),
                        valeur_importee: SIRET_B.into(),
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
        assert_eq!(noms_conflits(&conn, &etabs), vec!["numero_enregistrement"]);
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
        let champs = &analyser_etablissements(&conn, &etabs).unwrap()[0].champs;
        assert_eq!(
            champs,
            &vec![ChampConflit {
                champ: "enregistrement_date_echeance".into(),
                libelle: "Date d'échéance du numéro d'enregistrement".into(),
                est_date: true,
                valeur_actuelle: None,
                valeur_importee: "2029-03-31".into(),
            }]
        );
    }

    #[test]
    fn analyser_id_en_double_un_seul_conflit() {
        let conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "X"}), json!({"id": 1, "denomination": "Y"})];
        assert_eq!(analyser_etablissements(&conn, &etabs).unwrap().len(), 1);
    }

    // ── Application ──────────────────────────────────────────────────────────

    #[test]
    fn importer_sans_choix_garde_les_conflits_et_complete_les_vides() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "siret": SIRET_B, "ville": "Lyon"})];
        let bilan = importer(&mut conn, &etabs, &[]).unwrap();
        assert_eq!(bilan, BilanEtablissements { ajoutes: 0, champs_modifies: 1 });
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"));
        assert_eq!(texte(&conn, "siret"), s(SIRET_A));
        assert_eq!(texte(&conn, "ville"), s("Lyon"));
    }

    #[test]
    fn importer_champ_choisi_seul_ce_champ_remplace() {
        let mut conn = db_avec_etab();
        let etabs = [json!({"id": 1, "denomination": "Clinique Importée", "siret": SIRET_B})];
        let bilan = importer(&mut conn, &etabs, &choix(&["denomination"])).unwrap();
        assert_eq!(bilan.champs_modifies, 1);
        assert_eq!(texte(&conn, "denomination"), s("Clinique Importée"));
        assert_eq!(texte(&conn, "siret"), s(SIRET_A));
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
        importer(&mut conn, &[etab_export_complet()], &[]).unwrap();
        assert_eq!(
            echeances_etab(&conn, 1),
            (s("CODEP-LYO-2024-012345"), s("2029-03-31"), s("2026-01-15"), s("2027-01-15"))
        );
        assert_eq!(texte(&conn, "denomination"), s("Clinique Locale"), "conflit sans choix : valeur actuelle gardée");
    }

    #[test]
    fn importer_irsn_sans_echeance_sur_groupe_vide_envoi_plus_un_an() {
        let mut conn = db_avec_etab();
        importer(&mut conn, &[json!({"id": 1, "irsn_date_envoi": "2024-02-29"})], &[]).unwrap();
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
    fn importer_choix_irsn_incoherent_erreur_et_rien_ecrit() {
        let mut conn = db_vide();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination, irsn_date_envoi, irsn_date_echeance)
             VALUES (1, 'Existant', '2025-01-10', '2026-01-10');",
        )
        .unwrap();
        let etabs = [json!({"id": 1, "ville": "Lyon", "irsn_date_envoi": "2026-06-01"})];
        let tx = conn.transaction().unwrap();
        let err = importer_etablissements(&tx, &etabs, &choix(&["irsn_date_envoi"])).unwrap_err();
        drop(tx);
        assert!(err.contains("Import interrompu"), "{err}");
        assert!(err.contains("« Existant »"), "{err}");
        assert!(err.contains("postérieure à sa date d'envoi"), "{err}");
        assert_eq!(texte(&conn, "ville"), None);
        assert_eq!(echeances_etab(&conn, 1), (None, None, s("2025-01-10"), s("2026-01-10")));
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
        let mut conn = db_vide();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Autre')", []).unwrap();
        importer(&mut conn, &[json!({"denomination": "D", "irsn_date_envoi": "2026-01-15"})], &[]).unwrap();
        assert_eq!(echeances_etab(&conn, 2), (None, None, None, None));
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
}
