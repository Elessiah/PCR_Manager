//! Lot T : isolation des données entre établissements (tests seulement).
//!
//! Deux établissements complets sur le même poste : chaque liste, chaque compteur, l'historique
//! et les délais d'alerte ne renvoient que les données de l'établissement demandé ; la
//! suppression d'un établissement efface toutes ses données (et seulement les siennes).


use rusqlite::Connection;

const AUJ: &str = "2026-12-08";

fn base() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../schema.sql")).unwrap();
    for e in [1_i64, 2] {
        peupler(&conn, e);
    }
    crate::db::completer_delais_etablissements(&conn).unwrap();
    conn
}

/// Un établissement `e` complet ; ses ids sont tous entre `100 * e` et `100 * e + 99`.
fn peupler(conn: &Connection, e: i64) {
    let b = 100 * e;
    conn.execute_batch(&format!(
        "INSERT INTO etablissement (id, denomination) VALUES ({e}, 'Etab {e}');
         INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES ({t}, {e}, 'Nom{e}', 'Prenom{e}');
         INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES ({t2}, {e}, 'Autre{e}', 'Prenom{e}');
         INSERT INTO habilitation (travailleur_id, delai_alerte_visite_med) VALUES ({t}, 9);
         INSERT INTO appareil (id, etablissement_id, designation) VALUES ({a}, {e}, 'Arceau {e}');
         INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES ({t}, {a});
         INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES ({t2}, {a});
         INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES ({t2}, {a}, '2026-01-05');
         INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille) VALUES ({b1}, {t}, '2026-01-01', 'g');
         INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES ({b1}, 'epi', 's', 'EPI', 1, 'A');
         INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES ({b1}, {a}, 'annuelle_interne', '2026-01-02');
         INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES ({b2}, {a}, 'triennale_externe', '2025-01-02');
         INSERT INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, detecteur_numero,
             detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, dose_paravent,
             dose_poste_commande, dose_salle_reveil)
           VALUES ({b1}, 'PCR', 'Salle', 'M', 'T', 'N', '2025-06-01', '1 m', 70, 7, 'auto', 1, 1, 1, 1);
         INSERT INTO vt_interne_item (verification_id, code, cotation) VALUES ({b1}, 'c1', 'AR');
         INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
           VALUES ({b1}, {a}, 'externe', '2026-01-03', '2027-01-03', 'realise');
         INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES ({b1}, {a}, 'Panne {e}', '2026-02-01', 'x');
         INSERT INTO maintenance_preventive (id, appareil_id, date_maintenance) VALUES ({b1}, {a}, '2026-02-02');
         INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES
           ('etablissement', {e}, 'kbis', 'k.pdf', 'docs/e{e}-kbis.pdf'),
           ('travailleur', {t}, 'attestation', 't.pdf', 'docs/e{e}-trav.pdf'),
           ('appareil', {a}, 'notice', 'a.pdf', 'docs/e{e}-app.pdf'),
           ('controle_qualite', {b1}, 'rapport', 'c.pdf', 'docs/e{e}-cq.pdf'),
           ('verification', {b2}, 'rapport', 'v.pdf', 'docs/e{e}-vt.pdf'),
           ('panne', {b1}, 'bon', 'p.pdf', 'docs/e{e}-panne.pdf'),
           ('preventive', {b1}, 'bon', 'm.pdf', 'docs/e{e}-prev.pdf');",
        t = b + 1,
        t2 = b + 2,
        a = b + 1,
        b1 = b + 1,
        b2 = b + 2,
    ))
    .unwrap();
}

fn de(e: i64, id: i64) -> bool {
    id / 100 == e
}

