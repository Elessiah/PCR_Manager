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
    sum.is_multiple_of(10)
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
/// Types de document de la fiche établissement (un autre type ne serait jamais affiché).
pub const TYPES_DOCUMENT_ETABLISSEMENT: &[&str] = &["kbis", "enregistrement", "inventaire_irsn"];

/// Type du document unique d'un contrôle ou d'une maintenance (lot H) : « bon_intervention »
/// pour une panne, « rapport » sinon.
pub fn type_document_rapport(entity_type: &str) -> &'static str {
    if entity_type == "panne" { "bon_intervention" } else { "rapport" }
}

/// Extensions acceptées pour un document joint (ajout ou import d'une sauvegarde).
pub const EXTENSIONS_DOCUMENT: [&str; 6] = ["pdf", "jpg", "jpeg", "png", "doc", "docx"];

/// Rapport d'un contrôle ou d'une maintenance (lot H) : PDF uniquement.
pub fn document_pdf_seulement(entity_type: &str) -> bool {
    matches!(entity_type, "controle_qualite" | "verification" | "panne" | "preventive")
}

/// Vérifie l'extension et le début du contenu d'un document joint (ajout ou import) : un
/// rapport de contrôle ou de maintenance est un PDF ; tout fichier commence par la signature
/// de son format (un fichier renommé n'est jamais ouvert par une autre application).
pub fn valider_contenu_document(entity_type: &str, extension: &str, debut: &[u8]) -> Result<(), String> {
    const ERR_PDF: &str = "Le rapport doit être un fichier PDF valide. Choisissez un fichier PDF.";
    const ERR_TYPE: &str = "Type de fichier non accepté : choisissez un PDF, une image (JPG, PNG) ou un document Word (DOC, DOCX).";
    const ERR_CONTENU: &str = "Le contenu du fichier ne correspond pas à son type. Choisissez un fichier PDF, JPG, PNG, DOC ou DOCX valide.";
    let ext = extension.to_ascii_lowercase();
    let pdf_seulement = document_pdf_seulement(entity_type);
    if pdf_seulement && ext != "pdf" {
        return Err(ERR_PDF.to_string());
    }
    let signature: &[u8] = match ext.as_str() {
        "pdf" => b"%PDF-",
        "jpg" | "jpeg" => &[0xFF, 0xD8, 0xFF],
        "png" => &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
        "doc" => &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1],
        "docx" => &[b'P', b'K', 0x03, 0x04],
        _ => return Err(ERR_TYPE.to_string()),
    };
    if !debut.starts_with(signature) {
        return Err(if pdf_seulement { ERR_PDF } else { ERR_CONTENU }.to_string());
    }
    Ok(())
}

/// Vérifie la cible d'un document joint : entité connue et existante, type de document
/// court en `[a-z0-9_]` (et, pour l'établissement, l'un de ses trois types).
pub fn valider_cible_document(
    conn: &rusqlite::Connection,
    entity_type: &str,
    entity_id: i64,
    type_document: &str,
) -> Result<(), String> {
    const ERR_TYPE: &str = "Type de document non pris en charge.";
    if type_document.is_empty()
        || type_document.len() > 50
        || !type_document.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    {
        return Err(ERR_TYPE.to_string());
    }
    let requete = match entity_type {
        "etablissement" => {
            if !TYPES_DOCUMENT_ETABLISSEMENT.contains(&type_document) {
                return Err(ERR_TYPE.to_string());
            }
            "SELECT 1 FROM etablissement WHERE id = ?1"
        }
        "travailleur" => "SELECT 1 FROM travailleur WHERE id = ?1",
        "appareil" => "SELECT 1 FROM appareil WHERE id = ?1",
        // Lot H : un rapport PDF par contrôle ou maintenance (bon d'intervention d'une panne).
        "controle_qualite" | "verification" | "panne" | "preventive" => {
            if type_document != type_document_rapport(entity_type) {
                return Err(ERR_TYPE.to_string());
            }
            match entity_type {
                "controle_qualite" => "SELECT 1 FROM controle_qualite WHERE id = ?1",
                "verification" => "SELECT 1 FROM verification_technique WHERE id = ?1",
                "panne" => "SELECT 1 FROM panne WHERE id = ?1",
                _ => "SELECT 1 FROM maintenance_preventive WHERE id = ?1",
            }
        }
        _ => return Err(ERR_TYPE.to_string()),
    };
    let existe = conn
        .query_row(requete, [entity_id], |_| Ok(()))
        .map(|_| true)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(false),
            e => Err(e),
        })
        .map_err(|e| {
            eprintln!("[ERR] cible document: {}", e);
            "Impossible d'enregistrer le document".to_string()
        })?;
    if !existe {
        return Err("L'élément auquel rattacher le document n'existe plus. Rechargez la page.".to_string());
    }
    Ok(())
}

/// Longueur maximale (caractères) d'une saisie recopiée dans un message d'erreur.
const APERCU_MAX: usize = 20;

/// Saisie recopiée dans un message : caractères de contrôle retirés (pas de fausses lignes
/// dans les traces) et longueur bornée (un fichier importé peut contenir un texte énorme).
pub fn apercu_saisie(s: &str) -> String {
    let propre: String = s.chars().filter(|c| !c.is_control()).collect();
    if propre.chars().count() > APERCU_MAX {
        format!("{}…", propre.chars().take(APERCU_MAX).collect::<String>())
    } else {
        propre
    }
}

