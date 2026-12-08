use crate::db::DbState;
use crate::models::ControleQualite;
use crate::auth_totp;

pub(crate) const COLONNES_CQ: &str = "id, appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations, created_at";

pub(crate) fn ligne_controle(row: &rusqlite::Row) -> rusqlite::Result<ControleQualite> {
    Ok(ControleQualite {
        id: row.get(0)?,
        appareil_id: row.get(1)?,
        type_: row.get(2)?,
        date_realisation: row.get(3)?,
        date_echeance: row.get(4)?,
        controle_externe_id: row.get(5)?,
        organisme: row.get(6)?,
        realise_par: row.get(7)?,
        statut: row.get(8)?,
        observations: row.get(9)?,
        created_at: row.get(10)?,
    })
}

#[tauri::command]
pub async fn controle_qualite_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<ControleQualite>, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_controles(&conn, etablissement_id).map_err(|e| e.to_string())
}

/// Contrôles qualité des appareils d'un établissement (lot T : jamais ceux d'un autre).
pub(crate) fn lister_controles(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<ControleQualite>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLONNES_CQ} FROM controle_qualite \
         WHERE appareil_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1) ORDER BY id"
    ))?;
    let lignes = stmt.query_map([etablissement_id], ligne_controle)?;
    lignes.collect()
}

