//! Tests de l'import des travailleurs depuis Excel (lot V). Fichiers synthétiques construits ici
//! (jamais un vrai fichier) ; noms, n° de sécurité sociale et numéros fictifs.

use super::*;
use crate::commands::xlsx_ecriture::{ecrire_classeur, CelluleXlsx as X, FeuilleXlsx};
use std::io::Write;

const AUJ: (i32, u32, u32) = (2026, 12, 8);

fn auj() -> NaiveDate {
    NaiveDate::from_ymd_opt(AUJ.0, AUJ.1, AUJ.2).unwrap()
}

/// N° de sécurité sociale fictif valide (clé calculée) à partir de ses 13 premiers chiffres.
fn nss(corps: &str) -> String {
    let n: u64 = corps.parse().unwrap();
    format!("{corps}{:02}", 97 - n % 97)
}

/// Série Excel (système 1900) d'un jour.
fn serie(a: i32, m: u32, j: u32) -> f64 {
    (NaiveDate::from_ymd_opt(a, m, j).unwrap() - NaiveDate::from_ymd_opt(1899, 12, 30).unwrap()).num_days() as f64
}

fn t(s: &str) -> X {
    X::Texte(s.to_string(), 0)
}

fn p(s: &str) -> X {
    X::Partage(s.to_string())
}

fn date(a: i32, m: u32, j: u32) -> X {
    X::Nombre(serie(a, m, j), STYLE_DATE)
}

fn nombre(n: f64) -> X {
    X::Nombre(n, 0)
}

/// Lignes 1 et 2 du modèle (textes partagés, comme Excel).
fn en_tete_modele() -> Vec<(u32, Vec<(u32, X)>)> {
    let groupes = GROUPES.iter().map(|(g, _, _, de, _)| (de - 1, p(g))).collect();
    let en_tetes = EN_TETES.iter().enumerate().map(|(i, e)| (i as u32, p(e))).collect();
    vec![(1, groupes), (2, en_tetes)]
}

fn feuille(nom: &str, lignes: Vec<(u32, Vec<(u32, X)>)>) -> FeuilleXlsx {
    FeuilleXlsx { nom: nom.to_string(), lignes, ..Default::default() }
}

/// Classeur au modèle avec ces lignes de données (n° de ligne Excel, cellules).
fn classeur(donnees: Vec<(u32, Vec<(u32, X)>)>) -> Vec<u8> {
    let mut lignes = en_tete_modele();
    lignes.extend(donnees);
    ecrire_classeur(&[feuille("Travailleurs ICV", lignes)]).unwrap()
}

/// Ligne complète et valide : Dupont Marie, née le 15/03/1985.
fn ligne_complete(numero: u32) -> (u32, Vec<(u32, X)>) {
    (
        numero,
        vec![
            (0, p("Dupont")),
            (1, p("Marie")),
            (2, p("Infirmière")),
            (3, date(1985, 3, 15)),
            (4, nombre(nss("2850375123456").parse::<f64>().unwrap())),
            (5, p("Bloc")),
            (6, p("OUI")),
            (7, date(2019, 1, 10)),
            (8, nombre(7.0)),
            (9, date(2026, 1, 10)),
            (10, date(2024, 5, 2)),
            (11, p("OUI")),
            (12, p("05/06/2023")),
            (13, nombre(3.0)),
            (14, date(2026, 6, 5)),
            (16, p("OUI")),
            (17, date(2025, 9, 1)),
            (18, nombre(1.0)),
            (19, date(2026, 9, 1)),
            (21, p("NON")),
            (22, nombre(123456.0)),
            (23, p("A")),
            (24, p("OUI")),
            (25, nombre(987654321.0)),
        ],
    )
}

fn lire(octets: &[u8]) -> Vec<LigneBrute> {
    lire_classeur(octets).unwrap()
}

fn base() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../schema.sql")).unwrap();
    conn.execute_batch("INSERT INTO etablissement (id, denomination) VALUES (1, 'Actif'), (2, 'Autre');").unwrap();
    conn
}

fn analyse(conn: &rusqlite::Connection, octets: &[u8]) -> Analyse {
    analyser(conn, 1, &lire(octets), auj()).unwrap()
}

fn statut(a: &Analyse, ligne: u32) -> &LigneApercu {
    a.lignes.iter().find(|l| l.ligne == ligne).unwrap()
}

fn compte(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

// ── Modèle ──────────────────────────────────────────────────────────────────

#[test]
fn modele_vide_accepte_par_l_import_et_sans_donnee() {
    let modele = modele_xlsx().unwrap();
    assert_eq!(lire_classeur(&modele).unwrap_err(), MSG_VIDE);
    // Lignes 1 et 2 seulement : relues par calamine, rien d'autre.
    let mut c: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(modele)).unwrap();
    let nom = c.sheet_names()[0].clone();
    let mut r = c.worksheet_cells_reader(&nom).unwrap();
    let mut lignes = HashSet::new();
    let mut textes = Vec::new();
    while let Some(cell) = r.next_cell().unwrap() {
        lignes.insert(cell.get_position().0);
        if let DataRef::String(s) = cell.get_value() {
            textes.push(s.clone());
        }
    }
    assert_eq!(lignes, HashSet::from([0, 1]));
    assert_eq!(textes.len(), GROUPES.len() + NB_COLONNES);
    assert!(textes.contains(&"Numéro LANDAUER".to_string()));
}

