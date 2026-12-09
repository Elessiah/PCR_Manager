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
            (18, nombre(2.0)),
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
    // Revue sécurité, cycle 1 : le texte de la cellule n'est jamais cité, seul l'en-tête attendu.
    assert!(e.contains("N° sécu") && !e.contains("INSEE"), "{e}");
    assert!(!e.contains("Dupont") && !e.contains("28503"), "{e}");

    // Colonnes décalées : un libellé du modèle est cité, sous sa forme du modèle.
    let mut lignes = en_tete_modele();
    lignes[1].1[0] = (0, p(" prénom "));
    let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
    assert!(e.contains("en-tête « PRENOM » au lieu de « NOM »"), "{e}");
}

/// Revue sécurité, cycle 1 : un fichier sans la ligne des groupes, ou sans aucun en-tête, a un
/// travailleur en ligne 1 ou 2 ; le message de refus ne reprend aucune de ses valeurs.
#[test]
fn modele_refuse_sans_citer_les_donnees_d_un_fichier_sans_en_tetes() {
    let secret_nom = "Zyxwabc";
    let secret_nss = nss("2850375123456");
    let travailleur = |n: u32| (n, vec![(0, p(secret_nom)), (1, p("Qwertine")), (4, p(&secret_nss)), (5, p("Bloc secret"))]);
    let une_ligne_d_en_tetes = vec![(1, EN_TETES.iter().enumerate().map(|(i, e)| (i as u32, p(e))).collect()), travailleur(2), travailleur(3)];
    let sans_en_tete = vec![travailleur(1), travailleur(2)];
    let groupes_de_donnees = {
        let mut l = en_tete_modele();
        l[0].1 = vec![(0, p(secret_nom))];
        l
    };
    let en_trop = {
        let mut l = en_tete_modele();
        l[1].1.push((26, p(secret_nom)));
        l
    };
    for lignes in [une_ligne_d_en_tetes, sans_en_tete, groupes_de_donnees, en_trop] {
        let e = lire_classeur(&ecrire_classeur(&[feuille("F", lignes)]).unwrap()).unwrap_err();
        assert!(e.starts_with(MODELE), "{e}");
        for secret in [secret_nom, "Qwertine", secret_nss.as_str(), &secret_nss[..5], "secret"] {
            assert!(!e.contains(secret), "{secret} cité : {e}");
        }
    }
    assert_eq!(libelle_du_modele("n° SECU."), Some("N° sécu"));
    assert_eq!(libelle_du_modele("Suivi médicaux"), None);
    assert_eq!(libelle_du_modele("suivi medicals"), Some("SUIVI MEDICAL"));
    assert_eq!(libelle_du_modele("Dupont"), None);
}

/// Revue sécurité, cycle 1 : seul un fichier ordinaire est ouvert (un tube nommé bloquerait la
/// commande sans fin, un dossier ou un périphérique n'est pas un classeur).
#[test]
fn seul_un_fichier_ordinaire_est_ouvert() {
    let dossier = tempfile::tempdir().unwrap();
    let rep = dossier.path().join("liste.xlsx");
    std::fs::create_dir(&rep).unwrap();
    assert_eq!(lire_fichier(&rep).unwrap_err(), MSG_OUVERTURE);
    assert_eq!(lire_fichier(&dossier.path().join("absent.xlsx")).unwrap_err(), MSG_OUVERTURE);
    #[cfg(unix)]
    {
        let tube = dossier.path().join("tube.xlsx");
        let ok = std::process::Command::new("mkfifo").arg(&tube).status().is_ok_and(|s| s.success());
        if ok {
            // Sans le contrôle, l'ouverture attendrait un écrivain sans fin.
            assert_eq!(lire_fichier(&tube).unwrap_err(), MSG_OUVERTURE);
        }
        let lien = dossier.path().join("lien.xlsx");
        std::os::unix::fs::symlink("/dev/zero", &lien).unwrap();
        assert_eq!(lire_fichier(&lien).unwrap_err(), MSG_OUVERTURE);
    }
}

/// Revue sécurité, cycle 1 : l'analyse en attente est effacée à la déconnexion et à la
/// réinitialisation (`oublier_analyse`).
#[test]
fn analyse_en_attente_oubliee() {
    let conn = base();
    let (_, attente) = analyser_classeur(&conn, 1, lire(&classeur(vec![ligne_complete(3)])), auj()).unwrap();
    let etat = ImportExcelState::default();
    *etat.0.lock() = Some(attente);
    etat.oublier();
    assert!(etat.0.lock().is_none());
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
    assert!(e.contains("colonne AA") && e.contains("inattendu") && !e.contains("Commentaire"), "{e}");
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
            // « ECHEANCE (en année) » du suivi médical : 2 ans.
            visite_duree_mois: Some(24),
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
    // Secteur, Habilitation, échéances des formations, « à faire avant le », VALIDE et APVL :
    // n'importe quelle valeur (même une erreur Excel) ne change rien. L'échéance du suivi
    // médical (colonne S) n'est lue qu'avec une date de visite.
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
        (Some("2024-05-02".into()), Some("2023-06-05".into()), Some("2025-09-01".into()), Some(24), None, None, None)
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
    // Dans une partie lue (la feuille) : la décompression s'arrête au budget.
    let enorme = vec![b' '; DECOMPRESSE_MAX as usize + 1];
    let octets = avec_parties(&[("xl/worksheets/sheet1.xml", enorme.clone())]);
    assert!((octets.len() as u64) < TAILLE_MAX, "fichier compressé petit");
    refuse_borne(&octets, "bombe dans la feuille");
    // Dans une partie que le modèle n'utilise pas (revue sécurité, cycle 5) : jamais décompressée.
    let octets = avec_parties(&[("xl/media/image1.bin", enorme)]);
    lu_borne(&octets, 64, "bombe dans une partie inutile");

    let noms: Vec<String> = (0..=PARTIES_MAX).map(|i| format!("p{i}.xml")).collect();
    let parties: Vec<(&str, &[u8])> = noms.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_eq!(lire_classeur(&zip_avec(&parties)).unwrap_err(), MSG_DECOMPRESSE);
}