fn compte(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn chaque_liste_ne_renvoie_que_l_etablissement_demande() {
    let conn = base();
    for e in [1_i64, 2] {
        let travailleurs = crate::commands::travailleur::lister_travailleurs(&conn, e).unwrap();
        assert_eq!(travailleurs.len(), 2);
        assert!(travailleurs.iter().all(|t| de(e, t.id)));
        let appareils = crate::commands::appareil::lister_appareils(&conn, e).unwrap();
        assert_eq!(appareils.len(), 1);
        assert!(appareils.iter().all(|a| de(e, a.id)));
        let verifications = crate::commands::verification::lister_verifications(&conn, e).unwrap();
        assert_eq!(verifications.len(), 2);
        assert!(verifications.iter().all(|v| de(e, v.appareil_id)));
        let controles = crate::commands::controle_qualite::lister_controles(&conn, e).unwrap();
        assert!(!controles.is_empty());
        assert!(controles.iter().all(|c| de(e, c.appareil_id)));
        let pannes = crate::commands::maintenance::lister_pannes_portee(&conn, Some(e)).unwrap();
        assert_eq!(pannes.len(), 1);
        assert!(pannes.iter().all(|p| de(e, p.appareil_id)));
        let preventives = crate::commands::maintenance::lister_preventives_portee(&conn, Some(e)).unwrap();
        assert_eq!(preventives.len(), 1);
        assert!(preventives.iter().all(|p| de(e, p.appareil_id)));
        let grilles = crate::commands::vt_interne::lister_grilles_etablissement(&conn, e).unwrap();
        assert_eq!(grilles.len(), 1);
        assert!(grilles.iter().all(|g| de(e, g.appareil_id)));
        let documents = crate::commands::document::lister_documents_etablissement(&conn, e).unwrap();
        assert_eq!(documents.len(), 7, "tous les types de documents de l'établissement");
        assert!(documents.iter().all(|d| d.chemin_relatif.starts_with(&format!("docs/e{e}-"))));
        let a_former = crate::commands::formation::a_former(&conn, Some(e)).unwrap();
        assert_eq!(a_former.len(), 1, "seul le travailleur sans date de formation");
        assert!(a_former.iter().all(|f| de(e, f.travailleur_id) && de(e, f.appareil_id)));
        let evaluations = crate::commands::evaluation::dernieres_evaluations(&conn, Some(e)).unwrap();
        assert_eq!(evaluations.len(), 1);
        assert!(evaluations.iter().all(|r| de(e, r.travailleur_id)));
    }
    // Sans filtre (usages internes) : tout.
    assert_eq!(crate::commands::formation::a_former(&conn, None).unwrap().len(), 2);
    assert_eq!(crate::commands::evaluation::dernieres_evaluations(&conn, None).unwrap().len(), 2);
}

#[test]
fn historique_limite_a_l_etablissement_et_appareil_d_un_autre_vide() {
    let conn = base();
    for e in [1_i64, 2] {
        let h = crate::commands::historique::lire_historique(&conn, e, None).unwrap();
        assert_eq!(h.appareils.len(), 1);
        assert!(h.appareils.iter().all(|a| de(e, a.id)));
        assert!(!h.controles.is_empty() && h.controles.iter().all(|c| de(e, c.appareil_id)));
        assert!(!h.verifications.is_empty() && h.verifications.iter().all(|v| de(e, v.appareil_id)));
        assert!(h.grilles.len() == 1 && de(e, h.grilles[0].appareil_id));
        assert!(h.pannes.len() == 1 && de(e, h.pannes[0].appareil_id));
        assert!(h.preventives.len() == 1 && de(e, h.preventives[0].appareil_id));
        assert!(!h.documents.is_empty());
        assert!(h.documents.iter().all(|d| d.chemin_relatif.starts_with(&format!("docs/e{e}-"))));
    }
    let autre = crate::commands::historique::lire_historique(&conn, 1, Some(201)).unwrap();
    assert!(autre.appareils.is_empty() && autre.controles.is_empty() && autre.verifications.is_empty());
    assert!(autre.grilles.is_empty() && autre.pannes.is_empty() && autre.preventives.is_empty() && autre.documents.is_empty());
}

#[test]
fn delais_d_alerte_propres_a_chaque_etablissement() {
    let mut conn = base();
    let delai = |conn: &Connection, e: i64, item: &str| -> i64 {
        crate::commands::habilitation::delais_etablissement(conn, e)
            .unwrap()
            .into_iter()
            .find(|c| c.item_type == item)
            .unwrap()
            .delai_alerte_mois
    };
    assert_eq!(delai(&conn, 1, "visite_medicale"), 3);

    crate::commands::habilitation::enregistrer_delai(&mut conn, 1, "visite_medicale", 7, "default").unwrap();
    assert_eq!(delai(&conn, 1, "visite_medicale"), 7);
    assert_eq!(delai(&conn, 2, "visite_medicale"), 3, "l'autre établissement garde son délai");
    let perso = |conn: &Connection, t: i64| -> Option<i64> {
        conn.query_row("SELECT delai_alerte_visite_med FROM habilitation WHERE travailleur_id = ?1", [t], |r| r.get(0)).unwrap()
    };
    assert_eq!(perso(&conn, 101), Some(9), "« default » : délais personnalisés gardés");

    crate::commands::habilitation::enregistrer_delai(&mut conn, 1, "visite_medicale", 5, "all").unwrap();
    assert_eq!(perso(&conn, 101), None, "« all » : délais personnalisés de l'établissement effacés");
    assert_eq!(perso(&conn, 201), Some(9), "jamais ceux d'un autre établissement");
    assert_eq!(delai(&conn, 2, "visite_medicale"), 3);
}

#[test]
fn affectation_et_formation_entre_deux_etablissements_refusees() {
    let mut conn = base();
    assert!(crate::commands::travailleur_appareil::meme_etablissement(&conn, 101, 101).unwrap());
    assert!(!crate::commands::travailleur_appareil::meme_etablissement(&conn, 101, 201).unwrap());
    assert!(!crate::commands::travailleur_appareil::meme_etablissement(&conn, 999, 101).unwrap());

    let erreur = crate::commands::travailleur_appareil::affecter(&conn, 101, 201).unwrap_err();
    assert!(erreur.contains("deux établissements différents"));
    let erreur = crate::commands::formation::enregistrer_formations(&mut conn, &[101], 201, "2026-03-01", AUJ).unwrap_err();
    assert!(erreur.contains("autre établissement"));
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id = 101 AND appareil_id = 201"), 0);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id = 101 AND appareil_id = 201"), 0);
}