#[test]
fn en_tetes_normalises_acceptes() {
    let mut lignes = en_tete_modele();
    lignes[1].1[0] = (0, p("  nom. "));
    lignes[1].1[3] = (3, p("DATE DE\nNAISSANCE"));
    lignes[1].1[4] = (4, p("n°  SECU"));
    lignes[1].1[5] = (5, p("Secteur d\u{2019}activité"));
    lignes[1].1[22] = (22, p("N° carte suivi med."));
    lignes[1].1[25] = (25, p("numero landauer"));
    lignes[0].1[1] = (7, p("Formation RP Patients"));
    lignes.push(ligne_complete(3));
    let octets = ecrire_classeur(&[feuille("F", lignes)]).unwrap();
    assert_eq!(lire(&octets).len(), 1);
}

#[test]
fn en_tete_inattendu_refuse_avec_la_colonne() {
    let mut lignes = en_tete_modele();
    lignes[1].1[4] = (4, p("Numéro INSEE"));
    lignes.push(ligne_complete(3));
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("ligne 2, colonne E"), "{e}");
    assert!(e.contains("Numéro INSEE") && e.contains("N° sécu"), "{e}");
    assert!(!e.contains("Dupont") && !e.contains("28503"), "{e}");
}

#[test]
fn en_tete_manquant_ou_colonne_en_trop_refuses() {
    let mut lignes = en_tete_modele();
    lignes[1].1.remove(25);
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("colonne Z") && e.contains("manquant"), "{e}");

    let mut lignes = en_tete_modele();
    lignes[1].1.push((26, p("Commentaire")));
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("colonne AA") && e.contains("Commentaire"), "{e}");
}

#[test]
fn groupes_inverses_ou_absents_refuses() {
    // Formations patients / travailleurs inversées : mêmes en-têtes, mais pas le même sens.
    let mut lignes = en_tete_modele();
    lignes[0].1[1] = (7, p("FORMATION RP TRAVAILLEURS"));
    lignes[0].1[2] = (12, p("FORMATION RP PATIENT"));
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("ligne 1, colonne H"), "{e}");

    let mut lignes = en_tete_modele();
    lignes[0].1.remove(4);
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("DOSIMETRIE") && e.contains("absent"), "{e}");

    // Valeur numérique en en-tête : jamais citée.
    let mut lignes = en_tete_modele();
    lignes[0].1.push((30, nombre(42.0)));
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("colonne AE") && !e.contains("42"), "{e}");
}

#[test]
fn autres_feuilles_ignorees_seule_la_premiere_compte() {
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let modele = feuille("Travailleurs", lignes);
    let autre = feuille("Notes", vec![(1, vec![(0, p("n'importe quoi"))])]);
    assert_eq!(lire(&ecrire_classeur(&[modele.clone(), autre.clone()]).unwrap()).len(), 1);
    assert!(lire_classeur(&ecrire_classeur(&[autre, modele]).unwrap()).unwrap_err().starts_with(MODELE));
}

// ── Correspondance des colonnes ─────────────────────────────────────────────

#[test]
fn ligne_complete_correspondance_de_chaque_colonne() {
    let conn = base();
    let a = analyse(&conn, &classeur(vec![ligne_complete(3)]));
    assert_eq!(a.a_importer.len(), 1, "{:?}", a.lignes);
    let (n, tr) = &a.a_importer[0];
    assert_eq!(*n, 3);
    assert_eq!(
        *tr,
        TravailleurImporte {
            nom: "Dupont".into(),
            prenom: "Marie".into(),
            fonction: Some("Infirmier".into()),
            date_naissance: Some("1985-03-15".into()),
            nss: Some(nss("2850375123456")),
            categorie: Some("A".into()),
            carte_suivi: Some("123456".into()),
            landauer: Some("987654321".into()),
            // « MISE A JOUR FAITE LE » plus récente : elle remplace la date antérieure.
            formation_patients: Some("2024-05-02".into()),
            // Sans mise à jour : la date antérieure (texte JJ/MM/AAAA).
            formation_travailleurs: Some("2023-06-05".into()),
            visite_medicale: Some("2025-09-01".into()),
        }
    );
    let l = statut(&a, 3);
    assert_eq!((l.nom.as_str(), l.prenom.as_str(), l.statut.as_str()), ("Dupont", "Marie", STATUT_A_IMPORTER));
    assert!(l.erreurs.is_empty() && l.avertissements.is_empty(), "{l:?}");
}

#[test]
fn nombres_convertis_en_texte_sans_virgule_ni_exposant() {
    let conn = base();
    let a = analyse(
        &conn,
        &classeur(vec![(3, vec![(0, p("A")), (1, p("B")), (4, nombre(nss("1850375123456").parse().unwrap())), (22, nombre(1e14)), (25, X::Nombre(12.0, 3))])]),
    );
    let (_, tr) = &a.a_importer[0];
    assert_eq!(tr.nss.as_deref(), Some(nss("1850375123456").as_str()));
    assert_eq!(tr.carte_suivi.as_deref(), Some("100000000000000"));
    assert_eq!(tr.landauer.as_deref(), Some("12"));

    // N° de sécu en texte avec espaces : normalisé.
    let a = analyse(&conn, &classeur(vec![(3, vec![(0, p("A")), (1, p("B")), (4, p("1 85 03 75 123 456 ")), (22, nombre(12.5))])]));
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_ERREUR);
    let colonnes: Vec<&str> = l.erreurs.iter().map(|m| m.colonne.as_str()).collect();
    assert_eq!(colonnes, vec!["N° sécu", "N° Carte Suivi Méd"], "{l:?}");
}