#[test]
fn fichiers_malformes_refuses_sans_panique() {
    assert_eq!(lire_classeur(b"").unwrap_err(), MSG_ILLISIBLE);
    assert_eq!(lire_classeur(b"NOM;PRENOM\nDupont;Marie\n").unwrap_err(), MSG_ILLISIBLE);
    assert_eq!(lire_classeur(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0]).unwrap_err(), MSG_ILLISIBLE);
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
fn extension_autre_que_xlsx_ou_xls_refusee() {
    let dossier = tempfile::tempdir().unwrap();
    let csv = dossier.path().join("liste.csv");
    std::fs::write(&csv, b"x").unwrap();
    assert_eq!(lire_fichier(&csv).unwrap_err(), MSG_EXTENSION);
    let xlsx = dossier.path().join("liste.XLSX");
    std::fs::write(&xlsx, classeur(vec![ligne_complete(3)])).unwrap();
    assert_eq!(lire_fichier(&xlsx).unwrap().len(), 1);
    let xls = dossier.path().join("liste.xls");
    std::fs::write(&xls, classeur_xls(vec![ligne_xls(3)], false)).unwrap();
    assert_eq!(lire_fichier(&xls).unwrap().len(), 1);
    // Le contenu compte, pas le nom : un .xlsx renommé en .xls est lu.
    std::fs::write(&xls, classeur(vec![ligne_complete(3)])).unwrap();
    assert_eq!(lire_fichier(&xls).unwrap().len(), 1);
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

// ── Durée de la visite médicale (décision utilisateur du 08/12/2026) ───────

#[test]
fn duree_de_visite_lue_de_l_echeance_en_annees() {
    assert_eq!(duree_visite_mois(&Valeur::Vide), Some(12));
    assert_eq!(duree_visite_mois(&Valeur::Entier(1)), Some(12));
    assert_eq!(duree_visite_mois(&Valeur::Entier(2)), Some(24));
    assert_eq!(duree_visite_mois(&Valeur::Entier(10)), Some(120));
    assert_eq!(duree_visite_mois(&Valeur::Texte(" 3 ans ".into())), Some(36));
    assert_eq!(duree_visite_mois(&Valeur::Texte("1 AN".into())), Some(12));
    assert_eq!(duree_visite_mois(&Valeur::Texte("5".into())), Some(60));
    for v in [
        Valeur::Entier(0),
        Valeur::Entier(11),
        Valeur::Entier(-1),
        Valeur::Entier(i64::MAX),
        Valeur::Entier(i64::MIN),
        Valeur::Decimal(1.5),
        Valeur::Decimal(f64::NAN),
        Valeur::Texte("".into()),
        Valeur::Texte("deux ans".into()),
        Valeur::Texte("2,5".into()),
        Valeur::Texte("-2".into()),
        Valeur::Texte("18 mois".into()),
        Valeur::Texte("99999999999999999999".into()),
        Valeur::Date(auj()),
        Valeur::DateInvalide,
        Valeur::Booleen,
        Valeur::ErreurExcel,
        Valeur::TropLong,
    ] {
        assert_eq!(duree_visite_mois(&v), None, "{v:?}");
    }
}

#[test]
fn duree_de_visite_avec_avertissement_et_12_mois_par_defaut() {
    let mut conn = base();
    let visite = |n: &str, echeance: Option<X>| {
        let mut c = vec![(0, p(n)), (1, p("P")), (17, date(2025, 1, 1))];
        c.extend(echeance.map(|e| (18, e)));
        c
    };
    let octets = classeur(vec![
        (3, visite("Trois", Some(nombre(3.0)))),
        (4, visite("Decimale", Some(nombre(1.5)))),
        (5, visite("Trop", Some(p("15 ans")))),
        (6, visite("Vide", None)),
        // Sans date de visite : l'échéance n'est pas lue.
        (7, vec![(0, p("Sans")), (1, p("P")), (18, p("n'importe quoi"))]),
    ]);
    let (apercu, attente) = analyser_classeur(&conn, 1, lire(&octets), auj()).unwrap();
    let a = analyse(&conn, &octets);
    let duree = |l: u32| a.a_importer.iter().find(|(n, _)| *n == l).unwrap().1.visite_duree_mois;
    assert_eq!((duree(3), duree(4), duree(5), duree(6), duree(7)), (Some(36), Some(12), Some(12), Some(12), None));
    for l in [3, 6, 7] {
        assert!(statut(&a, l).avertissements.is_empty(), "ligne {l}");
    }
    for l in [4, 5] {
        let av = &statut(&a, l).avertissements;
        assert_eq!(av.len(), 1, "ligne {l}");
        assert_eq!(av[0].colonne, "ECHEANCE (en année) (suivi médical)");
        assert!(av[0].message.contains("12 mois") && !av[0].message.contains("15"), "{:?}", av[0]);
        assert_eq!(statut(&a, l).statut, STATUT_A_IMPORTER);
    }
    assert_eq!(appliquer(&mut conn, &attente, 1, apercu.a_importer).unwrap(), 5);
    let duree_base = |nom: &str| -> Option<i64> {
        conn.query_row(
            "SELECT h.visite_medicale_duree_mois FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = ?1",
            [nom],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(duree_base("Trois"), Some(36));
    assert_eq!(duree_base("Decimale"), Some(12));
    assert_eq!(duree_base("Vide"), Some(12));
    assert_eq!(compte(&conn, "SELECT COUNT(*) FROM habilitation h JOIN travailleur t ON t.id = h.travailleur_id WHERE t.nom = 'Sans'"), 0);
}

// ── Ancien format .xls (BIFF8 dans un fichier composé, construit ici) ───────

#[derive(Clone, Debug)]
enum Xc {
    Texte(String),
    /// Nombre et son format : 0 général, 1 date (format intégré 14).
    Nombre(f64, u16),
    /// Formule : valeur calculée gardée par Excel, format, jetons (précédés de leur longueur).
    Formule(f64, u16, Vec<u8>),
    /// Texte de la table des textes partagés (LabelSst), par son indice.
    Partage(u32),
}

/// Cellules d'une feuille .xls (ligne et colonne à partir de 0).
type FeuilleXls = Vec<(u32, u32, Xc)>;

fn tx(s: &str) -> Xc {
    Xc::Texte(s.to_string())
}

fn date_xls(a: i32, m: u32, j: u32) -> Xc {
    Xc::Nombre(serie(a, m, j), 1)
}

/// Jetons de la formule `=1`.
fn formule_un() -> Vec<u8> {
    vec![3, 0, 0x1E, 1, 0]
}

fn enr(typ: u16, data: &[u8]) -> Vec<u8> {
    let mut v = typ.to_le_bytes().to_vec();
    v.extend((data.len() as u16).to_le_bytes());
    v.extend(data);
    v
}

fn bof_xls(dt: u16) -> Vec<u8> {
    let mut d = 0x0600u16.to_le_bytes().to_vec();
    d.extend(dt.to_le_bytes());
    d.extend([0u8; 12]);
    enr(0x0809, &d)
}

fn chaine_xls(s: &str) -> Vec<u8> {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut d = (u.len() as u16).to_le_bytes().to_vec();
    d.push(1);
    for c in u {
        d.extend(c.to_le_bytes());
    }
    d
}

fn cellule_xls(ligne: u32, col: u32, c: &Xc) -> Vec<u8> {
    let mut d = (ligne as u16).to_le_bytes().to_vec();
    d.extend((col as u16).to_le_bytes());
    match c {
        Xc::Texte(s) => {
            d.extend(0u16.to_le_bytes());
            d.extend(chaine_xls(s));
            enr(0x0204, &d)
        }
        Xc::Nombre(n, xf) => {
            d.extend(xf.to_le_bytes());
            d.extend(n.to_le_bytes());
            enr(0x0203, &d)
        }
        Xc::Partage(indice) => {
            d.extend(0u16.to_le_bytes());
            d.extend(indice.to_le_bytes());
            enr(0x00FD, &d)
        }
        Xc::Formule(n, xf, jetons) => {
            d.extend(xf.to_le_bytes());
            d.extend(n.to_le_bytes());
            d.extend(0u16.to_le_bytes());
            d.extend(0u32.to_le_bytes());
            d.extend(jetons);
            enr(0x0006, &d)
        }
    }
}

/// Flux « Workbook » : enregistrements ajoutés après le BOF du classeur, calendrier, feuilles.
fn flux_xls(feuilles: &[(&str, FeuilleXls)], base_1904: bool, en_plus: &[Vec<u8>]) -> Vec<u8> {
    let mut globaux = bof_xls(0x0005);
    for e in en_plus {
        globaux.extend(e);
    }
    globaux.extend(enr(0x0022, &u16::from(base_1904).to_le_bytes()));
    for ifmt in [0u16, 14] {
        let mut xf = vec![0u8; 20];
        xf[2..4].copy_from_slice(&ifmt.to_le_bytes());
        globaux.extend(enr(0x00E0, &xf));
    }
    let corps: Vec<Vec<u8>> = feuilles
        .iter()
        .map(|(_, cellules)| {
            let mut f = bof_xls(0x0010);
            for (l, c, v) in cellules {
                f.extend(cellule_xls(*l, *c, v));
            }
            f.extend(enr(0x000A, &[]));
            f
        })
        .collect();
    let taille_feuilles: usize = feuilles.iter().map(|(nom, _)| 4 + 8 + nom.encode_utf16().count() * 2).sum();
    let mut pos = globaux.len() + taille_feuilles + 4;
    for ((nom, _), f) in feuilles.iter().zip(&corps) {
        let mut d = (pos as u32).to_le_bytes().to_vec();
        d.extend([0, 0]);
        let u: Vec<u16> = nom.encode_utf16().collect();
        d.push(u.len() as u8);
        d.push(1);
        for c in u {
            d.extend(c.to_le_bytes());
        }
        globaux.extend(enr(0x0085, &d));
        pos += f.len();
    }
    globaux.extend(enr(0x000A, &[]));
    for f in corps {
        globaux.extend(f);
    }
    globaux
}

/// Fichier composé OLE contenant ces flux.
fn composite(flux: &[(&str, &[u8])]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (nom, contenu) in flux {
        c.create_stream(nom).unwrap().write_all(contenu).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// Lignes 1 et 2 du modèle.
fn en_tete_xls() -> FeuilleXls {
    let mut c: FeuilleXls = GROUPES.iter().map(|(g, _, _, de, _)| (0, *de - 1, tx(g))).collect();
    c.extend(EN_TETES.iter().enumerate().map(|(i, e)| (1, i as u32, tx(e))));
    c
}

fn feuille_xls(donnees: Vec<(u32, Vec<(u32, Xc)>)>) -> FeuilleXls {
    let mut cellules = en_tete_xls();
    for (ligne, cs) in donnees {
        cellules.extend(cs.into_iter().map(|(col, v)| (ligne - 1, col, v)));
    }
    cellules
}

/// Classeur .xls au modèle avec ces lignes de données (n° de ligne Excel, cellules).
fn classeur_xls(donnees: Vec<(u32, Vec<(u32, Xc)>)>, base_1904: bool) -> Vec<u8> {
    let flux = flux_xls(&[("Travailleurs ICV", feuille_xls(donnees))], base_1904, &[]);
    composite(&[("/Workbook", &flux)])
}

/// Ligne valide au format .xls : textes, dates au format date, numéros en nombres, mise à jour
/// du suivi médical par une formule (seule sa valeur calculée compte), échéance 2 ans.
fn ligne_xls(numero: u32) -> (u32, Vec<(u32, Xc)>) {
    (
        numero,
        vec![
            (0, tx("Dupont")),
            (1, tx("Marie")),
            (2, tx("Infirmière")),
            (3, date_xls(1985, 3, 15)),
            (4, tx(&nss("2850375123456"))),
            (5, tx("Bloc")),
            (7, date_xls(2019, 1, 10)),
            (10, date_xls(2024, 5, 2)),
            (12, tx("05/06/2023")),
            (17, date_xls(2025, 9, 1)),
            (18, Xc::Nombre(2.0, 0)),
            (20, Xc::Formule(serie(2025, 10, 1), 1, formule_un())),
            (22, Xc::Nombre(123456.0, 0)),
            (23, tx("A")),
            (25, Xc::Nombre(987654321.0, 0)),
        ],
    )
}

/// Position et type de chaque enregistrement d'un flux BIFF bien formé.
fn enregistrements(flux: &[u8]) -> Vec<(usize, u16)> {
    let mut v = Vec::new();
    let mut pos = 0;
    while pos + 4 <= flux.len() {
        v.push((pos, u16::from_le_bytes([flux[pos], flux[pos + 1]])));
        pos += 4 + u16::from_le_bytes([flux[pos + 2], flux[pos + 3]]) as usize;
    }
    v
}

#[test]
fn xls_au_modele_lu_comme_le_xlsx() {
    let conn = base();
    // Un flux en plus (macros, propriétés) n'est jamais transmis à l'analyseur.
    let flux = flux_xls(&[("Travailleurs ICV", feuille_xls(vec![ligne_xls(3)]))], false, &[]);
    let octets = composite(&[("/Workbook", &flux), ("/_VBA_PROJECT_CUR", b"macro")]);
    let a = analyse(&conn, &octets);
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
            formation_patients: Some("2024-05-02".into()),
            formation_travailleurs: Some("2023-06-05".into()),
            // Mise à jour par formule : valeur calculée gardée par Excel, plus récente.
            visite_medicale: Some("2025-10-01".into()),
            visite_duree_mois: Some(24),
        }
    );
    assert!(statut(&a, 3).avertissements.is_empty(), "{:?}", statut(&a, 3));
    // Fichier sans flux « Workbook » : illisible.
    assert_eq!(lire_classeur(&composite(&[("/Autre", b"x")])).unwrap_err(), MSG_ILLISIBLE);
}

#[test]
fn xls_calendrier_1904_respecte() {
    let s1904 = |a, m, j| serie(a, m, j) - 1462.0;
    let ligne = vec![
        (0, tx("N")),
        (1, tx("P")),
        (3, Xc::Nombre(s1904(1985, 3, 15), 1)),
        // Nombre sans format de date dans une colonne de dates.
        (7, Xc::Nombre(s1904(2024, 6, 20), 0)),
        (12, Xc::Formule(s1904(2023, 2, 1), 1, formule_un())),
        (22, Xc::Nombre(44000.0, 0)),
    ];
    let conn = base();
    let a = analyse(&conn, &classeur_xls(vec![(3, ligne.clone())], true));
    let (_, tr) = &a.a_importer[0];
    assert_eq!(tr.date_naissance.as_deref(), Some("1985-03-15"));
    assert_eq!(tr.formation_patients.as_deref(), Some("2024-06-20"));
    assert_eq!(tr.formation_travailleurs.as_deref(), Some("2023-02-01"));
    assert_eq!(tr.carte_suivi.as_deref(), Some("44000"));
    // Mêmes nombres au calendrier 1900 : quatre ans et un jour plus tôt.
    let a = analyse(&conn, &classeur_xls(vec![(3, ligne)], false));
    assert_eq!(a.a_importer[0].1.date_naissance.as_deref(), Some("1981-03-14"));
}

#[test]
fn xls_hors_modele_ou_vide_refuse() {
    let mut cellules = feuille_xls(vec![(3, vec![(0, tx("N")), (1, tx("P"))])]);
    for (l, c, v) in cellules.iter_mut() {
        if (*l, *c) == (1, 2) {
            *v = tx("POSTE");
        }
    }
    let flux = flux_xls(&[("F", cellules)], false, &[]);
    let e = lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err();
    // Le texte de la cellule n'est pas cité (revue sécurité, cycle 1), seul l'en-tête attendu.
    assert!(e.starts_with(MODELE) && e.contains("colonne C") && e.contains("FONCTION") && !e.contains("POSTE"), "{e}");
    assert_eq!(lire_classeur(&classeur_xls(vec![], false)).unwrap_err(), MSG_VIDE);
    // Seule la première feuille compte.
    let flux = flux_xls(&[("Notes", vec![(0, 0, tx("x"))]), ("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[]);
    assert!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err().starts_with(MODELE));
}

#[test]
fn xls_formules_neutralisees_avant_l_analyseur() {
    // 200 références à un nom : de quoi multiplier le texte produit par l'analyseur.
    let mut jetons = Vec::new();
    for _ in 0..200 {
        jetons.extend([0x23u8, 1, 0, 0, 0]);
    }
    let mut formule = (jetons.len() as u16).to_le_bytes().to_vec();
    formule.extend(jetons);
    let mut feuille = feuille_xls(vec![(3, vec![(0, tx("N")), (1, tx("P"))])]);
    feuille.push((2, 12, Xc::Formule(serie(2024, 2, 1), 1, formule)));
    let avant = flux_xls(&[("Travailleurs", feuille)], false, &[]);
    let mut flux = avant.clone();
    assainir_flux_xls(&mut flux).unwrap();
    let changes: Vec<usize> = (0..flux.len()).filter(|i| flux[*i] != avant[*i]).collect();
    let (pos, _) = enregistrements(&avant).into_iter().find(|(_, t)| *t == 0x0006).unwrap();
    assert_eq!(changes, vec![pos + 4 + 20, pos + 4 + 21], "seule la longueur des jetons change");
    assert_eq!(&flux[pos + 24..pos + 26], &[0, 0]);
    // La valeur calculée reste lue.
    let lignes = lire_classeur(&composite(&[("/Workbook", &avant)])).unwrap();
    assert_eq!(lignes[0].cellules[12], Valeur::Date(NaiveDate::from_ymd_opt(2024, 2, 1).unwrap()));
}

#[test]
fn xls_feuille_hors_d_une_limite_d_enregistrement_refusee() {
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[]);
    let (i, _) = enregistrements(&flux).into_iter().find(|(_, t)| *t == 0x0085).unwrap();
    let origine = u32::from_le_bytes([flux[i + 4], flux[i + 5], flux[i + 6], flux[i + 7]]);
    for position in [origine + 1, origine + 2, flux.len() as u32, flux.len() as u32 + 10, u32::MAX] {
        let mut f = flux.clone();
        f[i + 4..i + 8].copy_from_slice(&position.to_le_bytes());
        assert_eq!(assainir_flux_xls(&mut f.clone()).unwrap_err(), MSG_ILLISIBLE, "{position}");
        assert_eq!(lire_classeur(&composite(&[("/Workbook", &f)])).unwrap_err(), MSG_ILLISIBLE, "{position}");
    }
    // Enregistrement tronqué en fin de flux.
    let mut f = flux.clone();
    f.extend([0x03, 0x02, 0x40, 0x00, 1, 2]);
    assert_eq!(assainir_flux_xls(&mut f).unwrap_err(), MSG_ILLISIBLE);
}

#[test]
fn xls_trop_de_feuilles_ou_de_cellules_refuse() {
    let noms: Vec<String> = (0..=XLS_FEUILLES_MAX).map(|i| format!("F{i}")).collect();
    let mut feuilles: Vec<(&str, FeuilleXls)> = noms.iter().map(|n| (n.as_str(), Vec::new())).collect();
    feuilles[0].1 = feuille_xls(vec![ligne_xls(3)]);
    let flux = flux_xls(&feuilles, false, &[]);
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err(), MSG_DECOMPRESSE);
    let flux = flux_xls(&feuilles[..XLS_FEUILLES_MAX], false, &[]);
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap().len(), 1, "100 feuilles : acceptées");

    // Deux cellules éloignées : un tableau plein de 12 millions de cellules, refusé avant
    // l'allocation.
    let mut feuille = feuille_xls(vec![ligne_xls(3)]);
    feuille.push((60_000, 200, tx("loin")));
    let flux = flux_xls(&[("Travailleurs", feuille)], false, &[]);
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err(), MSG_DECOMPRESSE);

    // Plus de 5000 lignes remplies : refusé.
    let lignes: Vec<(u32, Vec<(u32, Xc)>)> = (3..3 + LIGNES_MAX as u32 + 1).map(|l| (l, vec![(0, tx("N"))])).collect();
    assert_eq!(lire_classeur(&classeur_xls(lignes, false)).unwrap_err(), MSG_LIGNES);

    // Texte trop long : erreur de la ligne, le texte n'est pas gardé.
    let conn = base();
    let long = "x".repeat(CELLULE_MAX + 1);
    let a = analyse(&conn, &classeur_xls(vec![(3, vec![(0, tx(&long)), (1, tx("P"))])], false));
    assert_eq!(statut(&a, 3).statut, STATUT_ERREUR);
}

#[test]
fn xls_protege_ou_xlsx_chiffre_refuse() {
    let filepass = enr(0x002F, &[1, 0, 1, 0, 1, 0]);
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[filepass]);
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err(), MSG_PROTEGE);
    let chiffre = composite(&[("/EncryptionInfo", &[4u8, 0, 4, 0][..]), ("/EncryptedPackage", &[0u8; 64][..])]);
    assert_eq!(lire_classeur(&chiffre).unwrap_err(), MSG_PROTEGE);
}

/// Fichiers .xls tronqués ou altérés : l'analyseur est appelé sans le filet `catch_unwind` de
/// `lire_classeur`, pour qu'une panique fasse échouer le test.
#[test]
fn xls_malformes_refuses_sans_panique() {
    let mut cellules = feuille_xls(vec![ligne_xls(3), ligne_xls(4)]);
    cellules.push((4, 5, Xc::Partage(1)));
    let flux = flux_xls(&[("Travailleurs ICV", cellules)], false, &[sst(&["Dupont", "Bloc"])]);
    let bon = composite(&[("/Workbook", &flux)]);
    assert_eq!(lire_xls_verifie(&bon).unwrap().len(), 2);
    // Fichier composé tronqué ou altéré.
    for n in (0..bon.len()).step_by(37) {
        let r = lire_xls_verifie(&bon[..n]);
        // Sans en-tête complet : toujours refusé (au-delà, seuls des secteurs libres peuvent
        // manquer).
        assert!(n >= 512 || r.is_err(), "tronqué à {n}");
    }
    let mut graine: u32 = 4242;
    let mut alea = |borne: usize| {
        graine = graine.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (graine >> 8) as usize % borne
    };
    for _ in 0..300 {
        let mut altere = bon.clone();
        for _ in 0..4 {
            let i = alea(altere.len());
            altere[i] ^= (alea(255) + 1) as u8;
        }
        let _ = lire_xls_verifie(&altere);
    }
    // Flux tronqué à chaque taille, dans un conteneur valide.
    for n in 0..flux.len() {
        let _ = lire_xls_verifie(&composite(&[("/Workbook", &flux[..n])]));
    }
    // Flux altéré (en-têtes d'enregistrements, longueurs, positions), conteneur valide.
    for _ in 0..1500 {
        let mut altere = flux.clone();
        for _ in 0..1 + alea(6) {
            let i = alea(altere.len());
            altere[i] = match alea(4) {
                0 => 0,
                1 => 0xFF,
                _ => altere[i] ^ (alea(255) + 1) as u8,
            };
        }
        let _ = lire_xls_verifie(&composite(&[("/Workbook", &altere)]));
    }
}

/// Table des textes partagés (SST) en un seul enregistrement.
fn sst(textes: &[&str]) -> Vec<u8> {
    let mut d = (textes.len() as u32).to_le_bytes().to_vec();
    d.extend((textes.len() as u32).to_le_bytes());
    for t in textes {
        d.extend(chaine_xls(t));
    }
    enr(0x00FC, &d)
}

