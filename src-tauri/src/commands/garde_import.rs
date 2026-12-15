//! Garde de l'import d'une sauvegarde (revue sécurité du lot T, cycle 3) : défense en profondeur.
//!
//! Pendant la transaction d'import, chaque écriture (ajout, modification, suppression) d'une
//! ligne rattachée à un établissement est refusée par la base si cet établissement n'est pas
//! l'un de ceux que l'utilisateur a choisis pour ce fichier : même nom, « Fusionner dans »,
//! « Créer une nouvelle entreprise » (`import_etablissement::apparier_etablissements`), ou
//! l'établissement unique d'un poste qui reçoit un fichier sans liste d'établissements
//! (`export_import::etablissement_absent_du_fichier`). Le contrôle porte sur l'établissement
//! de la ligne en base, déduit de son parent (travailleur, appareil, vérification…), jamais
//! sur ce que dit le fichier : quelle que soit la règle d'appariement des fiches, une donnée
//! d'un établissement non choisi ne peut pas être modifiée. Un refus annule tout l'import.
//!
//! Déclencheurs temporaires (`TEMP`, propres à la connexion), créés dans la transaction et
//! supprimés à la fin de l'import (succès ou échec) ; une transaction annulée les retire aussi.
//! Aucune donnée n'y est écrite : seulement des ids d'établissements.

/// Marqueur de l'erreur levée par la garde (`validators::db_err` le traduit).
pub(crate) const MARQUEUR: &str = "GARDE_IMPORT_ETABLISSEMENT_NON_CHOISI";

/// Message montré à l'utilisateur quand la garde refuse une écriture.
pub(crate) const MESSAGE: &str = "le fichier contient des données d'un établissement que vous n'avez pas choisi pour cet import. Vérifiez que le fichier provient bien d'un export PCR Manager non modifié.";

/// Établissement de la base d'une ligne, à partir de la colonne `{}` (id du parent).
const ETAB_DIRECT: &str = "{}";
const ETAB_TRAVAILLEUR: &str = "(SELECT etablissement_id FROM main.travailleur WHERE id = {})";
const ETAB_APPAREIL: &str = "(SELECT etablissement_id FROM main.appareil WHERE id = {})";
const ETAB_VERIFICATION: &str =
    "(SELECT a.etablissement_id FROM main.verification_technique x JOIN main.appareil a ON a.id = x.appareil_id WHERE x.id = {})";
const ETAB_EVALUATION: &str =
    "(SELECT t.etablissement_id FROM main.evaluation x JOIN main.travailleur t ON t.id = x.travailleur_id WHERE x.id = {})";
const ETAB_CONTROLE: &str =
    "(SELECT a.etablissement_id FROM main.controle_qualite x JOIN main.appareil a ON a.id = x.appareil_id WHERE x.id = {})";

/// Tables gardées : (table, [(colonne du parent, établissement déduit de cette colonne)]).
/// `document` est traitée à part (parent selon `entity_type`).
pub(crate) const TABLES_GARDEES: &[(&str, &[(&str, &str)])] = &[
    ("etablissement", &[("id", ETAB_DIRECT)]),
    ("etablissement_delai_alerte", &[("etablissement_id", ETAB_DIRECT)]),
    ("travailleur", &[("etablissement_id", ETAB_DIRECT)]),
    ("appareil", &[("etablissement_id", ETAB_DIRECT)]),
    ("habilitation", &[("travailleur_id", ETAB_TRAVAILLEUR)]),
    ("evaluation", &[("travailleur_id", ETAB_TRAVAILLEUR)]),
    ("evaluation_item", &[("evaluation_id", ETAB_EVALUATION)]),
    ("travailleur_appareil", &[("travailleur_id", ETAB_TRAVAILLEUR), ("appareil_id", ETAB_APPAREIL)]),
    ("formation_appareil", &[("travailleur_id", ETAB_TRAVAILLEUR), ("appareil_id", ETAB_APPAREIL)]),
    ("verification_technique", &[("appareil_id", ETAB_APPAREIL)]),
    ("panne", &[("appareil_id", ETAB_APPAREIL)]),
    ("maintenance_preventive", &[("appareil_id", ETAB_APPAREIL)]),
    ("vt_interne_grille", &[("verification_id", ETAB_VERIFICATION)]),
    ("vt_interne_item", &[("verification_id", ETAB_VERIFICATION)]),
    ("controle_qualite", &[("appareil_id", ETAB_APPAREIL), ("controle_externe_id", ETAB_CONTROLE)]),
];