#[test]
fn dates_excel_series_et_textes() {
    assert_eq!(lire_date(&Valeur::Entier(serie(2024, 2, 29) as i64)).unwrap(), NaiveDate::from_ymd_opt(2024, 2, 29));
    assert_eq!(lire_date(&Valeur::Decimal(serie(2024, 2, 29) + 0.75)).unwrap(), NaiveDate::from_ymd_opt(2024, 2, 29));
    assert_eq!(lire_date(&Valeur::Texte("5/6/2023".into())).unwrap(), NaiveDate::from_ymd_opt(2023, 6, 5));
    assert_eq!(lire_date(&Valeur::Texte("05.06.2023".into())).unwrap(), NaiveDate::from_ymd_opt(2023, 6, 5));
    assert_eq!(lire_date(&Valeur::Texte("2023-06-05".into())).unwrap(), NaiveDate::from_ymd_opt(2023, 6, 5));
    assert_eq!(date_de_serie(1.0, true), NaiveDate::from_ymd_opt(1904, 1, 2));
    for faux in ["31/02/2020", "2023/06/05", "05/06/23", "le 5 juin", "05/06/2023 extra", "1/1/1/2020"] {
        assert!(lire_date(&Valeur::Texte(faux.into())).is_err(), "{faux}");
    }
    assert!(lire_date(&Valeur::Texte("01/01/1850".into())).unwrap_err().contains("année non plausible"));
    assert!(lire_date(&Valeur::Entier(10)).is_err(), "avant le 01/03/1900 : hors bornes");
    assert!(lire_date(&Valeur::Entier(9_999_999)).is_err());
    assert!(lire_date(&Valeur::Decimal(f64::NAN)).is_err());
    assert!(lire_date(&Valeur::DateInvalide).is_err());
    assert!(lire_date(&Valeur::Booleen).is_err());
}

#[test]
fn dates_hors_bornes_de_la_fiche_refusees() {
    let conn = base();
    let ligne = |n: u32, naissance: X, formation: X| (n, vec![(0, p("Nom")), (1, p(&format!("P{n}"))), (3, naissance), (7, formation)]);
    let a = analyse(
        &conn,
        &classeur(vec![
            ligne(3, date(2020, 1, 1), X::Texte(String::new(), 0)),
            ligne(4, date(1900, 6, 1), X::Texte(String::new(), 0)),
            ligne(5, p("01/01/2027"), X::Texte(String::new(), 0)),
            ligne(6, date(1980, 1, 1), date(2026, 12, 9)),
            ligne(7, date(1980, 1, 1), date(2026, 12, 8)),
        ]),
    );
    assert!(statut(&a, 3).erreurs[0].message.contains("moins de 14 ans"));
    assert!(statut(&a, 4).erreurs[0].message.contains("plus de 100 ans"));
    assert!(statut(&a, 5).erreurs[0].message.contains("futur"));
    let l6 = statut(&a, 6);
    assert_eq!(l6.erreurs[0].colonne, "DATE FORMATION (antérieure) (formation RP patients)");
    assert!(l6.erreurs[0].message.contains("futur"));
    assert_eq!(statut(&a, 7).statut, STATUT_A_IMPORTER, "date du jour acceptée");
}

#[test]
fn mise_a_jour_illisible_signalee_meme_si_l_anterieure_est_bonne() {
    let conn = base();
    let a = analyse(&conn, &classeur(vec![(3, vec![(0, p("N")), (1, p("P")), (17, date(2024, 1, 1)), (20, p("bientôt"))])]));
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_ERREUR);
    assert_eq!(l.erreurs[0].colonne, "MISE A JOUR FAITE LE (suivi médical)");
}

#[test]
fn fonction_et_categorie_reconnues_ou_laissees_vides_avec_avertissement() {
    assert_eq!(fonction_reconnue(" cardiologue  LIBÉRAL "), Some("Cardiologue_liberal"));
    assert_eq!(fonction_reconnue("Cardiologue_liberal"), Some("Cardiologue_liberal"));
    assert_eq!(fonction_reconnue("merm"), Some("MERM"));
    assert_eq!(fonction_reconnue("INFIRMIER"), Some("Infirmier"));
    assert_eq!(fonction_reconnue("Manipulateur radio"), None);
    assert_eq!(categorie_reconnue("b"), Some("B"));
    assert_eq!(categorie_reconnue("Cat. A"), Some("A"));
    assert_eq!(categorie_reconnue("Catégorie B"), Some("B"));
    assert_eq!(categorie_reconnue("C"), None);
    assert_eq!(categorie_reconnue("non classé"), None);

    let conn = base();
    let a = analyse(&conn, &classeur(vec![(3, vec![(0, p("N")), (1, p("P")), (2, p("Secrétaire")), (23, p("NC"))])]));
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_A_IMPORTER);
    assert_eq!(l.avertissements.len(), 2);
    assert_eq!((l.avertissements[0].colonne.as_str(), l.avertissements[1].colonne.as_str()), ("FONCTION", "Catégorie"));
    let (_, tr) = &a.a_importer[0];
    assert_eq!((tr.fonction.as_deref(), tr.categorie.as_deref()), (None, None));
}