/// Revue de code : la table des textes partagés est lue comme l'analyseur (morceaux CONTINUE,
/// textes enrichis), et ses textes cités par les cellules sont lus.
#[test]
fn xls_textes_partages_lus_et_mesures() {
    // « abcde » coupé entre SST (1 octet par caractère) et CONTINUE (2 octets), puis un texte
    // enrichi (2 mises en forme, 3 octets d'extension) coupé dans ses mises en forme.
    let mut sst1 = vec![0u8; 8];
    sst1.extend([5, 0, 0, b'a', b'b']);
    let mut suite = vec![1u8, b'c', 0, b'd', 0, b'e', 0];
    suite.extend([2, 0, 0x0C, 2, 0, 3, 0, 0, 0, b'x', b'y', 1, 1, 1, 1]);
    let suite2 = vec![2u8, 2, 2, 2, 9, 9, 9];
    assert_eq!(LecteurSst::longueurs(vec![&sst1, &suite, &suite2], usize::MAX), Ok(vec![5, 2]));
    // Malformées : texte qui dépasse, longueur tronquée, table sans en-tête.
    assert_eq!(LecteurSst::longueurs(vec![&[0u8, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, b'a'][..]], usize::MAX), Err(MSG_ILLISIBLE.to_string()));
    assert_eq!(LecteurSst::longueurs(vec![&[0u8, 0, 0, 0, 0, 0, 0, 0, 9][..]], usize::MAX), Err(MSG_ILLISIBLE.to_string()));
    assert_eq!(LecteurSst::longueurs(vec![&[0u8, 0][..]], usize::MAX), Err(MSG_ILLISIBLE.to_string()));
    assert_eq!(LecteurSst::longueurs(vec![&[0u8; 8][..]], usize::MAX), Ok(vec![]));

    // Classeur dont les en-têtes et les données viennent de la table.
    let mut textes: Vec<&str> = GROUPES.iter().map(|g| g.0).collect();
    textes.extend(EN_TETES.iter().copied());
    textes.extend(["Dupont", "Marie"]);
    let mut cellules: FeuilleXls = GROUPES.iter().enumerate().map(|(i, g)| (0, g.3 - 1, Xc::Partage(i as u32))).collect();
    let n = GROUPES.len() as u32;
    cellules.extend((0..EN_TETES.len() as u32).map(|c| (1, c, Xc::Partage(n + c))));
    let base = n + EN_TETES.len() as u32;
    cellules.extend([(2, 0, Xc::Partage(base)), (2, 1, Xc::Partage(base + 1)), (3, 0, Xc::Partage(999)), (3, 1, tx("P"))]);
    let flux = flux_xls(&[("Travailleurs", cellules)], false, &[sst(&textes)]);
    let lignes = lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap();
    assert_eq!(lignes[0].cellules[0], Valeur::Texte("Dupont".into()));
    assert_eq!(lignes[0].cellules[1], Valeur::Texte("Marie".into()));
    assert_eq!(lignes[1].cellules[0], Valeur::Vide, "indice hors de la table : cellule ignorée");
}

/// Revue de code : un texte partagé très long cité par des milliers de cellules ferait recopier
/// des Go par l'analyseur ; refusé avant.
#[test]
fn xls_texte_partage_recopie_trop_de_fois_refuse() {
    // Un texte de 60 000 caractères d'un octet (un seul enregistrement).
    let mut table = vec![1u8, 0, 0, 0, 1, 0, 0, 0];
    table.extend((60_000u16).to_le_bytes());
    table.push(0);
    table.extend(vec![b'x'; 60_000]);
    let table = enr(0x00FC, &table);
    let fichier = |copies: u32| {
        let mut cellules = feuille_xls(vec![(3, vec![(0, tx("N")), (1, tx("P"))])]);
        cellules.extend((0..copies).map(|i| (10 + i, 5, Xc::Partage(0))));
        let flux = flux_xls(&[("Travailleurs", cellules)], false, std::slice::from_ref(&table));
        composite(&[("/Workbook", &flux)])
    };
    let refuse = (XLS_TEXTES_MAX / 60_000 + 1) as u32;
    assert_eq!(lire_classeur(&fichier(refuse)).unwrap_err(), MSG_DECOMPRESSE);
    // En dessous de la limite : lu (la colonne F n'est pas importée).
    assert_eq!(lire_classeur(&fichier(50)).unwrap().len(), 1);
}

/// Revue de code : noms définis et feuilles autres que la première retirés avant l'analyseur
/// (une même position citée par 100 feuilles serait lue 100 fois) ; classeur masqué (FilePass
/// XOR) refusé comme un classeur chiffré.
#[test]
fn xls_noms_et_autres_feuilles_retires_masquage_refuse() {
    let mut nom = vec![0u8, 0, 0, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, b'N'];
    nom.extend([0x1E, 1, 0]);
    let flux = flux_xls(
        &[("Travailleurs", feuille_xls(vec![ligne_xls(3)])), ("Autre", vec![(0, 0, tx("x"))])],
        false,
        &[enr(0x0018, &nom)],
    );
    let types = |f: &[u8]| enregistrements(f).into_iter().map(|(_, t)| t).collect::<Vec<_>>();
    // La seconde feuille cite la même position que la première.
    let feuilles: Vec<usize> = enregistrements(&flux).into_iter().filter(|(_, t)| *t == 0x0085).map(|(p, _)| p).collect();
    let mut f = flux.clone();
    let premiere = f[feuilles[0] + 4..feuilles[0] + 8].to_vec();
    f[feuilles[1] + 4..feuilles[1] + 8].copy_from_slice(&premiere);
    let mut assaini = f.clone();
    assainir_flux_xls(&mut assaini).unwrap();
    let (avant, apres) = (types(&f), types(&assaini));
    assert_eq!(avant.iter().filter(|t| **t == 0x0018).count(), 1);
    assert_eq!(apres.iter().filter(|t| **t == 0x0018).count(), 0, "nom retiré");
    assert_eq!(apres.iter().filter(|t| **t == 0x0085).count(), 1, "seule la première feuille reste");
    assert_eq!(avant.len(), apres.len(), "positions inchangées");
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &f)])).unwrap().len(), 1);

    let xor = enr(0x002F, &[0, 0, 0x34, 0x12, 0x78, 0x56]);
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[xor]);
    assert_eq!(lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err(), MSG_PROTEGE);
}

// ── Revue données, cycle 1 ──────────────────────────────────────────────────

/// Une échéance du suivi médical recopiée sous la liste ne fait pas de lignes en erreur, ni un
/// refus pour trop de lignes ; sur une ligne remplie, elle est lue même si elle précède dans le
/// fichier la seule autre colonne remplie.
#[test]
fn echeance_seule_recopiee_sous_la_liste_ignoree() {
    let mut donnees = vec![
        ligne_complete(3),
        // Échéance avant la seule autre colonne remplie (mise à jour de la visite).
        (4, vec![(18, nombre(3.0)), (20, date(2025, 2, 1))]),
    ];
    donnees.extend((5..=LIGNES_MAX as u32 + 10).map(|l| (l, vec![(18, nombre(2.0))])));
    let lignes = lire(&classeur(donnees));
    assert_eq!(lignes.iter().map(|l| l.numero).collect::<Vec<_>>(), vec![3, 4]);
    assert_eq!(lignes[1].cellules[C_VISITE_ECHEANCE], Valeur::Entier(3));
    let conn = base();
    let a = analyser(&conn, 1, &lignes, auj()).unwrap();
    assert_eq!(a.a_importer.len(), 1, "{:?}", a.lignes);
    // Ligne 4 : sans nom ni prénom, en erreur pour ces seules colonnes (l'échéance est gardée).
    assert_eq!(statut(&a, 4).erreurs.len(), 2, "{:?}", statut(&a, 4));

    // Seule l'échéance : borne propre, sans tout garder en mémoire.
    let mut collecte = Collecte::new(false);
    for l in 0..ECHEANCES_SEULES_MAX as u32 {
        collecte.ajouter(2 + l, C_VISITE_ECHEANCE as u32, &DataRef::Float(2.0)).unwrap();
    }
    assert_eq!(
        collecte.ajouter(2 + ECHEANCES_SEULES_MAX as u32, C_VISITE_ECHEANCE as u32, &DataRef::Float(2.0)).unwrap_err(),
        MSG_DECOMPRESSE
    );
    assert!(collecte.lignes.is_empty());
    // Une échéance en texte long n'est pas gardée (jamais une durée lisible).
    let mut collecte = Collecte::new(false);
    let long = "2".repeat(40);
    collecte.ajouter(2, C_VISITE_ECHEANCE as u32, &DataRef::String(long)).unwrap();
    assert_eq!(collecte.echeances.get(&2), Some(&Valeur::TropLong));
}

#[test]
fn date_d_habilitation_avant_la_naissance_refusee() {
    let conn = base();
    let a = analyse(
        &conn,
        &classeur(vec![
            (3, vec![(0, p("N")), (1, p("Avant")), (3, date(1990, 5, 1)), (12, date(1990, 4, 30))]),
            (4, vec![(0, p("N")), (1, p("Jour")), (3, date(1990, 5, 1)), (20, date(1990, 5, 1))]),
            (5, vec![(0, p("N")), (1, p("SansNaissance")), (12, date(1950, 1, 1))]),
        ]),
    );
    let l = statut(&a, 3);
    assert_eq!(l.statut, STATUT_ERREUR);
    assert_eq!(l.erreurs[0].colonne, "DATE FORMATION (antérieure) (formation RP travailleurs)");
    assert!(l.erreurs[0].message.contains("antérieure à la date de naissance"), "{l:?}");
    assert_eq!(statut(&a, 4).statut, STATUT_A_IMPORTER);
    assert_eq!(statut(&a, 5).statut, STATUT_A_IMPORTER);
}

#[test]
fn numero_entier_trop_long_pour_excel_signale() {
    assert!(lire_texte(&Valeur::Decimal(1.234_567_890_123_456e15)).unwrap_err().contains("saisissez-le comme texte"));
    assert!(lire_texte(&Valeur::Decimal(12.5)).unwrap_err().contains("nombre à virgule"));
}

#[test]
fn en_tete_avec_indicateur_ordinal_et_merm_en_toutes_lettres() {
    assert_eq!(normaliser_en_tete("Nº sécu"), normaliser_en_tete("N° sécu"));
    assert_eq!(fonction_reconnue("Manipulateur en électroradiologie médicale"), Some("MERM"));
    assert_eq!(fonction_reconnue("manipulatrice en electroradiologie medicale"), Some("MERM"));
}

/// Travailleur saisi à l'écran avec les mêmes valeurs : fiche, puis habilitation enregistrée
/// par la requête de `habilitation_update`, avec le délai d'alerte affiché par l'écran.
fn saisie_a_l_ecran(conn: &rusqlite::Connection, nom: &str, t: &TravailleurImporte, delai: i64) -> i64 {
    conn.execute(
        "INSERT INTO travailleur (etablissement_id, nom, prenom, fonction, date_naissance, numero_securite_sociale, categorie_reglementaire, numero_suivi_medical, numero_porteur_dosimetrie_passive) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![nom, t.prenom, t.fonction, t.date_naissance, t.nss, t.categorie, t.carte_suivi, t.landauer],
    )
    .unwrap();
    let id = conn.last_insert_rowid();
    if t.formation_patients.is_none() && t.formation_travailleurs.is_none() && t.visite_medicale.is_none() {
        return id;
    }
    crate::commands::habilitation::check_habilitation_bornes(t.visite_medicale.as_deref(), None, t.visite_duree_mois, &[("d", Some(delai))])
        .unwrap();
    conn.execute(
        crate::commands::habilitation::SQL_HABILITATION_UPDATE,
        rusqlite::params![id, t.formation_travailleurs, t.formation_patients, t.visite_medicale, t.visite_duree_mois, None::<String>, delai, delai, delai],
    )
    .unwrap();
    id
}