/// Tables sans établissement (modèle des délais, journaux, état interne) : jamais gardées.
/// Toute table de la base doit figurer ici ou dans `TABLES_GARDEES` (test de garde).
#[cfg(test)]
pub(crate) const TABLES_SANS_ETABLISSEMENT: &[&str] =
    &["habilitation_config", "journal_acces", "registre_traitement", "cq_generation_suspendue", "sauvegarde_suivi"];

/// Établissement d'un document, selon l'élément auquel il est joint.
fn etab_document(ligne: &str) -> String {
    let r = |modele: &str| modele.replace("{}", &format!("{ligne}.entity_id"));
    format!(
        "(CASE {ligne}.entity_type WHEN 'etablissement' THEN {ligne}.entity_id WHEN 'travailleur' THEN {} WHEN 'appareil' THEN {} \
         WHEN 'controle_qualite' THEN {} WHEN 'verification' THEN {} \
         WHEN 'panne' THEN (SELECT a.etablissement_id FROM main.panne x JOIN main.appareil a ON a.id = x.appareil_id WHERE x.id = {ligne}.entity_id) \
         WHEN 'preventive' THEN (SELECT a.etablissement_id FROM main.maintenance_preventive x JOIN main.appareil a ON a.id = x.appareil_id WHERE x.id = {ligne}.entity_id) \
         END)",
        r(ETAB_TRAVAILLEUR),
        r(ETAB_APPAREIL),
        r(ETAB_CONTROLE),
        r(ETAB_VERIFICATION),
    )
}

fn non_permis(etab: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM temp.garde_import_permis p WHERE p.id = {etab})")
}

/// Condition de refus pour une ligne (`NEW` ou `OLD`). Ligne écrite (`NEW`) : son
/// établissement doit être connu et choisi (parent absent : refus). Ligne supprimée ou
/// remplacée (`OLD`) : refus si son établissement est connu et non choisi (un parent déjà
/// supprimé par une cascade a été contrôlé lui-même).
fn condition(table: &str, ligne: &str) -> String {
    let stricte = ligne == "NEW";
    let parties: Vec<String> = if table == "document" {
        let etab = etab_document(ligne);
        vec![if stricte { non_permis(&etab) } else { format!("({etab} IS NOT NULL AND {})", non_permis(&etab)) }]
    } else {
        let (_, colonnes) = TABLES_GARDEES.iter().find(|(t, _)| *t == table).expect("table gardée");
        colonnes
            .iter()
            .map(|(col, modele)| {
                let etab = modele.replace("{}", &format!("{ligne}.{col}"));
                if stricte {
                    format!("({ligne}.{col} IS NOT NULL AND {})", non_permis(&etab))
                } else {
                    format!("({etab} IS NOT NULL AND {})", non_permis(&etab))
                }
            })
            .collect()
    };
    parties.join(" OR ")
}

/// Instructions de création des déclencheurs (texte constant, construit à partir des seules
/// constantes de ce module).
fn declencheurs() -> Vec<(String, String)> {
    let mut tables: Vec<&str> = TABLES_GARDEES.iter().map(|(t, _)| *t).collect();
    tables.push("document");
    let mut sql = Vec::new();
    for table in tables {
        for (evenement, cond) in [
            ("INSERT", condition(table, "NEW")),
            ("UPDATE", format!("{} OR {}", condition(table, "OLD"), condition(table, "NEW"))),
            ("DELETE", condition(table, "OLD")),
        ] {
            let nom = format!("garde_import_{table}_{}", evenement.to_lowercase());
            sql.push((
                nom.clone(),
                format!(
                    "CREATE TEMP TRIGGER {nom} BEFORE {evenement} ON main.{table} WHEN {cond} \
                     BEGIN SELECT RAISE(ABORT, '{MARQUEUR}'); END"
                ),
            ));
        }
    }
    sql
}

/// Garde active : retirée à sa destruction (fin de l'import, succès ou échec).
pub(crate) struct GardeImport<'a> {
    conn: &'a rusqlite::Connection,
    noms: Vec<String>,
}

