//! Validation des saisies utilisateur côté backend.
//!
//! Règles et messages alignés sur `src/lib/formats.ts` / `src/lib/dates.ts` (front) :
//! le front valide avant envoi, le backend revalide (défense en profondeur) et renvoie
//! les MÊMES messages, explicites et en français, avec un exemple de ce qui est attendu.
//! Les mêmes chaînes sont reproduites dans le mock navigateur `src/lib/__mocks__/dev-data.ts`.
//!
//! Les validateurs d'identifiants (NSS, SIRET) sont tolérants sur la forme (espaces, points,
//! tirets) et renvoient la valeur NORMALISÉE, qui est celle à stocker.

/// Retire espaces, points, tirets et underscores (équivalent de `stripSeparators` côté front).
pub fn strip_separators(s: &str) -> String {
    s.chars()
        .filter(|c| !(c.is_whitespace() || *c == '.' || *c == '-' || *c == '_'))
        .collect()
}

fn pluriel_saisi(n: usize) -> &'static str {
    if n > 1 { "saisis" } else { "saisi" }
}

// ── Numéro de sécurité sociale (NIR) ────────────────────────────────────────

pub const NSS_MSG_CARACTERES: &str = "Le n° de sécurité sociale ne doit contenir que des chiffres (2A/2B acceptés pour la Corse). Ex. 1 85 03 75 123 456 78.";
pub const NSS_MSG_SEXE: &str = "Le n° de sécurité sociale doit commencer par 1 (homme) ou 2 (femme). Ex. 1 85 03 75 123 456 78.";
pub const NSS_MSG_CLE: &str = "La clé du n° de sécurité sociale (2 derniers chiffres) ne correspond pas. Vérifiez la saisie sur la carte Vitale.";

/// Normalise un NIR : sans séparateurs, en majuscules (2A/2B pour la Corse).
pub fn normalize_nss(s: &str) -> String {
    strip_separators(s).to_uppercase()
}

/// Valide un NIR (15 caractères : 13 + clé de 2 chiffres) et renvoie la valeur normalisée.
pub fn validate_nss(s: &str) -> Result<String, String> {
    let n = normalize_nss(s);
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit() || c == 'A' || c == 'B') {
        return Err(NSS_MSG_CARACTERES.to_string());
    }
    let len = n.chars().count();
    if len != 15 {
        return Err(format!(
            "Le n° de sécurité sociale doit comporter 15 chiffres (13 + 2 de clé) — {} {}. Ex. 1 85 03 75 123 456 78.",
            len,
            pluriel_saisi(len)
        ));
    }
    // A/B uniquement en positions 6-7 sous la forme 2A / 2B (département Corse).
    let b = n.as_bytes();
    let dept_ok = (b[5].is_ascii_digit() && b[6].is_ascii_digit())
        || (b[5] == b'2' && (b[6] == b'A' || b[6] == b'B'));
    let reste_ok = b[..5].iter().all(u8::is_ascii_digit) && b[7..].iter().all(u8::is_ascii_digit);
    if !dept_ok || !reste_ok {
        return Err(NSS_MSG_CARACTERES.to_string());
    }
    if !matches!(b[0], b'1' | b'2' | b'3' | b'7' | b'8') {
        return Err(NSS_MSG_SEXE.to_string());
    }
    // Clé = 97 - (13 premiers chiffres mod 97), avec 2A → 19 et 2B → 18.
    let body = n[..13].replacen("2A", "19", 1).replacen("2B", "18", 1);
    let body_num: u64 = body.parse().map_err(|_| NSS_MSG_CARACTERES.to_string())?;
    let key: u64 = n[13..].parse().map_err(|_| NSS_MSG_CARACTERES.to_string())?;
    if key != 97 - (body_num % 97) {
        return Err(NSS_MSG_CLE.to_string());
    }
    Ok(n)
}

// ── SIRET ───────────────────────────────────────────────────────────────────

pub const SIRET_MSG_CARACTERES: &str = "Le SIRET ne doit contenir que des chiffres. Ex. 732 829 320 00074.";
pub const SIRET_MSG_CLE: &str = "Ce SIRET n'existe pas (clé de contrôle incorrecte). Vérifiez-le sur votre Kbis ou sur annuaire-entreprises.data.gouv.fr.";

pub fn normalize_siret(s: &str) -> String {
    strip_separators(s)
}

fn luhn_ok(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, c)| {
            let mut d = u32::from(c - b'0');
            if i % 2 == 1 {
                d *= 2;
                if d > 9 {
                    d -= 9;
                }
            }
            d
        })
        .sum();
    sum % 10 == 0
}