/// Revue données, cycle 1 : un travailleur importé a les mêmes dates, la même durée de visite (donc
/// les mêmes échéances) et le même statut que s'il avait été saisi à l'écran avec ces valeurs.
#[test]
fn import_identique_a_une_saisie_a_l_ecran() {
    let mut conn = base();
    // Statut calculé au jour réel : dates relatives au jour du poste.
    let jour = aujourd_hui();
    let il_y_a = |mois: u32| {
        let d = jour.checked_sub_months(chrono::Months::new(mois)).unwrap();
        X::Nombre(serie(d.year(), d.month(), d.day()), STYLE_DATE)
    };
    let octets = classeur(vec![
        // À jour : visite il y a 6 mois tous les 2 ans, formations récentes.
        (3, vec![(0, p("A")), (1, p("Ajour")), (3, date(1980, 1, 1)), (7, il_y_a(12)), (12, il_y_a(6)), (17, il_y_a(6)), (18, nombre(2.0))]),
        // Visite annuelle dépassée, formation travailleurs dépassée (plus de 3 ans).
        (4, vec![(0, p("B")), (1, p("Retard")), (12, il_y_a(40)), (17, il_y_a(13)), (18, nombre(1.0))]),
        // Visite il y a 13 mois (mise à jour seule), échéance vide : 12 mois, dépassée.
        (5, vec![(0, p("C")), (1, p("Vide")), (20, il_y_a(13))]),
        // Visite il y a 13 mois, tous les 2 ans : valide.
        (6, vec![(0, p("D")), (1, p("Deux")), (17, il_y_a(13)), (18, p("2 ans"))]),
        // Sans aucune date.
        (7, vec![(0, p("E")), (1, p("Rien"))]),
    ]);
    let (apercu, attente) = analyser_classeur(&conn, 1, lire(&octets), jour).unwrap();
    let a = analyser(&conn, 1, &attente.lignes, jour).unwrap();
    assert_eq!(appliquer(&mut conn, &attente, 1, apercu.a_importer).unwrap(), 5);
    type Dates = Option<(Option<String>, Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>, Option<String>)>;
    let dates = |conn: &rusqlite::Connection, id: i64| -> Dates {
        use rusqlite::OptionalExtension;
        conn.query_row(
            "SELECT formation_rp_travailleurs_date, formation_rp_patients_date, visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption, dosimetrie_passive_date, dosimetrie_operationnelle_date FROM habilitation WHERE travailleur_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()
        .unwrap()
    };
    // Sans appareil affecté, compétences comptées valides dès qu'une habilitation existe.
    let statuts = ["partielle", "partielle", "partielle", "partielle", "non_validee"];
    assert_eq!(a.a_importer.len(), statuts.len());
    for ((_, t), attendu) in a.a_importer.iter().zip(statuts) {
        let importe: i64 =
            conn.query_row("SELECT id FROM travailleur WHERE prenom = ?1 AND nom = ?2", [&t.prenom, &t.nom], |r| r.get(0)).unwrap();
        let saisi = saisie_a_l_ecran(&conn, &format!("{}-ecran", t.nom), t, 3);
        assert_eq!(dates(&conn, importe), dates(&conn, saisi), "{}", t.prenom);
        let statut_importe = crate::commands::habilitation::statut_travailleur(&conn, importe).unwrap();
        let statut_saisi = crate::commands::habilitation::statut_travailleur(&conn, saisi).unwrap();
        assert_eq!(serde_json::to_value(&statut_importe).unwrap(), serde_json::to_value(&statut_saisi).unwrap(), "{}", t.prenom);
        assert_eq!(statut_importe.statut, attendu, "{}", t.prenom);
    }
    // Visite « tous les 2 ans » valide, « tous les ans » (ou échéance vide) dépassée.
    let details = |prenom: &str| {
        let id: i64 =
            conn.query_row("SELECT id FROM travailleur WHERE prenom = ?1 AND nom NOT LIKE '%-ecran'", [prenom], |r| r.get(0)).unwrap();
        let d = crate::commands::habilitation::statut_travailleur(&conn, id).unwrap().details;
        (d.visite_med_ok, d.formation_rp_ok, d.formation_rp_patients_ok)
    };
    assert_eq!(details("Ajour"), (true, true, true));
    assert_eq!(details("Retard"), (false, false, false));
    assert_eq!(details("Vide"), (false, false, false));
    assert_eq!(details("Deux"), (true, false, false));
}

// ── Revue sécurité, cycle 2 ─────────────────────────────────────────────────

/// Revue sécurité, cycle 2 (MAJEUR) : un texte partagé de plusieurs Mo cité par des centaines de
/// milliers de cellules des lignes 1 et 2 était recopié pour chacune (des centaines de Go :
/// l'application s'arrêtait faute de mémoire), et parcouru en entier pour chaque cellule de
/// données (des heures de calcul). Fichier de quelques dizaines de Ko une fois compressé.
#[test]
fn texte_partage_enorme_cite_partout_borne_en_memoire_et_en_temps() {
    let enorme = format!("Zyxwsecret{}", "a".repeat(2_000_000));
    let cite = || X::Brute("s", "0".into());
    // Lignes 1 et 2 : la même cellule répétée, citant le texte énorme (indice 0).
    let mut l1 = vec![(0, p(&enorme))];
    l1.extend((0..100_000).map(|_| (0, cite())));
    let mut l2 = vec![(1, cite())];
    l2.extend((0..100_000).map(|_| (1, cite())));
    let donnees = (3, (0..200_000).map(|i| (i % 2, cite())).collect::<Vec<_>>());
    let octets = classeur_brut(vec![(1, l1), (2, l2), donnees]);
    assert!((octets.len() as u64) < TAILLE_MAX, "fichier petit");
    let debut = Instant::now();
    let e = lire_classeur(&octets).unwrap_err();
    assert!(debut.elapsed() < Duration::from_secs(30), "lecture trop longue : {:?}", debut.elapsed());
    assert!(e.starts_with(MODELE) && !e.contains("Zyxw"), "{e}");

    // Au modèle : les cellules de données qui citent le texte énorme sont « trop longues ».
    let mut lignes = vec![(3, vec![(0, p(&enorme))])];
    lignes.extend(en_tete_modele());
    lignes.push((3, (0..200_000).map(|_| (1, cite())).collect()));
    let octets = classeur_brut(lignes);
    let debut = Instant::now();
    let lues = lire(&octets);
    assert!(debut.elapsed() < Duration::from_secs(30), "lecture trop longue : {:?}", debut.elapsed());
    assert_eq!(lues.len(), 1);
    assert_eq!(lues[0].cellules[C_NOM], Valeur::TropLong);
    assert_eq!(lues[0].cellules[C_PRENOM], Valeur::TropLong);
}

/// Revue sécurité, cycle 2 : les textes gardés (en-têtes, colonnes importées) sont bornés au total,
/// même quand un seul texte partagé est cité par toutes les cellules.
#[test]
fn textes_gardes_bornes_au_total() {
    let long = "x".repeat(CELLULE_MAX - 1);
    // L'échéance (32 caractères au plus) n'est pas gardée en texte long.
    let rangs = TEXTES_GARDES_MAX / ((COLONNES_IMPORTEES.len() - 1) * long.len()) + 2;
    assert!(rangs < LIGNES_MAX);
    let lignes: Vec<_> =
        (0..rangs as u32).map(|i| (3 + i, COLONNES_IMPORTEES.iter().map(|c| (*c as u32, p(&long))).collect())).collect();
    assert_eq!(lire_classeur(&classeur(lignes)).unwrap_err(), MSG_DECOMPRESSE);
    // Une liste ordinaire de 5000 travailleurs en est loin.
    let lignes: Vec<_> = (0..LIGNES_MAX as u32)
        .map(|i| {
            let (n, mut c) = ligne_complete(3 + i);
            c[1] = (1, p(&format!("Marie{n}")));
            (n, c)
        })
        .collect();
    let octets = classeur(lignes);
    // Revue sécurité, cycle 5 : mémoire et durée bornées pour une liste ordinaire complète.
    let (lu, pic, duree) = lecture_mesuree(&octets);
    assert_eq!(lu, Ok(LIGNES_MAX));
    assert!(pic < 128 * MO && duree < Duration::from_secs(20), "{} Mo, {duree:?}", pic / MO);
}

/// Revue sécurité, cycle 2 : une cellule des lignes 1 et 2 répétée à la même position remplace la
/// précédente (un seul texte gardé par colonne), et un texte trop long n'est jamais cité.
#[test]
fn en_tete_repete_ou_trop_long() {
    let mut lignes = en_tete_modele();
    lignes[1].1.push((0, p("NOM")));
    lignes.push(ligne_complete(3));
    assert_eq!(lire(&classeur_brut(lignes)).len(), 1);
    let mut lignes = en_tete_modele();
    lignes[1].1[0] = (0, p(&format!("Zyxw{}", "b".repeat(EN_TETE_OCTETS_MAX))));
    let e = lire_classeur(&classeur_brut(lignes)).unwrap_err();
    assert!(e.contains("colonne A") && !e.contains("Zyxw") && !e.contains("bbbb"), "{e}");
}

fn classeur_brut(lignes: Vec<(u32, Vec<(u32, X)>)>) -> Vec<u8> {
    ecrire_classeur(&[feuille("F", lignes)]).unwrap()
}

/// Revue sécurité, cycle 2 : une panique pendant la lecture n'écrit pas son message (il pourrait
/// reprendre un texte du fichier) ; le fil retrouve ensuite le crochet normal.
#[test]
fn panique_pendant_la_lecture_sans_trace() {
    assert!(!panique_muette());
    let r = sans_trace_de_panique(|| {
        assert!(panique_muette());
        panic!("Zyxw texte du fichier")
    });
    assert!(r.is_err());
    assert!(!panique_muette());
    let r = sans_trace_de_panique(|| {
        let _ = sans_trace_de_panique(|| ());
        panique_muette()
    });
    assert_eq!(r.ok(), Some(true));
    assert!(!panique_muette());
}

/// Valeurs piégées pour la colonne `col`, en .xlsx et en .xls : chacune porte un marqueur
/// (« QX<col>Z », chiffres 777…, années 2099 et 1777, 31/02).
fn pieges(col: u32) -> Vec<(X, Xc)> {
    let marque = format!("QX{col:02}Z");
    let texte = |s: String| (p(&s), tx(&s));
    let virgule = 777_000.0 + f64::from(col) + 0.25;
    let enorme = 7_770_000_000_000_000_000.0 + f64::from(col);
    vec![
        texte(marque.clone()),
        texte(format!("{marque}\tq")),
        texte(format!("{marque}{}", "y".repeat(120))),
        texte(format!("{marque}{}", "y".repeat(CELLULE_MAX))),
        (nombre(virgule), Xc::Nombre(virgule, 0)),
        (nombre(enorme), Xc::Nombre(enorme, 0)),
        (date(2099, 7, 7), date_xls(2099, 7, 7)),
        (date(1777, 7, 7), date_xls(1777, 7, 7)),
        texte(format!("{marque}/07/1977")),
        texte("31/02/1977".to_string()),
    ]
}

/// Aucun marqueur dans ce texte.
fn sans_marqueur(texte: &str) {
    for m in ["QX", "777", "2099", "31/02", "yyyy", "2850375", "Zyxw"] {
        assert!(!texte.contains(m), "marqueur {m} dans : {texte}");
    }
}

/// Aucun marqueur dans l'aperçu, hors nom et prénom de chaque ligne (montrés par décision), qui
/// ne montrent que leur propre colonne.
fn verifier_apercu_sans_marqueur(apercu: &ApercuImportTravailleurs) {
    for l in &apercu.lignes {
        for (champ, propre) in [(&l.nom, "QX00Z"), (&l.prenom, "QX01Z")] {
            assert!(!champ.replace(propre, "").contains("QX"), "autre colonne dans le nom ou le prénom : {champ}");
        }
        let mut copie = l.clone();
        copie.nom.clear();
        copie.prenom.clear();
        sans_marqueur(&serde_json::to_string(&copie).unwrap());
    }
    let mut copie = apercu.clone();
    copie.lignes.clear();
    // Le jeton est un identifiant aléatoire tiré par l'application (jamais du fichier) : ses
    // chiffres peuvent contenir « 777 » ou « 2099 » par hasard (test instable en CI). Il est
    // vérifié à part : uniquement des chiffres hexadécimaux et des tirets, aucun texte du fichier.
    assert!(
        !copie.jeton.is_empty() && copie.jeton.chars().all(|c| c.is_ascii_hexdigit() || c == '-'),
        "jeton inattendu : {}",
        copie.jeton
    );
    copie.jeton.clear();
    sans_marqueur(&serde_json::to_string(&copie).unwrap());
}

/// Revue sécurité, cycle 2 : garde structurelle. Chaque cellule des 26 colonnes reçoit tour à tour
/// des valeurs piégées (texte, tabulation, trop long, nombre à virgule, entier énorme, date future
/// ou ancienne, date illisible ou inexistante), en .xlsx et en .xls ; ni l'aperçu (hors nom et
/// prénom de sa ligne), ni un refus de l'application, ni un refus de lecture ne reprend un
/// marqueur. Même chose pour des marqueurs écrits à chaque colonne des lignes 1 et 2.
#[test]
fn aucune_valeur_du_fichier_dans_les_messages() {
    let nb = pieges(0).len();
    // Ligne 3 + v : variante v dans toutes les colonnes ; puis une ligne valide et son double.
    let mut xlsx = Vec::new();
    let mut xls = Vec::new();
    for v in 0..nb {
        let numero = 3 + v as u32;
        let (cx, cl): (Vec<_>, Vec<_>) = (0..NB_COLONNES as u32)
            .map(|c| {
                let (a, b) = pieges(c).swap_remove(v);
                ((c, a), (c, b))
            })
            .unzip();
        xlsx.push((numero, cx));
        xls.push((numero, cl));
    }
    let suite = 3 + nb as u32;
    xlsx.push(ligne_complete(suite));
    xlsx.push(ligne_complete(suite + 1));
    xls.push(ligne_xls(suite));
    xls.push(ligne_xls(suite + 1));
    // Un travailleur de la base porte le même n° de sécurité sociale que les deux lignes valides.
    let conn = base();
    conn.execute(
        "INSERT INTO travailleur (etablissement_id, nom, prenom, numero_securite_sociale) VALUES (1, 'Base', 'Base', ?1)",
        [nss("2850375123456")],
    )
    .unwrap();
    for octets in [classeur(xlsx), classeur_xls(xls, false)] {
        let lignes = lire(&octets);
        let (apercu, attente) = analyser_classeur(&conn, 1, lignes, auj()).unwrap();
        assert_eq!(apercu.erreurs, nb, "{:?}", apercu.lignes);
        assert_eq!(apercu.deja_presents, 2);
        verifier_apercu_sans_marqueur(&apercu);
        // Application refusée (autre établissement, base différente) : messages sans valeur.
        let mut autre = base();
        sans_marqueur(&appliquer(&mut autre, &attente, 2, 0).unwrap_err());
        sans_marqueur(&appliquer(&mut autre, &attente, 1, 99).unwrap_err());
    }
    // Marqueurs dans les lignes 1 et 2, à chaque colonne : refus sans aucun marqueur.
    for col in 0..=NB_COLONNES as u32 {
        for v in 0..nb {
            for ligne in [0usize, 1] {
                let (a, b) = pieges(col).swap_remove(v);
                let mut lignes = en_tete_modele();
                lignes[ligne].1.retain(|(c, _)| *c != col);
                lignes[ligne].1.push((col, a));
                let e = lire_classeur(&classeur_brut(lignes)).unwrap_err();
                assert!(e.starts_with(MODELE), "{e}");
                sans_marqueur(&e);
                let mut cellules: FeuilleXls =
                    en_tete_xls().into_iter().filter(|(l, c, _)| !(*l as usize == ligne && *c == col)).collect();
                cellules.push((ligne as u32, col, b));
                let flux = flux_xls(&[("F", cellules)], false, &[]);
                let e = lire_classeur(&composite(&[("/Workbook", &flux)])).unwrap_err();
                assert!(e.starts_with(MODELE), "{e}");
                sans_marqueur(&e);
            }
        }
    }
}

// ── Amplification dans l'analyseur à l'ouverture (revue sécurité, cycle 3) ──

/// Mémoire (pic des allocations du fil, analyseur compris) et durée de la lecture d'un classeur.
fn lecture_mesuree(octets: &[u8]) -> (Result<usize, String>, i64, Duration) {
    let debut = Instant::now();
    let (r, pic) = crate::commands::sauvegarde_flux::memoire::pic_pendant(|| lire_classeur(octets).map(|l| l.len()));
    (r, pic, debut.elapsed())
}

const MO: i64 = 1_000_000;

/// Lecture refusée comme classeur anormal, vite et sans allouer plus de 64 Mo.
fn refuse_borne(octets: &[u8], cas: &str) {
    assert!((octets.len() as u64) < TAILLE_MAX, "{cas} : fichier petit");
    let (r, pic, duree) = lecture_mesuree(octets);
    assert_eq!(r, Err(MSG_DECOMPRESSE.to_string()), "{cas}");
    assert!(pic < 64 * MO, "{cas} : {} Mo alloués", pic / MO);
    assert!(duree < Duration::from_secs(30), "{cas} : {duree:?}");
}

/// Lecture acceptée (une ligne de données), vite et sans allouer plus de `budget` Mo.
fn lu_borne(octets: &[u8], budget: i64, cas: &str) {
    let (r, pic, duree) = lecture_mesuree(octets);
    assert_eq!(r, Ok(1), "{cas}");
    assert!(pic < budget * MO, "{cas} : {} Mo alloués", pic / MO);
    assert!(duree < Duration::from_secs(30), "{cas} : {duree:?}");
}

/// Classeur au modèle (une ligne de données) dont ces parties sont remplacées ou ajoutées.
fn avec_parties(parties: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let octets = classeur(lignes);
    let mut sortie = Vec::new();
    {
        let mut src = zip::ZipArchive::new(Cursor::new(&octets)).unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(&mut sortie));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for i in 0..src.len() {
            let mut f = src.by_index(i).unwrap();
            let nom = f.name().unwrap().to_string();
            let mut contenu = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut contenu).unwrap();
            if let Some((_, c)) = parties.iter().find(|(n, _)| *n == nom) {
                contenu = c.clone();
            }
            z.start_file(nom, o).unwrap();
            z.write_all(&contenu).unwrap();
        }
        for (n, c) in parties {
            if src.by_name(n).is_err() {
                z.start_file(*n, o).unwrap();
                z.write_all(c).unwrap();
            }
        }
        z.finish().unwrap();
    }
    sortie
}