impl GardeImport<'_> {
    /// Installe la garde dans la transaction d'import : seuls les établissements `permis`
    /// (ids de la base) peuvent recevoir une écriture jusqu'à la destruction de la garde.
    pub(crate) fn installer(
        conn: &rusqlite::Connection,
        permis: impl IntoIterator<Item = i64>,
    ) -> rusqlite::Result<GardeImport<'_>> {
        conn.execute_batch(
            "DROP TABLE IF EXISTS temp.garde_import_permis; \
             CREATE TEMP TABLE garde_import_permis (id INTEGER PRIMARY KEY);",
        )?;
        {
            let mut st = conn.prepare("INSERT OR IGNORE INTO temp.garde_import_permis (id) VALUES (?1)")?;
            for id in permis {
                st.execute([id])?;
            }
        }
        let mut garde = GardeImport { conn, noms: Vec::new() };
        for (nom, sql) in declencheurs() {
            conn.execute_batch(&format!("DROP TRIGGER IF EXISTS temp.{nom};"))?;
            conn.execute_batch(&sql)?;
            garde.noms.push(nom);
        }
        Ok(garde)
    }
}

impl GardeImport<'_> {
    /// Délais d'alerte absents des établissements choisis complétés par le modèle
    /// (`db::completer_delais_etablissements`, limité aux établissements que la garde permet :
    /// les autres l'ont été à l'ouverture de la base).
    pub(crate) fn completer_delais(&self) -> rusqlite::Result<usize> {
        self.conn.execute(
            "INSERT OR IGNORE INTO main.etablissement_delai_alerte (etablissement_id, item_type, delai_alerte_mois)              SELECT e.id, c.item_type, c.delai_alerte_mois FROM main.etablissement e CROSS JOIN main.habilitation_config c              WHERE e.id IN (SELECT id FROM temp.garde_import_permis)",
            [],
        )
    }
}