/// Valide un SIRET (14 chiffres, clé de Luhn — exception La Poste) et renvoie la valeur normalisée.
pub fn validate_siret(s: &str) -> Result<String, String> {
    let n = normalize_siret(s);
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
        return Err(SIRET_MSG_CARACTERES.to_string());
    }
    if n.len() != 14 {
        return Err(format!(
            "Le SIRET doit comporter exactement 14 chiffres (SIREN à 9 chiffres + NIC à 5 chiffres) — {} {}.",
            n.len(),
            pluriel_saisi(n.len())
        ));
    }
    // La Poste (SIREN 356000000) est une exception connue à la clé de Luhn.
    if !n.starts_with("356000000") && !luhn_ok(&n) {
        return Err(SIRET_MSG_CLE.to_string());
    }
    Ok(n)
}

// ── Email ───────────────────────────────────────────────────────────────────

pub const EMAIL_MSG_ESPACE: &str = "L'adresse email ne doit pas contenir d'espace. Ex. jean.dupont@clinique.fr.";
pub const EMAIL_MSG_AROBASE: &str = "Il manque le « @ » dans l'adresse email. Ex. jean.dupont@clinique.fr.";
pub const EMAIL_MSG_DOMAINE: &str = "Adresse email incomplète : il manque le domaine (ex. @clinique.fr).";

/// Valide une adresse email (même règle que le front : `local@domaine.tld`, tld ≥ 2 caractères).
pub fn validate_email(s: &str) -> Result<(), String> {
    let s = s.trim();
    if s.chars().any(char::is_whitespace) {
        return Err(EMAIL_MSG_ESPACE.to_string());
    }
    if !s.contains('@') {
        return Err(EMAIL_MSG_AROBASE.to_string());
    }
    let mut parts = s.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some() || local.is_empty() {
        return Err(EMAIL_MSG_DOMAINE.to_string());
    }
    match domain.rfind('.') {
        Some(dot) if dot > 0 && domain[dot + 1..].chars().count() >= 2 => Ok(()),
        _ => Err(EMAIL_MSG_DOMAINE.to_string()),
    }
}

// ── Dates ───────────────────────────────────────────────────────────────────

pub const ANNEE_MIN: i32 = 1900;
pub const ANNEE_MAX: i32 = 2200;

/// Valide une date ISO `AAAA-MM-JJ` (format envoyé par le front) pour le champ `label`
/// (ex. « Date de naissance »). Refuse les dates inexistantes et les années absurdes.
pub fn validate_date_field(label: &str, s: &str) -> Result<(), String> {
    use chrono::Datelike;
    let s = s.trim();
    let b = s.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shape_ok {
        return Err(format!(
            "{label} : « {s} » n'est pas une date valide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/1985."
        ));
    }
    let date = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| {
        format!(
            "{label} : le {}/{}/{} n'existe pas dans le calendrier. Vérifiez le jour et le mois (format JJ/MM/AAAA, ex. 15/03/1985).",
            &s[8..10],
            &s[5..7],
            &s[0..4]
        )
    })?;
    let y = date.year();
    if !(ANNEE_MIN..=ANNEE_MAX).contains(&y) {
        return Err(format!(
            "{label} : l'année {y} n'est pas plausible (attendue entre {ANNEE_MIN} et {ANNEE_MAX}). Vérifiez la saisie, ex. 15/03/1985."
        ));
    }
    Ok(())
}

/// Variante sans libellé de champ (préférer `validate_date_field`).
#[allow(dead_code)]
pub fn validate_date(s: &str) -> Result<(), String> {
    validate_date_field("Date", s)
}

// ── Helpers pour les champs optionnels des commandes ────────────────────────

fn non_vide(v: Option<String>) -> Option<String> {
    v.and_then(|s| {
        let t = s.trim();
        if t.is_empty() { None } else { Some(t.to_string()) }
    })
}

/// NSS optionnel : vide → None, sinon valeur normalisée (validée).
pub fn opt_nss(v: Option<String>) -> Result<Option<String>, String> {
    non_vide(v).map(|s| validate_nss(&s)).transpose()
}

/// SIRET optionnel : vide → None, sinon valeur normalisée (validée).
pub fn opt_siret(v: Option<String>) -> Result<Option<String>, String> {
    non_vide(v).map(|s| validate_siret(&s)).transpose()
}

/// Email optionnel : vide → None, sinon valeur nettoyée (trim) et validée.
pub fn opt_email(v: Option<String>) -> Result<Option<String>, String> {
    non_vide(v)
        .map(|s| validate_email(&s).map(|_| s))
        .transpose()
}

/// Date optionnelle : vide → None, sinon valeur nettoyée (trim) et validée.
pub fn opt_date_field(label: &str, v: Option<String>) -> Result<Option<String>, String> {
    non_vide(v)
        .map(|s| validate_date_field(label, &s).map(|_| s))
        .transpose()
}