#[test]
fn colonnes_ignorees_jamais_lues() {
    // Secteur, Habilitation, échéances, « à faire avant le », VALIDE et APVL : n'importe quelle
    // valeur (même une erreur Excel) ne change rien.
    let conn = base();
    let ignorees = [5u32, 6, 8, 9, 11, 13, 14, 16, 18, 19, 21, 24];
    let mut cellules: Vec<(u32, X)> = vec![(0, p("N")), (1, p("P"))];
    for c in ignorees {
        cellules.push((c, X::Brute("e", "#N/A".into())));
    }
    let a = analyse(&conn, &classeur(vec![(3, cellules)]));
    assert_eq!(statut(&a, 3).statut, STATUT_A_IMPORTER, "{:?}", a.lignes);
}

#[test]
fn lignes_vides_ou_sans_colonne_importee_ignorees() {
    let lignes = lire(&classeur(vec![
        (3, vec![(0, p("Un")), (1, p("A"))]),
        (4, vec![(0, p("   "))]),
        // Formules recopiées dans les colonnes ignorées seulement.
        (5, vec![(11, p("NON")), (16, p("NON")), (21, p("NON"))]),
        (9, vec![(0, p("Deux")), (1, p("B"))]),
    ]));
    assert_eq!(lignes.iter().map(|l| l.numero).collect::<Vec<_>>(), vec![3, 9]);
}

#[test]
fn erreurs_sans_aucune_valeur_du_fichier() {
    let conn = base();
    let secret = "ZQXJ";
    let a = analyse(
        &conn,
        &classeur(vec![(
            3,
            vec![
                (0, p(&format!("{secret}\tnom"))),
                (2, X::Brute("b", "1".into())),
                (3, p(&format!("{secret}/01/1980"))),
                (4, p(&format!("1{secret}"))),
                (7, p(&format!("{secret}-1"))),
                (10, X::Brute("e", "#REF!".into())),
                (12, nombre(-5.0)),
                (17, p("99/99/9999")),
                (22, p(&format!("{secret}{}", "9".repeat(60)))),
                (23, X::Brute("b", "0".into())),
                (25, p(&format!("{secret}{}", "8".repeat(60)))),
            ],
        )]),
    );
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_ERREUR);
    assert!(l.erreurs.len() >= 10, "{l:?}");
    for m in l.erreurs.iter().chain(&l.avertissements) {
        assert!(!m.message.contains(secret) && !m.colonne.contains(secret), "{m:?}");
        assert!(!m.message.contains("9999") && !m.message.contains("8888"), "{m:?}");
    }
    // Le nom affiché dans l'aperçu (écran seulement) est débarrassé des tabulations.
    assert!(!l.nom.contains('\t'));
}

#[test]
fn nom_et_prenom_obligatoires_et_bornes() {
    let conn = base();
    let long = "x".repeat(NOM_MAX + 1);
    let a = analyse(
        &conn,
        &classeur(vec![(3, vec![(0, p("Seul"))]), (4, vec![(1, p("Prénom"))]), (5, vec![(0, p(&long)), (1, p("P"))])]),
    );
    assert_eq!(statut(&a, 3).erreurs[0].message, "le prénom est obligatoire.");
    assert_eq!(statut(&a, 4).erreurs[0].message, "le nom est obligatoire.");
    assert!(statut(&a, 5).erreurs[0].message.contains("100 caractères"));
    assert!(statut(&a, 5).nom.ends_with('…'));
}

// ── Doublons ────────────────────────────────────────────────────────────────

