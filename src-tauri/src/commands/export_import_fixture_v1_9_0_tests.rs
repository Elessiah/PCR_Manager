//! Lot W6 : reprise sous Windows d'une sauvegarde `PCREXP03` écrite par la 1.9.0 (dernière
//! version macOS). La fixture `tests/fixtures/sauvegarde_v1_9_0_demo.pcrexp` a été produite par
//! le code du tag `v1.9.0` à partir des seules données de démonstration (`seed_demo.sql` de la
//! 1.9.0 et `tests/fixtures/sauvegarde_v1_9_0_complement.sql`) ; procédure dans
//! `tests/fixtures/README.md`. Aucune donnée réelle.
//!
//! Les valeurs attendues sont écrites à la main depuis ces deux fichiers SQL et les règles
//! (formation RP travailleurs : 3 ans ; formation RP patients : 7 ans ; visite médicale : date
//! de péremption, sinon durée choisie, sinon 1 an ; VT interne : 1 an ; VT externe : 3 ans ;
//! CQ internes : +3, +6, +9 mois de l'échéance du CQ externe, bornés au dernier jour du mois),
//! jamais recopiées de la sortie de l'import.

use super::*;
use crate::commands::import_etablissement::Rattachement;

/// La sauvegarde, octet pour octet, telle que l'a écrite la 1.9.0.
const FIXTURE_V1_9_0: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_v1_9_0_demo.pcrexp"));
/// Code de la fixture (valeur de test, pas un secret), saisi comme l'affiche l'application.
const CODE_V1_9_0: &str = "DEMV-9TST-W6FX-K7MP";
/// Jour de l'import (référence des dates futures) : fixe, postérieur à toutes les dates passées
/// du seed.
const JOUR_IMPORT: &str = "2026-12-15";

/// Documents joints de la fixture : (nom du fichier, contenu fictif écrit par le générateur).
const DOCUMENTS_V1_9_0: [(&str, &[u8]); 5] = [
    ("notice-artis.pdf", b"%PDF-1.7 notice de demonstration (fixture W6)"),
    ("rapport-apave-2024.pdf", b"%PDF-1.7 rapport de demonstration (fixture W6)"),
    ("bon-intervention.pdf", b"%PDF-1.7 bon d'intervention de demonstration (fixture W6)"),
    ("attestation.png", b"\x89PNG\r\n\x1a\nattestation de demonstration (fixture W6)"),
    ("kbis-demo.pdf", b"%PDF-1.7 kbis de demonstration (fixture W6)"),
];

/// Poste Windows neuf, comme au premier lancement en production : `run_migrations` sur une
/// base vide, avec l'établissement n°1 sans nom que crée la production (`creer_premier_etablissement`,
/// posé avant les migrations : en debug, `run_migrations` insérerait sinon le seed de
/// démonstration dans une base sans établissement).
fn poste_neuf() -> rusqlite::Connection {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../schema.sql")).unwrap();
    assert_eq!(crate::db::creer_premier_etablissement(&conn).unwrap(), 1);
    crate::db::run_migrations(&mut conn).unwrap();
    assert_eq!((compter(&conn, "etablissement"), compter(&conn, "travailleur")), (1, 0));
    conn
}

/// Tables remplies par un import (données, configuration et état de la génération des CQ).
const TABLES_IMPORTEES: [&str; 18] = [
    "etablissement",
    "travailleur",
    "habilitation",
    "appareil",
    "verification_technique",
    "controle_qualite",
    "travailleur_appareil",
    "formation_appareil",
    "evaluation",
    "evaluation_item",
    "panne",
    "maintenance_preventive",
    "vt_interne_grille",
    "vt_interne_item",
    "document",
    "habilitation_config",
    "cq_generation_suspendue",
    "etablissement_delai_alerte",
];