#[test]
fn suppression_efface_toutes_les_donnees_de_l_etablissement_et_seulement_elles() {
    let mut conn = base();
    // Chaque table de données : nombre de lignes de l'établissement 1 avant suppression du 2.
    let tables_e1 = [
        "SELECT COUNT(*) FROM travailleur WHERE etablissement_id = 1",
        "SELECT COUNT(*) FROM appareil WHERE etablissement_id = 1",
        "SELECT COUNT(*) FROM habilitation WHERE travailleur_id < 200",
        "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id < 200",
        "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id < 200",
        "SELECT COUNT(*) FROM evaluation WHERE travailleur_id < 200",
        "SELECT COUNT(*) FROM verification_technique WHERE appareil_id < 200",
        "SELECT COUNT(*) FROM controle_qualite WHERE appareil_id < 200",
        "SELECT COUNT(*) FROM panne WHERE appareil_id < 200",
        "SELECT COUNT(*) FROM maintenance_preventive WHERE appareil_id < 200",
        "SELECT COUNT(*) FROM vt_interne_grille WHERE verification_id < 200",
        "SELECT COUNT(*) FROM etablissement_delai_alerte WHERE etablissement_id = 1",
        "SELECT COUNT(*) FROM document WHERE chemin_relatif LIKE 'docs/e1-%'",
    ];
    let avant: Vec<i64> = tables_e1.iter().map(|s| compte(&conn, s)).collect();

    let mut fichiers = crate::commands::etablissement::supprimer_etablissement(&mut conn, 2, "Etab 2").unwrap();
    fichiers.sort();

    let mut attendus: Vec<String> = ["app", "cq", "kbis", "panne", "prev", "trav", "vt"].iter().map(|s| format!("docs/e2-{s}.pdf")).collect();
    attendus.sort();
    assert_eq!(fichiers, attendus, "tous les fichiers de l'établissement, à supprimer après validation");
    let apres: Vec<i64> = tables_e1.iter().map(|s| compte(&conn, s)).collect();
    assert_eq!(avant, apres, "rien de l'autre établissement n'est touché");
    for sql in [
        "SELECT COUNT(*) FROM etablissement WHERE id = 2",
        "SELECT COUNT(*) FROM travailleur WHERE id >= 200",
        "SELECT COUNT(*) FROM appareil WHERE id >= 200",
        "SELECT COUNT(*) FROM habilitation WHERE travailleur_id >= 200",
        "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id >= 200 OR appareil_id >= 200",
        "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id >= 200 OR appareil_id >= 200",
        "SELECT COUNT(*) FROM evaluation WHERE travailleur_id >= 200",
        "SELECT COUNT(*) FROM evaluation_item WHERE evaluation_id >= 200",
        "SELECT COUNT(*) FROM verification_technique WHERE appareil_id >= 200",
        "SELECT COUNT(*) FROM vt_interne_grille WHERE verification_id >= 200",
        "SELECT COUNT(*) FROM vt_interne_item WHERE verification_id >= 200",
        "SELECT COUNT(*) FROM controle_qualite WHERE appareil_id >= 200",
        "SELECT COUNT(*) FROM panne WHERE appareil_id >= 200",
        "SELECT COUNT(*) FROM maintenance_preventive WHERE appareil_id >= 200",
        "SELECT COUNT(*) FROM etablissement_delai_alerte WHERE etablissement_id = 2",
        "SELECT COUNT(*) FROM document WHERE chemin_relatif LIKE 'docs/e2-%'",
    ] {
        assert_eq!(compte(&conn, sql), 0, "orphelin : {sql}");
    }
    let orphelins: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
    assert_eq!(orphelins, 0);
    // Journal : identifiants seulement (aucun nom).
    assert_eq!(
        compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'SUPPRESSION' AND entite = 'etablissement' AND entite_id = 2"),
        1
    );
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'SUPPRESSION' AND entite = 'travailleur'"), 2);
}