pub fn validate_date_field(label: &str, s: &str) -> Result<(), String> {
    use chrono::Datelike;
    let s = s.trim();
    let b = s.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shape_ok {
        let s = apercu_saisie(s);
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

/// Longueur maximale d'un numéro de dosimétrie (passive ou opérationnelle), comme la saisie.
pub const NUMERO_DOSIMETRIE_MAX: usize = 50;

/// Numéro de dosimétrie (`type_dosimetrie` : « passive » ou « operationnelle ») au plus
/// `NUMERO_DOSIMETRIE_MAX` caractères, sans caractère de contrôle (tabulation, retour à la
/// ligne…). Une valeur identique à celle déjà en base (`actuel`, ancienne saisie) reste
/// acceptée : la fiche peut toujours être enregistrée.
/// Le message ne reprend jamais la valeur saisie (donnée personnelle).
pub fn numero_dosimetrie_valide(type_dosimetrie: &str, numero: &str, actuel: Option<&str>) -> Result<(), String> {
    let numero = numero.trim();
    if actuel.is_some_and(|a| a.trim() == numero) {
        return Ok(());
    }
    let libelle = if type_dosimetrie == "passive" { "dosimétrie passive" } else { "dosimétrie opérationnelle" };
    if numero.chars().any(char::is_control) {
        return Err(format!("Le numéro de {libelle} contient un caractère non autorisé (tabulation ou retour à la ligne)."));
    }
    if numero.chars().count() > NUMERO_DOSIMETRIE_MAX {
        return Err(format!("Le numéro de {libelle} ne doit pas dépasser {NUMERO_DOSIMETRIE_MAX} caractères."));
    }
    Ok(())
}

/// Numéro de dosimétrie optionnel à enregistrer : espaces de bord retirés, vide → `None`.
pub fn numero_dosimetrie_nettoye(v: Option<String>) -> Option<String> {
    v.map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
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

/// Date obligatoire (AAAA-MM-JJ), jamais dans le futur (`aujourd_hui` : AAAA-MM-JJ) ni avant
/// 1950 : réalisation d'un contrôle, date d'une panne ou d'une maintenance (lot H).
pub fn required_past_date(label: &str, v: &str, aujourd_hui: &str) -> Result<String, String> {
    let d = required_date_field(label, v)?;
    if d.as_str() > aujourd_hui {
        return Err(format!("{label} ne peut pas être dans le futur. Saisissez une date passée ou celle du jour."));
    }
    if d.as_str() < "1950-01-01" {
        return Err(format!("{label} doit être postérieure au 01/01/1950."));
    }
    Ok(d)
}

/// Texte saisi (blancs retirés), au plus `max` caractères, sans caractère de contrôle sauf les
/// retours à la ligne et tabulations ; `None` si vide. `obligatoire` : vide refusé.
pub fn texte_saisi(label: &str, v: Option<&str>, max: usize, obligatoire: bool) -> Result<Option<String>, String> {
    let t = v.map(str::trim).unwrap_or("");
    if t.is_empty() {
        return if obligatoire { Err(format!("{label} est obligatoire.")) } else { Ok(None) };
    }
    if t.chars().count() > max {
        return Err(format!("{label} : {max} caractères au maximum."));
    }
    if t.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(format!("{label} contient un caractère non autorisé."));
    }
    Ok(Some(t.to_string()))
}

/// Saisie (groupée) d'une formation à un appareil : au moins un travailleur, au plus `max`,
/// identifiants strictement positifs (jamais une ligne inexistante cherchée en base).
pub fn valider_saisie_formation(travailleur_ids: &[i64], appareil_id: i64, max: usize) -> Result<(), String> {
    const ACTION: &str = "Impossible d'enregistrer la formation";
    if travailleur_ids.is_empty() {
        return Err(format!("{ACTION} : cochez au moins un travailleur."));
    }
    if travailleur_ids.len() > max {
        return Err(format!("{ACTION} : trop de travailleurs sélectionnés."));
    }
    if appareil_id < 1 {
        return Err(format!("{ACTION} : l'appareil n'existe plus. Rechargez la page."));
    }
    if travailleur_ids.iter().any(|&id| id < 1) {
        return Err(format!("{ACTION} : un travailleur sélectionné n'existe plus. Rechargez la page."));
    }
    Ok(())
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
        if detail.contains(crate::commands::garde_import::MARQUEUR) {
            format!("{action} : {}", crate::commands::garde_import::MESSAGE)
        } else if detail.contains("UNIQUE constraint failed") {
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

// ────────────────────────────────────────────────────────────────────────────
// Coordonnées de l'établissement (mêmes règles que la fiche : src/lib/formats.ts,
// src/modules/etablissement/validation.ts) : fiche (create/update) et import.
// ────────────────────────────────────────────────────────────────────────────

/// `STATUTS_JURIDIQUES` (src/modules/etablissement/validation.ts) : la fiche n'accepte que
/// cette liste (liste déroulante).
pub const STATUTS_JURIDIQUES: [&str; 7] =
    ["SAS", "SA", "SARL", "EIRL", "SCM", "Association", "Établissement public"];

/// Longueur maximale (caractères) d'un téléphone saisi ou importé (`TELEPHONE_MAX`, formats.ts).
pub const TELEPHONE_MAX: usize = 30;

/// Longueur maximale (caractères) d'un texte libre importé (dénomination, adresse, ville).
pub const TEXTE_IMPORT_MAX: usize = 500;

/// `validateCodePostal` (src/lib/formats.ts) : 5 chiffres, espaces retirés ; `None` si invalide.
pub fn normaliser_code_postal(v: &str) -> Option<String> {
    let n: String = v.chars().filter(|c| !c.is_whitespace()).collect();
    (n.len() == 5 && n.chars().all(|c| c.is_ascii_digit())).then_some(n)
}

/// `validatePhone` puis `normalizePhone` (src/lib/formats.ts) : 10 chiffres français (0X ou
/// +33 / 0033), enregistrés « 06 12 34 56 78 », ou numéro international « + » de 8 à 15
/// chiffres, conservé tel quel ; `None` si invalide ou plus long que `TELEPHONE_MAX`.
pub fn normaliser_telephone(s: &str) -> Option<String> {
    if s.chars().count() > TELEPHONE_MAX
        || s.chars().any(|c| !(c.is_ascii_digit() || c.is_whitespace() || ".+-()".contains(c)))
    {
        return None;
    }
    let mut d: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
    if let Some(rest) = d.strip_prefix("0033") {
        d = format!("+33{rest}");
    }
    if let Some(rest) = d.strip_prefix("+33") {
        let rest = rest.strip_prefix('0').unwrap_or(rest);
        if rest.len() == 9 {
            d = format!("0{rest}");
        }
    }
    if d.len() == 10 && d.starts_with('0') && d.chars().all(|c| c.is_ascii_digit()) {
        let paires: Vec<&str> = (0..5).map(|k| &d[2 * k..2 * k + 2]).collect();
        return Some(paires.join(" "));
    }
    let chiffres = s.chars().filter(char::is_ascii_digit).count();
    (s.starts_with('+') && (8..=15).contains(&chiffres)).then(|| s.to_string())
}

/// `validateSiteInternet` (src/modules/etablissement/validation.ts) :
/// `^(https?://)?[^\s/]+\.[a-z]{2,}(/.*)?$` (insensible à la casse).
pub fn site_internet_valide(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) {
        return false;
    }
    let bas = s.to_ascii_lowercase();
    let sans_schema = bas
        .strip_prefix("https://")
        .or_else(|| bas.strip_prefix("http://"))
        .unwrap_or(&bas);
    let hote = sans_schema.split('/').next().unwrap_or_default();
    match hote.rsplit_once('.') {
        Some((avant, tld)) => !avant.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_lowercase()),
        None => false,
    }
}

/// Texte libre importé (déjà sans espaces autour) : `None` s'il dépasse `TEXTE_IMPORT_MAX`
/// caractères ou contient un caractère de contrôle (fichier modifié).
pub fn texte_importe(v: &str) -> Option<String> {
    texte_importe_valide(v).then(|| v.to_string())
}

/// Texte libre importé acceptable : au plus `TEXTE_IMPORT_MAX` caractères, sans caractère de
/// contrôle ni de mise en forme bidirectionnelle (fichier modifié).
pub fn texte_importe_valide(v: &str) -> bool {
    v.chars().count() <= TEXTE_IMPORT_MAX && !v.chars().any(caractere_interdit)
}

/// Caractère de contrôle, ou de mise en forme bidirectionnelle (U+200E, U+200F, U+202A à
/// U+202E, U+2066 à U+2069) : il ferait afficher un nom autrement qu'il n'est écrit (sélecteur,
/// confirmation de suppression, PDF). Revue sécurité du lot T.
pub fn caractere_interdit(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Dénomination d'un établissement saisie (création, fiche, « Créer une nouvelle entreprise » à
/// l'import) : sans espaces autour, obligatoire, au plus `TEXTE_IMPORT_MAX` caractères (comme une
/// dénomination importée), sans caractère interdit (`caractere_interdit`). Revue sécurité du lot T.
pub fn valider_denomination(v: &str) -> Result<String, String> {
    let d = v.trim();
    if d.is_empty() {
        return Err("La dénomination de l'établissement est obligatoire. Ex. Clinique du Parc.".to_string());
    }
    if d.chars().count() > TEXTE_IMPORT_MAX {
        return Err(format!("La dénomination de l'établissement : {TEXTE_IMPORT_MAX} caractères au maximum."));
    }
    if d.chars().any(|c| caractere_interdit(c) || caractere_invisible(c)) {
        return Err("La dénomination de l'établissement contient un caractère non autorisé.".to_string());
    }
    Ok(d.to_string())
}

/// Caractère sans largeur (U+200B à U+200D, U+2060, U+FEFF) : deux dénominations qui ne
/// diffèrent que par lui s'affichent pareil (sélecteur, confirmation de suppression), et
/// `String.prototype.trim` (fenêtre) retire U+FEFF quand `str::trim` le garde. Refusé dans une
/// dénomination saisie, retiré à l'affichage. Revue sécurité du lot T, cycle 3.
pub fn caractere_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// Dénomination enregistrée telle qu'elle est affichée (sélecteur, fiche, confirmation de
/// suppression, étapes de l'import) : une dénomination enregistrée avant `valider_denomination`
/// (version précédente, ancien import) peut contenir des caractères interdits. Caractères de
/// mise en forme bidirectionnelle et sans largeur retirés, caractères de contrôle remplacés
/// par une espace. Revue sécurité du lot T, cycles 2 et 3.
pub fn denomination_affichable(v: &str) -> String {
    v.chars()
        .filter_map(|c| match c {
            c if c.is_control() => Some(' '),
            c if caractere_interdit(c) || caractere_invisible(c) => None,
            c => Some(c),
        })
        .collect()
}

pub const STATUT_MSG: &str = "Statut juridique non pris en charge : choisissez une valeur de la liste.";
pub const CODE_POSTAL_MSG: &str = "Le code postal doit comporter 5 chiffres. Ex. 75015.";
pub const TELEPHONE_MSG_CARACTERES: &str = "Le téléphone ne doit contenir que des chiffres. Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.";
pub const TELEPHONE_MSG_LONG: &str = "Numéro de téléphone trop long (30 caractères maximum). Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.";
pub const TELEPHONE_MSG_INCOMPLET: &str = "Numéro de téléphone incomplet : 10 chiffres attendus. Ex. 06 12 34 56 78 ou +33 6 12 34 56 78.";
pub const SITE_MSG_ESPACE: &str = "L'adresse du site ne doit pas contenir d'espace. Ex. www.clinique-saint-louis.fr.";
pub const SITE_MSG_INCOMPLET: &str = "Adresse de site incomplète. Ex. www.clinique-saint-louis.fr.";

/// Statut juridique, code postal, téléphone et site de la fiche (vides acceptés) : mêmes
/// règles et messages que le formulaire, appliquées aussi aux appels IPC directs.
pub fn valider_coordonnees_etablissement(
    statut_juridique: Option<&str>,
    code_postal: Option<&str>,
    telephone: Option<&str>,
    site_internet: Option<&str>,
) -> Result<(), String> {
    fn rempli(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    if rempli(statut_juridique).is_some_and(|s| !STATUTS_JURIDIQUES.contains(&s)) {
        return Err(STATUT_MSG.to_string());
    }
    if rempli(code_postal).is_some_and(|s| normaliser_code_postal(s).is_none()) {
        return Err(CODE_POSTAL_MSG.to_string());
    }
    if let Some(t) = rempli(telephone) {
        if t.chars().any(|c| !(c.is_ascii_digit() || c.is_whitespace() || ".+-()".contains(c))) {
            return Err(TELEPHONE_MSG_CARACTERES.to_string());
        }
        if t.chars().count() > TELEPHONE_MAX {
            return Err(TELEPHONE_MSG_LONG.to_string());
        }
        if normaliser_telephone(t).is_none() {
            return Err(TELEPHONE_MSG_INCOMPLET.to_string());
        }
    }
    if let Some(s) = rempli(site_internet) {
        if s.chars().any(char::is_whitespace) {
            return Err(SITE_MSG_ESPACE.to_string());
        }
        if !site_internet_valide(s) {
            return Err(SITE_MSG_INCOMPLET.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Clé NIR = 97 - (13 premiers chiffres mod 97), 2A → 19, 2B → 18.
    fn cle(body: &str) -> String {
        let b = body.replacen("2A", "19", 1).replacen("2B", "18", 1);
        format!("{:02}", 97 - b.parse::<u64>().unwrap() % 97)
    }

    // ── Cible d'un document joint ──
    fn db_cible() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("schema.sql")).unwrap();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique')", []).unwrap();
        conn
    }

    #[test]
    fn test_valider_cible_document_types_etablissement_acceptes() {
        let conn = db_cible();
        for t in TYPES_DOCUMENT_ETABLISSEMENT {
            assert!(valider_cible_document(&conn, "etablissement", 1, t).is_ok(), "{t}");
        }
    }

    #[test]
    fn test_valider_cible_document_refuse_type_ou_entite_inconnus() {
        let conn = db_cible();
        assert!(valider_cible_document(&conn, "etablissement", 1, "autre").is_err());
        assert!(valider_cible_document(&conn, "etablissement", 1, "").is_err());
        assert!(valider_cible_document(&conn, "etablissement", 1, "../kbis").is_err());
        assert!(valider_cible_document(&conn, "travailleur", 1, &"a".repeat(51)).is_err());
        assert!(valider_cible_document(&conn, "document", 1, "kbis").is_err());
    }

    #[test]
    fn test_valider_cible_document_refuse_entite_absente() {
        let conn = db_cible();
        let err = valider_cible_document(&conn, "etablissement", 999, "kbis").unwrap_err();
        assert!(err.contains("n'existe plus"));
        assert!(valider_cible_document(&conn, "travailleur", 1, "attestation").is_err());
    }

    // ── Aperçu de saisie dans les messages ──
    #[test]
    fn test_apercu_saisie_courte_inchangee() {
        assert_eq!(apercu_saisie("31/02/2026"), "31/02/2026");
    }

    #[test]
    fn test_apercu_saisie_longue_tronquee() {
        let a = apercu_saisie(&"x".repeat(10_000));
        assert_eq!(a.chars().count(), 21);
        assert!(a.ends_with('…'));
    }

    #[test]
    fn test_apercu_saisie_retire_les_caracteres_de_controle() {
        assert_eq!(apercu_saisie("ab\n[AUDIT] faux\r\u{1b}"), "ab[AUDIT] faux");
    }

    #[test]
    fn test_validate_date_field_message_borne_la_valeur() {
        let err = validate_date_field("Date", &format!("{}\nfaux", "9".repeat(5000))).unwrap_err();
        assert!(err.len() < 300, "message borné : {} octets", err.len());
        assert!(!err.contains('\n'));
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

    // ── Alignement des messages avec le front (src/lib/formats.ts) ──
    // Chaînes recopiées littéralement depuis formats.ts : si l'une change d'un côté,
    // ce test casse et rappelle de mettre l'autre côté à jour.

    #[test]
    fn messages_identiques_au_front() {
        assert_eq!(NSS_MSG_CARACTERES, "Le n° de sécurité sociale ne doit contenir que des chiffres (2A/2B acceptés pour la Corse). Ex. 1 85 03 75 123 456 78.");
        assert_eq!(NSS_MSG_SEXE, "Le n° de sécurité sociale doit commencer par 1 (homme) ou 2 (femme). Ex. 1 85 03 75 123 456 78.");
        assert_eq!(NSS_MSG_CLE, "La clé du n° de sécurité sociale (2 derniers chiffres) ne correspond pas. Vérifiez la saisie sur la carte Vitale.");
        assert_eq!(SIRET_MSG_CARACTERES, "Le SIRET ne doit contenir que des chiffres. Ex. 732 829 320 00074.");
        assert_eq!(SIRET_MSG_CLE, "Ce SIRET n'existe pas (clé de contrôle incorrecte). Vérifiez-le sur votre Kbis ou sur annuaire-entreprises.data.gouv.fr.");
        assert_eq!(EMAIL_MSG_ESPACE, "L'adresse email ne doit pas contenir d'espace. Ex. jean.dupont@clinique.fr.");
        assert_eq!(EMAIL_MSG_AROBASE, "Il manque le « @ » dans l'adresse email. Ex. jean.dupont@clinique.fr.");
        assert_eq!(EMAIL_MSG_DOMAINE, "Adresse email incomplète : il manque le domaine (ex. @clinique.fr).");
    }

    #[test]
    fn messages_longueur_identiques_au_front() {
        assert_eq!(
            validate_nss("12345").unwrap_err(),
            "Le n° de sécurité sociale doit comporter 15 chiffres (13 + 2 de clé) — 5 saisis. Ex. 1 85 03 75 123 456 78."
        );
        assert_eq!(
            validate_nss("1").unwrap_err(),
            "Le n° de sécurité sociale doit comporter 15 chiffres (13 + 2 de clé) — 1 saisi. Ex. 1 85 03 75 123 456 78."
        );
        assert_eq!(
            validate_siret("1234567890123").unwrap_err(),
            "Le SIRET doit comporter exactement 14 chiffres (SIREN à 9 chiffres + NIC à 5 chiffres) — 13 saisis."
        );
        assert_eq!(
            validate_siret("7").unwrap_err(),
            "Le SIRET doit comporter exactement 14 chiffres (SIREN à 9 chiffres + NIC à 5 chiffres) — 1 saisi."
        );
    }

    // ── NSS : compléments ──

    #[test]
    fn nss_separateurs_varies() {
        let k = cle("2900175123456");
        let attendu = format!("2900175123456{k}");
        for saisi in [
            format!("2.90.01.75.123.456.{k}"),
            format!("2-90-01-75-123-456-{k}"),
            format!("2_90_01_75_123_456_{k}"),
            format!("\t2 90 01 75 123 456 {k}\n"),
        ] {
            assert_eq!(validate_nss(&saisi).unwrap(), attendu, "{saisi:?}");
        }
    }

    #[test]
    fn nss_corse_avec_cle_calculee_sans_substitution_refusee() {
        // Clé calculée comme si 2A valait 18 (2B) : doit être refusée
        let body = "185032A123456";
        let cle_fausse = cle("185032B123456");
        assert_ne!(cle_fausse, cle(body));
        assert_eq!(validate_nss(&format!("{body}{cle_fausse}")).unwrap_err(), NSS_MSG_CLE);
        // Clé correcte, en minuscules et avec espaces
        let ok = format!("1 85 03 2a 123 456 {}", cle(body));
        assert_eq!(validate_nss(&ok).unwrap(), format!("{body}{}", cle(body)));
    }

    #[test]
    fn nss_corse_lettre_autre_que_a_b_refusee() {
        assert_eq!(validate_nss("185032C12345678").unwrap_err(), NSS_MSG_CARACTERES);
        // A/B en 7e position mais pas précédé de 2 (ex. 1A)
        assert_eq!(validate_nss("185031A12345678").unwrap_err(), NSS_MSG_CARACTERES);
        // A dans la clé
        assert_eq!(validate_nss("18503751234567A").unwrap_err(), NSS_MSG_CARACTERES);
    }

    #[test]
    fn nss_premier_chiffre() {
        for premier in ['1', '2', '3', '7', '8'] {
            let body = format!("{premier}850375123456");
            let nss = format!("{body}{}", cle(&body));
            assert!(validate_nss(&nss).is_ok(), "{nss}");
        }
        for premier in ['0', '4', '5', '6', '9'] {
            let body = format!("{premier}850375123456");
            let nss = format!("{body}{}", cle(&body));
            assert_eq!(validate_nss(&nss).unwrap_err(), NSS_MSG_SEXE, "{nss}");
        }
    }

    #[test]
    fn nss_cle_97_quand_reste_nul() {
        // 13 premiers chiffres multiples de 97 → clé = 97 (jamais 00)
        let n: u64 = 1_000_000_000_000u64.div_ceil(97) * 97;
        let body = n.to_string();
        assert_eq!(body.len(), 13);
        assert_eq!(cle(&body), "97");
        assert!(validate_nss(&format!("{body}97")).is_ok());
        assert_eq!(validate_nss(&format!("{body}00")).unwrap_err(), NSS_MSG_CLE);
    }

    #[test]
    fn nss_caracteres_et_vide() {
        assert_eq!(validate_nss("").unwrap_err(), NSS_MSG_CARACTERES);
        assert_eq!(validate_nss(" - . ").unwrap_err(), NSS_MSG_CARACTERES);
        assert_eq!(validate_nss("1 85 03 75 123 456 7é").unwrap_err(), NSS_MSG_CARACTERES);
        assert_eq!(validate_nss("1/85/03/75/123/456/78").unwrap_err(), NSS_MSG_CARACTERES);
        // Les caractères sont vérifiés avant la longueur (même ordre que le front)
        assert_eq!(validate_nss("12X").unwrap_err(), NSS_MSG_CARACTERES);
    }

    #[test]
    fn nss_longueur_14() {
        let err = validate_nss("1 85 03 75 123 456 7").unwrap_err();
        assert!(err.contains("14 saisis"), "{err}");
    }

    // ── SIRET : compléments ──

    #[test]
    fn siret_exemple_du_message_valide() {
        // L'exemple affiché à l'utilisateur doit lui-même être valide.
        assert_eq!(validate_siret("732 829 320 00074").unwrap(), "73282932000074");
    }

    #[test]
    fn siret_la_poste_seulement_siren_complet() {
        // Préfixe 35600000 sans le 9e zéro : pas d'exception, Luhn appliqué
        assert_eq!(validate_siret("35600001000000").unwrap_err(), SIRET_MSG_CLE);
        // La Poste mais longueur incorrecte : refusé quand même
        assert!(validate_siret("3560000000004").unwrap_err().contains("13 saisis"));
    }

    #[test]
    fn siret_caracteres_et_vide() {
        assert_eq!(validate_siret("").unwrap_err(), SIRET_MSG_CARACTERES);
        assert_eq!(validate_siret("   ").unwrap_err(), SIRET_MSG_CARACTERES);
        assert_eq!(validate_siret("732/829/320/00074").unwrap_err(), SIRET_MSG_CARACTERES);
        assert_eq!(validate_siret("FR 732 829 320").unwrap_err(), SIRET_MSG_CARACTERES);
    }

    #[test]
    fn siret_longueur_15() {
        let err = validate_siret("732 829 320 000740").unwrap_err();
        assert!(err.contains("15 saisis"), "{err}");
    }

    #[test]
    fn luhn_reference() {
        assert!(luhn_ok("73282932000074"));
        assert!(!luhn_ok("73282932000075"));
        assert!(luhn_ok("0"));
    }

    // ── Email : compléments ──

    #[test]
    fn email_cas_limites() {
        assert!(validate_email("prenom.nom+pcr@sous.domaine.clinique.fr").is_ok());
        assert_eq!(validate_email("a@b.fr.").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("a@").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert_eq!(validate_email("@").unwrap_err(), EMAIL_MSG_DOMAINE);
        // TLD d'un seul caractère (non ASCII compté comme 1 caractère, comme en JS)
        assert_eq!(validate_email("a@b.\u{e9}").unwrap_err(), EMAIL_MSG_DOMAINE);
        assert!(validate_email("a@b.f\u{e9}").is_ok());
        // Espace insécable : refusé comme un espace
        assert_eq!(validate_email("jean\u{a0}dupont@x.fr").unwrap_err(), EMAIL_MSG_ESPACE);
        // L'espace est signalé avant l'absence de @ (même ordre que le front)
        assert_eq!(validate_email("jean dupont").unwrap_err(), EMAIL_MSG_ESPACE);
    }

    // ── Dates : compléments ──

    #[test]
    fn date_inexistante_30_fevrier() {
        let err = validate_date_field("Date de visite médicale", "2024-02-30").unwrap_err();
        assert_eq!(
            err,
            "Date de visite médicale : le 30/02/2024 n'existe pas dans le calendrier. Vérifiez le jour et le mois (format JJ/MM/AAAA, ex. 15/03/1985)."
        );
        assert!(validate_date("2024-04-31").is_err());
        assert!(validate_date("2024-00-10").is_err());
        assert!(validate_date("2024-01-00").is_err());
    }

    #[test]
    fn date_format_message_complet() {
        assert_eq!(
            validate_date_field("Date de naissance", "1985-3-15").unwrap_err(),
            "Date de naissance : « 1985-3-15 » n'est pas une date valide. Saisissez-la au format JJ/MM/AAAA, ex. 15/03/1985."
        );
        for bad in ["", "abcd-ef-gh", "2024-01-15T00:00", "20240115", "+024-01-15", "2024-01-1\u{e9}"] {
            let err = validate_date_field("Date", bad).unwrap_err();
            assert!(err.starts_with("Date :"), "{bad:?} → {err}");
        }
    }

    #[test]
    fn date_trim_accepte() {
        assert!(validate_date_field("Date", " 2024-01-15 ").is_ok());
    }

    #[test]
    fn date_annee_hors_bornes_message_complet() {
        assert_eq!(
            validate_date_field("Date de naissance", "1899-12-31").unwrap_err(),
            "Date de naissance : l'année 1899 n'est pas plausible (attendue entre 1900 et 2200). Vérifiez la saisie, ex. 15/03/1985."
        );
        assert!(validate_date_field("Date", "0000-01-01").unwrap_err().contains("l'année 0 "));
        assert!(validate_date_field("Date", "9999-12-31").unwrap_err().contains("9999"));
    }

    // ── Helpers : compléments ──

    #[test]
    fn opt_nss_renvoie_valeur_normalisee() {
        let k = cle("185032A123456");
        assert_eq!(
            opt_nss(Some(format!(" 1 85 03 2a 123 456 {k} "))).unwrap(),
            Some(format!("185032A123456{k}"))
        );
        assert_eq!(opt_nss(Some(String::new())).unwrap(), None);
        assert_eq!(opt_nss(Some("123".into())).unwrap_err(), validate_nss("123").unwrap_err());
    }

    #[test]
    fn opt_siret_vide_et_erreur() {
        assert_eq!(opt_siret(None).unwrap(), None);
        assert_eq!(opt_siret(Some(" \t ".into())).unwrap(), None);
        assert_eq!(opt_siret(Some("12345678900016".into())).unwrap_err(), SIRET_MSG_CLE);
    }

    #[test]
    fn opt_email_vide_et_erreur() {
        assert_eq!(opt_email(None).unwrap(), None);
        assert_eq!(opt_email(Some("   ".into())).unwrap(), None);
        assert_eq!(opt_email(Some("abc".into())).unwrap_err(), EMAIL_MSG_AROBASE);
    }

    #[test]
    fn opt_date_field_trim_et_label() {
        assert_eq!(opt_date_field("Date", None).unwrap(), None);
        assert_eq!(opt_date_field("Date", Some("   ".into())).unwrap(), None);
        assert_eq!(opt_date_field("Date", Some(" 2024-01-15 ".into())).unwrap().as_deref(), Some("2024-01-15"));
        assert!(opt_date_field("Date de réalisation", Some("2024-02-30".into())).unwrap_err().starts_with("Date de réalisation :"));
    }

    #[test]
    fn required_date_field_cas() {
        assert_eq!(
            required_date_field("La date d'échéance", "").unwrap_err(),
            "La date d'échéance est obligatoire. Ex. 15/03/2025."
        );
        assert_eq!(required_date_field("La date d'échéance", " 2025-03-15 ").unwrap(), "2025-03-15");
        assert!(required_date_field("La date d'échéance", "2025-13-01").unwrap_err().starts_with("La date d'échéance :"));
    }

    // ── db_err : tous les cas ──

    fn sqlite_failure(code: i32, msg: &str) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), Some(msg.to_string()))
    }

    #[test]
    fn db_err_check_not_null_reels() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE t (id INTEGER PRIMARY KEY, nom TEXT NOT NULL, sexe TEXT CHECK(sexe IN ('M', 'F')));",
        )
        .unwrap();
        let e = conn
            .execute("INSERT INTO t (nom, sexe) VALUES ('a', 'X')", [])
            .map_err(db_err("Impossible d'enregistrer le travailleur", "d", "l"))
            .unwrap_err();
        assert_eq!(e, "Impossible d'enregistrer le travailleur : une valeur saisie n'est pas autorisée (choisissez une valeur proposée dans la liste).");
        let e = conn
            .execute("INSERT INTO t (nom) VALUES (NULL)", [])
            .map_err(db_err("Impossible d'enregistrer le travailleur", "d", "l"))
            .unwrap_err();
        assert_eq!(e, "Impossible d'enregistrer le travailleur : un champ obligatoire n'est pas renseigné.");
    }

    #[test]
    fn db_err_aucune_ligne() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);").unwrap();
        let e = conn
            .query_row("SELECT id FROM t WHERE id = 1", [], |r| r.get::<_, i64>(0))
            .map_err(db_err("Impossible de charger l'appareil", "d", "l"))
            .unwrap_err();
        assert_eq!(e, "Impossible de charger l'appareil : l'élément n'existe plus (il a peut-être été supprimé). Rechargez la page.");
    }

    #[test]
    fn db_err_base_verrouillee() {
        let e = db_err("Impossible d'enregistrer", "d", "l")(sqlite_failure(rusqlite::ffi::SQLITE_BUSY, "database is locked"));
        assert_eq!(e, "Impossible d'enregistrer : la base de données est occupée. Réessayez dans quelques secondes.");
    }

    #[test]
    fn db_err_cas_generique_sans_texte_brut() {
        let e = db_err("Impossible d'enregistrer", "d", "l")(sqlite_failure(
            rusqlite::ffi::SQLITE_ERROR,
            "no such column: secret_col in table travailleur",
        ));
        assert_eq!(e, "Impossible d'enregistrer. Réessayez ; si le problème persiste, redémarrez l'application.");
        let e = db_err("Impossible d'enregistrer", "d", "l")(rusqlite::Error::InvalidColumnName("x".into()));
        assert!(!e.to_lowercase().contains("column"), "{e}");
    }

    #[test]
    fn db_err_jamais_de_texte_sqlite_brut() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE p (id INTEGER PRIMARY KEY);
             CREATE TABLE c (id INTEGER PRIMARY KEY, p_id INTEGER NOT NULL REFERENCES p(id), u TEXT UNIQUE, k TEXT CHECK(k IN ('a')));
             INSERT INTO p (id) VALUES (1);
             INSERT INTO c (p_id, u) VALUES (1, 'x');",
        )
        .unwrap();
        for sql in [
            "INSERT INTO c (p_id, u) VALUES (1, 'x')",
            "INSERT INTO c (p_id) VALUES (42)",
            "INSERT INTO c (p_id, k) VALUES (1, 'z')",
            "INSERT INTO c (p_id) VALUES (NULL)",
            "INSERT INTO inexistante VALUES (1)",
        ] {
            let e = conn
                .execute(sql, [])
                .map_err(db_err("Impossible d'enregistrer", "doublon.", "lien."))
                .unwrap_err();
            assert!(e.starts_with("Impossible d'enregistrer"), "{sql} → {e}");
            for brut in ["constraint", "failed", "c.u", "c.p_id", "inexistante", "SQLITE", "no such"] {
                assert!(!e.contains(brut), "{sql} → {e} contient « {brut} »");
            }
        }
    }

    // ── Revue sécurité 2 : coordonnées de l'établissement ─────────────────────

    #[test]
    fn texte_importe_500_caracteres_accepte() {
        assert!(texte_importe(&"a".repeat(TEXTE_IMPORT_MAX)).is_some());
    }

    #[test]
    fn texte_importe_501_caracteres_refuse() {
        assert_eq!(texte_importe(&"a".repeat(TEXTE_IMPORT_MAX + 1)), None);
    }

    #[test]
    fn texte_importe_caractere_de_controle_refuse() {
        assert_eq!(texte_importe("12 rue\nde Paris"), None);
        assert_eq!(texte_importe("12 rue\u{85}de Paris"), None);
    }

    #[test]
    fn normaliser_telephone_30_caracteres_accepte() {
        let t = format!("+1 202 555 0100{}", " ".repeat(TELEPHONE_MAX - 15));
        assert_eq!(t.chars().count(), TELEPHONE_MAX);
        assert!(normaliser_telephone(&t).is_some());
    }

    #[test]
    fn normaliser_telephone_31_caracteres_refuse() {
        let t = format!("+1 202 555 0100{}", " ".repeat(TELEPHONE_MAX - 14));
        assert_eq!(normaliser_telephone(&t), None);
    }

    #[test]
    fn valider_coordonnees_vides_acceptees() {
        assert!(valider_coordonnees_etablissement(None, Some(""), Some("  "), None).is_ok());
    }

    #[test]
    fn valider_coordonnees_valides_acceptees() {
        assert!(valider_coordonnees_etablissement(Some("SAS"), Some("75 015"), Some("0612345678"), Some("www.clinique.fr")).is_ok());
    }

    #[test]
    fn valider_coordonnees_statut_hors_liste_refuse() {
        assert_eq!(valider_coordonnees_etablissement(Some("SNC"), None, None, None).unwrap_err(), STATUT_MSG);
    }

    #[test]
    fn valider_coordonnees_code_postal_invalide_refuse() {
        assert_eq!(valider_coordonnees_etablissement(None, Some("750"), None, None).unwrap_err(), CODE_POSTAL_MSG);
    }

    #[test]
    fn valider_coordonnees_telephone_lettres_refuse() {
        assert_eq!(valider_coordonnees_etablissement(None, None, Some("hello"), None).unwrap_err(), TELEPHONE_MSG_CARACTERES);
    }

    #[test]
    fn valider_coordonnees_telephone_trop_long_refuse() {
        let t = format!("+1{}", "0".repeat(TELEPHONE_MAX));
        assert_eq!(valider_coordonnees_etablissement(None, None, Some(&t), None).unwrap_err(), TELEPHONE_MSG_LONG);
    }

    #[test]
    fn valider_coordonnees_telephone_incomplet_refuse() {
        assert_eq!(valider_coordonnees_etablissement(None, None, Some("04 72"), None).unwrap_err(), TELEPHONE_MSG_INCOMPLET);
    }

    #[test]
    fn valider_coordonnees_site_avec_espace_refuse() {
        assert_eq!(valider_coordonnees_etablissement(None, None, None, Some("www.a b.fr")).unwrap_err(), SITE_MSG_ESPACE);
    }

    #[test]
    fn valider_coordonnees_site_incomplet_refuse() {
        assert_eq!(valider_coordonnees_etablissement(None, None, None, Some("clinique")).unwrap_err(), SITE_MSG_INCOMPLET);
    }

    #[test]
    fn texte_importe_valide_limites() {
        assert!(texte_importe_valide(&"é".repeat(TEXTE_IMPORT_MAX)));
        assert!(!texte_importe_valide(&"é".repeat(TEXTE_IMPORT_MAX + 1)));
        assert!(!texte_importe_valide("Radio\u{0}protection"));
        assert!(!texte_importe_valide("Radio\tprotection"));
        assert!(!texte_importe_valide("Clinique\u{202E}kraP"));
        assert!(!texte_importe_valide("Clinique\u{2066}A"));
        assert!(texte_importe_valide("Clinique Saint-Éloi ✓"));
    }

    #[test]
    fn denomination_affichable_sans_caractere_interdit() {
        assert_eq!(denomination_affichable("Clinique du Parc"), "Clinique du Parc");
        assert_eq!(denomination_affichable("Clinique \u{202E}kraP\u{202C}"), "Clinique kraP");
        assert_eq!(denomination_affichable("A\u{200E}\u{200F}\u{2066}B\u{2069}"), "AB");
        assert_eq!(denomination_affichable("Cli\nnique\t\u{0}"), "Cli nique  ");
        assert_eq!(denomination_affichable("Saint-Éloi ✓"), "Saint-Éloi ✓");
        assert!(valider_denomination(denomination_affichable("X\u{202E}\n").trim()).is_ok());
    }

    #[test]
    fn denomination_caracteres_sans_largeur_refuses_et_retires_a_l_affichage() {
        for c in ['\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{FEFF}'] {
            assert!(valider_denomination(&format!("Cab{c}inet")).is_err(), "{:?}", c);
            assert_eq!(denomination_affichable(&format!("{c}Cab{c}inet{c}")), "Cabinet");
        }
        // U+FEFF autour : `str::trim` le garde, la fenêtre (`trim` JavaScript) le retire ; la
        // dénomination à taper pour supprimer est la même des deux côtés.
        assert_eq!(crate::commands::etablissement::confirmation_attendue("Cabinet\u{FEFF}"), "Cabinet");
    }

    #[test]
    fn valider_denomination_bornes_et_caracteres() {
        assert_eq!(valider_denomination("  Clinique du Parc ").unwrap(), "Clinique du Parc");
        assert!(valider_denomination("   ").unwrap_err().contains("obligatoire"));
        assert!(valider_denomination(&"é".repeat(TEXTE_IMPORT_MAX)).is_ok());
        assert!(valider_denomination(&"é".repeat(TEXTE_IMPORT_MAX + 1)).unwrap_err().contains("500"));
        for faux in ["Clinique\nParc", "Clinique\tParc", "Clinique\u{0}", "Cli\u{85}nique", "Clinique \u{202E}kraP", "A\u{200F}B", "A\u{2069}"] {
            assert!(valider_denomination(faux).unwrap_err().contains("non autorisé"), "{faux:?}");
        }
    }

    // ── Numéro de dosimétrie (lot E) ──

    #[test]
    fn numero_dosimetrie_valide_50_caracteres_accepte() {
        assert_eq!(numero_dosimetrie_valide("passive", &"A".repeat(50), None), Ok(()));
    }

    #[test]
    fn numero_dosimetrie_valide_51_caracteres_refuse_sans_reprendre_la_valeur() {
        let numero = format!("SECRET{}", "9".repeat(45));

        let erreur = numero_dosimetrie_valide("operationnelle", &numero, None).unwrap_err();

        assert_eq!(erreur, "Le numéro de dosimétrie opérationnelle ne doit pas dépasser 50 caractères.");
    }

    #[test]
    fn numero_dosimetrie_valide_51_caracteres_identique_a_la_base_accepte() {
        let ancien = "B".repeat(51);

        assert_eq!(numero_dosimetrie_valide("passive", &ancien, Some(&ancien)), Ok(()));
    }

    #[test]
    fn numero_dosimetrie_valide_51_caracteres_different_de_la_base_refuse() {
        let erreur = numero_dosimetrie_valide("passive", &"C".repeat(51), Some(&"B".repeat(51))).unwrap_err();

        assert_eq!(erreur, "Le numéro de dosimétrie passive ne doit pas dépasser 50 caractères.");
    }

    #[test]
    fn numero_dosimetrie_valide_tabulation_refusee_sans_reprendre_la_valeur() {
        let erreur = numero_dosimetrie_valide("passive", "SECRET\t42", None).unwrap_err();

        assert_eq!(erreur, "Le numéro de dosimétrie passive contient un caractère non autorisé (tabulation ou retour à la ligne).");
    }

    #[test]
    fn numero_dosimetrie_valide_retour_a_la_ligne_refuse() {
        let erreur = numero_dosimetrie_valide("operationnelle", "OP\n1", None).unwrap_err();

        assert!(erreur.contains("caractère non autorisé"));
    }

    #[test]
    fn numero_dosimetrie_valide_tabulation_identique_a_la_base_acceptee() {
        assert_eq!(numero_dosimetrie_valide("passive", "AB\t12", Some("AB\t12")), Ok(()));
    }

    #[test]
    fn numero_dosimetrie_nettoye_blancs_retires() {
        assert_eq!(numero_dosimetrie_nettoye(Some(" N-1 ".to_string())), Some("N-1".to_string()));
    }

    #[test]
    fn numero_dosimetrie_nettoye_blanc_seul_devient_none() {
        assert_eq!(numero_dosimetrie_nettoye(Some("   ".to_string())), None);
    }

    #[test]
    fn numero_dosimetrie_nettoye_absent_reste_none() {
        assert_eq!(numero_dosimetrie_nettoye(None), None);
    }

    #[test]
    fn valider_saisie_formation_bornes_et_ids_positifs() {
        assert!(valider_saisie_formation(&[1, 2], 7, 3).is_ok());
        assert!(valider_saisie_formation(&[], 7, 3).unwrap_err().contains("au moins un travailleur"));
        assert!(valider_saisie_formation(&[1, 2, 3, 4], 7, 3).unwrap_err().contains("trop de travailleurs"));
        assert!(valider_saisie_formation(&[1, 2, 3], 7, 3).is_ok(), "exactement le maximum : accepté");
        assert!(valider_saisie_formation(&[1], 0, 3).unwrap_err().contains("l'appareil n'existe plus"));
        assert!(valider_saisie_formation(&[1], -1, 3).unwrap_err().contains("l'appareil n'existe plus"));
        assert!(valider_saisie_formation(&[1, 0], 7, 3).unwrap_err().contains("un travailleur sélectionné n'existe plus"));
        assert!(valider_saisie_formation(&[-5], 7, 3).unwrap_err().contains("un travailleur sélectionné n'existe plus"));
    }

    // ── valider_contenu_document (lot H, revue sécurité 1) ──────────────────

    #[test]
    fn valider_contenu_document_rapport_pdf_valide_accepte() {
        for entite in ["controle_qualite", "verification", "panne", "preventive"] {
            assert!(valider_contenu_document(entite, "PDF", b"%PDF-1.7").is_ok(), "{entite}");
        }
    }

    #[test]
    fn valider_contenu_document_rapport_docx_refuse() {
        let err = valider_contenu_document("verification", "docx", b"PK\x03\x04").unwrap_err();
        assert!(err.contains("PDF"));
    }

    #[test]
    fn valider_contenu_document_rapport_pdf_sans_signature_refuse() {
        let err = valider_contenu_document("controle_qualite", "pdf", b"PK\x03\x04").unwrap_err();
        assert!(err.contains("PDF"));
    }

    #[test]
    fn valider_contenu_document_etablissement_formats_acceptes() {
        assert!(valider_contenu_document("etablissement", "pdf", b"%PDF-1.4").is_ok());
        assert!(valider_contenu_document("etablissement", "jpg", &[0xFF, 0xD8, 0xFF, 0xE0]).is_ok());
        assert!(valider_contenu_document("etablissement", "jpeg", &[0xFF, 0xD8, 0xFF, 0xE0]).is_ok());
        assert!(valider_contenu_document("travailleur", "png", &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]).is_ok());
        assert!(valider_contenu_document("appareil", "doc", &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]).is_ok());
        assert!(valider_contenu_document("appareil", "docx", b"PK\x03\x04").is_ok());
    }

    #[test]
    fn valider_contenu_document_signature_ne_correspond_pas_refuse() {
        let err = valider_contenu_document("etablissement", "png", b"%PDF-1.4").unwrap_err();
        assert!(err.contains("ne correspond pas"));
    }

    #[test]
    fn valider_contenu_document_extension_inconnue_refusee() {
        let err = valider_contenu_document("etablissement", "exe", b"MZ").unwrap_err();
        assert!(err.contains("Type de fichier"));
    }

    #[test]
    fn valider_contenu_document_contenu_vide_refuse() {
        assert!(valider_contenu_document("etablissement", "pdf", b"").is_err());
    }
}