fn styles_xml(formats: &str, polices: &str, xfs: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><numFmts>{formats}</numFmts><fonts>{polices}</fonts><fills><fill/></fills><borders><border/></borders><cellXfs>{xfs}</cellXfs></styleSheet>"
    )
    .into_bytes()
}

/// Revue sécurité, cycle 3 (MAJEUR) : à l'ouverture d'un .xlsx, l'analyseur recopie pour chaque
/// style (`xf`) le nom de police et le format de nombre qu'il cite, et parcourt ce format. Un format
/// d'1 Mo cité par 20 000 styles (fichier de quelques Ko) faisait allouer 20 Go (200 styles : 200 Mo
/// et 6 s mesurés avant la correction) ; des centaines de milliers de styles vides, des Go.
#[test]
fn xlsx_styles_recopies_par_l_analyseur_bornes() {
    let enorme = format!("Zyxw{}", "0".repeat(1_000_000));
    let format_enorme = format!("<numFmt numFmtId=\"164\" formatCode=\"{enorme}\"/>");
    let s = styles_xml(&format_enorme, "<font/>", &"<xf numFmtId=\"164\"/>".repeat(20_000));
    refuse_borne(&avec_parties(&[("xl/styles.xml", s)]), "format de nombre cité par chaque style");
    let police = format!("<font><name val=\"{enorme}\"/></font>");
    let s = styles_xml("", &police, &"<xf fontId=\"0\"/>".repeat(20_000));
    refuse_borne(&avec_parties(&[("xl/styles.xml", s)]), "nom de police cité par chaque style");
    let s = styles_xml("", "<font/>", &"<xf/>".repeat(XLSX_STYLES_MAX + 1));
    refuse_borne(&avec_parties(&[("xl/styles.xml", s)]), "styles vides");
    let s = styles_xml("", &"<font/>".repeat(XLSX_STYLES_MAX + 1), "<xf/>");
    refuse_borne(&avec_parties(&[("xl/styles.xml", s)]), "polices vides");
    // Préfixe : compté. Dans une partie que le modèle n'utilise pas : jamais lue (revue sécurité,
    // cycle 5, liste blanche ; les cycles 3 et 4 la mesuraient et la refusaient).
    let s = styles_xml("", "<font/>", &"<x:xf/>".repeat(XLSX_STYLES_MAX + 1));
    refuse_borne(&avec_parties(&[("xl/styles.xml", s.clone())]), "styles préfixés");
    lu_borne(&avec_parties(&[("xl/autre.xml", s)]), 64, "styles dans une partie inutile");

    // Au plafond : lu, mémoire bornée.
    let s = styles_xml("", "<font/>", &"<xf/>".repeat(XLSX_STYLES_MAX));
    lu_borne(&avec_parties(&[("xl/styles.xml", s)]), 64, "styles au plafond");
    let format = format!("<numFmt numFmtId=\"164\" formatCode=\"{}\"/>", "0".repeat(1000));
    let n = XLSX_RECOPIES_MAX / 1100;
    let s = styles_xml(&format, "<font/>", &"<xf numFmtId=\"164\"/>".repeat(n));
    lu_borne(&avec_parties(&[("xl/styles.xml", s)]), 128, "recopies au plafond");
    // Classeur réel chargé : 60 000 styles, formats de 255 caractères et noms de 31 (maximums
    // d'Excel).
    let format = format!("<numFmt numFmtId=\"164\" formatCode=\"{}\"/>", "0".repeat(255));
    let police = format!("<font><name val=\"{}\"/></font>", "C".repeat(31));
    let s = styles_xml(&format, &police, &"<xf numFmtId=\"164\" fontId=\"0\"/>".repeat(60_000));
    lu_borne(&avec_parties(&[("xl/styles.xml", s)]), 128, "styles d'un classeur réel chargé");
}

fn classeur_xml(feuilles: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"F\" sheetId=\"1\" r:id=\"rId1\"/>{feuilles}</sheets></workbook>"
    )
    .into_bytes()
}

fn liens_xml(cible: &str) -> Vec<u8> {
    let t = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    format!(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{t}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId9\" Type=\"{t}/worksheet\" Target=\"{cible}\"/><Relationship Id=\"rId8\" Type=\"{t}/styles\" Target=\"styles.xml\"/></Relationships>"
    )
    .into_bytes()
}

/// Revue sécurité, cycle 3 (MAJEUR) : l'analyseur recopie, pour chaque feuille déclarée, le chemin
/// du classeur suivi de celui de la feuille. Un chemin d'1 Mo cité par des milliers de feuilles
/// (fichier de quelques Ko) faisait allouer des Go (200 feuilles : 200 Mo mesurés). Comme pour le
/// .xls (mêmes bornes, décision 7) : 100 feuilles au plus.
#[test]
fn xlsx_feuilles_et_chemins_bornes() {
    let enorme = format!("Zyxw{}", "a".repeat(1_000_000));
    let feuilles = |n: usize| (0..n).map(|i| format!("<sheet name=\"G{i}\" sheetId=\"{}\" r:id=\"rId9\"/>", i + 2)).collect::<String>();
    let f = avec_parties(&[("xl/workbook.xml", classeur_xml(&feuilles(20_000))), ("xl/_rels/workbook.xml.rels", liens_xml(&enorme))]);
    refuse_borne(&f, "chemin énorme cité par chaque feuille");
    let f = avec_parties(&[("xl/workbook.xml", classeur_xml(&feuilles(50))), ("xl/_rels/workbook.xml.rels", liens_xml(&enorme))]);
    refuse_borne(&f, "chemin énorme, 50 feuilles");
    let f = avec_parties(&[
        ("xl/workbook.xml", classeur_xml(&feuilles(XLS_FEUILLES_MAX))),
        ("xl/_rels/workbook.xml.rels", liens_xml("worksheets/sheet9.xml")),
    ]);
    refuse_borne(&f, "101 feuilles");
    let f = avec_parties(&[
        ("xl/workbook.xml", classeur_xml(&feuilles(XLS_FEUILLES_MAX - 1))),
        ("xl/_rels/workbook.xml.rels", liens_xml("worksheets/sheet9.xml")),
    ]);
    lu_borne(&f, 64, "100 feuilles");
}

/// Revue sécurité, cycle 3 : l'analyseur garde tous les textes partagés dès l'ouverture, même
/// vides (24 octets chacun pour 5 octets de XML) : 2 000 000 au plus.
#[test]
fn xlsx_textes_partages_vides_bornes() {
    // Table du modèle (en-têtes et ligne de données) suivie de textes vides, jusqu'à `total`.
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let mut archive = zip::ZipArchive::new(Cursor::new(classeur(lignes))).unwrap();
    let mut modele = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("xl/sharedStrings.xml").unwrap(), &mut modele).unwrap();
    let deja = modele.matches("<si>").count();
    let table = |total: usize| modele.replacen("</sst>", &format!("{}</sst>", "<si/>".repeat(total - deja)), 1).into_bytes();
    refuse_borne(&avec_parties(&[("xl/sharedStrings.xml", table(XLSX_TEXTES_PARTAGES_MAX + 1))]), "textes partagés vides");
    lu_borne(&avec_parties(&[("xl/sharedStrings.xml", table(XLSX_TEXTES_PARTAGES_MAX))]), 128, "textes partagés au plafond");
}

/// Enregistrement Label (0x0204, ligne, colonne, xf, puis texte) annonçant `cch` caractères d'un
/// octet, suivi de `presents` octets.
fn label_annonce(ligne: u32, col: u32, cch: u16, presents: usize) -> Vec<u8> {
    let mut d = (ligne as u16).to_le_bytes().to_vec();
    d.extend((col as u16).to_le_bytes());
    d.extend(0u16.to_le_bytes());
    d.extend(cch.to_le_bytes());
    d.push(0);
    d.extend(vec![b'x'; presents]);
    enr(0x0204, &d)
}

/// Revue sécurité, cycle 3 (MAJEUR) : pour le texte d'une cellule .xls (Label, RString, String),
/// l'analyseur réserve la longueur annoncée (jusqu'à 65 535) et la garde avec la cellule, puis la
/// copie de la feuille est effacée en entier : 2000 cellules annonçant 65 535 caractères pour un
/// seul présent allouaient 134 Mo (fichier de 45 Ko) ; un fichier de 10 Mo, des dizaines de Go.
#[test]
fn xls_texte_annonce_plus_long_que_present_borne() {
    let cellules = feuille_xls(vec![ligne_xls(3)]);
    let mut flux = flux_xls(&[("Travailleurs", cellules)], false, &[]);
    let fin = flux.len() - 4;
    let labels: Vec<u8> = (0..50_000u32).flat_map(|i| label_annonce(10 + i / 200, 30 + i % 200, 0xFFFF, 1)).collect();
    flux.splice(fin..fin, labels);
    let f = composite(&[("/Workbook", &flux)]);
    lu_borne(&f, 64, "textes annoncés plus longs que présents");

    // La longueur annoncée est ramenée aux octets présents ; un texte réel n'est pas touché.
    let mut flux = bof_xls(0x0005);
    let reel = label_annonce(0, 0, 3, 3);
    flux.extend(&reel);
    flux.extend(label_annonce(1, 0, 0xFFFF, 1));
    let mut riche = label_annonce(2, 0, 500, 4);
    riche[..2].copy_from_slice(&0x00D6u16.to_le_bytes());
    flux.extend(&riche);
    let mut chaine = 0xFFFFu16.to_le_bytes().to_vec();
    chaine.extend([1, b'a', 0]);
    flux.extend(enr(0x0207, &chaine));
    flux.extend(enr(0x0204, &[0, 0, 0, 0, 0, 0, 9])); // trop court pour la longueur : inchangé
    let avant = flux.clone();
    let _ = assainir_flux_xls(&mut flux);
    let pos = enregistrements(&avant);
    let cch = |f: &[u8], p: usize, off: usize| u16::from_le_bytes([f[p + 4 + off], f[p + 5 + off]]);
    assert_eq!(cch(&flux, pos[1].0, 6), 3, "texte réel inchangé");
    assert_eq!(cch(&flux, pos[2].0, 6), 2, "Label : octets présents (indicateur + 1)");
    assert_eq!(cch(&flux, pos[3].0, 6), 5, "RString");
    assert_eq!(cch(&flux, pos[4].0, 0), 3, "String");
    assert_eq!(flux[pos[5].0..], avant[pos[5].0..], "enregistrement trop court inchangé");
    assert_eq!(flux.len(), avant.len(), "positions inchangées");
}

// ── Bornes de bout en bout de ce que reçoit l'analyseur (revue sécurité, cycle 4) ──