/// Date obligatoire : message explicite si vide, sinon valeur nettoyée et validée.
pub fn required_date_field(label: &str, v: &str) -> Result<String, String> {
    let s = v.trim();
    if s.is_empty() {
        return Err(format!("{label} est obligatoire. Ex. 15/03/2025."));
    }
    validate_date_field(label, s)?;
    Ok(s.to_string())
}

// ── Erreurs SQLite → messages lisibles ──────────────────────────────────────

/// Traduit une erreur SQLite en message compréhensible. Le détail technique est
/// journalisé sur stderr (`eprintln!`), jamais remonté brut à l'utilisateur.
///
/// - `action` : ce qui a échoué, ex. « Impossible d'enregistrer l'appareil ».
/// - `doublon` : message si contrainte UNIQUE (ex. « Ce travailleur est déjà affecté à cet appareil. »).
/// - `lien` : message si contrainte FOREIGN KEY (ex. « l'élément est encore lié à … »).
pub fn db_err<'a>(action: &'a str, doublon: &'a str, lien: &'a str) -> impl Fn(rusqlite::Error) -> String + 'a {
    move |e: rusqlite::Error| {
        eprintln!("[db] {action}: {e}");
        let detail = e.to_string();
        if detail.contains("UNIQUE constraint failed") {
            format!("{action} : {doublon}")
        } else if detail.contains("FOREIGN KEY constraint failed") {
            format!("{action} : {lien}")
        } else if detail.contains("CHECK constraint failed") {
            format!("{action} : une valeur saisie n'est pas autorisée (choisissez une valeur proposée dans la liste).")
        } else if detail.contains("NOT NULL constraint failed") {
            format!("{action} : un champ obligatoire n'est pas renseigné.")
        } else if detail.contains("database is locked") {
            format!("{action} : la base de données est occupée. Réessayez dans quelques secondes.")
        } else if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
            format!("{action} : l'élément n'existe plus (il a peut-être été supprimé). Rechargez la page.")
        } else {
            format!("{action}. Réessayez ; si le problème persiste, redémarrez l'application.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Clé NIR = 97 - (13 premiers chiffres mod 97), 2A → 19, 2B → 18.
    fn cle(body: &str) -> String {
        let b = body.replacen("2A", "19", 1).replacen("2B", "18", 1);
        format!("{:02}", 97 - b.parse::<u64>().unwrap() % 97)
    }

    // ── SIRET ──
    #[test]
    fn siret_ok_luhn() {
        // 123 456 789 00015 : SIRET valide (clé de Luhn correcte)
        assert_eq!(validate_siret("12345678900015").unwrap(), "12345678900015");
    }

    #[test]
    fn siret_with_spaces_normalized() {
        assert_eq!(validate_siret(" 123 456 789 00015 ").unwrap(), "12345678900015");
        assert_eq!(validate_siret("123.456.789-00015").unwrap(), "12345678900015");
    }

    #[test]
    fn siret_bad_luhn() {
        assert_eq!(validate_siret("12345678900016").unwrap_err(), SIRET_MSG_CLE);
    }

    #[test]
    fn siret_la_poste_exception() {
        // La Poste : la clé de Luhn ne s'applique pas
        assert!(validate_siret("35600000000048").is_ok());
        assert!(validate_siret("35600000012345").is_ok());
    }

    #[test]
    fn siret_too_short_message() {
        let err = validate_siret("123456789012").unwrap_err();
        assert!(err.contains("14 chiffres"), "{err}");
        assert!(err.contains("12 saisis"), "{err}");
    }

    #[test]
    fn siret_non_digit() {
        assert_eq!(validate_siret("1234567890123A").unwrap_err(), SIRET_MSG_CARACTERES);
    }

    // ── NSS ──
    #[test]
    fn nss_ok() {
        let nss = format!("1850375123456{}", cle("1850375123456"));
        assert_eq!(validate_nss(&nss).unwrap(), nss);
    }

    #[test]
    fn nss_with_spaces_normalized() {
        let k = cle("1850375123456");
        let saisi = format!("1 85 03 75 123 456 {k}");
        assert_eq!(validate_nss(&saisi).unwrap(), format!("1850375123456{k}"));
    }

    #[test]
    fn nss_corse_2a_2b() {
        let a = format!("185032A123456{}", cle("185032A123456"));
        assert!(validate_nss(&a).is_ok(), "{a}");
        let b = format!("285032b123456{}", cle("285032B123456"));
        assert_eq!(validate_nss(&b).unwrap(), b.to_uppercase());
    }

    #[test]
    fn nss_letter_elsewhere_rejected() {
        assert_eq!(validate_nss("1A5032A12345678").unwrap_err(), NSS_MSG_CARACTERES);
        assert_eq!(validate_nss("185033A12345678").unwrap_err(), NSS_MSG_CARACTERES);
    }

    #[test]
    fn nss_bad_key() {
        let k: u32 = cle("1850375123456").parse().unwrap();
        let bad = format!("1850375123456{:02}", (k % 97) + 1);
        assert_eq!(validate_nss(&bad).unwrap_err(), NSS_MSG_CLE);
    }

    #[test]
    fn nss_bad_sex_digit() {
        assert_eq!(validate_nss("585037512345678").unwrap_err(), NSS_MSG_SEXE);
    }

    #[test]
    fn nss_wrong_length_message() {
        let err = validate_nss("1234567890123456").unwrap_err();
        assert!(err.contains("15 chiffres"), "{err}");
        assert!(err.contains("16 saisis"), "{err}");
    }

    #[test]
    fn nss_non_digit() {
        assert_eq!(validate_nss("12345678901234X").unwrap_err(), NSS_MSG_CARACTERES);
    }

    // ── Email ──
    #[test]
    fn email_ok() {
        assert!(validate_email("jean.dupont@clinique.fr").is_ok());
        assert!(validate_email(" a@b.co ").is_ok());
    }

    #[test]
    fn email_no_at() {
        assert_eq!(validate_email("abc.def").unwrap_err(), EMAIL_MSG_AROBASE);
    }

    #[test]
    fn email_space() {
        assert_eq!(validate_email("jean dupont@x.fr").unwrap_err(), EMAIL_MSG_ESPACE);
    }

    #[test]
    fn email_no_domain() {
        assert_eq!(validate_email("a@bc").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("a@b.c").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("@b.fr").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("a@b@c.fr").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("a@.fr").unwrap_err(), EMAIL_MSG_DOMAINE);
    }

    // ── Dates ──
    #[test]
    fn date_ok() {
        assert!(validate_date("2024-01-15").is_ok());
        assert!(validate_date_field("Date de naissance", "1985-03-15").is_ok());
        assert!(validate_date("2024-02-29").is_ok());
    }

    #[test]
    fn date_bad_format_has_label() {
        let err = validate_date_field("Date de naissance", "15/03/1985").unwrap_err();
        assert!(err.starts_with("Date de naissance :"), "{err}");
        assert!(err.contains("JJ/MM/AAAA"), "{err}");
        assert!(validate_date("2024/01/15").is_err());
    }

    #[test]
    fn date_bad_month() {
        let err = validate_date_field("Date de réalisation", "2024-13-15").unwrap_err();
        assert!(err.contains("n'existe pas"), "{err}");
        assert!(err.contains("15/13/2024"), "{err}");
        assert!(validate_date("2023-02-29").is_err());
    }

    #[test]
    fn date_absurd_year() {
        let err = validate_date_field("Date de naissance", "0198-05-03").unwrap_err();
        assert!(err.contains("0198") || err.contains("198"), "{err}");
        assert!(err.contains("1900"), "{err}");
        assert!(validate_date("2201-01-01").is_err());
        assert!(validate_date("1899-12-31").is_err());
        assert!(validate_date("1900-01-01").is_ok());
        assert!(validate_date("2200-12-31").is_ok());
    }

    // ── Helpers ──
    #[test]
    fn opt_helpers() {
        assert_eq!(opt_nss(None).unwrap(), None);
        assert_eq!(opt_nss(Some("  ".into())).unwrap(), None);
        assert_eq!(opt_siret(Some("123 456 789 00015".into())).unwrap().as_deref(), Some("12345678900015"));
        assert_eq!(opt_email(Some(" a@b.fr ".into())).unwrap().as_deref(), Some("a@b.fr"));
        assert_eq!(opt_date_field("Date", Some("".into())).unwrap(), None);
        assert!(opt_date_field("Date", Some("2024-99-01".into())).is_err());
        assert!(required_date_field("Date de réalisation", " ").unwrap_err().contains("obligatoire"));
    }

    #[test]
    fn db_err_translates_constraints() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE p (id INTEGER PRIMARY KEY);
             CREATE TABLE c (id INTEGER PRIMARY KEY, p_id INTEGER REFERENCES p(id), u TEXT UNIQUE);
             INSERT INTO p (id) VALUES (1);
             INSERT INTO c (id, p_id, u) VALUES (1, 1, 'x');",
        )
        .unwrap();
        let e = conn
            .execute("INSERT INTO c (p_id, u) VALUES (1, 'x')", [])
            .map_err(db_err("Impossible d'ajouter", "déjà présent.", "lié."))
            .unwrap_err();
        assert_eq!(e, "Impossible d'ajouter : déjà présent.");
        let e = conn
            .execute("DELETE FROM p WHERE id = 1", [])
            .map_err(db_err("Impossible de supprimer", "doublon.", "encore lié."))
            .unwrap_err();
        assert_eq!(e, "Impossible de supprimer : encore lié.");
    }
}