#[test]
fn doublons_dans_la_base_et_dans_le_fichier() {
    let conn = base();
    conn.execute(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance, numero_securite_sociale) VALUES (10, 1, 'Martin', 'Léa', '1990-04-02', ?1)",
        [nss("2900475000001")],
    )
    .unwrap();
    // Ancienne saisie JJ/MM/AAAA et n° de sécu avec espaces.
    conn.execute(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance, numero_securite_sociale) VALUES (11, 1, 'Le Goff', 'Éric', '05/06/1975', ?1)",
        [format!("1 75 06 {}", &nss("1750629000002")[5..])],
    )
    .unwrap();
    let a = analyse(
        &conn,
        &classeur(vec![
            // Même n° de sécu, autre nom.
            (3, vec![(0, p("Autre")), (1, p("Nom")), (4, p(&nss("2900475000001")))]),
            // Même identité (casse, accents, espaces ignorés), sans n° de sécu.
            (4, vec![(0, p("MARTIN")), (1, p("lea")), (3, p("02/04/1990"))]),
            (5, vec![(0, p("legoff")), (1, p("ERIC ")), (3, date(1975, 6, 5))]),
            (6, vec![(0, p("Le Goff")), (1, p("Eric")), (4, p(&nss("1750629000002")))]),
            // Même nom et prénom mais autre date : importé.
            (7, vec![(0, p("Martin")), (1, p("Léa")), (3, p("03/04/1990"))]),
            // Doublons dans le fichier.
            (8, vec![(0, p("Neuf")), (1, p("A")), (4, p(&nss("1800175000003")))]),
            (9, vec![(0, p("Neuf bis")), (1, p("B")), (4, p(&nss("1800175000003")))]),
            (10, vec![(0, p("Durand")), (1, p("Zoé")), (3, p("01/01/1980"))]),
            (11, vec![(0, p("DURAND")), (1, p("Zoe")), (3, date(1980, 1, 1))]),
        ]),
    );
    for l in [3, 4, 5, 6] {
        assert_eq!(statut(&a, l).statut, STATUT_DEJA_PRESENT, "ligne {l}");
        assert!(statut(&a, l).doublon.as_ref().unwrap().starts_with("Déjà présent"), "ligne {l}");
    }
    assert!(statut(&a, 3).doublon.as_ref().unwrap().contains("n° de sécurité sociale"));
    assert!(statut(&a, 4).doublon.as_ref().unwrap().contains("nom, prénom et date de naissance"));
    assert_eq!(statut(&a, 9).doublon.as_deref(), Some("En double dans le fichier (même n° de sécurité sociale que la ligne 8) : ignorée."));
    assert!(statut(&a, 11).doublon.as_ref().unwrap().contains("que la ligne 10"));
    let importes: Vec<u32> = a.a_importer.iter().map(|(n, _)| *n).collect();
    assert_eq!(importes, vec![7, 8, 10]);
}

/// Revue de code (correctness) : deux homonymes sans date de naissance, ou avec des n° de sécu
/// différents, sont deux personnes ; un n° de sécu d'un seul côté ne les distingue pas.
#[test]
fn homonymes_sans_date_ou_avec_nss_differents_importes() {
    let conn = base();
    conn.execute_batch(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (10, 1, 'Martin', 'Marie');
         INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance) VALUES (11, 1, 'Petit', 'Jean', '1980-01-01');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance, numero_securite_sociale) VALUES (12, 1, 'Roux', 'Anne', '1970-07-07', ?1)",
        [nss("2700775000004")],
    )
    .unwrap();
    let a = analyse(
        &conn,
        &classeur(vec![
            // Homonyme sans date, en base et dans le fichier : importé (une fois chacun).
            (3, vec![(0, p("Martin")), (1, p("Marie")), (4, p(&nss("2850375000005")))]),
            (4, vec![(0, p("MARTIN")), (1, p("marie")), (4, p(&nss("2860375000006")))]),
            // Même identité qu'en base, n° de sécu seulement dans le fichier : doublon.
            (5, vec![(0, p("Petit")), (1, p("Jean")), (3, p("01/01/1980")), (4, p(&nss("1800175000007")))]),
            // Même identité qu'en base, n° de sécu différents des deux côtés : deux personnes.
            (6, vec![(0, p("Roux")), (1, p("Anne")), (3, p("07/07/1970")), (4, p(&nss("2700775000008")))]),
            // Même identité qu'en base, sans n° de sécu dans le fichier : doublon.
            (7, vec![(0, p("Roux")), (1, p("Anne")), (3, p("07/07/1970"))]),
            // Dans le fichier : même identité, n° de sécu différents → deux personnes ; puis sans n° → doublon.
            (8, vec![(0, p("Blanc")), (1, p("Luc")), (3, p("02/02/1982")), (4, p(&nss("1820275000009")))]),
            (9, vec![(0, p("Blanc")), (1, p("Luc")), (3, p("02/02/1982")), (4, p(&nss("1820275000010")))]),
            (10, vec![(0, p("Blanc")), (1, p("Luc")), (3, p("02/02/1982"))]),
        ]),
    );
    let importes: Vec<u32> = a.a_importer.iter().map(|(n, _)| *n).collect();
    assert_eq!(importes, vec![3, 4, 6, 8, 9], "{:?}", a.lignes);
    for l in [5, 7] {
        assert!(statut(&a, l).doublon.as_ref().unwrap().starts_with("Déjà présent"), "ligne {l}");
    }
    assert!(statut(&a, 10).doublon.as_ref().unwrap().contains("que la ligne 8"));
}

/// Revue de code (correctness) : une « MISE A JOUR FAITE LE » plus ancienne que la date
/// antérieure ne fait pas reculer l'échéance : la plus récente des deux est gardée.
#[test]
fn date_la_plus_recente_des_deux_gardee() {
    let conn = base();
    let a = analyse(
        &conn,
        &classeur(vec![(
            3,
            vec![
                (0, p("N")),
                (1, p("P")),
                (7, date(2025, 1, 10)),
                (10, date(2021, 5, 1)),
                (12, date(2020, 3, 3)),
                (15, date(2024, 4, 4)),
                (20, p("01/02/2025")),
            ],
        )]),
    );
    let (_, tr) = &a.a_importer[0];
    assert_eq!(tr.formation_patients.as_deref(), Some("2025-01-10"));
    assert_eq!(tr.formation_travailleurs.as_deref(), Some("2024-04-04"));
    assert_eq!(tr.visite_medicale.as_deref(), Some("2025-02-01"), "mise à jour seule");
}