impl Drop for GardeImport<'_> {
    fn drop(&mut self) {
        for nom in &self.noms {
            if let Err(e) = self.conn.execute_batch(&format!("DROP TRIGGER IF EXISTS temp.{nom};")) {
                eprintln!("[import] garde : retrait impossible ({e})");
            }
        }
        if let Err(e) = self.conn.execute_batch("DROP TABLE IF EXISTS temp.garde_import_permis;") {
            eprintln!("[import] garde : retrait impossible ({e})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Choisi'), (2, 'Autre');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (10, 1, 'A', 'A'), (20, 2, 'B', 'B');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (100, 1, 'X'), (200, 2, 'Y');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (1000, 100, 'annuelle_interne', '2024-01-01'), (2000, 200, 'annuelle_interne', '2024-01-01');
             INSERT INTO habilitation (travailleur_id) VALUES (20);",
        )
        .unwrap();
        conn
    }

    fn refuse(conn: &rusqlite::Connection, sql: &str) {
        let e = conn.execute_batch(sql).expect_err(sql).to_string();
        assert!(e.contains(MARQUEUR), "{sql} : {e}");
    }

    #[test]
    fn toute_table_de_la_base_est_gardee_ou_sans_etablissement() {
        let conn = base();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for t in tables {
            assert!(
                t == "document" || TABLES_GARDEES.iter().any(|(g, _)| *g == t) || TABLES_SANS_ETABLISSEMENT.contains(&t.as_str()),
                "table « {t} » : à garder (garde_import) ou à déclarer sans établissement"
            );
        }
    }

    #[test]
    fn ecritures_dans_un_etablissement_non_choisi_refusees() {
        let conn = base();
        let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Deferred).unwrap();
        let garde = GardeImport::installer(&tx, [1]).unwrap();
        refuse(&tx, "UPDATE etablissement SET ville = 'Paris' WHERE id = 2");
        refuse(&tx, "DELETE FROM etablissement WHERE id = 2");
        refuse(&tx, "INSERT INTO etablissement (id, denomination) VALUES (3, 'Non prévu')");
        refuse(&tx, "INSERT INTO etablissement_delai_alerte (etablissement_id, item_type, delai_alerte_mois) VALUES (2, 'x', 3)");
        refuse(&tx, "INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (21, 2, 'C', 'C')");
        refuse(&tx, "UPDATE travailleur SET nom = 'Z' WHERE id = 20");
        refuse(&tx, "UPDATE travailleur SET etablissement_id = 2 WHERE id = 10");
        refuse(&tx, "UPDATE travailleur SET etablissement_id = 1 WHERE id = 20");
        refuse(&tx, "INSERT INTO appareil (id, etablissement_id, designation) VALUES (201, 2, 'Z')");
        refuse(&tx, "UPDATE habilitation SET visite_medicale_date = '2024-01-01' WHERE travailleur_id = 20");
        refuse(&tx, "UPDATE habilitation SET travailleur_id = 20 WHERE travailleur_id = 20");
        refuse(&tx, "INSERT INTO evaluation (travailleur_id, date_evaluation) VALUES (20, '2024-01-01')");
        refuse(&tx, "INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (10, 200)");
        refuse(&tx, "INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (20, 100)");
        refuse(&tx, "INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (10, 200, '2024-01-01')");
        refuse(&tx, "INSERT INTO verification_technique (appareil_id, type, date_realisation) VALUES (200, 'annuelle_interne', '2024-02-01')");
        refuse(&tx, "UPDATE verification_technique SET observations = 'x' WHERE id = 2000");
        refuse(&tx, "INSERT INTO panne (appareil_id, type_panne, date_panne, constat) VALUES (200, 'x', '2024-01-01', 'x')");
        refuse(&tx, "INSERT INTO maintenance_preventive (appareil_id, date_maintenance) VALUES (200, '2024-01-01')");
        refuse(&tx, "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (200, 'externe', '2024-01-01', 'Planifié')");
        refuse(&tx, "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('travailleur', 20, 'autre', 'a.pdf', 'documents/a.pdf')");
        refuse(&tx, "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('verification', 2000, 'rapport', 'a.pdf', 'documents/b.pdf')");
        refuse(&tx, "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('etablissement', 2, 'kbis', 'a.pdf', 'documents/c.pdf')");
        // Parent inconnu : refusé (jamais une ligne sans établissement connu).
        refuse(&tx, "INSERT INTO habilitation (travailleur_id) VALUES (999)");
        // Établissement choisi : écritures permises.
        tx.execute_batch(
            "UPDATE etablissement SET ville = 'Lyon' WHERE id = 1;
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (11, 1, 'C', 'C');
             INSERT INTO habilitation (travailleur_id, visite_medicale_date) VALUES (11, '2024-01-01');
             INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (11, 100);
             INSERT INTO verification_technique (appareil_id, type, date_realisation) VALUES (100, 'annuelle_interne', '2024-02-01');
             INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (100, 'externe', '2024-01-01', 'planifie');
             INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('travailleur', 11, 'autre', 'a.pdf', 'documents/d.pdf');
             DELETE FROM travailleur WHERE id = 11;",
        )
        .unwrap();
        drop(garde);
        // Garde retirée : plus aucun déclencheur temporaire, les écritures normales reprennent.
        let restants: i64 = tx.query_row("SELECT COUNT(*) FROM sqlite_temp_master", [], |r| r.get(0)).unwrap();
        assert_eq!(restants, 0);
        tx.execute_batch("UPDATE travailleur SET nom = 'Z' WHERE id = 20").unwrap();
        tx.commit().unwrap();
    }

    #[test]
    fn garde_retiree_par_l_annulation_de_la_transaction() {
        let mut conn = base();
        {
            let tx = conn.transaction().unwrap();
            let garde = GardeImport::installer(&tx, [1]).unwrap();
            std::mem::forget(garde);
            tx.rollback().unwrap();
        }
        let restants: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_temp_master", [], |r| r.get(0)).unwrap();
        assert_eq!(restants, 0);
        conn.execute_batch("UPDATE travailleur SET nom = 'Z' WHERE id = 20").unwrap();
    }

    #[test]
    fn message_de_la_garde_traduit() {
        let conn = base();
        let _garde = GardeImport::installer(&conn, [1]).unwrap();
        let e = conn.execute("UPDATE travailleur SET nom = 'Z' WHERE id = 20", []).unwrap_err();
        let m = crate::validators::db_err("Import interrompu", "", "")(e);
        assert!(m.contains("établissement que vous n'avez pas choisi"), "{m}");
    }
}