/// CRC-32 (zip) d'un contenu.
fn crc32_zip(d: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Zip écrit à la main : une seule donnée compressée (`donnees`, qui décompresse en `sortie`),
/// citée par `n` entrées du répertoire central, toutes à la même position.
fn zip_donnees_partagees(n: usize, donnees: &[u8], sortie: &[u8]) -> Vec<u8> {
    let crc = crc32_zip(sortie);
    let mut z = Vec::new();
    let nom = b"xl/a.xml";
    z.extend(0x0403_4b50u32.to_le_bytes());
    z.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
    z.extend(crc.to_le_bytes());
    z.extend((donnees.len() as u32).to_le_bytes());
    z.extend((sortie.len() as u32).to_le_bytes());
    z.extend((nom.len() as u16).to_le_bytes());
    z.extend(0u16.to_le_bytes());
    z.extend(nom);
    z.extend(donnees);
    let debut_central = z.len();
    for i in 0..n {
        let nom = format!("p{i}.xml");
        z.extend(0x0201_4b50u32.to_le_bytes());
        z.extend([20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        z.extend(crc.to_le_bytes());
        z.extend((donnees.len() as u32).to_le_bytes());
        z.extend((sortie.len() as u32).to_le_bytes());
        z.extend((nom.len() as u16).to_le_bytes());
        z.extend([0u8; 16]);
        z.extend(nom.as_bytes());
    }
    let taille_central = z.len() - debut_central;
    z.extend(0x0605_4b50u32.to_le_bytes());
    z.extend([0u8; 4]);
    z.extend((n as u16).to_le_bytes());
    z.extend((n as u16).to_le_bytes());
    z.extend((taille_central as u32).to_le_bytes());
    z.extend((debut_central as u32).to_le_bytes());
    z.extend(0u16.to_le_bytes());
    z
}

/// Revue sécurité, cycle 4 (MAJEUR) : 2000 entrées du répertoire central citant les mêmes 10 Mo
/// de blocs compressés vides (qui ne décompressent rien) faisaient tout décompresser 2000 fois à
/// chaque lecture du classeur : 200 entrées, 90 s mesurées avant la correction (2000 : des
/// minutes). Les données compressées ne peuvent plus dépasser le fichier.
#[test]
fn zip_donnees_citees_par_plusieurs_entrees_refusees_sans_les_lire() {
    let mut blocs = Vec::with_capacity(10_000_006);
    for _ in 0..2_000_000 {
        blocs.extend([0u8, 0, 0, 0xFF, 0xFF]);
    }
    blocs.extend([1u8, 1, 0, 0xFE, 0xFF, b'a']);
    let seule = zip_donnees_partagees(1, &blocs, b"a");
    assert_eq!(verifier_zip(&seule), Ok(()), "une seule entrée : décompressée une fois");
    let debut = Instant::now();
    let partagee = zip_donnees_partagees(PARTIES_MAX, &blocs, b"a");
    assert!((partagee.len() as u64) < TAILLE_MAX);
    assert_eq!(verifier_zip(&partagee).unwrap_err(), MSG_ILLISIBLE);
    assert_eq!(lire_classeur(&partagee).unwrap_err(), MSG_ILLISIBLE);
    // Quelques octets cités deux fois : le total reste sous la taille du fichier, accepté.
    assert_eq!(verifier_zip(&zip_donnees_partagees(2, &[3, 0], b"")), Ok(()));
    assert!(debut.elapsed() < Duration::from_secs(5), "{:?}", debut.elapsed());
    // Un classeur ordinaire passe.
    assert_eq!(verifier_zip(&classeur(vec![ligne_complete(3)])), Ok(()));
}

/// Partie XML du classeur au modèle (une ligne de données).
fn partie_du_modele(nom: &str) -> String {
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let mut archive = zip::ZipArchive::new(Cursor::new(classeur(lignes))).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut archive.by_name(nom).unwrap(), &mut s).unwrap();
    s
}

/// Revue sécurité, cycle 4 : l'analyseur garde dès l'ouverture chaque nom défini, chaque lien du
/// classeur et chaque format de nombre (50 à 200 octets pour 25 à 45 octets de XML) : 1 200 000
/// liens vides allouaient 236 Mo, 2 000 000 noms 115 Mo, 1 200 000 formats 159 Mo. Bornés.
#[test]
fn xlsx_noms_liens_et_formats_bornes() {
    let wb = partie_du_modele("xl/workbook.xml");
    let rels = partie_du_modele("xl/_rels/workbook.xml.rels");
    let st = partie_du_modele("xl/styles.xml");
    let noms = |n: usize| {
        let noms: String = (0..n).map(|i| format!("<definedName name=\"n{i}\"/>")).collect();
        wb.replacen("</workbook>", &format!("<definedNames>{noms}</definedNames></workbook>"), 1).into_bytes()
    };
    let liens = |n: usize| {
        let liens: String = (0..n).map(|i| format!("<Relationship Id=\"r{i}\" Type=\"\" Target=\"\"/>")).collect();
        rels.replacen("</Relationships>", &format!("{liens}</Relationships>"), 1).into_bytes()
    };
    let formats = |n: usize| {
        let f: String = (0..n).map(|i| format!("<numFmt numFmtId=\"{}\" formatCode=\"0\"/>", 200 + i)).collect();
        st.replacen("<fonts", &format!("<numFmts>{f}</numFmts><fonts"), 1).into_bytes()
    };
    refuse_borne(&avec_parties(&[("xl/workbook.xml", noms(XLSX_NOMS_LIENS_MAX + 1))]), "noms définis");
    refuse_borne(&avec_parties(&[("xl/_rels/workbook.xml.rels", liens(XLSX_NOMS_LIENS_MAX + 1))]), "liens");
    refuse_borne(&avec_parties(&[("xl/styles.xml", formats(XLSX_STYLES_MAX + 1))]), "formats de nombre");
    lu_borne(&avec_parties(&[("xl/workbook.xml", noms(XLSX_NOMS_LIENS_MAX))]), 64, "noms au plafond");
    lu_borne(&avec_parties(&[("xl/_rels/workbook.xml.rels", liens(XLSX_NOMS_LIENS_MAX - 10))]), 64, "liens au plafond (les autres parties en ont)");
    lu_borne(&avec_parties(&[("xl/styles.xml", formats(XLSX_STYLES_MAX))]), 64, "formats au plafond");
}

/// Table des textes partagés vide suivie de `n` CONTINUE vides.
fn table_et_suites(n: usize) -> Vec<u8> {
    let mut table = enr(0x00FC, &[0u8; 8]);
    for _ in 0..n {
        table.extend(enr(0x003C, &[]));
    }
    table
}

/// Revue sécurité, cycle 4 (MAJEUR) : l'analyseur retire chaque morceau CONTINUE du début de sa
/// liste (temps quadratique). Une table suivie de 100 000 CONTINUE vides (fichier de 400 Ko)
/// prenait 2 s mesurées avant la correction ; 2 500 000 dans un fichier de 10 Mo, une vingtaine
/// de minutes. Au plus `XLS_SUITES_TEXTES_MAX`, toutes tables ensemble.
#[test]
fn xls_suites_des_textes_partages_bornees() {
    let fichier = |tables: &[Vec<u8>]| {
        let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, tables);
        composite(&[("/Workbook", &flux)])
    };
    refuse_borne(&fichier(&[table_et_suites(2_000_000)]), "2 000 000 CONTINUE");
    refuse_borne(&fichier(&[table_et_suites(XLS_SUITES_TEXTES_MAX + 1)]), "une de trop");
    let moitie = table_et_suites(XLS_SUITES_TEXTES_MAX / 2 + 1);
    refuse_borne(&fichier(&[moitie.clone(), moitie]), "réparties sur deux tables");
    let (r, _, duree) = lecture_mesuree(&fichier(&[table_et_suites(XLS_SUITES_TEXTES_MAX)]));
    assert_eq!(r, Ok(1));
    assert!(duree < Duration::from_secs(5), "{duree:?}");
}

/// Revue sécurité, cycle 4 : seuls les enregistrements utiles à la première feuille restent.
/// Une fusion de cellules qui annonce plus de plages qu'elle n'en contient fait paniquer
/// l'analyseur (lecture hors des bornes) : retirée avant, comme les formules partagées, les
/// références externes et les enregistrements inconnus. Lu ici sans filet anti-panique.
#[test]
fn xls_seuls_les_enregistrements_utiles_restent() {
    let globaux = [enr(0x0017, &[0xFF, 0xFF]), enr(0x013D, &[0u8; 64])];
    let mut flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &globaux);
    let fin = flux.len() - 4;
    let ajouts: Vec<u8> = [
        enr(0x00E5, &[0xFF, 0xFF, 0, 0]),             // MergeCells : 65 535 plages annoncées, aucune
        enr(0x04BC, &[0, 0, 9, 0, 0, 3, 0, 1, 0x1E]), // ShrFmla
        enr(0x0221, &[0u8; 20]),                      // Array
        enr(0x1234, &[7u8; 10]),                      // inconnu
    ]
    .concat();
    flux.splice(fin..fin, ajouts);
    let mut assaini = flux.clone();
    assainir_flux_xls(&mut assaini).unwrap();
    assert_eq!(assaini.len(), flux.len(), "positions inchangées");
    for (pos, typ) in enregistrements(&flux) {
        let apres = u16::from_le_bytes([assaini[pos], assaini[pos + 1]]);
        if BIFF_GARDES.contains(&typ) {
            assert_eq!(apres, typ, "gardé : {typ:#06x}");
        } else {
            assert_eq!(apres, 0, "retiré : {typ:#06x}");
        }
    }
    let lignes = lire_xls_verifie(&composite(&[("/Workbook", &flux)])).unwrap();
    assert_eq!(lignes.len(), 1);
    assert_eq!(lignes[0].cellules[0], Valeur::Texte("Dupont".into()));
}

/// Ligne de nombres (MulRk) : ligne, première colonne, (xf, nombre RK) par colonne, dernière.
fn nombres_rk(ligne: u16, premiere: u16, nombres: &[i32], derniere: u16) -> Vec<u8> {
    let mut d = ligne.to_le_bytes().to_vec();
    d.extend(premiere.to_le_bytes());
    for n in nombres {
        d.extend(0u16.to_le_bytes());
        d.extend(((n << 2) | 2).to_le_bytes());
    }
    d.extend(derniere.to_le_bytes());
    enr(0x00BD, &d)
}

/// Revue sécurité, cycle 4 : une ligne de nombres dont la dernière colonne précède la première
/// (ou dont la longueur ne correspond pas) fait calculer l'analyseur hors des bornes (panique en
/// mode test) : refusée avant. Une ligne correcte est lue. Sans filet anti-panique.
#[test]
fn xls_ligne_de_nombres_incoherente_refusee() {
    let avec = |rk: Vec<u8>| {
        let mut flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[]);
        let fin = flux.len() - 4;
        flux.splice(fin..fin, rk);
        composite(&[("/Workbook", &flux)])
    };
    // Ligne 3 du classeur (2 en partant de 0) : remplace les numéros des colonnes 22 à 24.
    let lignes = lire_xls_verifie(&avec(nombres_rk(2, 22, &[111, 222, 333], 24))).unwrap();
    assert_eq!(lignes.len(), 1);
    assert_eq!(lignes[0].cellules[22], Valeur::Entier(111));
    assert_eq!(lignes[0].cellules[23], Valeur::Entier(222));
    for (cas, rk) in [
        ("dernière avant la première", nombres_rk(2, 5, &[], 4)),
        ("toutes les colonnes", nombres_rk(2, 0, &[], 0xFFFF)),
        ("longueur fausse", nombres_rk(2, 1, &[1, 2], 5)),
        ("trop court", enr(0x00BD, &[0, 0, 1])),
    ] {
        assert_eq!(lire_xls_verifie(&avec(rk)).unwrap_err(), MSG_ILLISIBLE, "{cas}");
    }
}

/// Revue sécurité, cycle 4 : le texte d'un format de nombre .xls (réservé à la longueur annoncée)
/// est ramené aux octets présents comme celui des cellules.
#[test]
fn xls_format_de_nombre_longueur_bornee() {
    let mut d = 164u16.to_le_bytes().to_vec();
    d.extend(0xFFFFu16.to_le_bytes());
    d.extend([0, b'0']);
    let mut flux = bof_xls(0x0005);
    flux.extend(enr(0x041E, &d));
    flux.extend(enr(0x000A, &[]));
    let _ = assainir_flux_xls(&mut flux);
    assert_eq!(u16::from_le_bytes([flux[26], flux[27]]), 2, "indicateur + 1 octet présent");
}


// ── Liste blanche de ce que reçoit l'analyseur (revue sécurité, cycle 5) ──

const ESPACE: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const LIENS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Cellule de texte partagé (indice dans `textes`, ajouté au besoin).
fn cellule_partagee(textes: &mut Vec<String>, reference: &str, style: u32, texte: &str) -> String {
    let i = textes.iter().position(|t| t == texte).unwrap_or_else(|| {
        textes.push(texte.to_string());
        textes.len() - 1
    });
    format!("<c r=\"{reference}\" s=\"{style}\" t=\"s\"><v>{i}</v></c>")
}