/// Classeur au calendrier 1904 (anciens Excel pour Mac) : `<workbookPr date1904="1"/>`.
fn en_1904(octets: &[u8]) -> Vec<u8> {
    let mut sortie = Vec::new();
    {
        let mut src = zip::ZipArchive::new(Cursor::new(octets)).unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(&mut sortie));
        let o = zip::write::SimpleFileOptions::default();
        for i in 0..src.len() {
            let mut f = src.by_index(i).unwrap();
            let nom = f.name().unwrap().to_string();
            let mut contenu = String::new();
            std::io::Read::read_to_string(&mut f, &mut contenu).unwrap();
            if nom == "xl/workbook.xml" {
                contenu = contenu.replacen("<sheets>", "<workbookPr date1904=\"1\"/><sheets>", 1);
            }
            z.start_file(nom, o).unwrap();
            z.write_all(contenu.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }
    sortie
}

/// Revue de code (correctness) : dans un classeur au calendrier 1904, un nombre d'une colonne de
/// dates (format de date retiré) est lu avec ce calendrier, comme une cellule au format date.
#[test]
fn calendrier_1904_respecte_pour_les_nombres_et_les_dates() {
    let base_1904 = NaiveDate::from_ymd_opt(1904, 1, 1).unwrap();
    let serie_1904 = |a, m, j| (NaiveDate::from_ymd_opt(a, m, j).unwrap() - base_1904).num_days() as f64;
    let octets = en_1904(&classeur(vec![(
        3,
        vec![
            (0, p("N")),
            (1, p("P")),
            (3, nombre(serie_1904(1985, 3, 15))),
            (7, X::Nombre(serie_1904(2024, 6, 20), STYLE_DATE)),
            (12, nombre(serie_1904(2023, 2, 1) + 0.5)),
            // Colonne qui n'est pas une date : le nombre reste un numéro.
            (22, nombre(44000.0)),
        ],
    )]));
    let conn = base();
    let a = analyse(&conn, &octets);
    let (_, tr) = &a.a_importer[0];
    assert_eq!(tr.date_naissance.as_deref(), Some("1985-03-15"));
    assert_eq!(tr.formation_patients.as_deref(), Some("2024-06-20"));
    assert_eq!(tr.formation_travailleurs.as_deref(), Some("2023-02-01"));
    assert_eq!(tr.carte_suivi.as_deref(), Some("44000"));

    // Même nombre dans un classeur au calendrier 1900 : quatre ans et un jour plus tard.
    let a = analyse(&conn, &classeur(vec![(3, vec![(0, p("N")), (1, p("P")), (7, nombre(serie(2024, 6, 20)))])]));
    assert_eq!(a.a_importer[0].1.formation_patients.as_deref(), Some("2024-06-20"));
    assert_eq!(date_numerique(Valeur::Entier(44000), true), Valeur::Date(base_1904 + chrono::Duration::days(44000)));
    assert_eq!(date_numerique(Valeur::Entier(0), true), Valeur::Entier(0), "hors des jours représentables : inchangé");
}

#[test]
fn travailleurs_d_un_autre_etablissement_jamais_rapproches_ni_modifies() {
    let mut conn = base();
    conn.execute(
        "INSERT INTO travailleur (id, etablissement_id, nom, prenom, date_naissance, numero_securite_sociale) VALUES (20, 2, 'Dupont', 'Marie', '1985-03-15', ?1)",
        [nss("2850375123456")],
    )
    .unwrap();
    let avant: String = conn.query_row("SELECT nom || prenom || updated_at FROM travailleur WHERE id = 20", [], |r| r.get(0)).unwrap();
    let octets = classeur(vec![ligne_complete(3)]);
    let (apercu, attente) = analyser_classeur(&conn, 1, lire(&octets), auj()).unwrap();
    assert_eq!(apercu.a_importer, 1);
    assert_eq!(appliquer(&mut conn, &attente, 1, 1).unwrap(), 1);
    let apres: String = conn.query_row("SELECT nom || prenom || updated_at FROM travailleur WHERE id = 20", [], |r| r.get(0)).unwrap();
    assert_eq!(avant, apres);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur WHERE etablissement_id = 2"), 1);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM habilitation WHERE travailleur_id = 20"), 0);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur WHERE etablissement_id = 1"), 1);
}

// ── Écriture ────────────────────────────────────────────────────────────────