#[test]
fn suppression_impossible_si_cles_etrangeres_inactives() {
    let mut conn = base();
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    let erreur = crate::commands::etablissement::supprimer_etablissement(&mut conn, 2, "Etab 2").unwrap_err();
    assert!(erreur.contains("intégrité"));
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur WHERE etablissement_id = 2"), 2);
}

fn identite(nom: &str) -> crate::commands::etablissement::IdentiteEtablissement {
    crate::commands::etablissement::IdentiteEtablissement {
        denomination: nom.to_string(),
        statut_juridique: None,
        siret: None,
        adresse: None,
        code_postal: None,
        ville: Some("Lyon".to_string()),
        telephone: None,
        email: None,
        site_internet: None,
        kbis_chemin: None,
    }
}

#[test]
fn renommer_vers_un_nom_pris_refuse_mais_homonymes_existants_restent_modifiables() {
    let mut conn = base();
    let err = crate::commands::etablissement::enregistrer_etablissement(&mut conn, 2, &identite(" etab 1 "), None).unwrap_err();
    assert!(err.contains("s'appelle déjà"), "{err}");
    // Deux homonymes (import, ou base d'avant le lot T) : chacun reste modifiable sous son nom.
    conn.execute("UPDATE etablissement SET denomination = 'Etab 1' WHERE id = 2", []).unwrap();
    crate::commands::etablissement::enregistrer_etablissement(&mut conn, 2, &identite("Etab 1"), None).unwrap();
    let ville: String = conn.query_row("SELECT ville FROM etablissement WHERE id = 2", [], |r| r.get(0)).unwrap();
    assert_eq!(ville, "Lyon");
}

#[test]
fn affectation_ancienne_entre_deux_etablissements_gardee_mais_jamais_a_former() {
    let conn = base();
    // Lien créé avant le lot T (aujourd'hui refusé) : travailleur de 2, appareil de 1.
    conn.execute("INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (201, 101)", []).unwrap();
    for e in [1_i64, 2] {
        let a_former = crate::commands::formation::a_former(&conn, Some(e)).unwrap();
        assert!(!a_former.iter().any(|x| x.travailleur_id == 201 && x.appareil_id == 101), "établissement {e}");
    }
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id = 201 AND appareil_id = 101"), 1);
}

#[test]
fn liens_anciens_entre_deux_etablissements_invisibles_et_sans_effet_sur_les_statuts() {
    let conn = base();
    // Travailleur 250 de l'établissement 2, seulement lié (avant le lot T) à l'appareil 101 de 1.
    conn.execute_batch(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (250, 2, 'Seul', 'Lien');
         INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (250, 101);
         INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (202, 101, '2025-03-03');",
    )
    .unwrap();
    // Rien à corriger pour l'utilisateur : le lien caché ne rend pas le statut partiel.
    assert!(crate::commands::formation::formations_ok(&conn, 250).unwrap());
    assert!(crate::commands::evaluation::evaluation_ok(&conn, 250).unwrap());
    assert!(crate::commands::travailleur_appareil::appareils_affectes(&conn, 250).unwrap().is_empty());
    assert_eq!(crate::commands::travailleur_appareil::appareils_affectes(&conn, 201).unwrap(), vec![201]);
    // Fiche appareil 101 : seulement les travailleurs de l'établissement 1.
    let affectations = crate::commands::formation::affectations_appareil(&conn, 101).unwrap();
    assert!(!affectations.is_empty());
    assert!(affectations.iter().all(|a| de(1, a.travailleur_id)), "{affectations:?}");
    // Fiche travailleur 202 : la formation à l'appareil 101 (autre établissement) n'apparaît pas.
    let formations = crate::commands::formation::lister_pour_travailleur(&conn, 202).unwrap();
    assert!(formations.iter().all(|f| de(2, f.appareil_id)), "{formations:?}");
    assert_eq!(formations.len(), 1);
    // Les liens restent en base (décision du 08/12/2026).
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id = 250"), 1);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id = 202"), 2);
}

#[test]
fn premier_etablissement_cree_seulement_sur_une_base_vide() {
    let conn = base();
    conn.execute("DELETE FROM etablissement WHERE id = 1", []).unwrap();
    assert_eq!(crate::db::creer_premier_etablissement(&conn).unwrap(), 0);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM etablissement WHERE id = 1"), 0);
    conn.execute("DELETE FROM etablissement", []).unwrap();
    assert_eq!(crate::db::creer_premier_etablissement(&conn).unwrap(), 1);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM etablissement WHERE id = 1"), 1);
}