/// Classeur écrit comme Excel l'enregistre (deux feuilles, thème, propriétés, styles complets,
/// formats de date personnalisés, commentaires, dessin, lien externe, macros, XML personnalisé,
/// chaîne de calcul…), au modèle, avec deux travailleurs.
fn classeur_reel() -> Vec<u8> {
    let mut textes: Vec<String> = Vec::new();
    let mut l1 = String::new();
    for (g, _, _, de, _) in GROUPES {
        let r = format!("{}1", crate::commands::xlsx_ecriture::lettres_colonne(de - 1));
        l1.push_str(&cellule_partagee(&mut textes, &r, 2, g));
    }
    let mut l2 = String::new();
    for (i, e) in EN_TETES.iter().enumerate() {
        let r = format!("{}2", crate::commands::xlsx_ecriture::lettres_colonne(i as u32));
        l2.push_str(&cellule_partagee(&mut textes, &r, 2, e));
    }
    let mut l3 = cellule_partagee(&mut textes, "A3", 0, "Dupont");
    // Prénom en texte en ligne ; date de naissance au format « jj/mm/aaaa » (format 164).
    l3.push_str(&format!(
        "<c r=\"B3\" t=\"inlineStr\"><is><t>Marie</t></is></c>{}<c r=\"D3\" s=\"1\"><v>{}</v></c><c r=\"E3\" s=\"5\"><v>{}</v></c>",
        cellule_partagee(&mut textes, "C3", 0, "Infirmière"),
        serie(1985, 3, 15),
        nss("2850375123456")
    ));
    // Formation patients au format date « [$-40C]j mmmm aaaa » (165) ; suivi médical au format
    // intégré 14 ; échéance par formule (valeur calculée seule) ; catégorie, numéros.
    l3.push_str(&format!(
        "<c r=\"H3\" s=\"4\"><v>{}</v></c><c r=\"R3\" s=\"3\"><v>{}</v></c><c r=\"S3\"><f>1+1</f><v>2</v></c><c r=\"W3\"><v>123456</v></c>{}<c r=\"Z3\" s=\"5\"><v>987654321</v></c>",
        serie(2019, 1, 10),
        serie(2025, 9, 1),
        cellule_partagee(&mut textes, "X3", 0, "A")
    ));
    let l4 = format!(
        "{}{}<c r=\"D4\" s=\"1\"><v>{}</v></c>",
        cellule_partagee(&mut textes, "A4", 0, "Martin"),
        cellule_partagee(&mut textes, "B4", 0, "Paul"),
        serie(1990, 7, 1)
    );
    let ligne = |n: u32, c: &str| format!("<row r=\"{n}\" spans=\"1:26\" x14ac:dyDescent=\"0.25\">{c}</row>");
    let feuille1 = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<worksheet xmlns=\"{ESPACE}\" xmlns:r=\"{LIENS}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"x14ac xr\" xmlns:x14ac=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac\" xmlns:xr=\"http://schemas.microsoft.com/office/spreadsheetml/2014/revision\" xr:uid=\"{{00000000-0001-0000-0000-000000000000}}\"><sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr><dimension ref=\"A1:Z4\"/><sheetViews><sheetView tabSelected=\"1\" workbookViewId=\"0\"><pane ySplit=\"2\" topLeftCell=\"A3\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight=\"15\" x14ac:dyDescent=\"0.25\"/><cols><col min=\"1\" max=\"26\" width=\"18.7109375\" customWidth=\"1\"/></cols><sheetData>{}{}{}{}</sheetData><mergeCells count=\"1\"><mergeCell ref=\"A1:G1\"/></mergeCells><conditionalFormatting sqref=\"L3:L4\"><cfRule type=\"cellIs\" dxfId=\"0\" priority=\"1\" operator=\"equal\"><formula>\"NON\"</formula></cfRule></conditionalFormatting><dataValidations count=\"1\"><dataValidation type=\"list\" sqref=\"X3:X4\"><formula1>\"A,B\"</formula1></dataValidation></dataValidations><hyperlinks><hyperlink ref=\"A4\" r:id=\"rId9\"/></hyperlinks><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\" r:id=\"rId1\"/><drawing r:id=\"rId2\"/><legacyDrawing r:id=\"rId3\"/></worksheet>",
        ligne(1, &l1),
        ligne(2, &l2),
        ligne(3, &l3),
        ligne(4, &l4)
    );
    let mut sst = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<sst xmlns=\"{ESPACE}\" count=\"60\" uniqueCount=\"{}\">", textes.len());
    for t in &textes {
        match t.as_str() {
            // Texte riche (deux morceaux mis en forme) et lecture phonétique ignorée.
            "IDENTITE" => sst.push_str("<si><r><rPr><b/><sz val=\"11\"/><rFont val=\"Calibri\"/></rPr><t>IDENT</t></r><r><t>ITE</t></r></si>"),
            "Dupont" => sst.push_str("<si><t>Dupont</t><rPh sb=\"0\" eb=\"1\"><t>ZYXWPHONETIQUE</t></rPh><phoneticPr fontId=\"1\"/></si>"),
            _ => sst.push_str(&format!("<si><t xml:space=\"preserve\">{}</t></si>", t.replace('&', "&amp;").replace('\'', "&apos;"))),
        }
    }
    sst.push_str("</sst>");
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<styleSheet xmlns=\"{ESPACE}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"x14ac x16r2 xr\" xmlns:x14ac=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac\"><numFmts count=\"3\"><numFmt numFmtId=\"164\" formatCode=\"dd/mm/yyyy\"/><numFmt numFmtId=\"165\" formatCode=\"[$-40C]d\\ mmmm\\ yyyy;@\"/><numFmt numFmtId=\"166\" formatCode=\"0\"/></numFmts><fonts count=\"3\" x14ac:knownFonts=\"1\"><font><sz val=\"11\"/><color theme=\"1\"/><name val=\"Calibri\"/><family val=\"2\"/><scheme val=\"minor\"/></font><font><b/><sz val=\"11\"/><color rgb=\"FFFFFFFF\"/><name val=\"Calibri\"/><family val=\"2\"/></font><font><sz val=\"8\"/><name val=\"Tahoma\"/></font></fonts><fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF1F4E78\"/><bgColor indexed=\"64\"/></patternFill></fill></fills><borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style=\"thin\"><color indexed=\"64\"/></left><right style=\"thin\"><color indexed=\"64\"/></right><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/><xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"6\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"164\" fontId=\"0\" fillId=\"0\" borderId=\"1\" xfId=\"0\" applyNumberFormat=\"1\" applyBorder=\"1\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"center\" wrapText=\"1\"/></xf><xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/><xf numFmtId=\"165\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"><protection locked=\"0\"/></xf><xf numFmtId=\"166\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles><dxfs count=\"1\"><dxf><font><color rgb=\"FF9C0006\"/></font><fill><patternFill><bgColor rgb=\"FFFFC7CE\"/></patternFill></fill></dxf></dxfs><tableStyles count=\"0\" defaultTableStyle=\"TableStyleMedium2\" defaultPivotStyle=\"PivotStyleLight16\"/><extLst><ext uri=\"{{EB79DEF2-80B8-43e5-95BD-54CBDDF9020C}}\" xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\"><x14:slicerStyles defaultSlicerStyle=\"SlicerStyleLight1\"/></ext></extLst></styleSheet>"
    );
    let classeur = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<workbook xmlns=\"{ESPACE}\" xmlns:r=\"{LIENS}\"><fileVersion appName=\"xl\" lastEdited=\"7\" lowestEdited=\"7\" rupBuild=\"27328\"/><workbookPr defaultThemeVersion=\"166925\"/><bookViews><workbookView xWindow=\"-120\" yWindow=\"-120\" windowWidth=\"29040\" windowHeight=\"15840\"/></bookViews><sheets><sheet name=\"Travailleurs ICV\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Notes\" sheetId=\"2\" state=\"hidden\" r:id=\"rId2\"/></sheets><externalReferences><externalReference r:id=\"rId6\"/></externalReferences><definedNames><definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">'Travailleurs ICV'!$A$2:$Z$4</definedName><definedName name=\"_xlnm.Print_Area\" localSheetId=\"0\">'Travailleurs ICV'!$A$1:$Z$4</definedName><definedName name=\"Lien\">[1]Feuil1!$A$1</definedName></definedNames><calcPr calcId=\"191029\"/><extLst><ext uri=\"{{140A7094-0E35-4892-8432-C4D2E57EDEB5}}\" xmlns:x15=\"http://schemas.microsoft.com/office/spreadsheetml/2010/11/main\"><x15:workbookPr chartTrackingRefBase=\"1\"/></ext></extLst></workbook>"
    );
    let rel = |id: &str, genre: &str, cible: &str| format!("<Relationship Id=\"{id}\" Type=\"{LIENS}/{genre}\" Target=\"{cible}\"/>");
    let rels_classeur = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}{}{}{}{}{}{}</Relationships>",
        rel("rId3", "theme", "theme/theme1.xml"),
        rel("rId2", "worksheet", "worksheets/sheet2.xml"),
        rel("rId1", "worksheet", "worksheets/sheet1.xml"),
        rel("rId6", "externalLink", "externalLinks/externalLink1.xml"),
        rel("rId5", "sharedStrings", "sharedStrings.xml"),
        rel("rId4", "styles", "styles.xml"),
        rel("rId7", "calcChain", "calcChain.xml"),
    );
    let rels_feuille = format!(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}{}{}<Relationship Id=\"rId9\" Type=\"{LIENS}/hyperlink\" Target=\"http://exemple.invalid/zyxw\" TargetMode=\"External\"/><Relationship Id=\"rId4\" Type=\"{LIENS}/comments\" Target=\"../comments1.xml\"/></Relationships>",
        rel("rId1", "printerSettings", "../printerSettings/printerSettings1.bin"),
        rel("rId2", "drawing", "../drawings/drawing1.xml"),
        rel("rId3", "vmlDrawing", "../drawings/vmlDrawing1.vml"),
    );
    let paquet = format!(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId3\" Type=\"{LIENS}/extended-properties\" Target=\"docProps/app.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId1\" Type=\"{LIENS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let parties: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", b"<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>".to_vec()),
        ("_rels/.rels", paquet.into_bytes()),
        ("docProps/app.xml", b"<Properties><Application>Microsoft Excel</Application><Company>ZYXW</Company></Properties>".to_vec()),
        ("docProps/core.xml", b"<cp:coreProperties xmlns:cp=\"x\"><dc:creator xmlns:dc=\"y\">ZYXW</dc:creator></cp:coreProperties>".to_vec()),
        ("xl/workbook.xml", classeur.into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels_classeur.into_bytes()),
        ("xl/theme/theme1.xml", format!("<a:theme xmlns:a=\"x\" name=\"Office\">{}</a:theme>", "<a:font script=\"Jpan\" typeface=\"x\"/>".repeat(200)).into_bytes()),
        ("xl/styles.xml", styles.into_bytes()),
        ("xl/sharedStrings.xml", sst.into_bytes()),
        ("xl/worksheets/sheet1.xml", feuille1.into_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels_feuille.into_bytes()),
        ("xl/worksheets/sheet2.xml", format!("<worksheet xmlns=\"{ESPACE}\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>ZYXW autre feuille</t></is></c></row></sheetData></worksheet>").into_bytes()),
        ("xl/comments1.xml", b"<comments><authors><author>ZYXW</author></authors></comments>".to_vec()),
        ("xl/drawings/drawing1.xml", b"<xdr:wsDr xmlns:xdr=\"x\"/>".to_vec()),
        ("xl/drawings/vmlDrawing1.vml", b"<xml><v:shape/></xml>".to_vec()),
        ("xl/printerSettings/printerSettings1.bin", vec![0xAB; 4000]),
        ("xl/externalLinks/externalLink1.xml", b"<externalLink><externalBook r:id=\"rId1\"/></externalLink>".to_vec()),
        ("xl/externalLinks/_rels/externalLink1.xml.rels", b"<Relationships><Relationship Id=\"rId1\" Target=\"file:///C:/zyxw.xlsx\" TargetMode=\"External\"/></Relationships>".to_vec()),
        ("xl/calcChain.xml", b"<calcChain><c r=\"S3\" i=\"1\"/></calcChain>".to_vec()),
        ("xl/vbaProject.bin", vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 1, 2, 3]),
        ("customXml/item1.xml", b"<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><x>&e;</x>".to_vec()),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (nom, contenu) in &parties {
        z.start_file(*nom, o).unwrap();
        z.write_all(contenu).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Noms des parties d'un paquet.
fn noms_des_parties(paquet: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(paquet)).unwrap();
    let mut noms: Vec<String> = (0..archive.len()).map(|i| archive.by_index(i).unwrap().name().unwrap().to_string()).collect();
    noms.sort();
    noms
}

/// Revue sécurité, cycle 5 : l'analyseur ne reçoit qu'un classeur neuf (liste blanche) ; un
/// classeur réel (enregistré par Excel : deux feuilles, thème, styles complets, formats de date
/// personnalisés, commentaires, dessin, lien externe, macros…) est lu comme avant.
#[test]
fn xlsx_seules_les_parties_utiles_vont_a_l_analyseur() {
    let octets = classeur_reel();
    let mut paquet = paquet_xlsx_minimal(&octets).unwrap();
    assert_eq!(
        noms_des_parties(&paquet),
        [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/_rels/workbook.xml.rels",
            "xl/sharedStrings.xml",
            "xl/styles.xml",
            "xl/workbook.xml",
            "xl/worksheets/sheet1.xml",
        ]
    );
    // Rien des autres parties ; styles réduits aux formats intégrés, sans police ni texte de format.
    let texte = String::from_utf8_lossy(&paquet).into_owned();
    assert!(!texte.contains("ZYXW autre") && !texte.contains("Office") && !texte.contains("passwd"), "parties retirées");
    assert!(!texte.contains("Tahoma") && !texte.contains("mmmm") && !texte.contains("definedName") && !texte.contains("exemple.invalid"));
    assert!(texte.contains("<cellXfs count=\"6\"><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/><xf numFmtId=\"14\"/><xf numFmtId=\"0\"/></cellXfs>"), "{texte}");
    paquet.zeroize();

    let (lu, pic, duree) = lecture_mesuree(&octets);
    assert_eq!(lu, Ok(2));
    assert!(pic < 16 * MO && duree < Duration::from_secs(5), "{} Mo, {duree:?}", pic / MO);
    let lignes = lire(&octets);
    let c = &lignes[0].cellules;
    assert_eq!(lignes[0].numero, 3);
    assert_eq!(c[C_NOM], Valeur::Texte("Dupont".into()), "lecture phonétique ignorée");
    assert_eq!(c[C_PRENOM], Valeur::Texte("Marie".into()));
    assert_eq!(c[C_FONCTION], Valeur::Texte("Infirmière".into()));
    assert_eq!(c[C_NAISSANCE], Valeur::Date(NaiveDate::from_ymd_opt(1985, 3, 15).unwrap()));
    assert_eq!(c[C_NSS], Valeur::Entier(nss("2850375123456").parse().unwrap()), "format « 0 » : nombre");
    assert_eq!(c[C_PAT_DATE], Valeur::Date(NaiveDate::from_ymd_opt(2019, 1, 10).unwrap()));
    assert_eq!(c[C_VISITE_DATE], Valeur::Date(NaiveDate::from_ymd_opt(2025, 9, 1).unwrap()));
    assert_eq!(c[C_VISITE_ECHEANCE], Valeur::Entier(2), "valeur calculée de la formule");
    assert_eq!(c[C_CARTE], Valeur::Entier(123456));
    assert_eq!(c[C_CATEGORIE], Valeur::Texte("A".into()));
    assert_eq!(c[C_LANDAUER], Valeur::Entier(987654321));
    assert_eq!(lignes[1].cellules[C_NAISSANCE], Valeur::Date(NaiveDate::from_ymd_opt(1990, 7, 1).unwrap()));
    // Analyse complète : deux travailleurs à importer.
    let conn = base();
    let a = analyse(&conn, &octets);
    assert_eq!(a.lignes.len(), 2);
}

/// Classeur au modèle (une ligne : date de naissance au style 1) dont le style 1 a ce format.
fn classeur_au_format(format: &str, id: &str) -> Vec<u8> {
    let styles = format!(
        "<?xml version=\"1.0\"?><styleSheet xmlns=\"{ESPACE}\"><numFmts><numFmt numFmtId=\"164\" formatCode=\"{}\"/></numFmts><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"{id}\"/><xf/><xf numFmtId=\"49\"/></cellXfs></styleSheet>",
        format.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
    );
    avec_parties(&[("xl/styles.xml", styles.into_bytes())])
}

/// Valeur de la date de naissance (D3) telle que l'analyseur la lit dans ce paquet.
fn naissance_par_l_analyseur(paquet: &[u8]) -> String {
    let mut x: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(paquet)).unwrap();
    let premiere = x.sheet_names()[0].clone();
    let mut r = x.worksheet_cells_reader(&premiere).unwrap();
    while let Some(c) = r.next_cell().unwrap() {
        if c.get_position() == (2, 3) {
            return format!("{:?}", c.get_value());
        }
    }
    panic!("D3 absente")
}

/// Revue sécurité, cycle 5 : les styles reconstruits gardent la nature (date, durée, autre) que
/// l'analyseur donnait à chaque format du fichier d'origine : même valeur lue, format par format.
#[test]
fn xlsx_formats_de_nombre_classes_comme_l_analyseur() {
    let formats = [
        "dd/mm/yyyy", "[$-40C]d\\ mmmm\\ yyyy;@", "d/m/yy", "yyyy\\-mm\\-dd", "General", "0", "0.00", "#,##0.00\\ \"€\"",
        "0.00E+00", "[h]:mm:ss", "[mm]:ss", "[ss]", "h:mm AM/PM", "\"Date\" 0", "[Red]0", "@", "aaa", "aaaa", "e", "ge.m.d",
        "[$€-40C] #,##0.00", "mmss.0", "B2yyyy", "\\d0", "_d0", "*d0", "0;[Red]-0;\"d\"", "[[[[d", "]]]]d", "ddd", "0 \"jours\"",
        "[$-F800]dddd\\,\\ mmmm\\ dd\\,\\ yyyy", "[DBNum1]General", "#,##0 ;(#,##0)", "", "\"\"\"d\"",
    ];
    for f in formats {
        let octets = classeur_au_format(f, "164");
        let mut paquet = paquet_xlsx_minimal(&octets).unwrap();
        assert_eq!(naissance_par_l_analyseur(&paquet), naissance_par_l_analyseur(&octets), "format « {f} »");
        paquet.zeroize();
    }
    for id in ["0", "1", "14", "15", "22", "27", "36", "45", "46", "47", "49", "50", "58", "59", "164x", "014", ""] {
        let octets = classeur_au_format("0", id);
        let paquet = paquet_xlsx_minimal(&octets).unwrap();
        assert_eq!(naissance_par_l_analyseur(&paquet), naissance_par_l_analyseur(&octets), "format intégré {id}");
    }
    assert_eq!(format_personnalise("dd/mm/yyyy"), FormatNombre::Date);
    assert_eq!(format_personnalise("[h]:mm"), FormatNombre::Duree);
    assert_eq!(format_personnalise("0.00"), FormatNombre::Autre);
    // 300 crochets ouverts : pas de dépassement (l'analyseur, lui, ajoute sans borne).
    assert_eq!(format_personnalise(&"[".repeat(300)), FormatNombre::Autre);
}

/// Revue sécurité, cycle 5 : chaque partie est décompressée une seule fois. Deux chemins vers la
/// même entrée (feuille = styles, feuille = textes partagés, classeur = liens) : refusé.
#[test]
fn xlsx_partie_lue_deux_fois_refusee() {
    let rels = partie_du_modele("xl/_rels/workbook.xml.rels");
    for cible in ["styles.xml", "sharedStrings.xml", "../_rels/.rels", "/xl/workbook.xml", "_rels/workbook.xml.rels"] {
        let r = rels.replacen("worksheets/sheet1.xml", cible, 1).into_bytes();
        assert_eq!(lire_classeur(&avec_parties(&[("xl/_rels/workbook.xml.rels", r)])).unwrap_err(), MSG_ILLISIBLE, "{cible}");
    }
    // Feuille d'un autre genre (graphique) : illisible.
    let r = rels.replacen("/worksheet\"", "/chartsheet\"", 1).into_bytes();
    assert_eq!(lire_classeur(&avec_parties(&[("xl/_rels/workbook.xml.rels", r)])).unwrap_err(), MSG_ILLISIBLE);
    // Chemins comparés comme l'analyseur : casse et « \ » ignorés.
    let r = rels.replacen("worksheets/sheet1.xml", "WorkSheets\\Sheet1.XML", 1).into_bytes();
    assert_eq!(lire_classeur(&avec_parties(&[("xl/_rels/workbook.xml.rels", r)])).map(|l| l.len()), Ok(1));
}