#[test]
fn appliquer_ecrit_fiches_et_habilitations_en_une_fois() {
    let mut conn = base();
    let octets = classeur(vec![
        ligne_complete(3),
        (4, vec![(0, p("Sans")), (1, p("Dates"))]),
        (5, vec![(0, p("Seule")), (1, p("Formation")), (12, date(2024, 2, 1))]),
        (6, vec![(0, p("Erreur"))]),
    ]);
    let (apercu, attente) = analyser_classeur(&conn, 1, lire(&octets), auj()).unwrap();
    assert_eq!((apercu.a_importer, apercu.deja_presents, apercu.erreurs), (3, 0, 1));
    assert_eq!(apercu.etablissement_id, 1);
    assert_eq!(appliquer(&mut conn, &attente, 1, 3).unwrap(), 3);

    let (nom, fonction, naissance, nss_base, cat, carte, landauer, etab): (String, String, String, String, String, String, String, i64) = conn
        .query_row(
            "SELECT nom, fonction, date_naissance, numero_securite_sociale, categorie_reglementaire, numero_suivi_medical, numero_porteur_dosimetrie_passive, etablissement_id FROM travailleur WHERE nom = 'Dupont'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .unwrap();
    assert_eq!(
        (nom.as_str(), fonction.as_str(), naissance.as_str(), cat.as_str(), carte.as_str(), landauer.as_str(), etab),
        ("Dupont", "Infirmier", "1985-03-15", "A", "123456", "987654321", 1)
    );
    assert_eq!(nss_base, nss("2850375123456"));
    type LigneHabilitation = (Option<String>, Option<String>, Option<String>, Option<i64>, Option<String>, Option<i64>, Option<String>);
    let hab: LigneHabilitation = conn
        .query_row(
            "SELECT formation_rp_patients_date, formation_rp_travailleurs_date, visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption, delai_alerte_visite_med, dosimetrie_passive_date FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = 'Dupont'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .unwrap();
    assert_eq!(
        hab,
        (Some("2024-05-02".into()), Some("2023-06-05".into()), Some("2025-09-01".into()), Some(12), None, None, None)
    );
    // Sans date : aucune habilitation ; formation seule : pas de durée de visite.
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = 'Sans'"), 0);
    assert_eq!(
        compte(&conn, "SELECT COUNT(*) FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = 'Seule' AND visite_medicale_duree_mois IS NULL AND formation_rp_travailleurs_date = '2024-02-01'"),
        1
    );
    // Journal : identifiants seulement.
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'CREATION' AND entite = 'travailleur'"), 3);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE operation = 'CREATION' AND entite = 'travailleur' AND champ_nir = 1"), 1);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces WHERE entite = 'habilitation'"), 2);
}

#[test]
fn appliquer_refuse_un_autre_etablissement_ou_une_base_changee_sans_rien_ecrire() {
    let mut conn = base();
    let octets = classeur(vec![ligne_complete(3), (4, vec![(0, p("Autre")), (1, p("Personne")), (3, p("01/01/1980"))])]);
    let (_, attente) = analyser_classeur(&conn, 1, lire(&octets), auj()).unwrap();
    assert_eq!(appliquer(&mut conn, &attente, 2, 2).unwrap_err(), MSG_ETAB_CHANGE);
    assert_eq!(appliquer(&mut conn, &attente, 1, 5).unwrap_err(), MSG_DONNEES_CHANGEES);
    // Un travailleur ajouté entre l'aperçu et la confirmation devient un doublon : refus.
    conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'autre', 'PERSONNE')", []).unwrap();
    conn.execute("UPDATE travailleur SET date_naissance = '1980-01-01'", []).unwrap();
    assert_eq!(appliquer(&mut conn, &attente, 1, 2).unwrap_err(), MSG_DONNEES_CHANGEES);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur"), 1);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM habilitation"), 0);
    // Établissement supprimé entre-temps.
    conn.execute("DELETE FROM travailleur", []).unwrap();
    conn.execute("DELETE FROM etablissement WHERE id = 1", []).unwrap();
    assert_eq!(appliquer(&mut conn, &attente, 1, 2).unwrap_err(), MSG_ETAB_ABSENT);
}

#[test]
fn appliquer_annule_tout_si_une_ecriture_echoue() {
    let mut conn = base();
    let octets = classeur(vec![ligne_complete(3), (4, vec![(0, p("Deux")), (1, p("B")), (17, date(2024, 1, 1))])]);
    let (_, attente) = analyser_classeur(&conn, 1, lire(&octets), auj()).unwrap();
    // L'habilitation du second travailleur échoue : rien n'est gardé.
    conn.execute_batch(
        "CREATE TRIGGER echec BEFORE INSERT ON habilitation WHEN NEW.visite_medicale_date = '2024-01-01' BEGIN SELECT RAISE(ABORT, 'x'); END;",
    )
    .unwrap();
    assert!(appliquer(&mut conn, &attente, 1, 2).is_err());
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM travailleur"), 0);
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM journal_acces"), 0);
}

// ── Bornes et fichiers malformés ────────────────────────────────────────────

#[test]
fn trop_de_lignes_refuse() {
    let lignes: Vec<_> = (0..=LIGNES_MAX as u32).map(|i| (3 + i, vec![(0, p("N")), (1, p(&format!("P{i}")))])).collect();
    assert_eq!(lire_classeur(&classeur(lignes)).unwrap_err(), MSG_LIGNES);
    let lignes: Vec<_> = (0..LIGNES_MAX as u32).map(|i| (3 + i, vec![(0, p("N")), (1, p(&format!("P{i}")))])).collect();
    assert_eq!(lire(&classeur(lignes)).len(), LIGNES_MAX);
}

#[test]
fn cellule_trop_longue_erreur_de_la_ligne() {
    let conn = base();
    let a = analyse(&conn, &classeur(vec![(3, vec![(0, p("N")), (1, p("P")), (2, t(&"y".repeat(CELLULE_MAX + 1)))])]));
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_ERREUR);
    assert!(l.erreurs[0].message.contains("trop long"));
}

#[test]
fn fichier_trop_gros_refuse() {
    let mut octets = b"PK\x03\x04".to_vec();
    octets.resize(TAILLE_MAX as usize + 1, 0);
    assert_eq!(lire_classeur(&octets).unwrap_err(), MSG_TROP_GROS);
}