#[tauri::command]
pub async fn controle_qualite_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<ControleQualite, String> {
    auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations, created_at FROM controle_qualite WHERE id = ?1")
        .map_err(|e| e.to_string())?;

    let controle = stmt
        .query_row([id], |row| {
            Ok(ControleQualite {
                id: row.get(0)?,
                appareil_id: row.get(1)?,
                type_: row.get(2)?,
                date_realisation: row.get(3)?,
                date_echeance: row.get(4)?,
                controle_externe_id: row.get(5)?,
                organisme: row.get(6)?,
                realise_par: row.get(7)?,
                statut: row.get(8)?,
                observations: row.get(9)?,
                created_at: row.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?;

    Ok(controle)
}

/// Expression SQL « date de réalisation vide » de la colonne donnée : NULL ou uniquement des
/// blancs, y compris Unicode (U+00A0, U+2000–U+200A, U+3000, U+FEFF…), comme `.trim()` côté
/// front (`dateVide`) et [`date_vide`] côté Rust. Même liste de blancs dans toutes les
/// requêtes de ce module : une base déjà migrée qui garderait une telle date (non remise à
/// NULL) la voit absente partout.
macro_rules! date_vide {
    ($c:literal) => {
        concat!("(trim(COALESCE(", $c, ", ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = '')")
    };
}

/// Date de réalisation de la colonne donnée, blancs autour retirés (comme `dateSaisie` côté front).
macro_rules! date_trim {
    ($c:literal) => {
        concat!("trim(", $c, ", char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279))")
    };
}
pub(crate) use date_trim;

/// Date effective (AAAA-MM-JJ) d'un CQ en SQL, préfixe de table compris (`"e."` ou `""`) :
/// réalisation (blancs autour retirés), à défaut échéance (`externeDate` côté front).
macro_rules! date_effective {
    ($t:literal) => {
        concat!(
            "substr(CASE WHEN trim(COALESCE(", $t, "date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = '' THEN ",
            $t, "date_echeance ELSE trim(", $t, "date_realisation, char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) END, 1, 10)"
        )
    };
}

/// Observations d'un contrôle enregistré « Réalisé » : la consigne [`NOTE_ANCIEN_REALISE`]
/// (posée par la migration 4) n'est pas un résultat et ne reste pas une fois la date saisie.
pub fn observations_enregistrees(statut: &str, observations: Option<String>) -> Option<String> {
    if statut == "realise" && observations.as_deref().map(str::trim) == Some(NOTE_ANCIEN_REALISE) {
        None
    } else {
        observations
    }
}

const TYPES: [&str; 3] = ["externe", "partiel_interne", "complet_interne"];
const STATUTS: [&str; 3] = ["planifie", "realise", "en_retard"];

fn est_interne(type_: &str) -> bool {
    type_ == "partiel_interne" || type_ == "complet_interne"
}

/// Règles communes à la création et à la modification d'un contrôle qualité :
/// type et statut connus, « Réalisé » ⇔ date de réalisation, réalisation jamais dans le futur, « En retard »
/// seulement si l'échéance est atteinte (même règle que `statusFromDate` côté front :
/// échéance ≤ aujourd'hui).
/// `date_realisation` et `date_echeance` doivent déjà être validées (format ISO).
pub fn verifier_controle(type_: &str, statut: &str, date_realisation: Option<&str>, date_echeance: &str, aujourd_hui: &str) -> Result<(), String> {
    if !TYPES.contains(&type_) {
        return Err("Type de contrôle qualité inconnu : choisissez externe, partiel interne ou complet interne.".into());
    }
    if !STATUTS.contains(&statut) {
        return Err("Statut de contrôle qualité inconnu : choisissez « Planifié », « Réalisé » ou « En retard ».".into());
    }
    match (statut, date_realisation) {
        ("realise", None) => Err("Un contrôle « Réalisé » doit avoir une date de réalisation (ex. 15/03/2025).".into()),
        (s, Some(_)) if s != "realise" => Err(
            "Une date de réalisation est saisie : le contrôle doit avoir le statut « Réalisé », ou effacez la date.".into(),
        ),
        (_, Some(d)) if d > aujourd_hui => Err("La date de réalisation ne peut pas être dans le futur.".into()),
        ("en_retard", None) if date_echeance > aujourd_hui => Err(
            "Un contrôle dont l'échéance n'est pas encore atteinte ne peut pas être « En retard » : choisissez « Planifié ».".into(),
        ),
        _ => Ok(()),
    }
}

/// Seul un CQ externe se crée à la main : ses 3 contrôles internes (partiel +3 mois,
/// complet +6 mois, partiel +9 mois) sont générés par le trigger `trg_generer_cq_internes`.
pub fn verifier_creation(type_: &str, controle_externe_id: Option<i64>) -> Result<(), String> {
    if est_interne(type_) || controle_externe_id.is_some() {
        return Err("Les contrôles qualité internes sont planifiés automatiquement après le contrôle externe (partiel à 3 mois, complet à 6 mois, partiel à 9 mois) : saisissez leur réalisation depuis la fiche de l'appareil.".into());
    }
    Ok(())
}

/// Caractère blanc au sens de `String.prototype.trim` (front) : espaces Unicode, fins de
/// ligne et U+FEFF, mais pas U+0085 (que `str::trim` retirerait).
pub(crate) fn blanc(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// Date de réalisation absente ou faite de blancs (même règle que `dateVide` côté front).
pub fn date_vide(d: Option<&str>) -> bool {
    d.is_none_or(|d| d.chars().all(blanc))
}

/// Jour (AAAA-MM-JJ) d'une date de réalisation saisie, blancs autour retirés ; `None` si
/// absente ou faite de blancs (même règle que `dateSaisie` côté front).
pub fn jour_saisi(d: Option<&str>) -> Option<String> {
    d.filter(|d| !date_vide(Some(d))).map(|d| jour_de(d.trim_matches(blanc)).to_string())
}

fn jour_de(d: &str) -> &str {
    d.get(..10).unwrap_or(d)
}

/// Une modification ne change ni le type, ni l'appareil, ni le rattachement d'un contrôle
/// (sinon un cycle n'aurait plus exactement ses 3 contrôles internes), ni les dates d'un
/// externe (le trigger n'a calculé les jalons des internes qu'à l'insertion).
/// Un interne n'est jamais réalisé avant le contrôle externe de son cycle, et la
/// réalisation d'un interne en double (hérité de l'ancien formulaire) ne s'annule pas.
#[allow(clippy::too_many_arguments)]
pub fn verifier_modification(
    conn: &rusqlite::Connection,
    id: i64,
    appareil_id: i64,
    type_: &str,
    controle_externe_id: Option<i64>,
    date_echeance: &str,
    date_realisation: Option<&str>,
    statut: &str,
) -> Result<(), String> {
    let lecture_err = || crate::validators::db_err(
        "Impossible d'enregistrer le contrôle qualité",
        "conflit de données.",
        "données liées introuvables. Rechargez la page.",
    );
    #[allow(clippy::type_complexity)]
    let actuel: Option<(i64, String, Option<i64>, String, Option<String>, String)> = conn
        .query_row(
            "SELECT appareil_id, type, controle_externe_id, date_echeance, date_realisation, statut FROM controle_qualite WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .map(Some)
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
        .map_err(lecture_err())?;
    let Some((app_actuel, type_actuel, externe_actuel, echeance_actuelle, realisation_actuelle, statut_actuel)) = actuel else {
        return Err("Ce contrôle qualité n'existe plus. Rechargez la page.".into());
    };
    // Échéance comparée au jour (une échéance héritée « AAAA-MM-JJTHH:MM:SS » est la même).
    let echeance_changee = jour_de(echeance_actuelle.trim_matches(blanc)) != jour_de(date_echeance);
    if app_actuel != appareil_id || type_actuel != type_ || externe_actuel != controle_externe_id {
        return Err("Le type, l'appareil et le rattachement d'un contrôle qualité ne se modifient pas.".into());
    }
    // Blancs autour de la date retirés (comme `dateSaisie` côté front).
    let realisation_actuelle = realisation_actuelle
        .filter(|d| !date_vide(Some(d)))
        .map(|d| d.trim_matches(blanc).to_string());
    if !est_interne(type_) {
        // Les jalons des internes (+3 / +6 / +9 mois) dépendent des dates de l'externe.
        // Seule exception : une date de réalisation absente (« Réalisé » hérité sans date) ou
        // dans le futur se complète / se corrige ; l'échéance reste figée (les jalons des
        // internes ont été calculés sur elle) et une date valide ne se change plus.
        // Un externe « Réalisé » (même sans date) ne repasse pas planifié / en retard : il
        // cesserait d'être la référence de son cycle et ne pourrait plus être réalisé.
        if statut_actuel == "realise" && statut != "realise" {
            return Err("Un contrôle qualité externe réalisé ne repasse pas « Planifié » ou « En retard » : il fixe le cycle de ses 3 contrôles internes.".into());
        }
        let future = realisation_actuelle.as_deref().is_some_and(|d| jour_de(d) > aujourd_hui().as_str());
        let absente_realise = realisation_actuelle.is_none() && statut_actuel == "realise";
        let completion = (future || absente_realise) && date_realisation.is_some() && !echeance_changee;
        if let (true, Some(d)) = (completion, date_realisation) {
            // La date de l'externe définit le cycle : elle ne peut pas suivre un interne déjà réalisé.
            let premier: Option<String> = conn
                .query_row(
                    concat!(
                        "SELECT MIN(substr(", date_trim!("date_realisation"), ", 1, 10)) FROM controle_qualite WHERE controle_externe_id = ?1 AND NOT ",
                        date_vide!("date_realisation")
                    ),
                    [id],
                    |r| r.get(0),
                )
                .map_err(lecture_err())?;
            if premier.as_deref().is_some_and(|p| jour_de(d) > p) {
                return Err("Le contrôle externe ne peut pas être postérieur à un contrôle interne déjà réalisé de son cycle.".into());
            }
            // Ni changer sa place parmi les externes réalisés de l'appareil (même ordre que
            // `compareExterneDesc` côté front : date effective puis id) : un autre cycle
            // deviendrait le cycle courant, ou un ancien cycle le redeviendrait, sans retour
            // possible (la date complétée ne se modifie plus).
            let autres: Vec<(String, i64)> = conn
                .prepare(concat!(
                    "SELECT ", date_effective!(""), ", id FROM controle_qualite \
                     WHERE appareil_id = ?1 AND type = 'externe' AND id <> ?2 \
                       AND (statut = 'realise' OR NOT ", date_vide!("date_realisation"), ")"
                ))
                .and_then(|mut s| {
                    s.query_map(rusqlite::params![appareil_id, id], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map_err(lecture_err())?;
            // Place de référence : celle de l'échéance (comme pour une date absente). Une date
            // future (faute de frappe) met l'externe en tête à tort : sa correction lui rend la
            // place de son échéance, sans jamais faire d'un ancien cycle le cycle courant (même
            // si la vraie date suit celle d'un externe plus récent : le message invite à
            // vérifier les dates des autres externes).
            let cle_actuelle = (jour_de(&echeance_actuelle).to_string(), id);
            let cle_nouvelle = (jour_de(d).to_string(), id);
            if autres.iter().any(|autre| (*autre < cle_actuelle) != (*autre < cle_nouvelle)) {
                return Err("Cette date changerait l'ordre des contrôles externes de l'appareil (un autre cycle deviendrait le cycle courant) : saisissez une date comprise entre celles du contrôle externe précédent et du suivant. Si le contrôle a vraiment été réalisé à cette date, vérifiez d'abord les dates des autres contrôles externes de l'appareil.".into());
            }
        }
        if !completion && (echeance_changee || realisation_actuelle.as_deref().map(jour_de) != date_realisation.map(jour_de)) {
            return Err("Les dates d'un contrôle qualité externe ne se modifient pas : elles fixent les échéances des 3 contrôles internes du cycle.".into());
        }
        return Ok(());
    }
    // « Réalisé » sans date (décision H3) : reste réalisé, seule sa date se complète.
    if statut_actuel == "realise" && realisation_actuelle.is_none() && statut != "realise" {
        return Err("Ce contrôle qualité est « Réalisé » sans date de réalisation : complétez la date, sa réalisation ne s'annule pas.".into());
    }
    // Échéances des internes = jalons du cycle (+3 / +6 / +9 mois), fixées par le trigger.
    if echeance_changee {
        return Err("L'échéance d'un contrôle qualité interne est fixée par le cycle (3, 6 ou 9 mois après le contrôle externe) et ne se modifie pas.".into());
    }
    // Contrôlé seulement si la date change : une ligne héritée déjà datée avant son externe
    // reste modifiable (réalisé par, observations).
    let jour = |d: &str| d.get(..10).unwrap_or(d).to_string();
    let date_change = date_realisation.map(jour) != realisation_actuelle.as_deref().map(jour);
    if let (Some(d), Some(externe), true) = (date_realisation, controle_externe_id, date_change) {
        let reference: Option<String> = conn
            .query_row(
                concat!("SELECT ", date_effective!(""), " FROM controle_qualite WHERE id = ?1"),
                [externe],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
            .map_err(lecture_err())?;
        if reference.is_some_and(|r| d < r.as_str()) {
            return Err("Un contrôle qualité interne ne peut pas être réalisé avant le contrôle externe de son cycle.".into());
        }
    }
    // Annulation de la réalisation : refusée si l'interne redevenu planifié serait
    // un doublon supprimé par le nettoyage (sinon il resterait « en retard » à vie).
    let etait_realise = statut_actuel == "realise" || realisation_actuelle.is_some();
    if etait_realise && statut != "realise" && serait_un_doublon(conn, id).map_err(lecture_err())? {
        return Err("Ce contrôle qualité interne est un doublon hérité d'une ancienne version : le cycle a déjà ses 3 contrôles internes, sa réalisation ne peut pas être annulée.".into());
    }
    Ok(())
}

/// Simule l'annulation de la réalisation de `id` puis le nettoyage des doublons,
/// et annule le tout : vrai si le contrôle aurait été supprimé.
fn serait_un_doublon(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(simuler_annulation(conn, id)?.0)
}

/// Simulation (annulée) : `id` repassé planifié, puis nettoyage des doublons.
/// Retourne (`id` supprimé, nombre de lignes supprimées parmi `id` et les internes du
/// même CQ externe). Seul le cycle de `id` est nettoyé (aucun nettoyage pour une ligne
/// détachée) : les doublons d'autres cycles ne sont ni nettoyés ni comptés.
fn simuler_annulation(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<(bool, usize)> {
    const MEME_CYCLE: &str = "SELECT COUNT(*) FROM controle_qualite \
         WHERE id = ?1 OR (?2 IS NOT NULL AND controle_externe_id = ?2)";
    conn.execute_batch("SAVEPOINT simulation_doublon")?;
    let resultat = (|| {
        let externe: Option<i64> = conn
            .query_row("SELECT controle_externe_id FROM controle_qualite WHERE id = ?1", [id], |r| r.get(0))
            .map(Some)
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })?
            .flatten();
        let compter = || conn.query_row(MEME_CYCLE, rusqlite::params![id, externe], |r| r.get::<_, i64>(0));
        let avant = compter()?;
        conn.execute(
            "UPDATE controle_qualite SET statut = 'planifie', date_realisation = NULL WHERE id = ?1",
            [id],
        )?;
        // Nettoyage limité au cycle de `id` (les règles ne comparent un interne qu'aux
        // internes de son externe) : même résultat, coût borné par la taille du cycle. Un
        // interne détaché n'est jamais supprimé par le nettoyage.
        if externe.is_some() {
            nettoyer_doublons(conn, externe)?;
        }
        let reste: i64 = conn.query_row("SELECT COUNT(*) FROM controle_qualite WHERE id = ?1", [id], |r| r.get(0))?;
        Ok((reste == 0, usize::try_from(avant - compter()?).unwrap_or(0)))
    })();
    conn.execute_batch("ROLLBACK TO simulation_doublon; RELEASE simulation_doublon")?;
    resultat
}

pub(crate) fn aujourd_hui() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[tauri::command]
pub async fn controle_qualite_create(
    appareil_id: i64,
    type_: String,
    date_realisation: Option<String>,
    date_echeance: String,
    controle_externe_id: Option<i64>,
    organisme: Option<String>,
    realise_par: Option<String>,
    statut: String,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<i64, String> {
    auth_totp::ensure_authenticated(&session)?;
    let date_echeance = crate::validators::required_date_field("La date d'échéance", &date_echeance)?;
    let date_realisation = crate::validators::opt_date_field("Date de réalisation", date_realisation)?;
    verifier_creation(&type_, controle_externe_id)?;
    verifier_controle(&type_, &statut, date_realisation.as_deref(), &date_echeance, &aujourd_hui())?;
    let mut conn = state.get()?;
    ecrire_et_journaliser(
        &mut conn,
        "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, controle_externe_id, organisme, realise_par, statut, observations)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            appareil_id,
            type_,
            date_realisation,
            date_echeance,
            controle_externe_id,
            organisme,
            realise_par,
            statut,
            observations,
        ],
        "CREATION",
        None,
    )
}

#[tauri::command]
pub async fn controle_qualite_update(
    id: i64,
    appareil_id: i64,
    type_: String,
    date_realisation: Option<String>,
    date_echeance: String,
    controle_externe_id: Option<i64>,
    organisme: Option<String>,
    realise_par: Option<String>,
    statut: String,
    observations: Option<String>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let date_echeance = crate::validators::required_date_field("La date d'échéance", &date_echeance)?;
    let date_realisation = crate::validators::opt_date_field("Date de réalisation", date_realisation)?;
    verifier_controle(&type_, &statut, date_realisation.as_deref(), &date_echeance, &aujourd_hui())?;
    let mut conn = state.get()?;
    verifier_modification(&conn, id, appareil_id, &type_, controle_externe_id, &date_echeance, date_realisation.as_deref(), &statut)?;
    let observations = observations_enregistrees(&statut, observations);
    ecrire_et_journaliser(
        &mut conn,
        "UPDATE controle_qualite SET appareil_id = ?1, type = ?2, date_realisation = ?3, date_echeance = ?4, controle_externe_id = ?5, organisme = ?6, realise_par = ?7, statut = ?8, observations = ?9 WHERE id = ?10",
        rusqlite::params![
            appareil_id,
            type_,
            date_realisation,
            date_echeance,
            controle_externe_id,
            organisme,
            realise_par,
            statut,
            observations,
            id,
        ],
        "MODIFICATION",
        Some(id),
    )?;
    Ok(())
}

/// Écrit un contrôle qualité et sa trace `journal_acces` dans UNE transaction (rien n'est
/// enregistré sans sa trace). `id` : contrôle modifié ; `None` : id de la ligne insérée.
fn ecrire_et_journaliser(
    conn: &mut rusqlite::Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    operation: &str,
    id: Option<i64>,
) -> Result<i64, String> {
    let err = crate::validators::db_err(
        "Impossible d'enregistrer le contrôle qualité",
        "ce contrôle existe déjà.",
        "l'appareil ou le contrôle externe de rattachement n'existe plus. Rechargez la page.",
    );
    let id_cree = id.is_none();
    let tx = conn.transaction().map_err(&err)?;
    if tx.execute(sql, params).map_err(&err)? == 0 {
        // Contrôle supprimé depuis une autre fenêtre : rien d'écrit, aucune trace.
        return Err("Impossible d'enregistrer le contrôle qualité : ce contrôle n'existe plus. Rechargez la page.".to_string());
    }
    let id = id.unwrap_or_else(|| tx.last_insert_rowid());
    crate::db::journaliser(&tx, operation, "controle_qualite", Some(id), false).map_err(&err)?;
    if id_cree {
        // Internes générés par `trg_generer_cq_internes` à la création d'un externe : tracés aussi.
        let internes: Vec<i64> = tx
            .prepare("SELECT id FROM controle_qualite WHERE controle_externe_id = ?1 AND id <> ?1 ORDER BY id")
            .and_then(|mut st| st.query_map([id], |r| r.get(0))?.collect())
            .map_err(&err)?;
        for interne in internes {
            crate::db::journaliser(&tx, "CREATION", "controle_qualite", Some(interne), false).map_err(&err)?;
        }
    }
    tx.commit().map_err(&err)?;
    Ok(id)
}

#[tauri::command]
pub async fn controle_qualite_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    auth_totp::ensure_authenticated(&session)?;
    let mut conn = state.get()?;
    let fichiers = supprimer_controle_et_rapports(&mut conn, id)?;
    drop(conn);
    crate::commands::document::supprimer_fichiers_documents(&app_handle, &fichiers);
    Ok(())
}

/// Suppression demandée depuis la fiche (lot H) : contrôle (et internes vierges d'un externe),
/// trace dans `journal_acces`, rapports des contrôles supprimés. Renvoie les fichiers à
/// supprimer après validation.
pub(crate) fn supprimer_controle_et_rapports(conn: &mut rusqlite::Connection, id: i64) -> Result<Vec<String>, String> {
    let err = || crate::validators::db_err(
        "Impossible de supprimer le contrôle qualité",
        "conflit de données.",
        "des données liées empêchent la suppression. Rechargez la page.",
    );
    let tx = conn.transaction().map_err(err())?;
    verifier_suppression(&tx, id)?;
    let existe: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM controle_qualite WHERE id = ?1)", [id], |r| r.get(0)).map_err(err())?;
    if !existe {
        return Err("Impossible de supprimer le contrôle qualité : il n'existe plus. Rechargez la page.".to_string());
    }
    crate::db::journaliser(&tx, "SUPPRESSION", "controle_qualite", Some(id), false).map_err(err())?;
    supprimer_controle_qualite(&tx, id).map_err(err())?;
    let fichiers = crate::commands::document::purger_documents_orphelins(&tx).map_err(err())?;
    tx.commit().map_err(err())?;
    Ok(fichiers)
}

/// Condition SQL « contrôle non réalisé » pour la table (ou l'alias) donné : ni statut
/// « Réalisé », ni date de réalisation (blancs exclus, comme `isRealise` côté front).
macro_rules! non_realise {
    ($t:literal) => {
        concat!(
            "(", $t, ".statut <> 'realise' AND trim(COALESCE(", $t,
            ".date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = '')"
        )
    };
}
pub(crate) use non_realise;

/// Seuls se suppriment un CQ externe (ses internes vierges avec lui, les autres détachés) et
/// un CQ interne détaché non réalisé (historique). Un interne d'un cycle ou réalisé (trace
/// réglementaire) ne se supprime jamais : le cycle garde ses 3 internes.
pub fn verifier_suppression(conn: &rusqlite::Connection, id: i64) -> Result<(), String> {
    let refuse: bool = conn
        .query_row(
            concat!(
                "SELECT c.type <> 'externe' AND (NOT ", non_realise!("c"), " OR EXISTS(\
                   SELECT 1 FROM controle_qualite e WHERE e.id = c.controle_externe_id \
                   AND e.type = 'externe' AND e.appareil_id = c.appareil_id)) \
                 FROM controle_qualite c WHERE c.id = ?1"
            ),
            [id],
            |r| r.get(0),
        )
        .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(false) } else { Err(e) })
        .map_err(crate::validators::db_err(
            "Impossible de supprimer le contrôle qualité",
            "conflit de données.",
            "des données liées empêchent la suppression. Rechargez la page.",
        ))?;
    if refuse {
        return Err("Ce contrôle qualité interne ne se supprime pas : seul un contrôle interne détaché et non réalisé se supprime (un contrôle réalisé est une trace réglementaire, un cycle garde ses 3 contrôles internes).".into());
    }
    Ok(())
}

/// Champ texte renseigné : non vide après retrait des blancs (espaces, tabulations, retours
/// à la ligne…), comme `.trim()` côté front.
fn est_renseigne(v: Option<&str>) -> bool {
    v.is_some_and(|s| !s.trim().is_empty())
}

/// Observation posée par [`normaliser_statuts_cq`] sur un interne « Réalisé » sans date
/// repassé planifié, si ses observations sont vides : trace de l'ancien statut ; l'interne
/// est alors « renseigné » et reste conservé, détaché, si son CQ externe est supprimé
/// (comme avant la migration). Même texte que `NOTE_ANCIEN_REALISE` (dev-data.ts).
pub const NOTE_ANCIEN_REALISE: &str =
    "Ancienne saisie « Réalisé » sans date de réalisation : saisir la date de réalisation.";

/// Échéances qu'a pu générer le trigger pour le jalon +`mois` d'un CQ externe d'échéance
/// `echeance_externe` : formule actuelle (`min(+n mois, dernier jour du mois)`) et ancienne
/// (`+n mois`, non bornée : déborde sur le mois suivant).
fn jalons_trigger(conn: &rusqlite::Connection, echeance_externe: &str, mois: i64) -> rusqlite::Result<[String; 2]> {
    conn.query_row(
        "SELECT min(date(?1, ?2), date(?1, 'start of month', ?3, '-1 day')), date(?1, ?2)",
        rusqlite::params![echeance_externe, format!("+{mois} months"), format!("+{} months", mois + 1)],
        |r| Ok([r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default()]),
    )
}

/// Supprime un contrôle qualité. Pour un CQ externe, les internes rattachés non
/// réalisés et vierges sont supprimés ; les internes réalisés, ou non réalisés mais
/// renseignés (réalisé par, organisme ou observations : lignes héritées, p. ex. un
/// « Réalisé » sans date repassé planifié par la migration 4), sont détachés
/// (`controle_externe_id = NULL`) pour conserver l'historique.
/// À appeler dans une transaction.
pub fn supprimer_controle_qualite(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<()> {
    // « Vierge » décidé en Rust (`str::trim`, tous les blancs Unicode) et non en SQL
    // (`trim()` ne retire que les espaces) : même règle que `aDesDonnees` côté front.
    let vierges: Vec<i64> = conn
        .prepare(concat!(
            "SELECT id, realise_par, organisme, observations FROM controle_qualite \
             WHERE controle_externe_id = ?1 AND ", non_realise!("controle_qualite")
        ))?
        .query_map([id], |r| {
            Ok((r.get::<_, i64>(0)?, [r.get::<_, Option<String>>(1)?, r.get(2)?, r.get(3)?]))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, champs)| !champs.iter().any(|c| est_renseigne(c.as_deref())))
        .map(|(interne, _)| interne)
        .collect();
    for interne in vierges {
        conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [interne])?;
    }
    conn.execute(
        "UPDATE controle_qualite SET controle_externe_id = NULL WHERE controle_externe_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [id])?;
    Ok(())
}

/// Supprime les contrôles internes en double, sans jamais toucher un contrôle réalisé.
/// Idempotent. Retourne le nombre de lignes supprimées.
///
/// Règle A — partiels créés par l'ancien formulaire (mai–nov. 2026) en plus du trigger :
/// `partiel_interne` non réalisé, rattaché à un externe ayant plus de 3 internes, échéance
/// à +90/+180/+270 jours (±1 j) de l'échéance de l'externe, et différente des dates
/// générées par le trigger (+3 / +9 mois, avec ou sans bornage au dernier jour du mois).
///
/// Règle B — doublons exacts : entre deux internes non réalisés de même type, même
/// externe et même échéance, on garde le plus ancien (id le plus petit).
pub fn nettoyer_cq_internes_doublons(conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
    nettoyer_doublons(conn, None)
}

/// [`nettoyer_cq_internes_doublons`] limité aux internes de l'externe `cycle` (`None` : toute
/// la table).
fn nettoyer_doublons(conn: &rusqlite::Connection, cycle: Option<i64>) -> rusqlite::Result<usize> {
    const REGLE_A: &str = concat!(
        "SELECT i.id FROM controle_qualite i \
         JOIN controle_qualite e ON e.id = i.controle_externe_id AND e.type = 'externe' \
         WHERE i.type = 'partiel_interne' AND ", non_realise!("i"), " \
           AND (SELECT COUNT(*) FROM controle_qualite x WHERE x.controle_externe_id = e.id) > 3 \
           AND i.date_echeance NOT IN ( \
                 date(e.date_echeance, '+3 months'), \
                 date(e.date_echeance, '+9 months'), \
                 date(e.date_echeance, 'start of month', '+4 months', '-1 day'), \
                 date(e.date_echeance, 'start of month', '+10 months', '-1 day')) \
           AND (abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 90) <= 1 \
             OR abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 180) <= 1 \
             OR abs(julianday(i.date_echeance) - julianday(e.date_echeance) - 270) <= 1) \
           AND (?1 IS NULL OR i.controle_externe_id = ?1)"
    );
    const REGLE_B: &str = concat!(
        "SELECT i.id FROM controle_qualite i \
         WHERE i.controle_externe_id IS NOT NULL \
           AND i.type IN ('partiel_interne', 'complet_interne') AND ", non_realise!("i"), " \
           AND EXISTS (SELECT 1 FROM controle_qualite k \
                       WHERE k.controle_externe_id = i.controle_externe_id \
                         AND k.type = i.type AND k.date_echeance = i.date_echeance \
                         AND k.id < i.id AND ", non_realise!("k"), ") \
           AND (?1 IS NULL OR i.controle_externe_id = ?1)"
    );

    let mut total = 0;
    for regle in [REGLE_A, REGLE_B] {
        // Candidats calculés avant toute suppression (la règle A dépend du nombre d'internes).
        let ids: Vec<i64> = conn
            .prepare(regle)?
            .query_map([cycle], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let n = conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [id])?;
            if n > 0 {
                // Toute suppression est journalisée (import compris : la ligne journalisée en
                // CREATION ne disparaît jamais sans trace).
                crate::db::journaliser(conn, "SUPPRESSION", "controle_qualite", Some(id), false)?;
            }
            total += n;
        }
    }
    Ok(total)
}

/// Bilan de [`normaliser_statuts_cq`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NormalisationCq {
    /// Lignes dont le statut a été aligné sur la date de réalisation.
    pub corriges: usize,
    /// Lignes incohérentes laissées telles quelles (décision requise), par id croissant.
    pub laisses: Vec<i64>,
}

/// Aligne le statut des CQ hérités (ancien formulaire libre, fichiers importés) sur leur
/// date de réalisation, selon les règles de [`verifier_controle`]. Idempotent.
///
/// Corrigé (cible univoque, aucune donnée perdue) :
/// - date de réalisation passée sans le statut « Réalisé » → « Réalisé » (déjà compté
///   réalisé partout : `isRealise` côté front, `non_realise!` côté backend) ;
/// - « En retard » dont l'échéance n'est pas atteinte → « Planifié » ;
/// - « Réalisé » sans date d'un interne du cycle courant (rattaché au CQ externe de référence
///   de l'appareil, même ordre que `compareExterneDesc` côté front) → « Planifié » : la
///   réalisation se saisit à nouveau sur la fiche appareil ([`NOTE_ANCIEN_REALISE`] en
///   observation si elles sont vides). Seulement pour une échéance qu'a pu produire le
///   trigger (partiel +3 / +9 mois, complet +6 mois ; formule actuelle bornée au dernier
///   jour du mois, ou ancienne non bornée) et dont le jalon n'est occupé par aucun autre
///   interne du même type du cycle (réalisé daté ou non réalisé, à l'une ou l'autre date du
///   jalon) : le cycle garde au plus ses 3 internes à saisir.
///
/// Laissé tel quel (décision requise) :
/// - « Réalisé » sans date d'un CQ externe : ses dates ne se modifient pas, il ne pourrait
///   plus être réalisé (et la référence du cycle changerait) ;
/// - « Réalisé » sans date d'un interne détaché ou d'un ancien cycle : hors cycle courant, il
///   ne pourrait plus être saisi (l'historique le montrerait « manqué ») ;
/// - « Réalisé » sans date d'un interne hors jalon (créé à la main) ou dont le jalon est déjà
///   occupé par un autre interne du cycle ;
/// - « Réalisé » sans date dont le passage en planifié ferait supprimer une ligne du même
///   cycle par le nettoyage des doublons (lui-même ou un interne identique) ;
/// - date de réalisation dans le futur (faute de frappe ou contrôle à venir ?).
pub fn normaliser_statuts_cq(conn: &rusqlite::Connection, aujourd_hui: &str) -> rusqlite::Result<NormalisationCq> {
    normaliser_statuts_cq_portee(conn, aujourd_hui, None)
}

/// [`normaliser_statuts_cq`] limitée aux ids de `portee` (fin d'import : seules les lignes
/// importées sont normalisées ; les lignes déjà en base l'ont été par la migration 4 et ne
/// changent pas à cause d'un import sans rapport). `None` = toute la table.
pub fn normaliser_statuts_cq_portee(
    conn: &rusqlite::Connection,
    aujourd_hui: &str,
    portee: Option<&std::collections::HashSet<i64>>,
) -> rusqlite::Result<NormalisationCq> {
    let dans_portee = |id: &i64| portee.is_none_or(|p| p.contains(id));
    let ids = |sql: &str| -> rusqlite::Result<Vec<i64>> {
        let tous: Vec<i64> = conn
            .prepare(sql)?
            .query_map([aujourd_hui], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(tous.into_iter().filter(|id| dans_portee(id)).collect())
    };
    let mut bilan = NormalisationCq::default();
    // Date faite de blancs (y compris Unicode : U+00A0…) = date absente : enregistrée NULL,
    // pour que les requêtes SQL (`date_vide!`, `date_effective!`, `non_realise!`) et le front
    // la voient absente de la même façon. Le statut ne change pas.
    let blanches: Vec<(i64, String)> = conn
        .prepare("SELECT id, date_realisation FROM controle_qualite WHERE date_realisation IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, _) in blanches.iter().filter(|(id, d)| dans_portee(id) && date_vide(Some(d))) {
        conn.execute("UPDATE controle_qualite SET date_realisation = NULL WHERE id = ?1", [id])?;
    }
    // Dates entourées de blancs (« 2042-01-01 ») : enregistrées sans eux, pour que les
    // comparaisons SQL `substr(…, 1, 10)` ci-dessous et partout ailleurs portent sur le jour.
    for (id, d) in blanches.iter().filter(|(id, d)| dans_portee(id) && !date_vide(Some(d))) {
        let nette = d.trim_matches(blanc);
        if nette != d {
            conn.execute("UPDATE controle_qualite SET date_realisation = ?2 WHERE id = ?1", rusqlite::params![id, nette])?;
        }
    }
    let echeances: Vec<(i64, String)> = conn
        .prepare("SELECT id, date_echeance FROM controle_qualite WHERE date_echeance IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, d) in echeances.iter().filter(|(id, d)| dans_portee(id) && !date_vide(Some(d))) {
        let nette = d.trim_matches(blanc);
        if nette != d {
            conn.execute("UPDATE controle_qualite SET date_echeance = ?2 WHERE id = ?1", rusqlite::params![id, nette])?;
        }
    }
    // Seule une vraie date (jour existant, AAAA-MM-JJ) passée vaut réalisation : un texte
    // (« 15/03/2025 », « 2024 à voir ») ne marque jamais un contrôle « Réalisé » ; la ligne est
    // laissée telle quelle (listée).
    let dates_passees: Vec<(i64, String)> = conn
        .prepare(
            "SELECT id, date_realisation FROM controle_qualite
             WHERE statut <> 'realise' AND trim(COALESCE(date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) <> ''
               AND substr(date_realisation, 1, 10) <= ?1",
        )?
        .query_map([aujourd_hui], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, date) in dates_passees.into_iter().filter(|(id, _)| dans_portee(id)) {
        if jour_saisi(Some(&date)).is_some_and(|jour| crate::validators::validate_date(&jour).is_ok()) {
            bilan.corriges += conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [id])?;
        } else {
            bilan.laisses.push(id);
        }
    }
    for id in ids(
        "SELECT id FROM controle_qualite
         WHERE statut = 'en_retard' AND trim(COALESCE(date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = ''
           AND substr(date_echeance, 1, 10) > ?1",
    )? {
        bilan.corriges += conn.execute("UPDATE controle_qualite SET statut = 'planifie' WHERE id = ?1", [id])?;
    }
    // Interne rattaché au CQ externe de référence de son appareil (réalisé d'abord, puis
    // date de réalisation à défaut échéance, puis id).
    struct SansDate {
        id: i64,
        cycle_courant: bool,
        type_: String,
        echeance: String,
        externe_id: Option<i64>,
        externe_echeance: Option<String>,
        observations: Option<String>,
    }
    let sans_date: Vec<SansDate> = conn
        .prepare(
            "SELECT i.id, i.type IN ('partiel_interne', 'complet_interne') AND i.controle_externe_id = (
                 SELECT e.id FROM controle_qualite e
                 WHERE e.appareil_id = i.appareil_id AND e.type = 'externe'
                 ORDER BY (e.statut = 'realise' OR trim(COALESCE(e.date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) <> '') DESC,
                          substr(CASE WHEN trim(COALESCE(e.date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = '' THEN e.date_echeance ELSE e.date_realisation END, 1, 10) DESC,
                          e.id DESC
                 LIMIT 1),
                 i.type, substr(i.date_echeance, 1, 10), i.controle_externe_id, x.date_echeance, i.observations
             FROM controle_qualite i
             LEFT JOIN controle_qualite x ON x.id = i.controle_externe_id
             WHERE i.statut = 'realise' AND trim(COALESCE(i.date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = ''
             ORDER BY i.id",
        )?
        .query_map([], |r| Ok(SansDate {
            id: r.get(0)?,
            cycle_courant: r.get::<_, Option<bool>>(1)?.unwrap_or(false),
            type_: r.get(2)?,
            echeance: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            externe_id: r.get(4)?,
            externe_echeance: r.get(5)?,
            observations: r.get(6)?,
        }))?
        .collect::<rusqlite::Result<_>>()?;
    // Une ligne à la fois, dans l'ordre des ids : chaque ligne voit celles déjà repassées en
    // planifié (deux doublons sans date d'un même jalon ne repassent jamais tous les deux).
    for c in sans_date.into_iter().filter(|c| dans_portee(&c.id)) {
        if !c.cycle_courant || !jalon_libre(conn, &c)? || simuler_annulation(conn, c.id)?.1 > 0 {
            bilan.laisses.push(c.id);
            continue;
        }
        let observations = if est_renseigne(c.observations.as_deref()) { c.observations } else { Some(NOTE_ANCIEN_REALISE.to_string()) };
        bilan.corriges += conn.execute(
            "UPDATE controle_qualite SET statut = 'planifie', date_realisation = NULL, observations = ?2 WHERE id = ?1",
            rusqlite::params![c.id, observations],
        )?;
    }
    // Vrai si l'échéance est celle d'un jalon du trigger (formule actuelle ou ancienne) et
    // qu'aucun autre interne du même type du cycle n'occupe ce jalon (à l'une ou l'autre
    // date), hors autres « Réalisé » sans date (candidats eux aussi, traités par id).
    fn jalon_libre(conn: &rusqlite::Connection, c: &SansDate) -> rusqlite::Result<bool> {
        let (Some(externe_id), Some(externe_echeance)) = (c.externe_id, c.externe_echeance.as_deref()) else {
            return Ok(false);
        };
        let mois: &[i64] = match c.type_.as_str() {
            "partiel_interne" => &[3, 9],
            "complet_interne" => &[6],
            _ => return Ok(false),
        };
        for &n in mois {
            let jalons = jalons_trigger(conn, externe_echeance, n)?;
            if !jalons.contains(&c.echeance) {
                continue;
            }
            let occupe: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM controle_qualite k
                   WHERE k.controle_externe_id = ?1 AND k.id <> ?2 AND k.type = ?3
                     AND substr(k.date_echeance, 1, 10) IN (?4, ?5)
                     AND NOT (k.statut = 'realise' AND trim(COALESCE(k.date_realisation, ''), char(9, 10, 11, 12, 13, 32, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288, 65279)) = ''))",
                rusqlite::params![externe_id, c.id, c.type_, jalons[0], jalons[1]],
                |r| r.get(0),
            )?;
            return Ok(!occupe);
        }
        Ok(false)
    }
    bilan.laisses.extend(ids(
        "SELECT id FROM controle_qualite
         WHERE date_realisation IS NOT NULL AND substr(date_realisation, 1, 10) > ?1",
    )?);
    bilan.laisses.sort_unstable();
    Ok(bilan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn init_test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory DB");
        conn.execute_batch(include_str!("../schema.sql"))
            .expect("Failed to execute schema");
        conn
    }

    fn journal_cq(conn: &Connection) -> Vec<(String, i64)> {
        conn.prepare("SELECT operation, entite_id FROM journal_acces WHERE entite = 'controle_qualite' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn db_appareil() -> Connection {
        let conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (1, 1, 'A', 0);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn ecrire_et_journaliser_creation_puis_modification_tracees_avec_l_id() {
        let mut conn = db_appareil();
        let id = ecrire_et_journaliser(
            &mut conn,
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', '2026-01-10', 'planifie')",
            &[],
            "CREATION",
            None,
        )
        .unwrap();
        ecrire_et_journaliser(&mut conn, "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-01-10' WHERE id = ?1", &[&id], "MODIFICATION", Some(id))
            .unwrap();

        let journal = journal_cq(&conn);
        assert_eq!(journal.first(), Some(&("CREATION".to_string(), id)));
        assert_eq!(journal.last(), Some(&("MODIFICATION".to_string(), id)));
    }

    #[test]
    fn ecrire_et_journaliser_creation_externe_trace_aussi_les_trois_internes_generes() {
        let mut conn = db_appareil();

        let id = ecrire_et_journaliser(
            &mut conn,
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', '2026-01-10', 'planifie')",
            &[],
            "CREATION",
            None,
        )
        .unwrap();

        let internes: Vec<i64> = conn
            .prepare("SELECT id FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([id], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(internes.len(), 3);
        let mut attendu = vec![("CREATION".to_string(), id)];
        attendu.extend(internes.iter().map(|i| ("CREATION".to_string(), *i)));
        assert_eq!(journal_cq(&conn), attendu);
    }

    #[test]
    fn ecrire_et_journaliser_controle_supprime_erreur_sans_trace() {
        let mut conn = db_appareil();

        let err = ecrire_et_journaliser(&mut conn, "UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", &[&999i64], "MODIFICATION", Some(999));

        assert!(err.unwrap_err().contains("n'existe plus"));
        assert!(journal_cq(&conn).is_empty());
    }

    #[test]
    fn ecrire_et_journaliser_ecriture_refusee_rien_d_enregistre_ni_trace() {
        let mut conn = db_appareil();
        let err = ecrire_et_journaliser(
            &mut conn,
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (99, 'externe', '2026-01-10', 'planifie')",
            &[],
            "CREATION",
            None,
        );

        assert!(err.is_err());
        assert!(journal_cq(&conn).is_empty());
    }

    #[test]
    fn test_trg_generer_cq_internes() {
        let conn = init_test_db();

        conn.execute(
            "INSERT INTO etablissement (denomination) VALUES (?1)",
            rusqlite::params!["Test Etab"],
        )
        .expect("Failed to insert etablissement");

        conn.execute(
            "INSERT INTO appareil (etablissement_id, designation, utilisation_partagee) VALUES (?1, ?2, ?3)",
            rusqlite::params![1i64, "Test Device", 0i64],
        )
        .expect("Failed to insert appareil");

        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                1i64,
                "externe",
                "2026-01-15",
                "planifie",
            ],
        )
        .expect("Failed to insert CQ externe");

        let mut stmt = conn
            .prepare("SELECT COUNT(*) FROM controle_qualite WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')")
            .expect("Failed to prepare count");

        let count: i64 = stmt
            .query_row([1i64], |row| row.get(0))
            .expect("Failed to count");

        assert_eq!(count, 3, "Should have 3 internal CQ generated by trigger");

        let mut stmt = conn
            .prepare(
                "SELECT type, date_echeance FROM controle_qualite
                 WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')
                 ORDER BY date_echeance"
            )
            .expect("Failed to prepare fetch");

        let internal_cqs: Vec<(String, String)> = stmt
            .query_map([1i64], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("Failed to query")
            .filter_map(|r| r.ok())
            .collect();

        assert_eq!(internal_cqs.len(), 3);

        assert_eq!(internal_cqs[0].0, "partiel_interne");
        assert_eq!(internal_cqs[0].1, "2026-04-15");

        assert_eq!(internal_cqs[1].0, "complet_interne");
        assert_eq!(internal_cqs[1].1, "2026-07-15");

        assert_eq!(internal_cqs[2].0, "partiel_interne");
        assert_eq!(internal_cqs[2].1, "2026-10-15");

        let mut stmt = conn
            .prepare("SELECT controle_externe_id FROM controle_qualite WHERE appareil_id = ?1 AND type IN ('partiel_interne', 'complet_interne')")
            .expect("Failed to prepare external ref");

        let external_refs: Vec<i64> = stmt
            .query_map([1i64], |row| row.get(0))
            .expect("Failed to query")
            .filter_map(|r| r.ok())
            .collect();

        for external_ref in external_refs {
            assert_eq!(external_ref, 1, "All internal CQ should reference external CQ id=1");
        }
    }

    // ── Helpers ──────────────────────────────────────────────────────────────

    fn db_avec_appareil() -> Connection {
        let conn = init_test_db();
        conn.execute_batch(
            "INSERT INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (1, 1, 'App', 0);",
        ).unwrap();
        conn
    }

    fn inserer_externe(conn: &Connection, date: &str) -> i64 {
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 'externe', ?1, ?1, 'realise')",
            [date],
        ).unwrap();
        conn.last_insert_rowid()
    }

    /// Reproduit l'ancien formulaire : 3 partiels à +90/+180/+270 jours.
    fn inserer_partiels_formulaire(conn: &Connection, externe_id: i64) {
        for jours in [90, 180, 270] {
            conn.execute(
                "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 SELECT 1, 'partiel_interne', date(date_echeance, ?1), id, 'planifie'
                 FROM controle_qualite WHERE id = ?2",
                rusqlite::params![format!("+{} days", jours), externe_id],
            ).unwrap();
        }
    }

    fn internes(conn: &Connection, externe_id: i64) -> Vec<(String, String)> {
        conn.prepare(
            "SELECT type, date_echeance FROM controle_qualite
             WHERE controle_externe_id = ?1 ORDER BY date_echeance, type",
        ).unwrap()
        .query_map([externe_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        .collect::<Result<_, _>>().unwrap()
    }

    fn trigger_attendu(conn: &Connection, externe_id: i64) -> Vec<(String, String)> {
        conn.query_row(
            "SELECT min(date(date_echeance, '+3 months'), date(date_echeance, 'start of month', '+4 months', '-1 day')),
                    min(date(date_echeance, '+6 months'), date(date_echeance, 'start of month', '+7 months', '-1 day')),
                    min(date(date_echeance, '+9 months'), date(date_echeance, 'start of month', '+10 months', '-1 day'))
             FROM controle_qualite WHERE id = ?1",
            [externe_id],
            |r| Ok(vec![
                ("partiel_interne".to_string(), r.get(0)?),
                ("complet_interne".to_string(), r.get(1)?),
                ("partiel_interne".to_string(), r.get(2)?),
            ]),
        ).unwrap()
    }

    #[test]
    fn test_trigger_borne_au_dernier_jour_du_mois() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2025-05-31");
        assert_eq!(internes(&conn, e), vec![
            ("partiel_interne".to_string(), "2025-08-31".to_string()),
            ("complet_interne".to_string(), "2025-11-30".to_string()),
            ("partiel_interne".to_string(), "2026-02-28".to_string()),
        ]);
        let e = inserer_externe(&conn, "2027-05-31"); // 2028 bissextile
        assert_eq!(internes(&conn, e)[2].1, "2028-02-29");
    }

    // ── Trigger suspendu ─────────────────────────────────────────────────────

    #[test]
    fn test_trigger_suspendu_ne_genere_rien() {
        let conn = db_avec_appareil();
        conn.execute("INSERT INTO cq_generation_suspendue (id) VALUES (1)", []).unwrap();
        let e = inserer_externe(&conn, "2026-01-15");
        assert!(internes(&conn, e).is_empty());

        conn.execute("DELETE FROM cq_generation_suspendue", []).unwrap();
        let e2 = inserer_externe(&conn, "2026-02-15");
        assert_eq!(internes(&conn, e2).len(), 3, "le trigger reprend une fois le drapeau retiré");
    }

    // ── Nettoyage ────────────────────────────────────────────────────────────

    #[test]
    fn test_nettoyage_supprime_les_partiels_du_formulaire() {
        let conn = db_avec_appareil();
        let mut externes = vec![];
        // Dates couvrant les cas limites : +3 mois = 89, 91 ou 92 jours.
        for date in ["2026-05-10", "2026-04-15", "2026-02-01", "2026-08-31"] {
            let e = inserer_externe(&conn, date);
            inserer_partiels_formulaire(&conn, e);
            assert_eq!(internes(&conn, e).len(), 6);
            externes.push(e);
        }

        let n = nettoyer_cq_internes_doublons(&conn).unwrap();
        assert_eq!(n, 12);
        for e in &externes {
            let mut attendu = trigger_attendu(&conn, *e);
            attendu.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            assert_eq!(internes(&conn, *e), attendu, "seuls les 3 internes du trigger restent (externe {})", e);
        }

        // Idempotent
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 0);
    }

    #[test]
    fn test_nettoyage_tolere_un_jour_de_decalage() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-06-01");
        for jours in [89, 181, 270] {
            conn.execute(
                "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (1, 'partiel_interne', date('2026-06-01', ?1), ?2, 'planifie')",
                rusqlite::params![format!("+{} days", jours), e],
            ).unwrap();
        }
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 3);
        assert_eq!(internes(&conn, e).len(), 3);
    }

    #[test]
    fn nettoyer_cq_internes_doublons_suppressions_journalisees() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-06-01");
        for jours in [89, 181, 270] {
            conn.execute(
                "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (1, 'partiel_interne', date('2026-06-01', ?1), ?2, 'planifie')",
                rusqlite::params![format!("+{} days", jours), e],
            ).unwrap();
        }

        let n = nettoyer_cq_internes_doublons(&conn).unwrap();

        let journalisees: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_acces WHERE operation = 'SUPPRESSION' AND entite = 'controle_qualite'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(journalisees, 3);
    }

    #[test]
    fn test_nettoyage_ne_touche_jamais_un_controle_realise() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-05-10");
        inserer_partiels_formulaire(&conn, e);
        // L'utilisateur a réalisé le partiel +90 j créé par le formulaire.
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-08-08'
             WHERE controle_externe_id = ?1 AND date_echeance = date('2026-05-10', '+90 days')",
            [e],
        ).unwrap();
        // Un autre a une date de réalisation sans statut à jour : considéré réalisé.
        conn.execute(
            "UPDATE controle_qualite SET date_realisation = '2026-11-01'
             WHERE controle_externe_id = ?1 AND date_echeance = date('2026-05-10', '+180 days')",
            [e],
        ).unwrap();

        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 1, "seul le +270 j non réalisé part");
        assert_eq!(internes(&conn, e).len(), 5);
    }

    #[test]
    fn test_nettoyage_sans_doublon_ne_supprime_rien() {
        let conn = db_avec_appareil();
        // +3 mois = 89 j (01/02) ou 91 j (15/04) : la ligne du trigger tombe dans la
        // fenêtre +90 j ±1, mais l'externe n'a que 3 internes et la date est celle du trigger.
        for date in ["2026-02-01", "2026-04-15"] {
            let e = inserer_externe(&conn, date);
            assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 0);
            assert_eq!(internes(&conn, e).len(), 3);
        }
    }

    #[test]
    fn test_nettoyage_doublons_exacts_garde_le_plus_ancien() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let ids = |conn: &Connection| -> Vec<i64> {
            conn.prepare("SELECT id FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id").unwrap()
                .query_map([e], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let ids_trigger = ids(&conn);
        // Copie exacte des 3 internes (ex. ancien import).
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             SELECT appareil_id, type, date_echeance, controle_externe_id, statut
             FROM controle_qualite WHERE controle_externe_id = ?1",
            [e],
        ).unwrap();
        assert_eq!(nettoyer_cq_internes_doublons(&conn).unwrap(), 3);
        assert_eq!(ids(&conn), ids_trigger);
    }

    // ── Suppression d'un CQ externe ──────────────────────────────────────────

    #[test]
    fn test_suppression_externe_cascade_et_detache_les_realises() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-14'
             WHERE controle_externe_id = ?1 AND date_echeance = '2026-04-15'",
            [e],
        ).unwrap();
        let realise_id: i64 = conn.query_row(
            "SELECT id FROM controle_qualite WHERE date_echeance = '2026-04-15'", [], |r| r.get(0),
        ).unwrap();

        // Sans le correctif, la clé étrangère fait échouer la suppression.
        assert!(conn.execute("DELETE FROM controle_qualite WHERE id = ?1", [e]).is_err());

        supprimer_controle_qualite(&conn, e).unwrap();

        let restants: Vec<(i64, Option<i64>)> = conn
            .prepare("SELECT id, controle_externe_id FROM controle_qualite ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<Result<_, _>>().unwrap();
        assert_eq!(restants, vec![(realise_id, None)], "seul l'interne réalisé reste, détaché");
    }

    #[test]
    fn test_suppression_interne_simple() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let interne: i64 = conn.query_row(
            "SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1", [e], |r| r.get(0),
        ).unwrap();
        supprimer_controle_qualite(&conn, interne).unwrap();
        assert_eq!(internes(&conn, e).len(), 2);
    }
    // ── Règles de saisie (création / modification) ───────────────────────────

    #[test]
    fn test_verifier_controle() {
        let j = "2026-11-30";
        let ech = "2026-10-01";
        assert!(verifier_controle("partiel_interne", "realise", Some("2026-11-30"), ech, j).is_ok());
        assert!(verifier_controle("complet_interne", "planifie", None, "2027-01-01", j).is_ok());
        assert!(verifier_controle("externe", "en_retard", None, ech, j).is_ok());
        assert!(verifier_controle("partiel_interne", "realise", None, ech, j).unwrap_err().contains("date de réalisation"));
        assert!(verifier_controle("partiel_interne", "planifie", Some("2026-11-01"), ech, j).unwrap_err().contains("« Réalisé »"));
        assert!(verifier_controle("partiel_interne", "realise", Some("2026-12-01"), ech, j).unwrap_err().contains("futur"));
        assert!(verifier_controle("autre", "realise", Some("2026-11-01"), ech, j).is_err());
        assert!(verifier_controle("externe", "effectue", None, ech, j).is_err());
    }

    #[test]
    fn test_en_retard_seulement_si_echeance_atteinte() {
        let j = "2026-11-30";
        // Même règle que statusFromDate (front) : échéance ≤ aujourd'hui = en retard.
        assert!(verifier_controle("partiel_interne", "en_retard", None, "2026-11-30", j).is_ok());
        assert!(verifier_controle("partiel_interne", "en_retard", None, "2026-11-29", j).is_ok());
        assert!(verifier_controle("partiel_interne", "en_retard", None, "2026-12-01", j).unwrap_err().contains("« Planifié »"));
        assert!(verifier_controle("externe", "en_retard", None, "2027-03-01", j).is_err());
        assert!(verifier_controle("partiel_interne", "planifie", None, "2026-12-01", j).is_ok());
    }

    #[test]
    fn test_creation_manuelle_d_un_interne_refusee() {
        assert!(verifier_creation("externe", None).is_ok());
        for t in ["partiel_interne", "complet_interne"] {
            assert!(verifier_creation(t, None).unwrap_err().contains("planifiés automatiquement"));
        }
        assert!(verifier_creation("externe", Some(1)).is_err());
    }

    #[test]
    fn test_modification_garde_type_appareil_et_rattachement() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let interne: i64 = conn.query_row(
            "SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1", [e], |r| r.get(0),
        ).unwrap();
        let ech: String = conn.query_row("SELECT date_echeance FROM controle_qualite WHERE id = ?1", [interne], |r| r.get(0)).unwrap();
        let p = "planifie";
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, None, p).is_ok());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-15"), "realise").is_ok());
        assert!(verifier_modification(&conn, interne, 1, "complet_interne", Some(e), &ech, None, p).is_err());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", None, &ech, None, p).is_err());
        assert!(verifier_modification(&conn, interne, 2, "partiel_interne", Some(e), &ech, None, p).is_err());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), "2026-12-31", None, p).unwrap_err().contains("fixée par le cycle"));
        assert!(verifier_modification(&conn, 9999, 1, "externe", None, "2026-01-15", None, p).unwrap_err().contains("n'existe plus"));
        // Toujours exactement 3 internes rattachés.
        assert_eq!(internes(&conn, e).len(), 3);
    }

    /// Externe « Réalisé » sans date (ancienne saisie) : sa date se complète, une fois ;
    /// l'échéance (jalons des internes) et une date valide restent figées.
    #[test]
    fn test_externe_realise_sans_date_se_complete() {
        let conn = db_avec_appareil();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let e = conn.last_insert_rowid();
        let r = "realise";
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-10"), r).is_ok());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", None, r).is_ok());
        // Échéance figée, statut « planifié » refusé.
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-02-15", Some("2026-01-10"), r).is_err());
        // Une fois la date saisie, elle ne change plus.
        conn.execute("UPDATE controle_qualite SET date_realisation = '2026-01-10' WHERE id = ?1", [e]).unwrap();
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-12"), r).is_err());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-10"), r).is_ok());
    }

    /// Date de réalisation d'un externe dans le futur (« Date à vérifier ») : corrigeable.
    #[test]
    fn test_externe_date_future_se_corrige() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2099-01-15");
        let r = "realise";
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2099-01-15", Some("2026-01-10"), r).is_ok());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2099-06-15", Some("2026-01-10"), r).is_err());
    }

    /// Externe importé « planifié » avec une date future, ou date faite de blancs : corrigeable.
    #[test]
    fn test_externe_date_future_planifie_ou_blanche_se_corrige() {
        let conn = db_avec_appareil();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut) VALUES (1, 'externe', '2099-05-01', '2099-05-01', 'planifie')",
            [],
        ).unwrap();
        let futur = conn.last_insert_rowid();
        assert!(verifier_modification(&conn, futur, 1, "externe", None, "2099-05-01", Some("2026-05-01"), "realise").is_ok());
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut) VALUES (1, 'externe', '  ', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let blanche = conn.last_insert_rowid();
        assert!(verifier_modification(&conn, blanche, 1, "externe", None, "2026-01-15", Some("2026-01-10"), "realise").is_ok());
    }

    /// La date complétée d'un externe ne peut pas suivre un interne déjà réalisé de son cycle.
    #[test]
    fn test_externe_date_completee_pas_apres_un_interne_realise() {
        let conn = db_avec_appareil();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', '2026-01-15', 'realise')",
            [],
        ).unwrap();
        let e = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, controle_externe_id, statut)
             VALUES (1, 'partiel_interne', '2026-02-10', '2026-02-20', ?1, 'realise')", [e],
        ).unwrap();
        let err = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-03-01"), "realise").unwrap_err();
        assert!(err.contains("postérieur à un contrôle interne"));
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-02-10"), "realise").is_ok());
    }

    /// Cas H3 (b), (c), (e) : un interne « Réalisé » sans date (détaché, ancien cycle ou hors
    /// jalon) se complète, avec la règle « pas avant son externe » seulement s'il en a un.
    #[test]
    fn test_interne_realise_sans_date_se_complete() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             VALUES (1, 'partiel_interne', '2026-02-20', ?1, 'realise')", [e],
        ).unwrap();
        let hors_jalon = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut)
             VALUES (1, 'complet_interne', '2026-03-01', 'realise')", [],
        ).unwrap();
        let detache = conn.last_insert_rowid();
        let r = "realise";
        assert!(verifier_modification(&conn, hors_jalon, 1, "partiel_interne", Some(e), "2026-02-20", Some("2026-02-25"), r).is_ok());
        assert!(verifier_modification(&conn, hors_jalon, 1, "partiel_interne", Some(e), "2026-02-20", Some("2026-01-01"), r).is_err());
        assert!(verifier_modification(&conn, detache, 1, "complet_interne", None, "2026-03-01", Some("2026-03-05"), r).is_ok());
    }

    #[test]
    fn test_dates_d_un_externe_figees() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let r = "realise";
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-06-15", Some("2026-01-15"), r).unwrap_err().contains("dates d'un contrôle qualité externe"));
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-15"), r).is_ok());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-10"), r).is_err());
        assert!(verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", None, "planifie").is_err());
    }

    #[test]
    fn test_interne_jamais_realise_avant_l_externe() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let (interne, ech): (i64, String) = conn.query_row(
            "SELECT id, date_echeance FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id LIMIT 1", [e],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        let r = "realise";
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-01-14"), r).unwrap_err().contains("avant le contrôle externe"));
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-01-15"), r).is_ok());
        // La date de réalisation de l'externe prime sur son échéance.
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-02-01' WHERE id = ?1", [e]).unwrap();
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-01-20"), r).is_err());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-02-01"), r).is_ok());
        // Externe stocké avec une heure : même jour accepté (comparaison sur AAAA-MM-JJ).
        conn.execute("UPDATE controle_qualite SET date_realisation = '2026-02-01T00:00:00' WHERE id = ?1", [e]).unwrap();
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-02-01"), r).is_ok());
        // Ligne héritée déjà datée avant l'externe : modifiable tant que la date ne change pas.
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-01-20' WHERE id = ?1", [interne]).unwrap();
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-01-20"), r).is_ok());
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech, Some("2026-01-21"), r).is_err());
    }

    #[test]
    fn test_annulation_d_un_doublon_herite_refusee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-06-01");
        // Partiel de l'ancien formulaire (+180 j), réalisé par l'ancien « Marquer effectué ».
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut, date_realisation)
             VALUES (1, 'partiel_interne', date('2026-06-01', '+180 days'), ?1, 'realise', '2026-09-10')",
            [e],
        ).unwrap();
        let doublon = conn.last_insert_rowid();
        let ech: String = conn.query_row("SELECT date_echeance FROM controle_qualite WHERE id = ?1", [doublon], |r| r.get(0)).unwrap();
        let err = verifier_modification(&conn, doublon, 1, "partiel_interne", Some(e), &ech, None, "planifie").unwrap_err();
        assert!(err.contains("doublon"), "{err}");
        // La simulation est annulée : rien n'a changé.
        assert_eq!(internes(&conn, e).len(), 4);
        let statut: String = conn.query_row("SELECT statut FROM controle_qualite WHERE id = ?1", [doublon], |r| r.get(0)).unwrap();
        assert_eq!(statut, "realise");
        // Modifier sa réalisation reste possible.
        assert!(verifier_modification(&conn, doublon, 1, "partiel_interne", Some(e), &ech, Some("2026-09-11"), "realise").is_ok());

        // Un interne du trigger réalisé, lui, s'annule.
        let (interne, ech3): (i64, String) = conn.query_row(
            "SELECT id, date_echeance FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id LIMIT 1", [e],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-09-01' WHERE id = ?1", [interne]).unwrap();
        assert!(verifier_modification(&conn, interne, 1, "partiel_interne", Some(e), &ech3, None, "planifie").is_ok());
    }

    // ── Normalisation statut ⇔ date (migration 4, import) ────────────────────

    const AUJ: &str = "2026-11-30";

    fn statut_et_date(conn: &Connection, id: i64) -> (String, Option<String>) {
        conn.query_row("SELECT statut, date_realisation FROM controle_qualite WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
    }

    fn premier_interne(conn: &Connection, externe_id: i64) -> i64 {
        conn.query_row("SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1", [externe_id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn normaliser_date_sans_statut_realise_devient_realise() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_realisation = ?1 WHERE id = ?2", rusqlite::params![AUJ, i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![] });
        assert_eq!(statut_et_date(&conn, i), ("realise".to_string(), Some(AUJ.to_string())));
    }

    #[test]
    fn normaliser_date_future_laissee_et_listee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_realisation = '2026-12-01' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i] });
        assert_eq!(statut_et_date(&conn, i).0, "planifie");
    }

    #[test]
    fn normaliser_en_retard_echeance_future_devient_planifie() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute("UPDATE controle_qualite SET statut = 'en_retard' WHERE controle_externe_id = ?1", [e]).unwrap();
        // Dernier interne : échéance future ; premier : échéance aujourd'hui (borne).
        let futur = conn.query_row("SELECT MAX(id) FROM controle_qualite WHERE controle_externe_id = ?1", [e], |r| r.get::<_, i64>(0)).unwrap();
        conn.execute("UPDATE controle_qualite SET date_echeance = '2026-12-01' WHERE id = ?1", [futur]).unwrap();
        let aujourdhui = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_echeance = ?1 WHERE id = ?2", rusqlite::params![AUJ, aujourdhui]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan.corriges, 1);
        assert_eq!(statut_et_date(&conn, futur).0, "planifie");
        assert_eq!(statut_et_date(&conn, aujourdhui).0, "en_retard", "échéance atteinte : reste en retard");
    }

    #[test]
    fn normaliser_realise_sans_date_interne_du_cycle_courant_devient_planifie() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![] });
        assert_eq!(statut_et_date(&conn, i), ("planifie".to_string(), None));
        assert_eq!(internes(&conn, e).len(), 3, "le cycle garde ses 3 internes");
    }

    #[test]
    fn normaliser_realise_sans_date_externe_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute("UPDATE controle_qualite SET date_realisation = NULL WHERE id = ?1", [e]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![e] });
        assert_eq!(statut_et_date(&conn, e), ("realise".to_string(), None));
    }

    #[test]
    fn normaliser_realise_sans_date_interne_d_un_ancien_cycle_laisse() {
        let conn = db_avec_appareil();
        let ancien = inserer_externe(&conn, "2025-01-15");
        let i = premier_interne(&conn, ancien);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        inserer_externe(&conn, "2026-01-15");

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i] });
        assert_eq!(statut_et_date(&conn, i).0, "realise");
    }

    #[test]
    fn normaliser_realise_sans_date_qui_ferait_supprimer_une_copie_planifiee_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        // Copie planifiée (id plus grand) : doublon exact dès que `i` repasse planifié.
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             SELECT appareil_id, type, date_echeance, controle_externe_id, 'planifie' FROM controle_qualite WHERE id = ?1",
            [i],
        ).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i] });
        assert_eq!(internes(&conn, e).len(), 4, "simulation annulée : rien de supprimé");
    }

    #[test]
    fn normaliser_realise_sans_date_interne_detache_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        supprimer_controle_qualite(&conn, e).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i] });
        assert_eq!(statut_et_date(&conn, i).0, "realise");
    }

    #[test]
    fn normaliser_realise_sans_date_doublon_herite_laisse_sans_suppression() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-06-01");
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut, realise_par)
             VALUES (1, 'partiel_interne', date('2026-06-01', '+180 days'), ?1, 'realise', 'Dr X')",
            [e],
        ).unwrap();
        let doublon = conn.last_insert_rowid();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![doublon] });
        assert_eq!(internes(&conn, e).len(), 4, "simulation annulée : rien de supprimé");
        assert_eq!(statut_et_date(&conn, doublon).0, "realise");
    }

    #[test]
    fn normaliser_deux_doublons_exacts_sans_date_seul_le_premier_repasse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             SELECT appareil_id, type, date_echeance, controle_externe_id, 'realise' FROM controle_qualite WHERE id = ?1",
            [i],
        ).unwrap();
        let copie = conn.last_insert_rowid();
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![copie] });
        assert_eq!(statut_et_date(&conn, i).0, "planifie");
        assert_eq!(statut_et_date(&conn, copie).0, "realise");
    }

    #[test]
    fn normaliser_deuxieme_passage_ne_change_rien() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        conn.execute("UPDATE controle_qualite SET date_realisation = '2027-01-01' WHERE id = ?1", [i + 1]).unwrap();
        normaliser_statuts_cq(&conn, AUJ).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i + 1] });
    }

    // ── Cycle 3 : jalons du trigger, portée, suppression sans perte ─────────

    #[test]
    fn normaliser_realise_sans_date_hors_jalon_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             VALUES (1, 'complet_interne', '2026-03-01', ?1, 'realise')",
            [e],
        ).unwrap();
        let fait_main = conn.last_insert_rowid();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![fait_main] });
        assert_eq!(statut_et_date(&conn, fait_main).0, "realise");
    }

    #[test]
    fn normaliser_realise_sans_date_jalon_deja_realise_avec_date_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let trigger = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10' WHERE id = ?1", [trigger]).unwrap();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             VALUES (1, 'partiel_interne', '2026-04-15', ?1, 'realise')",
            [e],
        ).unwrap();
        let copie = conn.last_insert_rowid();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![copie] });
        assert_eq!(statut_et_date(&conn, copie).0, "realise");
    }

    #[test]
    fn normaliser_jalon_ancienne_formule_non_bornee_devient_planifie() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2025-11-30");
        let i = premier_interne(&conn, e);
        // Ancien trigger : date('2025-11-30', '+3 months') = 2026-03-02 (non borné au 28/02).
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_echeance = '2026-03-02' WHERE id = ?1",
            [i],
        ).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![] });
        assert_eq!(statut_et_date(&conn, i), ("planifie".to_string(), None));
    }

    #[test]
    fn normaliser_doublon_d_un_autre_appareil_n_empeche_pas_la_correction() {
        let conn = db_avec_appareil();
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (2, 1, 'App 2', 0)", []).unwrap();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (2, 'externe', '2026-02-01', '2026-02-01', 'realise')",
            [],
        ).unwrap();
        let autre = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             SELECT appareil_id, type, date_echeance, controle_externe_id, 'planifie'
             FROM controle_qualite WHERE controle_externe_id = ?1 ORDER BY id LIMIT 1",
            [autre],
        ).unwrap();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![] });
        assert_eq!(statut_et_date(&conn, i).0, "planifie");
        assert_eq!(internes(&conn, autre).len(), 4, "doublon de l'autre appareil intact (simulation annulée)");
    }

    #[test]
    fn normaliser_portee_ligne_hors_portee_inchangee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        let portee: std::collections::HashSet<i64> = [i + 1].into_iter().collect();

        let bilan = normaliser_statuts_cq_portee(&conn, AUJ, Some(&portee)).unwrap();

        assert_eq!(bilan, NormalisationCq::default());
        assert_eq!(statut_et_date(&conn, i).0, "realise");
    }

    #[test]
    fn normaliser_portee_ligne_dans_la_portee_corrigee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        let portee: std::collections::HashSet<i64> = [i].into_iter().collect();

        let bilan = normaliser_statuts_cq_portee(&conn, AUJ, Some(&portee)).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 1, laisses: vec![] });
        assert_eq!(statut_et_date(&conn, i).0, "planifie");
    }

    fn rattachement(conn: &Connection, id: i64) -> Option<Option<i64>> {
        conn.query_row("SELECT controle_externe_id FROM controle_qualite WHERE id = ?1", [id], |r| r.get(0))
            .map(Some)
            .or_else(|e| if e == rusqlite::Error::QueryReturnedNoRows { Ok(None) } else { Err(e) })
            .unwrap()
    }

    #[test]
    fn supprimer_interne_non_realise_renseigne_detache_et_conserve() {
        for colonne in ["realise_par", "organisme", "observations"] {
            let conn = db_avec_appareil();
            let e = inserer_externe(&conn, "2026-01-15");
            let i = premier_interne(&conn, e);
            conn.execute(&format!("UPDATE controle_qualite SET {} = 'Dr X' WHERE id = ?1", colonne), [i]).unwrap();

            supprimer_controle_qualite(&conn, e).unwrap();

            assert_eq!(rattachement(&conn, i), Some(None), "{} renseigné : conservé, détaché", colonne);
            assert_eq!(rattachement(&conn, i + 1), None, "interne vierge supprimé");
        }
    }

    // ── Cycle 4 : jalons réellement produits par le trigger, note, blancs ───

    fn inserer_interne(conn: &Connection, externe: i64, type_: &str, echeance: &str, statut: &str) -> i64 {
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             VALUES (1, ?1, ?2, ?3, ?4)",
            rusqlite::params![type_, echeance, externe, statut],
        ).unwrap();
        conn.last_insert_rowid()
    }

    fn observations(conn: &Connection, id: i64) -> Option<String> {
        conn.query_row("SELECT observations FROM controle_qualite WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn normaliser_dernier_jour_du_mois_hors_formule_du_trigger_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let trigger = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-10' WHERE id = ?1", [trigger]).unwrap();
        let fait_main = inserer_interne(&conn, e, "partiel_interne", "2026-04-30", "realise");

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![fait_main] });
        assert_eq!(statut_et_date(&conn, fait_main).0, "realise");
    }

    #[test]
    fn normaliser_jalon_realise_a_l_autre_formule_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-31");
        let trigger = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', date_realisation = '2026-04-20' WHERE id = ?1", [trigger]).unwrap();
        // Ancienne formule : date('2026-01-31', '+3 months') = 2026-05-01 (trigger actuel : 30/04).
        let copie = inserer_interne(&conn, e, "partiel_interne", "2026-05-01", "realise");

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![copie] });
    }

    #[test]
    fn normaliser_jalon_occupe_par_un_interne_planifie_laisse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-31");
        let copie = inserer_interne(&conn, e, "partiel_interne", "2026-05-01", "realise");

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![copie] });
        let planifies: i64 = conn
            .query_row("SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = ?1 AND statut = 'planifie'", [e], |r| r.get(0))
            .unwrap();
        assert_eq!(planifies, 3, "toujours 3 internes à saisir");
    }

    #[test]
    fn normaliser_conversion_observations_vides_pose_la_note() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', observations = ' \n' WHERE id = ?1", [i]).unwrap();

        normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(observations(&conn, i).as_deref(), Some(NOTE_ANCIEN_REALISE));
    }

    #[test]
    fn normaliser_conversion_observations_saisies_conservees() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise', observations = 'Conforme' WHERE id = ?1", [i]).unwrap();

        normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(observations(&conn, i).as_deref(), Some("Conforme"));
    }

    #[test]
    fn supprimer_apres_normalisation_interne_converti_conserve_detache() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET statut = 'realise' WHERE id = ?1", [i]).unwrap();
        normaliser_statuts_cq(&conn, AUJ).unwrap();

        supprimer_controle_qualite(&conn, e).unwrap();

        assert_eq!(rattachement(&conn, i), Some(None));
    }

    #[test]
    fn supprimer_interne_texte_apres_retour_ligne_detache() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET observations = '\n x' WHERE id = ?1", [i]).unwrap();

        supprimer_controle_qualite(&conn, e).unwrap();

        assert_eq!(rattachement(&conn, i), Some(None));
    }

    #[test]
    fn supprimer_interne_blancs_tabulation_retour_ligne_supprime() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET observations = '\n\t', realise_par = '\r\n' WHERE id = ?1", [i]).unwrap();

        supprimer_controle_qualite(&conn, e).unwrap();

        assert_eq!(rattachement(&conn, i), None);
    }

    #[test]
    fn supprimer_interne_non_realise_blancs_seulement_supprime() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET realise_par = '  ', observations = '' WHERE id = ?1", [i]).unwrap();

        supprimer_controle_qualite(&conn, e).unwrap();

        assert_eq!(rattachement(&conn, i), None);
    }

    // ── Cycle 5 data-integrity ───────────────────────────────────────────────

    fn inserer_externe_sans_date(conn: &Connection, echeance: &str) -> i64 {
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, statut) VALUES (1, 'externe', ?1, 'realise')",
            [echeance],
        ).unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn verifier_modification_externe_realise_sans_date_vers_planifie_refuse() {
        let conn = db_avec_appareil();
        let e = inserer_externe_sans_date(&conn, "2026-01-15");

        let planifie = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", None, "planifie");
        let en_retard = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", None, "en_retard");

        assert!(planifie.unwrap_err().contains("ne repasse pas"));
        assert!(en_retard.unwrap_err().contains("ne repasse pas"));
    }

    #[test]
    fn verifier_modification_completion_qui_change_l_ordre_des_externes_refusee() {
        let conn = db_avec_appareil();
        let ancien = inserer_externe_sans_date(&conn, "2024-01-15");
        inserer_externe(&conn, "2025-01-10");

        let err = verifier_modification(&conn, ancien, 1, "externe", None, "2024-01-15", Some("2025-06-01"), "realise").unwrap_err();

        assert!(err.contains("changerait l'ordre"));
    }

    #[test]
    fn verifier_modification_completion_dans_son_rang_acceptee() {
        let conn = db_avec_appareil();
        let ancien = inserer_externe_sans_date(&conn, "2024-01-15");
        inserer_externe(&conn, "2025-01-10");

        let res = verifier_modification(&conn, ancien, 1, "externe", None, "2024-01-15", Some("2024-01-10"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_modification_date_future_corrigee_apres_l_externe_precedent_acceptee() {
        let conn = db_avec_appareil();
        inserer_externe(&conn, "2025-01-10");
        let futur = inserer_externe(&conn, "2099-01-15");

        let res = verifier_modification(&conn, futur, 1, "externe", None, "2099-01-15", Some("2026-01-15"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_modification_interne_date_blanche_ne_borne_pas_la_completion() {
        let conn = db_avec_appareil();
        let e = inserer_externe_sans_date(&conn, "2026-01-15");
        conn.execute(
            "UPDATE controle_qualite SET statut = 'realise', date_realisation = ?2 WHERE id = (SELECT MIN(id) FROM controle_qualite WHERE controle_externe_id = ?1)",
            rusqlite::params![e, "\n"],
        ).unwrap();

        let res = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-20"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_suppression_interne_detache_non_realise_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "partiel_interne", "2026-04-15", "planifie");
        conn.execute("UPDATE controle_qualite SET controle_externe_id = NULL WHERE id = ?1", [i]).unwrap();

        assert!(verifier_suppression(&conn, i).is_ok());
    }

    #[test]
    fn verifier_suppression_interne_rattache_refusee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);

        assert!(verifier_suppression(&conn, i).unwrap_err().contains("ne se supprime pas"));
    }

    #[test]
    fn verifier_suppression_interne_detache_realise_refusee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let par_date = inserer_interne(&conn, e, "partiel_interne", "2026-04-15", "planifie");
        let par_statut = inserer_interne(&conn, e, "partiel_interne", "2026-04-15", "realise");
        conn.execute("UPDATE controle_qualite SET date_realisation = '2026-04-10' WHERE id = ?1", [par_date]).unwrap();
        conn.execute("UPDATE controle_qualite SET controle_externe_id = NULL WHERE id IN (?1, ?2)", [par_date, par_statut]).unwrap();

        assert!(verifier_suppression(&conn, par_date).is_err());
        assert!(verifier_suppression(&conn, par_statut).is_err());
    }

    #[test]
    fn verifier_suppression_externe_ou_id_inconnu_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");

        assert!(verifier_suppression(&conn, e).is_ok());
        assert!(verifier_suppression(&conn, 9999).is_ok());
    }

    #[test]
    fn observations_enregistrees_note_retiree_seulement_si_realise() {
        let note = Some(NOTE_ANCIEN_REALISE.to_string());

        assert_eq!(observations_enregistrees("realise", note.clone()), None);
        assert_eq!(observations_enregistrees("planifie", note.clone()), note);
        assert_eq!(observations_enregistrees("realise", Some("Conforme".into())), Some("Conforme".to_string()));
    }

    #[test]
    fn supprimer_externe_interne_date_blanche_non_realise_supprime() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_realisation = ' \t' WHERE id = ?1", [i]).unwrap();

        supprimer_controle_qualite(&conn, e).unwrap();

        assert_eq!(rattachement(&conn, i), None);
    }

    // ── Cycle 6 data-integrity ───────────────────────────────────────────────

    fn inserer_externe_date_future(conn: &Connection, echeance: &str, realisation: &str) -> i64 {
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_realisation, date_echeance, statut)
             VALUES (1, 'externe', ?1, ?2, 'realise')",
            [realisation, echeance],
        ).unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn verifier_modification_date_future_d_un_ancien_externe_corrigee_a_sa_place_acceptee() {
        let conn = db_avec_appareil();
        let ancien = inserer_externe_date_future(&conn, "2024-01-15", "2042-01-15");
        inserer_externe(&conn, "2025-01-10");

        let res = verifier_modification(&conn, ancien, 1, "externe", None, "2024-01-15", Some("2024-01-15"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_modification_date_future_corrigee_apres_l_externe_suivant_refusee() {
        let conn = db_avec_appareil();
        let ancien = inserer_externe_date_future(&conn, "2024-01-15", "2042-01-15");
        inserer_externe(&conn, "2025-01-10");

        let err = verifier_modification(&conn, ancien, 1, "externe", None, "2024-01-15", Some("2025-06-01"), "realise").unwrap_err();

        assert!(err.contains("changerait l'ordre"));
    }

    #[test]
    fn verifier_modification_interne_realise_sans_date_annulation_refusee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "complet_interne", "2026-07-15", "realise");

        let err = verifier_modification(&conn, i, 1, "complet_interne", Some(e), "2026-07-15", None, "planifie").unwrap_err();

        assert!(err.contains("sans date de réalisation"));
    }

    #[test]
    fn verifier_modification_interne_realise_sans_date_completion_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "complet_interne", "2026-07-15", "realise");

        let res = verifier_modification(&conn, i, 1, "complet_interne", Some(e), "2026-07-15", Some("2026-07-10"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_suppression_interne_rattache_a_un_autre_interne_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let autre = premier_interne(&conn, e);
        let i = inserer_interne(&conn, autre, "partiel_interne", "2026-04-15", "planifie");

        assert!(verifier_suppression(&conn, i).is_ok());
    }

    #[test]
    fn verifier_suppression_interne_rattache_a_l_externe_d_un_autre_appareil_acceptee() {
        let conn = db_avec_appareil();
        conn.execute("INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (2, 1, 'App 2', 0)", []).unwrap();
        let e = inserer_externe(&conn, "2026-01-15");
        conn.execute(
            "INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
             VALUES (2, 'partiel_interne', '2026-04-15', ?1, 'planifie')",
            [e],
        ).unwrap();
        let i = conn.last_insert_rowid();

        assert!(verifier_suppression(&conn, i).is_ok());
    }

    #[test]
    fn normaliser_date_blanche_unicode_mise_a_null_statut_inchange() {
        let conn = db_avec_appareil();
        let e = inserer_externe_date_future(&conn, "2026-01-15", "\u{a0}");

        normaliser_statuts_cq(&conn, "2026-06-01").unwrap();

        let (date, statut): (Option<String>, String) = conn
            .query_row("SELECT date_realisation, statut FROM controle_qualite WHERE id = ?1", [e], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((date, statut.as_str()), (None, "realise"));
    }

    #[test]
    fn date_vide_blancs_unicode_vides_date_renseignee_non() {
        assert!(date_vide(None));
        assert!(date_vide(Some(" \t\n")));
        assert!(date_vide(Some("\u{a0}\u{feff}")));
        assert!(!date_vide(Some("2026-01-01")));
    }

    #[test]
    fn verifier_suppression_interne_detache_date_insecable_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "partiel_interne", "2026-04-15", "planifie");
        conn.execute(
            "UPDATE controle_qualite SET controle_externe_id = NULL, date_realisation = ?2 WHERE id = ?1",
            rusqlite::params![i, "\u{a0}"],
        ).unwrap();

        assert!(verifier_suppression(&conn, i).is_ok());
    }

    #[test]
    fn jour_saisi_blancs_et_heure() {
        assert_eq!(jour_saisi(None), None);
        assert_eq!(jour_saisi(Some("\u{a0} ")), None);
        assert_eq!(jour_saisi(Some(" 2027-01-01 ")).as_deref(), Some("2027-01-01"));
        assert_eq!(jour_saisi(Some("2026-03-05T10:00:00")).as_deref(), Some("2026-03-05"));
    }

    #[test]
    fn verifier_modification_externe_date_future_avec_espace_se_corrige() {
        let conn = db_avec_appareil();
        let e = inserer_externe_date_future(&conn, "2026-01-15", " 2042-01-01");

        let res = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-15"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_modification_externe_date_avec_heure_meme_jour_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe_date_future(&conn, "2026-03-05", "2026-03-05T10:00:00");

        let res = verifier_modification(&conn, e, 1, "externe", None, "2026-03-05", Some("2026-03-05"), "realise");

        assert!(res.is_ok());
    }

    #[test]
    fn verifier_modification_externe_date_avec_heure_autre_jour_refusee() {
        let conn = db_avec_appareil();
        let e = inserer_externe_date_future(&conn, "2026-03-05", "2026-03-05T10:00:00");

        let err = verifier_modification(&conn, e, 1, "externe", None, "2026-03-05", Some("2026-03-04"), "realise").unwrap_err();

        assert!(err.contains("ne se modifient pas"));
    }

    // ── Cycle 8 data-integrity ───────────────────────────────────────────────

    fn dates(conn: &Connection, id: i64) -> (Option<String>, String, String) {
        conn.query_row("SELECT date_realisation, date_echeance, statut FROM controle_qualite WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
    }

    #[test]
    fn normaliser_date_entouree_de_blancs_enregistree_nette() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_realisation = ' 2042-01-01' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(dates(&conn, i).0.as_deref(), Some("2042-01-01"));
        assert_eq!(dates(&conn, i).2, "planifie", "date future : pas « Réalisé »");
        assert!(bilan.laisses.contains(&i));
    }

    #[test]
    fn normaliser_echeance_entouree_de_blancs_nette() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "partiel_interne", " 2027-04-15 ", "planifie");

        normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(dates(&conn, i).1, "2027-04-15");
    }

    #[test]
    fn verifier_modification_echeance_heritee_avec_heure_completion_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "partiel_interne", "2026-04-15T00:00:00", "realise");

        let res = verifier_modification(&conn, i, 1, "partiel_interne", Some(e), "2026-04-15", Some("2026-04-10"), "realise");

        assert!(res.is_ok(), "{:?}", res);
    }

    #[test]
    fn verifier_modification_echeance_heritee_jour_different_refuse() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = inserer_interne(&conn, e, "partiel_interne", "2026-04-15T00:00:00", "realise");

        let err = verifier_modification(&conn, i, 1, "partiel_interne", Some(e), "2026-04-16", Some("2026-04-10"), "realise").unwrap_err();

        assert!(err.contains("ne se modifie pas"));
    }

    #[test]
    fn verifier_modification_externe_echeance_avec_heure_completion_acceptee() {
        let conn = db_avec_appareil();
        let e = inserer_externe_sans_date(&conn, "2026-01-15T00:00:00");

        let res = verifier_modification(&conn, e, 1, "externe", None, "2026-01-15", Some("2026-01-10"), "realise");

        assert!(res.is_ok(), "{:?}", res);
    }

    #[test]
    fn normaliser_date_non_iso_passee_laissee_et_listee() {
        let conn = db_avec_appareil();
        let e = inserer_externe(&conn, "2026-01-15");
        let i = premier_interne(&conn, e);
        conn.execute("UPDATE controle_qualite SET date_realisation = '15/03/2025' WHERE id = ?1", [i]).unwrap();

        let bilan = normaliser_statuts_cq(&conn, AUJ).unwrap();

        assert_eq!(bilan, NormalisationCq { corriges: 0, laisses: vec![i] });
        assert_eq!(statut_et_date(&conn, i).0, "planifie");
    }
}