fn compter(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn texte<P: rusqlite::Params>(conn: &rusqlite::Connection, sql: &str, p: P) -> Option<String> {
    conn.query_row(sql, p, |r| r.get(0)).unwrap()
}

/// Importe la fixture comme `data_import_encrypted` : fichier transmis par la fenêtre, lecture
/// au fil de l'eau (documents préparés dans `documents/`), analyse, puis la suite de la commande
/// (`importer_sauvegarde_lue` : transaction, documents, validation) avec le choix de
/// l'utilisateur pour les deux établissements.
fn importer_fixture(base: &std::path::Path, conn: &mut rusqlite::Connection) -> ImportResultExtended {
    // « Cabinet Cardio Démo » fusionné dans l'établissement n°1 (sans nom) du poste neuf ;
    // « Centre Imagerie Démo » créé sous son nom.
    importer_fixture_avec(
        base,
        conn,
        vec![
            Rattachement { ligne: 0, fusionner_dans: Some(1), denomination: None },
            Rattachement { ligne: 1, fusionner_dans: None, denomination: Some("Centre Imagerie Démo".into()) },
        ],
    )
}

/// Dépose la fixture comme fichier transmis par la fenêtre : rend son identifiant.
fn deposer_fixture(base: &std::path::Path) -> String {
    let jeton = sauvegarde_flux::nouveau_jeton();
    let mut f = sauvegarde_flux::creer_en_cours(base, Sens::Import, &jeton).unwrap();
    f.write_all(FIXTURE_V1_9_0).unwrap();
    jeton
}

/// Fichiers présents dans `documents/`.
fn fichiers_documents(base: &std::path::Path) -> usize {
    fs::read_dir(base.join("documents")).map(|d| d.count()).unwrap_or(0)
}

/// `importer_fixture` avec les choix `rattachements` de l'étape « Établissements ».
fn importer_fixture_avec(base: &std::path::Path, conn: &mut rusqlite::Connection, rattachements: Vec<Rattachement>) -> ImportResultExtended {
    let jeton = deposer_fixture(base);
    let (mut payload, mut prepares) = lire_sauvegarde_en_cours(base, &jeton, CODE_V1_9_0, true, &|| Ok(())).unwrap();
    payload.rattachements = Some(rattachements);
    // Analyse (`data_import_analyser`) : appariement vu par l'utilisateur ; sur un poste neuf,
    // aucun conflit à trancher (les champs vides du n°1 reprennent ceux du fichier).
    let rattachements = payload.rattachements.as_deref();
    let ie = crate::commands::import_etablissement::analyser_etablissements(conn, &payload.etablissements, rattachements).unwrap();
    assert!(ie.iter().all(|c| c.champs.is_empty()), "aucun conflit d'établissement");
    let vu = crate::commands::import_etablissement::appariement_vu(conn, &payload.etablissements, rattachements).unwrap();
    let resultat = importer_sauvegarde_lue(
        conn,
        base,
        &payload,
        &mut prepares,
        &[],
        &vu,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &jour_reference(Some(JOUR_IMPORT), JOUR_IMPORT),
    )
    .unwrap();
    drop(prepares);
    sauvegarde_flux::supprimer_en_cours(base, Sens::Import, &jeton);
    resultat
}

#[test]
fn fixture_v1_9_0_est_une_sauvegarde_pcrexp03_lue_avec_son_code_seulement() {
    assert!(FIXTURE_V1_9_0.starts_with(sauvegarde_flux::VERSION_V3));
    let mut ignorer = sauvegarde_flux::IgnorerDocuments;
    let p = lire_sauvegarde(std::io::Cursor::new(FIXTURE_V1_9_0), "demv 9tst w6fx k7mp", &mut ignorer, &|| Ok(())).unwrap();
    assert_eq!(p.version, FORMAT_EXPORT);
    assert_eq!(p.etablissements.len(), 2);
    assert_eq!(p.travailleurs.len(), 6);
    assert_eq!(p.documents.len(), DOCUMENTS_V1_9_0.len());
    let err = lire_sauvegarde(std::io::Cursor::new(FIXTURE_V1_9_0), "DEMV-9TST-W6FX-K7MQ", &mut ignorer, &|| Ok(())).unwrap_err();
    assert_eq!(err, ERREUR_CODE);
}

#[test]
fn fixture_v1_9_0_importee_sans_perte_sur_un_poste_neuf() {
    let base = tempfile::tempdir().unwrap();
    let mut conn = poste_neuf();
    let r = importer_fixture(base.path(), &mut conn);
    assert!(r.appareils_non_rattaches.is_empty() && r.travailleurs_non_rattaches.is_empty());
    assert_eq!((r.lignes_non_importees, r.lignes_travailleurs_non_importees), (0, 0));

    // Nombres par table : seed_demo.sql (1.9.0) + complément.
    let neuf = poste_neuf();
    let attendus: [(&str, i64); TABLES_IMPORTEES.len()] = [
        ("etablissement", 2),
        ("travailleur", 4 + 2),
        ("habilitation", 4 + 2),
        ("appareil", 2 + 1),
        ("verification_technique", 4 + 1),
        // 3 CQ externes (2 du seed, 1 du complément), chacun avec ses 3 CQ internes.
        ("controle_qualite", 3 * 4),
        ("travailleur_appareil", 4 + 1),
        ("formation_appareil", 3 + 1),
        ("evaluation", 1),
        ("evaluation_item", 14),
        ("panne", 1),
        ("maintenance_preventive", 1),
        ("vt_interne_grille", 1),
        ("vt_interne_item", 8),
        ("document", 5),
        ("habilitation_config", compter(&neuf, "habilitation_config")),
        ("cq_generation_suspendue", 0),
        // Délais d'alerte : un jeu complet par établissement.
        ("etablissement_delai_alerte", 2 * compter(&neuf, "etablissement_delai_alerte")),
    ];
    for ((table, n), nom) in attendus.into_iter().zip(TABLES_IMPORTEES) {
        assert_eq!(table, nom);
        assert_eq!(compter(&conn, table), n, "{table}");
    }

    // Établissements : le n°1 reprend la fiche du cabinet, le second est créé sous son nom.
    assert_eq!(texte(&conn, "SELECT denomination FROM etablissement WHERE id = 1", []).as_deref(), Some("Cabinet Cardio Démo"));
    assert_eq!(texte(&conn, "SELECT ville FROM etablissement WHERE id = 1", []).as_deref(), Some("Paris"));
    let (enregistrement, irsn_envoi, irsn_echeance): (Option<String>, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT enregistrement_date_echeance, irsn_date_envoi, irsn_date_echeance FROM etablissement WHERE denomination = 'Centre Imagerie Démo'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (enregistrement.as_deref(), irsn_envoi.as_deref(), irsn_echeance.as_deref()),
        (Some("2028-06-30"), Some("2026-02-01"), Some("2027-02-01"))
    );
    // Chaque travailleur et chaque appareil dans son établissement.
    let etab_travailleur = |nom: &str| {
        texte(&conn, "SELECT e.denomination FROM travailleur t JOIN etablissement e ON e.id = t.etablissement_id WHERE t.nom = ?1", [nom])
    };
    for nom in ["Martin", "Dubois", "Leroy", "Bernard"] {
        assert_eq!(etab_travailleur(nom).as_deref(), Some("Cabinet Cardio Démo"), "{nom}");
    }
    for nom in ["Petit", "Moreau"] {
        assert_eq!(etab_travailleur(nom).as_deref(), Some("Centre Imagerie Démo"), "{nom}");
    }
    let etab_appareil = |serie: &str| {
        texte(&conn, "SELECT e.denomination FROM appareil a JOIN etablissement e ON e.id = a.etablissement_id WHERE a.numero_serie = ?1", [serie])
    };
    assert_eq!(etab_appareil("SN-AQ-2019-001").as_deref(), Some("Cabinet Cardio Démo"));
    assert_eq!(etab_appareil("SN-OEC-2021-007").as_deref(), Some("Cabinet Cardio Démo"));
    assert_eq!(etab_appareil("SN-ZEN-2023-042").as_deref(), Some("Centre Imagerie Démo"));

    // Dates des habilitations conservées (dosimétrie comprise).
    let dates = |nom: &str| -> [Option<String>; 7] {
        conn.query_row(
            "SELECT h.dosimetrie_passive_date, h.dosimetrie_operationnelle_date, h.formation_rp_travailleurs_date, \
             h.formation_rp_patients_date, h.visite_medicale_date, h.visite_medicale_date_peremption, \
             CAST(h.visite_medicale_duree_mois AS TEXT) \
             FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = ?1",
            [nom],
            |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?]),
        )
        .unwrap()
    };
    let s = |v: &str| Some(v.to_string());
    assert_eq!(dates("Martin"), [s("2026-01-15"), s("2026-01-15"), s("2024-02-10"), s("2022-05-20"), s("2026-03-10"), None, None]);
    assert_eq!(dates("Dubois"), [s("2026-02-01"), s("2026-02-01"), s("2023-06-15"), s("2024-03-15"), s("2025-06-20"), None, None]);
    assert_eq!(dates("Leroy"), [s("2025-12-10"), None, s("2022-11-08"), None, s("2024-09-25"), None, None]);
    assert_eq!(dates("Bernard"), [s("2026-03-15"), s("2026-03-15"), s("2025-01-20"), None, s("2026-03-01"), None, None]);
    assert_eq!(dates("Petit"), [s("2026-01-05"), s("2026-01-05"), s("2025-03-12"), s("2024-10-01"), s("2025-09-30"), None, s("24")]);
    assert_eq!(dates("Moreau"), [s("2025-06-01"), None, s("2021-05-17"), None, s("2024-01-15"), s("2027-01-15"), None]);

    // Documents : rattachés au bon élément, contenus identiques dans `documents/`.
    for (nom, contenu) in DOCUMENTS_V1_9_0 {
        let chemin = texte(&conn, "SELECT chemin_relatif FROM document WHERE nom_fichier = ?1", [nom]).unwrap();
        assert!(chemin.starts_with("documents/"), "{nom}");
        assert_eq!(fs::read(base.path().join(&chemin)).unwrap(), contenu, "{nom}");
    }
    let cible = |nom: &str| -> (String, String, String) {
        conn.query_row(
            "SELECT d.entity_type, d.type_document, CASE d.entity_type \
               WHEN 'appareil' THEN (SELECT numero_serie FROM appareil WHERE id = d.entity_id) \
               WHEN 'travailleur' THEN (SELECT nom FROM travailleur WHERE id = d.entity_id) \
               WHEN 'etablissement' THEN (SELECT denomination FROM etablissement WHERE id = d.entity_id) \
               WHEN 'verification' THEN (SELECT type || ' ' || date_realisation FROM verification_technique WHERE id = d.entity_id) \
               WHEN 'panne' THEN (SELECT date_panne FROM panne WHERE id = d.entity_id) END \
             FROM document d WHERE d.nom_fichier = ?1",
            [nom],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    let t = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(cible("notice-artis.pdf"), t("appareil", "notice", "SN-AQ-2019-001"));
    assert_eq!(cible("rapport-apave-2024.pdf"), t("verification", "rapport", "triennale_externe 2024-05-15"));
    assert_eq!(cible("bon-intervention.pdf"), t("panne", "bon_intervention", "2025-10-03"));
    assert_eq!(cible("attestation.png"), t("travailleur", "attestation", "Petit"));
    assert_eq!(cible("kbis-demo.pdf"), t("etablissement", "kbis", "Centre Imagerie Démo"));
}

/// Même sauvegarde importée deux fois (clé USB rebranchée, import relancé) : les deux
/// établissements sont retrouvés par leur nom, rien n'est ajouté une seconde fois.
#[test]
fn fixture_v1_9_0_importee_deux_fois_aucun_doublon() {
    let base = tempfile::tempdir().unwrap();
    let mut conn = poste_neuf();
    importer_fixture(base.path(), &mut conn);
    let tables = TABLES_IMPORTEES;
    let avant: Vec<i64> = tables.iter().map(|t| compter(&conn, t)).collect();
    assert_eq!(fichiers_documents(base.path()), 5);

    let r = importer_fixture_avec(base.path(), &mut conn, vec![]);

    assert_eq!((r.travailleurs_added, r.appareils_added, r.etablissements_added), (0, 0, 0));
    let apres: Vec<i64> = tables.iter().map(|t| compter(&conn, t)).collect();
    assert_eq!(apres, avant);
    assert_eq!(fichiers_documents(base.path()), 5, "aucun fichier de document en double");
}

/// Mauvais code : la lecture pour l'import échoue avant la base (la commande s'arrête là) et
/// ne laisse aucun document préparé dans `documents/`.
#[test]
fn fixture_v1_9_0_mauvais_code_aucun_document_prepare() {
    let base = tempfile::tempdir().unwrap();
    let jeton = deposer_fixture(base.path());

    let err = lire_sauvegarde_en_cours(base.path(), &jeton, "DEMV-9TST-W6FX-K7MQ", true, &|| Ok(())).err().unwrap();

    assert_eq!(err, ERREUR_CODE);
    assert_eq!(fichiers_documents(base.path()), 0);
}

#[test]
fn fixture_v1_9_0_echeances_des_appareils_identiques_apres_import() {
    let base = tempfile::tempdir().unwrap();
    let mut conn = poste_neuf();
    importer_fixture(base.path(), &mut conn);

    // Prochaines vérifications techniques : dernière date + 1 an (interne), + 3 ans (externe).
    let vt: Vec<(String, String, String)> = conn
        .prepare(
            "SELECT a.numero_serie, v.type, v.prochaine_echeance FROM v_prochaine_verification v \
             JOIN appareil a ON a.id = v.appareil_id ORDER BY a.numero_serie, v.type",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let t = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(
        vt,
        vec![
            t("SN-AQ-2019-001", "annuelle_interne", "2026-11-20"),
            t("SN-AQ-2019-001", "triennale_externe", "2027-05-15"),
            t("SN-OEC-2021-007", "annuelle_interne", "2026-06-10"),
            t("SN-OEC-2021-007", "triennale_externe", "2027-11-08"),
            t("SN-ZEN-2023-042", "annuelle_interne", "2027-04-14"),
        ]
    );

    // Contrôles qualité : échéance, statut et date de réalisation, par appareil. Les internes
    // suivent leur externe (+3 / +6 / +9 mois, bornés au dernier jour du mois : 31/01/2027 + 3
    // mois = 30/04/2027).
    type Cq = (String, String, String, String, Option<String>);
    let cq: Vec<Cq> = conn
        .prepare(
            "SELECT a.numero_serie, c.type, c.date_echeance, c.statut, c.date_realisation FROM controle_qualite c \
             JOIN appareil a ON a.id = c.appareil_id ORDER BY a.numero_serie, c.date_echeance, c.type",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let c = |a: &str, ty: &str, e: &str, st: &str, real: Option<&str>| -> Cq {
        (a.to_string(), ty.to_string(), e.to_string(), st.to_string(), real.map(str::to_string))
    };
    assert_eq!(
        cq,
        vec![
            c("SN-AQ-2019-001", "externe", "2025-11-20", "realise", Some("2025-11-20")),
            c("SN-AQ-2019-001", "partiel_interne", "2026-02-20", "planifie", None),
            c("SN-AQ-2019-001", "complet_interne", "2026-05-20", "planifie", None),
            c("SN-AQ-2019-001", "partiel_interne", "2026-08-20", "planifie", None),
            c("SN-OEC-2021-007", "externe", "2026-01-10", "realise", Some("2026-01-10")),
            c("SN-OEC-2021-007", "partiel_interne", "2026-04-10", "planifie", None),
            c("SN-OEC-2021-007", "complet_interne", "2026-07-10", "planifie", None),
            c("SN-OEC-2021-007", "partiel_interne", "2026-10-10", "planifie", None),
            c("SN-ZEN-2023-042", "externe", "2027-01-31", "planifie", None),
            c("SN-ZEN-2023-042", "partiel_interne", "2027-04-30", "planifie", None),
            c("SN-ZEN-2023-042", "complet_interne", "2027-07-31", "planifie", None),
            c("SN-ZEN-2023-042", "partiel_interne", "2027-10-31", "planifie", None),
        ]
    );
    // Chaque interne rattaché à l'externe de son appareil (cycle conservé).
    let orphelins: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM controle_qualite i LEFT JOIN controle_qualite e ON e.id = i.controle_externe_id \
             WHERE i.type <> 'externe' AND (e.id IS NULL OR e.type <> 'externe' OR e.appareil_id <> i.appareil_id)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphelins, 0);
}

/// Attendu pour un travailleur : (nom, dosimétries inscrites, échéance formation RP
/// travailleurs, échéance formation RP patients, échéance visite médicale, évaluation ok,
/// formations aux appareils ok).
type HabilitationAttendue = (&'static str, bool, Option<&'static str>, Option<&'static str>, Option<&'static str>, bool, bool);

#[test]
fn fixture_v1_9_0_statuts_d_habilitation_identiques_apres_import() {
    let base = tempfile::tempdir().unwrap();
    let mut conn = poste_neuf();
    importer_fixture(base.path(), &mut conn);

    // Les statuts dépendent du jour (comme dans l'application) : chaque item est valide tant
    // que son échéance, écrite ici depuis le seed, n'est pas dépassée.
    // Toutes les dates du seed sont passées : seule l'échéance compte. Le jour est relu après les
    // calculs ; s'il a changé (minuit), le test recommence sur le nouveau jour.
    loop {
        let aujourd_hui = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
        let resultats = statuts(&conn);
        if chrono::Local::now().date_naive().format("%Y-%m-%d").to_string() == aujourd_hui {
            verifier_statuts(&aujourd_hui, &resultats);
            return;
        }
    }
}

fn statuts(conn: &rusqlite::Connection) -> Vec<(String, crate::models::HabilitationStatus)> {
    conn.prepare("SELECT id, nom FROM travailleur ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .unwrap()
        .map(|l| {
            let (id, nom) = l.unwrap();
            (nom, crate::commands::habilitation::statut_travailleur(conn, id).unwrap())
        })
        .collect()
}

fn verifier_statuts(aujourd_hui: &str, statuts: &[(String, crate::models::HabilitationStatus)]) {
    let valide = |echeance: Option<&str>| echeance.is_some_and(|e| aujourd_hui <= e);
    let attendus: [HabilitationAttendue; 6] = [
        // Affecté à l'appareil 1 (formé), aucune évaluation : compétences non acquises.
        ("Martin", true, Some("2027-02-10"), Some("2029-05-20"), Some("2027-03-10"), false, true),
        // Affecté aux appareils 1 et 2 (formé aux deux), aucune évaluation.
        ("Dubois", true, Some("2026-06-15"), Some("2031-03-15"), Some("2026-06-20"), false, true),
        // Pas de dosimétrie opérationnelle, ni de formation RP patients ; aucune affectation.
        ("Leroy", false, Some("2025-11-08"), None, Some("2025-09-25"), true, true),
        // Affecté à l'appareil 1 sans formation (« À former »).
        ("Bernard", true, Some("2028-01-20"), None, Some("2027-03-01"), false, false),
        // Visite à durée choisie (24 mois) ; évaluation entièrement « A » ; formée à son appareil.
        ("Petit", true, Some("2028-03-12"), Some("2031-10-01"), Some("2027-09-30"), true, true),
        // Visite à date de péremption ; aucune affectation.
        ("Moreau", false, Some("2024-05-17"), None, Some("2027-01-15"), true, true),
    ];
    assert_eq!(statuts.len(), attendus.len());
    for (nom, dosimetries, rp_trav, rp_pat, visite, evaluation, formations) in attendus {
        let st = &statuts.iter().find(|(n, _)| n == nom).unwrap().1;
        let d = &st.details;
        assert_eq!(d.dosimetries_ok, dosimetries, "{nom} dosimétries");
        assert_eq!(d.formation_rp_ok, valide(rp_trav), "{nom} formation RP travailleurs");
        assert_eq!(d.formation_rp_patients_ok, valide(rp_pat), "{nom} formation RP patients");
        assert_eq!(d.visite_med_ok, valide(visite), "{nom} visite médicale");
        assert_eq!((d.evaluation_ok, d.formations_ok), (evaluation, formations), "{nom} compétences");
        assert_eq!(d.competences_ok, evaluation && formations, "{nom}");
        let items = [d.formation_rp_ok, d.formation_rp_patients_ok, d.dosimetries_ok, d.competences_ok, d.visite_med_ok];
        let statut = if items.iter().all(|&b| b) {
            "validee"
        } else if items.iter().any(|&b| b) {
            "partielle"
        } else {
            "non_validee"
        };
        assert_eq!(st.statut, statut, "{nom}");
    }
}

/// Garantie du lot W6 : les trois formats de sauvegarde écrits depuis la 1.5.0 restent lus
/// (fixtures `PCREXP01`, `PCREXP02`, `PCREXP03` et celle de la 1.9.0), sur tous les systèmes.
#[test]
fn formats_pcrexp01_a_03_toujours_reconnus() {
    let b64 = |f: &str| general_purpose::STANDARD.decode(f.trim()).unwrap();
    let fixtures: [(Vec<u8>, &[u8; 8], &str); 4] = [
        (b64(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp01.pcrexp"))), b"PCREXP01", "FIXTR-V1AB2"),
        (b64(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp02.pcrexp"))), b"PCREXP02", "FIXTR-V2CD3"),
        (b64(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sauvegarde_pcrexp03.pcrexp"))), b"PCREXP03", "FXTR-V3EF-GH4J-K5MN"),
        (FIXTURE_V1_9_0.to_vec(), b"PCREXP03", CODE_V1_9_0),
    ];
    for (octets, version, code) in fixtures {
        assert!(octets.starts_with(version));
        let p = lire_sauvegarde(std::io::Cursor::new(&octets), code, &mut sauvegarde_flux::IgnorerDocuments, &|| Ok(())).unwrap();
        assert!(!p.travailleurs.is_empty(), "{}", String::from_utf8_lossy(version));
    }
}