fn zip_avec(parties: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (nom, contenu) in parties {
        z.start_file(*nom, o).unwrap();
        z.write_all(contenu).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn bombe_zip_refusee_avant_lecture() {
    let enorme = vec![b' '; DECOMPRESSE_MAX as usize + 1];
    let octets = zip_avec(&[("xl/worksheets/sheet1.xml", &enorme)]);
    assert!((octets.len() as u64) < TAILLE_MAX, "fichier compressé petit");
    assert_eq!(lire_classeur(&octets).unwrap_err(), MSG_DECOMPRESSE);

    let noms: Vec<String> = (0..=PARTIES_MAX).map(|i| format!("p{i}.xml")).collect();
    let parties: Vec<(&str, &[u8])> = noms.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_eq!(lire_classeur(&zip_avec(&parties)).unwrap_err(), MSG_DECOMPRESSE);
}

#[test]
fn fichiers_malformes_refuses_sans_panique() {
    assert_eq!(lire_classeur(b"").unwrap_err(), MSG_ILLISIBLE);
    assert_eq!(lire_classeur(b"NOM;PRENOM\nDupont;Marie\n").unwrap_err(), MSG_ILLISIBLE);
    assert_eq!(lire_classeur(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0]).unwrap_err(), MSG_PROTEGE);
    assert_eq!(lire_classeur(b"PK\x03\x04 tronque").unwrap_err(), MSG_ILLISIBLE);
    // Classeur valide tronqué à chaque taille : toujours une erreur propre.
    let bon = classeur(vec![ligne_complete(3)]);
    for n in (0..bon.len()).step_by(97) {
        assert!(lire_classeur(&bon[..n]).is_err(), "tronqué à {n}");
    }
    // Octets altérés : jamais de panique (erreur ou lecture).
    let mut graine: u32 = 12345;
    for _ in 0..200 {
        let mut altere = bon.clone();
        for _ in 0..8 {
            graine = graine.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let i = (graine as usize) % altere.len();
            altere[i] ^= (graine >> 16) as u8 | 1;
        }
        let _ = lire_classeur(&altere);
    }
    // Zip valide sans classeur, ou feuille XML cassée.
    assert_eq!(lire_classeur(&zip_avec(&[("a.txt", b"bonjour")])).unwrap_err(), MSG_ILLISIBLE);
    let mut casse = Vec::new();
    {
        let mut src = zip::ZipArchive::new(Cursor::new(&bon)).unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(&mut casse));
        let o = zip::write::SimpleFileOptions::default();
        for i in 0..src.len() {
            let mut f = src.by_index(i).unwrap();
            let nom = f.name().unwrap().to_string();
            let mut contenu = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut contenu).unwrap();
            if nom.ends_with("sheet1.xml") {
                contenu.truncate(contenu.len() / 2);
            }
            z.start_file(nom, o).unwrap();
            z.write_all(&contenu).unwrap();
        }
        z.finish().unwrap();
    }
    assert_eq!(lire_classeur(&casse).unwrap_err(), MSG_ILLISIBLE);
}

#[test]
fn extension_autre_que_xlsx_refusee() {
    let dossier = tempfile::tempdir().unwrap();
    let csv = dossier.path().join("liste.csv");
    std::fs::write(&csv, b"x").unwrap();
    assert_eq!(lire_fichier(&csv).unwrap_err(), MSG_EXTENSION);
    let xlsx = dossier.path().join("liste.XLSX");
    std::fs::write(&xlsx, classeur(vec![ligne_complete(3)])).unwrap();
    assert_eq!(lire_fichier(&xlsx).unwrap().len(), 1);
}

// ── Normalisation ───────────────────────────────────────────────────────────

#[test]
fn normalisation_des_en_tetes_et_des_noms() {
    assert_eq!(normaliser_en_tete("  MISE A JOUR\r\nFAITE   LE.. "), "mise a jour faite le");
    assert_eq!(normaliser_en_tete("N° Carte Suivi Méd"), "n° carte suivi med");
    assert_eq!(normaliser_en_tete("Catégorie"), normaliser_en_tete("CATEGORIE"));
    // Accents décomposés (saisie macOS).
    assert_eq!(normaliser_en_tete("Cate\u{301}gorie"), "categorie");
    assert_eq!(cle_nom(" Le  Goff "), cle_nom("LEGOFF"));
    assert_eq!(cle_nom("Éloïse"), "eloise");
    assert_ne!(cle_nom("Jean-Pierre"), cle_nom("Jean Pierre"));
}

#[test]
fn nom_de_colonne_avec_son_groupe() {
    assert_eq!(nom_colonne(0), "NOM");
    assert_eq!(nom_colonne(10), "MISE A JOUR FAITE LE (formation RP patients)");
    assert_eq!(nom_colonne(15), "MISE A JOUR FAITE LE (formation RP travailleurs)");
    assert_eq!(nom_colonne(17), "DATE SUIVI MEDICAL (antérieure)");
    assert_eq!(nom_colonne(20), "MISE A JOUR FAITE LE (suivi médical)");
    assert_eq!(nom_colonne(25), "Numéro LANDAUER");
}