/// Revue sécurité, cycle 5 : les parties que le modèle n'utilise pas ne sont jamais décompressées,
/// même nombreuses et énormes une fois décompressées (60 × 32 Mo).
#[test]
fn xlsx_parties_inutiles_jamais_decompressees() {
    let bombe = zip_avec(&[("b", &vec![0u8; 32_000_000])]);
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let modele = classeur(lignes);
    let mut sortie = Vec::new();
    {
        let mut src = zip::ZipArchive::new(Cursor::new(&modele)).unwrap();
        let mut b = zip::ZipArchive::new(Cursor::new(&bombe)).unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(&mut sortie));
        for i in 0..src.len() {
            z.raw_copy_file(src.by_index(i).unwrap()).unwrap();
        }
        for i in 0..60 {
            z.raw_copy_file_rename(b.by_index(0).unwrap(), format!("xl/media/image{i}.png")).unwrap();
        }
        z.finish().unwrap();
    }
    assert!((sortie.len() as u64) < TAILLE_MAX);
    let debut = Instant::now();
    assert_eq!(lire_classeur(&sortie).map(|l| l.len()), Ok(1));
    assert!(debut.elapsed() < Duration::from_secs(3), "{:?}", debut.elapsed());
}

/// Revue sécurité, cycle 5 : une balise aux centaines de milliers d'attributs est lue en temps
/// linéaire (doublons non vérifiés : la vérification est quadratique).
#[test]
fn xlsx_attributs_nombreux_lus_en_temps_lineaire() {
    let attributs: String = (0..200_000).map(|i| format!(" a{i}=\"1\"")).collect();
    let st = partie_du_modele("xl/styles.xml").replacen("<xf ", &format!("<xf{attributs} "), 1).into_bytes();
    let rels = partie_du_modele("xl/_rels/workbook.xml.rels").replacen("<Relationship ", &format!("<Relationship{attributs} "), 1).into_bytes();
    let debut = Instant::now();
    lu_borne(&avec_parties(&[("xl/styles.xml", st), ("xl/_rels/workbook.xml.rels", rels)]), 64, "attributs nombreux");
    assert!(debut.elapsed() < Duration::from_secs(10), "{:?}", debut.elapsed());
}

/// Revue sécurité, cycle 5 : bornes du .xls alignées sur le .xlsx : 2 000 000 textes partagés et
/// 100 000 styles au plus (l'analyseur garde une chaîne par texte, même vide, et un style par XF).
#[test]
fn xls_textes_partages_et_styles_bornes() {
    // Table de textes vides (3 octets chacun), répartie en morceaux de 8 223 octets.
    let table = |n: usize| {
        let donnees = vec![0u8; 3 * n];
        let mut morceaux = donnees.chunks(8223);
        let mut premier = vec![0u8; 8];
        premier.extend(morceaux.next().unwrap_or(&[]));
        let mut t = enr(0x00FC, &premier);
        for m in morceaux {
            t.extend(enr(0x003C, m));
        }
        t
    };
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[table(XLSX_TEXTES_PARTAGES_MAX + 1)]);
    let mut assaini = flux.clone();
    assert_eq!(assainir_flux_xls(&mut assaini).unwrap_err(), MSG_DECOMPRESSE);
    refuse_borne(&composite(&[("/Workbook", &flux)]), "textes partagés .xls");
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[table(1000)]);
    assert_eq!(lire_xls_verifie(&composite(&[("/Workbook", &flux)])).map(|l| l.len()), Ok(1));

    let styles: Vec<u8> = (0..XLSX_STYLES_MAX).flat_map(|_| enr(0x00E0, &[0u8; 20])).collect();
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, std::slice::from_ref(&styles));
    refuse_borne(&composite(&[("/Workbook", &flux)]), "styles .xls");
    let styles = styles[..(XLSX_STYLES_MAX - 10) * 24].to_vec();
    let flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)]))], false, &[styles]);
    lu_borne(&composite(&[("/Workbook", &flux)]), 64, "styles .xls au plafond");
}

/// Revue sécurité, cycle 5 : en .xls aussi, liste blanche jusqu'au bout : hors de la partie
/// globale et de la première feuille, tout enregistrement est retiré (autres feuilles, ajouts
/// après la fin) ; la première feuille reste lue.
#[test]
fn xls_hors_globaux_et_premiere_feuille_tout_retire() {
    let autre: FeuilleXls = vec![(0, 0, tx("Zyxw autre feuille")), (1, 1, Xc::Nombre(5.0, 0))];
    let mut flux = flux_xls(&[("Travailleurs", feuille_xls(vec![ligne_xls(3)])), ("Notes", autre)], false, &[]);
    flux.extend(enr(0x0204, &[0u8; 9]));
    flux.extend(enr(0x0809, &[0u8; 16]));
    let avant = flux.clone();
    assainir_flux_xls(&mut flux).unwrap();
    assert_eq!(flux.len(), avant.len(), "positions inchangées");
    let recs = enregistrements(&avant);
    let fin_globale = recs.iter().find(|(_, t)| *t == 0x000A).map(|(p, _)| p + 4).unwrap();
    let premiere = u32::from_le_bytes(avant[recs.iter().find(|(_, t)| *t == 0x0085).unwrap().0 + 4..][..4].try_into().unwrap()) as usize;
    let fin_premiere = recs.iter().find(|(p, t)| *p > premiere && *t == 0x000A).map(|(p, _)| p + 4).unwrap();
    let mut retires = 0;
    for (pos, _) in recs {
        let apres = u16::from_le_bytes([flux[pos], flux[pos + 1]]);
        if pos >= fin_globale && !(premiere..fin_premiere).contains(&pos) {
            assert_eq!(apres, 0, "retiré à {pos}");
            retires += 1;
        }
    }
    assert!(retires >= 6, "autre feuille et ajouts retirés : {retires}");
    let lignes = lire_xls_verifie(&composite(&[("/Workbook", &avant)])).unwrap();
    assert_eq!(lignes.len(), 1);
    assert_eq!(lignes[0].cellules[0], Valeur::Texte("Dupont".into()));
}

// ── Compteur de balises des parties recopiées (revue sécurité, cycle 6) ──

/// Balises comptées dans ce texte, envoyé en morceaux de `pas` octets.
fn compter_balises(texte: &[u8], pas: usize) -> Result<MesuresXlsx, String> {
    let mut mesures = MesuresXlsx::default();
    let mut compteur = CompteurBalises::default();
    for morceau in texte.chunks(pas) {
        compteur.avancer(morceau, &mut mesures)?;
    }
    if compteur.etat == 2 {
        compteur.finir_nom(&mut mesures)?;
    }
    Ok(mesures)
}

/// Revue sécurité, cycle 6 : le compteur compte le nom local, comme l'analyseur, quelle que soit
/// la longueur du préfixe (un préfixe de plus de 31 lettres cachait l'élément) ; commentaires,
/// CDATA, instructions et `<` dans un attribut ne cachent rien (au pire comptés en trop), et une
/// balise coupée entre deux morceaux est comptée une fois.
#[test]
fn compteur_de_balises_nom_local_et_pieges() {
    let long = "p".repeat(40);
    let texte = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE sst [<!ENTITY e \"x\">]><sst><{long}:si/><a:b:si><x:si>\
         <!-- <si> --><![CDATA[<si>]]><?pi <si>?><si a=\"<si>\" b='>'/><si\t/><si\n></si><sic/><s/><{long}:c r=\"A1\"/><c/>"
    );
    for pas in [1, 2, 3, 7, 4096] {
        let m = compter_balises(texte.as_bytes(), pas).unwrap();
        // Préfixe long, a:b:si, x:si, commentaire, CDATA, instruction, si, <si> de l'attribut,
        // si + tabulation, si + saut de ligne : jamais moins que ce que l'analyseur lit.
        assert_eq!(m.textes_partages, 10, "morceaux de {pas}");
        assert_eq!(m.cellules, 2, "morceaux de {pas}");
    }
    // Balise en fin de flux, sans `>` : comptée.
    assert_eq!(compter_balises(b"<sst><si", 1).unwrap().textes_partages, 1);
    // Au-delà des bornes, même cachés derrière un long préfixe : refusé.
    let trop = format!("<{long}:si/>").repeat(XLSX_TEXTES_PARTAGES_MAX + 1);
    assert_eq!(compter_balises(trop.as_bytes(), 64 * 1024).unwrap_err(), MSG_DECOMPRESSE);
    let trop = format!("<{long}:c/>").repeat(CELLULES_MAX + 1);
    assert_eq!(compter_balises(trop.as_bytes(), 64 * 1024).unwrap_err(), MSG_DECOMPRESSE);
}

/// En UTF-16 (petit-boutiste, avec marque d'ordre), déclaration comprise.
fn en_utf16(texte: &str) -> Vec<u8> {
    let texte = texte.replacen("encoding=\"UTF-8\"", "encoding=\"UTF-16\"", 1);
    let mut v = vec![0xFF, 0xFE];
    for u in texte.encode_utf16() {
        v.extend(u.to_le_bytes());
    }
    v
}

/// Revue sécurité, cycle 6 : une partie recopiée en UTF-16 (ou UTF-32) échappait au compteur, qui
/// lit des octets ; un octet nul n'existe jamais dans un XML en UTF-8 : refusé, sans rien garder.
#[test]
fn xlsx_parties_recopiees_en_utf16_refusees() {
    assert_eq!(compter_balises(b"<sst>\0<si/>", 4096).unwrap_err(), MSG_ILLISIBLE);
    for partie in ["xl/worksheets/sheet1.xml", "xl/sharedStrings.xml"] {
        let octets = avec_parties(&[(partie, en_utf16(&partie_du_modele(partie)))]);
        assert_eq!(lire_classeur(&octets).unwrap_err(), MSG_ILLISIBLE, "{partie}");
    }
    // Bombe en UTF-16 : 5 000 000 textes partagés vides (au-delà de la borne) refusés vite.
    let sst = partie_du_modele("xl/sharedStrings.xml");
    let fin = sst.rfind("</sst>").unwrap();
    let bombe = format!("{}{}{}", &sst[..fin], "<si/>".repeat(5_000_000), &sst[fin..]);
    let octets = avec_parties(&[("xl/sharedStrings.xml", en_utf16(&bombe))]);
    assert!((octets.len() as u64) < TAILLE_MAX);
    let (r, pic, duree) = lecture_mesuree(&octets);
    assert_eq!(r, Err(MSG_ILLISIBLE.to_string()));
    assert!(pic < 64 * MO && duree < Duration::from_secs(30), "{} Mo, {duree:?}", pic / MO);
}

/// Préfixe sur chaque élément (comme l'écrivent l'Open XML SDK et d'autres outils), espace de
/// noms par défaut nommé.
fn avec_prefixe(xml: &str, prefixe: &str) -> String {
    let mut sortie = String::with_capacity(xml.len() * 2);
    let mut car = xml.chars().peekable();
    while let Some(c) = car.next() {
        sortie.push(c);
        if c == '<' {
            if car.peek() == Some(&'/') {
                sortie.push(car.next().unwrap());
            }
            if car.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                sortie.push_str(prefixe);
                sortie.push(':');
            }
        }
    }
    sortie.replace("xmlns=\"", &format!("xmlns:{prefixe}=\""))
}

/// Revue sécurité, cycle 6 : non-régression sur des classeurs écrits par d'autres logiciels
/// (équivalents synthétiques) : éléments préfixés (`x:`), préfixe de liens autre que `r:`, chemins
/// absolus dans les liens (LibreOffice, Numbers, bibliothèques) : mêmes valeurs et mêmes dates.
#[test]
fn xlsx_d_autres_logiciels_lus_comme_excel() {
    let mut lignes = en_tete_modele();
    lignes.push(ligne_complete(3));
    let reference = lire(&classeur(lignes));
    assert_eq!(reference.len(), 1);
    let mut parties: Vec<(&str, Vec<u8>)> = ["xl/worksheets/sheet1.xml", "xl/workbook.xml", "xl/styles.xml"]
        .into_iter()
        .map(|p| {
            let s = avec_prefixe(&partie_du_modele(p), "x").replace("xmlns:r=", "xmlns:rel=").replace(" r:id=", " rel:id=");
            (p, s.into_bytes())
        })
        .collect();
    let rels = partie_du_modele("xl/_rels/workbook.xml.rels").replace("Target=\"", "Target=\"/xl/");
    let paquet = partie_du_modele("_rels/.rels").replace("Target=\"xl/", "Target=\"/xl/");
    assert!(rels.contains("/xl/worksheets/sheet1.xml") && paquet.contains("/xl/workbook.xml"));
    parties.push(("xl/_rels/workbook.xml.rels", rels.into_bytes()));
    parties.push(("_rels/.rels", paquet.into_bytes()));
    let octets = avec_parties(&parties);
    let mut paquet = paquet_xlsx_minimal(&octets).unwrap();
    assert!(String::from_utf8_lossy(&paquet).contains("<x:c "), "feuille recopiée telle quelle");
    paquet.zeroize();
    let lu = lire(&octets);
    assert_eq!(lu.len(), 1);
    assert_eq!(lu[0].cellules, reference[0].cellules);
}

/// Revue sécurité, cycle 6 : un attribut énorme (60 Mo) d'une petite partie lue (format de nombre,
/// lien du paquet) n'est jamais recopié : mémoire de l'ordre du budget de décompression (le format
/// de 60 Mo était recopié avant d'être classé : 124 Mo).
#[test]
fn xlsx_attribut_enorme_jamais_recopie() {
    let gros = "0".repeat(60_000_000);
    let st = partie_du_modele("xl/styles.xml");
    let numfmt = format!("<numFmts><numFmt numFmtId=\"300\" formatCode=\"{gros}\"/></numFmts>");
    let st = match st.find("<numFmts") {
        Some(p) => format!("{}{numfmt}{}", &st[..p], &st[p..]),
        None => st.replacen("<cellXfs", &format!("{numfmt}<cellXfs"), 1),
    };
    let rels = partie_du_modele("_rels/.rels").replacen("Target=\"xl/workbook.xml\"", &format!("Target=\"xl/workbook.xml\" Autre=\"{gros}\""), 1);
    for (partie, contenu) in [("xl/styles.xml", st), ("_rels/.rels", rels)] {
        let octets = avec_parties(&[(partie, contenu.into_bytes())]);
        assert!((octets.len() as u64) < TAILLE_MAX);
        let (r, pic, duree) = lecture_mesuree(&octets);
        assert!(r.is_err(), "{partie}");
        assert!(pic < 96 * MO && duree < Duration::from_secs(30), "{partie} : {} Mo, {duree:?}", pic / MO);
    }
    // Un format ordinaire est toujours classé comme par l'analyseur.
    let octets = classeur_au_format("dd/mm/yyyy", "164");
    assert_eq!(naissance_par_l_analyseur(&paquet_xlsx_minimal(&octets).unwrap()), naissance_par_l_analyseur(&octets));
}
