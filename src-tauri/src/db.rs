use rusqlite::{Connection, OptionalExtension};
use anyhow::{Result, Context};
use parking_lot::{Mutex, MutexGuard, MappedMutexGuard};
use tauri::Manager;
use zeroize::Zeroizing;
use std::path::PathBuf;

pub struct DbState {
    pub conn: Mutex<Option<Connection>>,
}

impl DbState {
    /// Retourne un guard vers la connexion active.
    /// Erreur si la DB n'est pas encore ouverte (auth iPhone requise).
    pub fn get(&self) -> Result<MappedMutexGuard<'_, Connection>, String> {
        let guard = self.conn.lock();
        if guard.is_none() {
            return Err(
                "Base de données non disponible : authentification requise".into(),
            );
        }
        Ok(MutexGuard::map(guard, |opt| opt.as_mut().unwrap()))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Chemins de fichiers
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_local_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
}

// ─────────────────────────────────────────────────────────────────────────────
// Gestion de la clé DB (élément combiné `secrets_v2`, enveloppé par Windows Hello et / ou le
// TPM) : voir `keychain.rs` et `protection_cle.rs`
// ─────────────────────────────────────────────────────────────────────────────

/// Essaie `key` sur la base `pcr.db` de `dir` (base absente → `Opens`).
/// Sert à vérifier une clé avant de supprimer quoi que ce soit du trousseau. Seule une erreur
/// SQLITE_NOTADB signifie « mauvaise clé » ; toute autre erreur (verrou, E/S) reste `Unknown`.
pub fn key_opens_db(dir: &std::path::Path, key: &str) -> crate::keychain::Probe {
    use crate::keychain::Probe;
    let path = dir.join("pcr.db");
    if !path.exists() {
        return Probe::Opens;
    }
    let Ok(conn) = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE) else {
        return Probe::Unknown;
    };
    let escaped = Zeroizing::new(key.replace('\'', "''"));
    if conn.execute_batch(&Zeroizing::new(format!("PRAGMA key = '{}';", escaped.as_str()))).is_err() {
        return Probe::Unknown;
    }
    match conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)) {
        Ok(_) => Probe::Opens,
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::NotADatabase => {
            Probe::WrongKey
        }
        Err(_) => Probe::Unknown,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Ouverture de la connexion SQLCipher
// ─────────────────────────────────────────────────────────────────────────────

/// Ouvre la DB avec une clé explicite.
pub fn open_db_with_key(app: &tauri::AppHandle, key: &str) -> Result<Connection> {
    let dir = app_data_dir(app);
    std::fs::create_dir_all(&dir).context("Impossible de créer le dossier AppData")?;
    // Dossier recréé après une réinitialisation : privé avant d'y créer la base.
    crate::fichiers_prives::proteger_dossier_ou_journaliser(&dir, "de l'application");

    let conn = Connection::open(dir.join("pcr.db"))
        .context("Impossible d'ouvrir la connexion SQLCipher")?;

    let escaped = Zeroizing::new(key.replace('\'', "''"));
    conn.execute_batch(&Zeroizing::new(format!("PRAGMA key = '{}';", escaped.as_str())))
        .context("PRAGMA key échoué")?;
    temp_store_en_memoire(&conn)?;

    Ok(conn)
}

/// Lot W5 : tables, index et tris temporaires de SQLite gardés en mémoire, jamais dans un
/// fichier temporaire (non chiffré) de `%TEMP%`. Déjà le défaut de la compilation SQLCipher
/// (`SQLITE_TEMP_STORE=2`) ; posé et relu explicitement.
pub fn temp_store_en_memoire(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA temp_store = MEMORY;").context("PRAGMA temp_store échoué")?;
    let valeur: i64 = conn.query_row("PRAGMA temp_store", [], |r| r.get(0)).context("PRAGMA temp_store illisible")?;
    if valeur != 2 {
        anyhow::bail!("PRAGMA temp_store non appliqué");
    }
    Ok(())
}

/// Ouvre la DB avec la clé de l'élément combiné `secrets_v2`.
/// La clé vient de la mémoire si les secrets ont déjà été lus pendant cette connexion.
pub fn open_db_keyring(app: &tauri::AppHandle) -> Result<Connection> {
    let kc = app.state::<crate::keychain::Keychain>();
    kc.with_secrets(crate::keychain::Creation::CreateIfMissing, |s| open_db_with_key(app, &s.db_key))
        .map_err(|e| anyhow::anyhow!(e.message()))?
}

/// Ouvre la DB avec la clé de `secrets_v2` et exécute les migrations en attente.
/// Si la clé ne correspond plus à la DB (SQLITE_NOTADB), la DB est mise de côté (renommée,
/// jamais supprimée : elle reste récupérable si l'ancienne clé réapparaît) et une base vide est
/// créée pour que l'application reste utilisable.
pub fn open_and_migrate(app: &tauri::AppHandle) -> Result<Connection> {
    // Réinitialisation commencée et non terminée : aucune base n'est ouverte (ni créée).
    if let Err(m) = crate::reinitialisation::verifier_app(app) {
        return Err(anyhow::anyhow!(m));
    }
    // Dossier copié depuis l'ancienne version macOS : refus explicite, jamais une base vide à
    // la place de la base du Mac (revue W7).
    if let Err(m) = refuser_dossier_mac(&app_data_dir(app)) {
        return Err(anyhow::anyhow!(m));
    }
    let mut conn = open_db_keyring(app)?;
    if let Err(e) = run_migrations(&mut conn) {
        let is_wrong_key = e.to_string().contains("not a database")
            || e.to_string().contains("SQLITE_NOTADB");
        if is_wrong_key {
            // La clé du keyring ne correspond plus à la DB (credential perdu/réinitialisé).
            // On ne détruit jamais les données : la base est renommée et conservée.
            drop(conn);
            let kept = set_aside_unreadable_db(&app_data_dir(app))?;
            // Nouvelle base : aucune sauvegarde de l'ancienne n'y sera notée (lot W2).
            crate::commands::parametres::oublier_en_attente();
            // Nom du fichier seulement : jamais le chemin complet, qui contient le nom du compte
            // Windows (revue de sécurité W7).
            eprintln!(
                "PCR Manager : base illisible avec la clé enregistrée, conservée sous {}",
                nom_journalisable(&kept)
            );
            let mut fresh_conn = open_db_keyring(app)?;
            run_migrations(&mut fresh_conn)?;
            return Ok(fresh_conn);
        }
        return Err(e);
    }
    // Écritures de documents interrompues par un arrêt brutal (import, ajout) : fichiers non
    // enregistrés supprimés.
    crate::commands::document::nettoyer_ecritures_interrompues(&app_data_dir(app), &conn);
    // Les sauvegardes en cours d'une exécution précédente sont purgées au démarrage seulement
    // (`lib.rs`, `purger_au_demarrage`) : jamais ici, où une reconnexion supprimerait l'export
    // ou le fichier transmis de la fenêtre encore ouverte.
    Ok(conn)
}

/// Clé enveloppée de l'ancien mode Mac (versions macOS, code retiré au lot W7). Sa présence
/// signale un dossier de données copié depuis un Mac : la base qu'il contient ne s'ouvre qu'avec
/// la clé du trousseau de ce Mac.
pub const ANCIEN_FICHIER_MAC: &str = "mac_wrapped_db_key.bin";

/// Message affiché quand le dossier de données vient de l'ancienne version macOS.
pub const MESSAGE_DOSSIER_MAC: &str = "Ce dossier de données vient de l'ancienne version macOS de PCR Manager : sa base ne peut pas être ouverte sous Windows. Rien n'a été modifié.\n1. Sur le Mac, faites une sauvegarde chiffrée (.pcrexp).\n2. Sur ce PC, cliquez « Code perdu ? Réinitialiser l'application » : cela efface définitivement le dossier copié, d'où l'étape 1.\n3. Importez la sauvegarde .pcrexp.\nSans le Mac ni sauvegarde .pcrexp, ne réinitialisez pas : gardez ce dossier.";

/// `Ok` si `dir` ne contient pas de fichier de l'ancien mode Mac. Fichier présent (quel que soit
/// son type) : `MESSAGE_DOSSIER_MAC`. Erreur autre que « absent » : fermé par défaut.
pub fn refuser_dossier_mac(dir: &std::path::Path) -> Result<(), &'static str> {
    match std::fs::symlink_metadata(dir.join(ANCIEN_FICHIER_MAC)) {
        Ok(_) => Err(MESSAGE_DOSSIER_MAC),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(crate::reinitialisation::MESSAGE_ETAT_INVERIFIABLE),
    }
}

/// Nom de fichier seul de `chemin`, pour les journaux (jamais le dossier, qui contient le nom du
/// compte Windows).
fn nom_journalisable(chemin: &std::path::Path) -> String {
    chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Renomme `pcr.db` (et ses fichiers -wal / -shm) en `pcr.db.illisible-<horodatage>` dans `dir`.
/// Ne supprime rien ; échoue si le renommage est impossible (on n'ouvre alors pas de base vide).
fn set_aside_unreadable_db(dir: &std::path::Path) -> Result<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target = dir.join(format!("pcr.db.illisible-{stamp}"));
    std::fs::rename(dir.join("pcr.db"), &target)
        // Nom de fichier seul : le message peut atteindre l'écran de démarrage, sans session.
        .with_context(|| format!("Impossible de mettre de côté la base illisible vers {}", nom_journalisable(&target)))?;
    for suffix in ["-wal", "-shm"] {
        let side = dir.join(format!("pcr.db{suffix}"));
        if side.exists() {
            let _ = std::fs::rename(&side, dir.join(format!("pcr.db.illisible-{stamp}{suffix}")));
        }
    }
    Ok(target)
}


/// Génère une clé DB aléatoire (32 octets → 64 chars hex).
pub fn generate_db_key() -> String {
    use rand::{RngCore, TryRngCore};
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.unwrap_err().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Schéma
// ─────────────────────────────────────────────────────────────────────────────

const SCHEMA: &str = include_str!("schema.sql");
#[cfg(debug_assertions)]
const SEED_DEMO: &str = include_str!("seed_demo.sql");

/// Colonnes ajoutées à `etablissement` par la migration 5 (aussi déclarées dans schema.sql).
const ETABLISSEMENT_COLONNES_V5: &[&str] = &[
    "numero_enregistrement",
    "enregistrement_date_echeance",
    "irsn_date_envoi",
    "irsn_date_echeance",
];

/// Migration 10 (lot H) : reconstruit la table `document` si son CHECK n'accepte pas encore les
/// rapports des contrôles et maintenances (base créée avant le lot H). Aucune clé étrangère ne
/// pointe vers `document` : copie simple, ids et horodatages conservés. Idempotent.
fn elargir_types_document(conn: &Connection) -> Result<()> {
    let sql: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'document'", [], |r| r.get(0))
        .context("Lecture du schéma de la table document")?;
    if sql.contains("'preventive'") {
        return Ok(());
    }
    // Plus grand id déjà attribué (documents supprimés compris) : conservé, pour qu'un id du
    // journal d'accès ne désigne jamais un autre document après la reconstruction.
    let sequence: Option<i64> = {
        use rusqlite::OptionalExtension;
        conn.query_row("SELECT seq FROM sqlite_sequence WHERE name = 'document'", [], |r| r.get(0))
            .optional()
            .context("Lecture de la séquence de la table document")?
    };
    conn.execute_batch(
        "CREATE TABLE document_v10 (
             id             INTEGER PRIMARY KEY AUTOINCREMENT,
             entity_type    TEXT    NOT NULL
                                CHECK(entity_type IN ('etablissement', 'travailleur', 'appareil',
                                                      'controle_qualite', 'verification', 'panne', 'preventive')),
             entity_id      INTEGER NOT NULL,
             type_document  TEXT    NOT NULL,
             nom_fichier    TEXT    NOT NULL,
             chemin_relatif TEXT    NOT NULL,
             uploaded_at    TEXT    NOT NULL DEFAULT (datetime('now'))
         );
         INSERT INTO document_v10 (id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at)
             SELECT id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at FROM document;
         DROP TABLE document;
         ALTER TABLE document_v10 RENAME TO document;",
    )
    .context("Reconstruction de la table document")?;
    if let Some(seq) = sequence {
        let n = conn
            .execute("UPDATE sqlite_sequence SET seq = MAX(seq, ?1) WHERE name = 'document'", [seq])
            .context("Séquence de la table document")?;
        if n == 0 {
            conn.execute("INSERT INTO sqlite_sequence (name, seq) VALUES ('document', ?1)", [seq])
                .context("Séquence de la table document")?;
        }
    }
    Ok(())
}

/// `ALTER TABLE … ADD COLUMN` seulement si la colonne manque (une base neuve l'a déjà via
/// schema.sql) : les autres erreurs SQL remontent au lieu d'être ignorées.
fn ajouter_colonne_si_absente(conn: &Connection, table: &str, colonne: &str, type_sql: &str) -> Result<()> {
    let existe: bool = conn
        .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?
        .exists([colonne])?;
    if !existe {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {colonne} {type_sql}"))?;
    }
    Ok(())
}

/// Colonnes de date (jour `AAAA-MM-JJ`) de chaque table, converties par la migration 6. Les
/// horodatages (`created_at`, `updated_at`, `uploaded_at`, `horodatage`) n'en font pas partie.
const COLONNES_DATES: &[(&str, &[&str])] = &[
    ("etablissement", &["enregistrement_date_echeance", "irsn_date_envoi", "irsn_date_echeance"]),
    ("travailleur", &["date_naissance", "date_debut_activite"]),
    (
        "habilitation",
        &[
            "dosimetrie_passive_date",
            "dosimetrie_operationnelle_date",
            "formation_rp_travailleurs_date",
            "formation_rp_patients_date",
            "visite_medicale_date",
            "visite_medicale_date_peremption",
        ],
    ),
    ("verification_technique", &["date_realisation"]),
    ("controle_qualite", &["date_realisation", "date_echeance"]),
    ("evaluation", &["date_evaluation"]),
    ("formation_appareil", &["date_formation"]),
    ("appareil", &["date_mise_en_service"]),
    ("panne", &["date_panne"]),
    ("maintenance_preventive", &["date_maintenance"]),
    // Clé `verification_id` (alias de rowid) : la conversion adresse les lignes par rowid.
    ("vt_interne_grille", &["detecteur_date_etalonnage"]),
];

/// Triggers `updated_at` des tables de `COLONNES_DATES` : une conversion de format n'est pas
/// une modification de la fiche, la date de dernière modification est conservée.
const TRIGGERS_UPDATED_AT: &[&str] =
    &["trg_etablissement_updated", "trg_travailleur_updated", "trg_appareil_updated", "trg_habilitation_updated"];

/// Bilan de `convertir_dates_heritees` : valeurs converties, et par colonne (`table.colonne`)
/// le nombre de valeurs non vides laissées telles quelles (illisibles ou impossibles) ; ids
/// des contrôles qualité dont une date a été convertie, et des internes des externes d'un
/// appareil dont un externe a été converti (leur jalon et l'externe de référence de l'appareil
/// dépendent de son échéance) : statut à réaligner sur la date.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct BilanDates {
    pub converties: usize,
    pub laissees: Vec<(String, usize)>,
    pub cq_convertis: std::collections::HashSet<i64>,
}

/// Migration 6 : réécrit en ISO `AAAA-MM-JJ` les dates enregistrées dans un ancien format
/// (« 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 »…), selon la règle unique
/// `export_import::date_heritee_en_iso`. Une valeur déjà ISO (`AAAA-MM-JJ`), vide, NULL, non
/// textuelle, illisible ou impossible (31/02, année hors 1900–2200) n'est jamais modifiée.
/// Idempotente ; à exécuter dans une transaction (les triggers `updated_at`, retirés le temps
/// de la conversion, sont recréés à l'identique).
pub(crate) fn convertir_dates_heritees(conn: &Connection) -> Result<BilanDates> {
    // Point de sauvegarde propre : en cas d'erreur, conversions annulées et triggers
    // `updated_at` restaurés, même si l'appelant n'a pas ouvert de transaction.
    conn.execute_batch("SAVEPOINT convertir_dates_heritees")?;
    // ROLLBACK TO et RELEASE exécutés séparément : l'échec de l'un n'empêche jamais l'autre.
    let annuler = || {
        let _ = conn.execute_batch("ROLLBACK TO convertir_dates_heritees");
        let _ = conn.execute_batch("RELEASE convertir_dates_heritees");
    };
    match convertir_dates_heritees_sans_retour(conn) {
        Ok(bilan) => match conn.execute_batch("RELEASE convertir_dates_heritees") {
            Ok(()) => Ok(bilan),
            Err(e) => {
                annuler();
                Err(e.into())
            }
        },
        Err(e) => {
            annuler();
            Err(e)
        }
    }
}

fn convertir_dates_heritees_sans_retour(conn: &Connection) -> Result<BilanDates> {
    let mut triggers = Vec::new();
    for nom in TRIGGERS_UPDATED_AT {
        let sql: Option<String> = conn
            .query_row("SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = ?1", [nom], |r| r.get(0))
            .optional()?;
        if let Some(sql) = sql {
            conn.execute_batch(&format!("DROP TRIGGER {nom}"))?;
            triggers.push(sql);
        }
    }
    let mut bilan = BilanDates::default();
    for (table, colonnes) in COLONNES_DATES {
        for col in *colonnes {
            // Colonne ajoutée par une migration postérieure (ex. appareil.date_mise_en_service,
            // migration 10) : absente d'une ancienne base, rien à convertir.
            // Une table absente, elle, reste une erreur (la requête ci-dessous échoue).
            let (colonnes_table, existe): (i64, bool) = conn.query_row(
                &format!("SELECT COUNT(*), COALESCE(MAX(name = ?1), 0) FROM pragma_table_info('{table}')"),
                [col],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if colonnes_table > 0 && !existe {
                continue;
            }
            // Valeurs déjà de la forme AAAA-MM-JJ écartées d'emblée : jamais réécrites.
            let lignes: Vec<(i64, String)> = conn
                .prepare(&format!(
                    "SELECT rowid, {col} FROM {table} WHERE typeof({col}) = 'text' AND {col} NOT GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'"
                ))?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut laissees = 0;
            for (id, valeur) in lignes {
                match crate::commands::export_import::date_heritee_en_iso(&valeur) {
                    Some(iso) if iso != valeur => {
                        conn.execute(&format!("UPDATE {table} SET {col} = ?1 WHERE rowid = ?2"), rusqlite::params![iso, id])?;
                        bilan.converties += 1;
                        if *table == "controle_qualite" {
                            bilan.cq_convertis.insert(id);
                        }
                    }
                    Some(_) => {}
                    None if valeur.chars().all(crate::commands::controle_qualite::blanc) => {}
                    None => laissees += 1,
                }
            }
            if laissees > 0 {
                bilan.laissees.push((format!("{table}.{col}"), laissees));
            }
        }
    }
    if !bilan.cq_convertis.is_empty() {
        // Internes rattachés à un externe d'un appareil dont un externe a été converti : la
        // règle « Réalisé sans date » de la migration 4 dépend de l'échéance de leur externe et
        // de l'externe de référence de l'appareil (rang par date), qu'elle n'avait pas pu lire.
        let internes: Vec<(i64, i64)> = conn
            .prepare(
                "SELECT i.id, x.id FROM controle_qualite i
                 JOIN controle_qualite e ON e.id = i.controle_externe_id
                 JOIN controle_qualite x ON x.appareil_id = e.appareil_id AND x.type = 'externe'",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let convertis = bilan.cq_convertis.clone();
        bilan.cq_convertis.extend(internes.into_iter().filter(|(_, x)| convertis.contains(x)).map(|(id, _)| id));
    }
    for sql in triggers {
        conn.execute_batch(&sql)?;
    }
    Ok(bilan)
}

/// Table `sauvegarde_suivi` présente (les déclencheurs du rappel y écrivent).
fn suivi_present(conn: &Connection) -> bool {
    conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sauvegarde_suivi'", [], |r| r.get::<_, i64>(0))
        .map(|n| n > 0)
        .unwrap_or(false)
}

pub fn run_migrations(conn: &mut Connection) -> Result<()> {
    let resultat = migrer(conn);
    // Rappel de sauvegarde (lot W2) : déclencheurs de comptage des écritures, recréés à chaque
    // ouverture d'après les colonnes actuelles des tables, APRÈS les écritures automatiques
    // (premier établissement, délais, démo), qui ne sont pas des écritures de l'utilisateur.
    // Recréés aussi après un échec (la connexion peut rester ouverte), mais
    // seulement si `sauvegarde_suivi` existe : sinon chaque écriture échouerait.
    let declencheurs = if resultat.is_ok() || suivi_present(conn) {
        creer_declencheurs_suivi(conn).context("Déclencheurs du rappel de sauvegarde")
    } else {
        Ok(())
    };
    if let (Err(_), Err(e)) = (&resultat, &declencheurs) {
        // Échec de la migration renvoyé ; celui des déclencheurs signalé aussi (comptage arrêté).
        eprintln!("[db] déclencheurs du rappel de sauvegarde non recréés : {e:#}");
    }
    resultat?;
    declencheurs
}

fn migrer(conn: &mut Connection) -> Result<()> {
    // Les triggers sont déclarés en `CREATE TRIGGER IF NOT EXISTS` : on les supprime
    // d'abord pour que schema.sql reste la seule source de vérité de leur définition
    // (sinon une base existante garderait l'ancienne version).
    conn.execute_batch("DROP TRIGGER IF EXISTS trg_generer_cq_internes;")
        .context("Suppression de l'ancien trigger trg_generer_cq_internes")?;
    // Déclencheurs du rappel de sauvegarde (lot W2) : ils nomment chaque colonne, ce qui
    // empêcherait une migration de retirer ou renommer une colonne. Retirés pendant les
    // migrations, recréés à la fin d'après les colonnes du moment.
    retirer_declencheurs_suivi(conn).context("Retrait des déclencheurs du rappel de sauvegarde")?;
    conn.execute_batch(SCHEMA)
        .map_err(|e| anyhow::anyhow!("Échec de l'initialisation du schéma: {e}"))?;
    // Un drapeau de suspension ne peut pas survivre à un import (posé et retiré dans
    // la même transaction), mais on le vide par sécurité.
    conn.execute_batch("DELETE FROM cq_generation_suspendue;")
        .context("Réinitialisation de cq_generation_suspendue")?;

    let user_version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap_or(0);

    if user_version < 1 {
        // Migration 1 (historique) : recréait `competence_travailleur` avec ON DELETE CASCADE.
        // Table supprimée par la migration 9 (lot G) : plus rien à faire, seule la version
        // avance.
        let tx = conn.transaction().context("Migration 1 : begin")?;
        tx.pragma_update(None, "user_version", 1i64)
            .context("Migration 1 : user_version")?;
        tx.commit().context("Migration 1 : commit")?;
    }

    if user_version < 2 {
        let tx = conn.transaction().context("Migration 2 : begin")?;
        // ALTER TABLE ADD COLUMN échoue si la colonne existe déjà (nouvelles installs via schema.sql).
        // On ignore ces erreurs silencieusement.
        for col in &[
            "delai_alerte_dosimetrie_passive",
            "delai_alerte_dosimetrie_op",
            "delai_alerte_formation_rp_trav",
            "delai_alerte_formation_rp_pat",
            "delai_alerte_visite_med",
        ] {
            let _ = tx.execute_batch(&format!(
                "ALTER TABLE habilitation ADD COLUMN {} INTEGER", col
            ));
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS habilitation_config (
                 item_type         TEXT    PRIMARY KEY,
                 delai_alerte_mois INTEGER NOT NULL
             );
             INSERT OR IGNORE INTO habilitation_config (item_type, delai_alerte_mois) VALUES
                 ('dosimetrie_passive',        1),
                 ('dosimetrie_operationnelle', 1),
                 ('formation_rp_travailleur',  1),
                 ('formation_rp_patient',      1),
                 ('visite_medicale',           3);",
        )
        .context("Migration 2 : table habilitation_config")?;
        tx.pragma_update(None, "user_version", 2i64)
            .context("Migration 2 : user_version")?;
        tx.commit().context("Migration 2 : commit")?;
    }

    if user_version < 3 {
        // Migration 3 : de mai à novembre 2026, le formulaire de CQ externe créait 3
        // partiels internes (+90/+180/+270 j) en plus des 3 générés par le trigger.
        // Supprime ces doublons non réalisés (jamais un contrôle réalisé).
        let tx = conn.transaction().context("Migration 3 : begin")?;
        let n = crate::commands::controle_qualite::nettoyer_cq_internes_doublons(&tx)
            .context("Migration 3 : nettoyage des CQ internes en double")?;
        if n > 0 {
            eprintln!("[migration 3] {} contrôle(s) interne(s) en double supprimé(s)", n);
        }
        tx.pragma_update(None, "user_version", 3i64)
            .context("Migration 3 : user_version")?;
        tx.commit().context("Migration 3 : commit")?;
    }

    if user_version < 4 {
        // Migration 4 : statut ⇔ date des CQ hérités (ancien formulaire libre, imports).
        // Un CQ « Réalisé » sans date de réalisation repasse « Planifié » (re-saisissable),
        // une date sans le statut devient « Réalisé », un « En retard » avant l'échéance
        // redevient « Planifié ». Les cas ambigus restent tels quels (voir la fonction).
        let tx = conn.transaction().context("Migration 4 : begin")?;
        let bilan = crate::commands::controle_qualite::normaliser_statuts_cq(
            &tx,
            &crate::commands::controle_qualite::aujourd_hui(),
        )
        .context("Migration 4 : normalisation statut / date des contrôles qualité")?;
        if bilan.corriges > 0 || !bilan.laisses.is_empty() {
            eprintln!(
                "[migration 4] {} contrôle(s) qualité corrigé(s), incohérents laissés tels quels : {:?}",
                bilan.corriges, bilan.laisses
            );
        }
        tx.pragma_update(None, "user_version", 4i64)
            .context("Migration 4 : user_version")?;
        tx.commit().context("Migration 4 : commit")?;
    }

    if user_version < 5 {
        // Migration 5 (lot D) : numéro d'enregistrement et inventaire IRSN de l'établissement.
        // Exécutée après la migration 4 (bloc ci-dessus) : user_version ne passe à 5 que si la
        // base est en version 4 (garde conservée ; l'ajout des colonnes est idempotent).
        let tx = conn.transaction().context("Migration 5 : begin")?;
        for col in ETABLISSEMENT_COLONNES_V5 {
            ajouter_colonne_si_absente(&tx, "etablissement", col, "TEXT")
                .with_context(|| format!("Migration 5 : colonne etablissement.{col}"))?;
        }
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 5 : lecture de user_version")?;
        if version_courante >= 4 {
            tx.pragma_update(None, "user_version", 5i64)
                .context("Migration 5 : user_version")?;
        }
        tx.commit().context("Migration 5 : commit")?;
    }

    if user_version < 6 {
        // Migration 6 (lot B) : dates enregistrées dans un ancien format (versions antérieures,
        // fichiers importés) réécrites en ISO ; valeurs illisibles laissées telles quelles.
        let tx = conn.transaction().context("Migration 6 : begin")?;
        let bilan = convertir_dates_heritees(&tx).context("Migration 6 : conversion des dates en ISO")?;
        if bilan.converties > 0 || !bilan.laissees.is_empty() {
            // Nombres seulement : aucune valeur (date de naissance) dans le journal.
            eprintln!(
                "[migration 6] {} date(s) convertie(s) en AAAA-MM-JJ, illisibles laissées telles quelles : {:?}",
                bilan.converties, bilan.laissees
            );
        }
        // La migration 4 n'a pas pu lire ces dates : statut ⇔ date des CQ convertis réaligné
        // avec ses règles (mêmes cas laissés tels quels), limité à ces lignes.
        if !bilan.cq_convertis.is_empty() {
            let cq = crate::commands::controle_qualite::normaliser_statuts_cq_portee(
                &tx,
                &crate::commands::controle_qualite::aujourd_hui(),
                Some(&bilan.cq_convertis),
            )
            .context("Migration 6 : normalisation statut / date des contrôles qualité convertis")?;
            if cq.corriges > 0 || !cq.laisses.is_empty() {
                eprintln!(
                    "[migration 6] {} contrôle(s) qualité corrigé(s), incohérents laissés tels quels : {:?}",
                    cq.corriges, cq.laisses
                );
            }
        }
        // Comme la migration 5 : version 6 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 6 : lecture de user_version")?;
        if version_courante >= 5 {
            tx.pragma_update(None, "user_version", 6i64)
                .context("Migration 6 : user_version")?;
        }
        tx.commit().context("Migration 6 : commit")?;
    }

    if user_version < 7 {
        // Migration 7 (lot E) : numéro du travailleur dans l'application de dosimétrie
        // opérationnelle (donnée personnelle, base chiffrée uniquement). Ajout idempotent.
        let tx = conn.transaction().context("Migration 7 : begin")?;
        ajouter_colonne_si_absente(&tx, "travailleur", "numero_dosimetrie_operationnelle", "TEXT")
            .context("Migration 7 : colonne travailleur.numero_dosimetrie_operationnelle")?;
        // Comme les migrations 5 et 6 : version 7 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 7 : lecture de user_version")?;
        if version_courante >= 6 {
            tx.pragma_update(None, "user_version", 7i64)
                .context("Migration 7 : user_version")?;
        }
        tx.commit().context("Migration 7 : commit")?;
    }

    if user_version < 8 {
        // Migration 8 (lot F) : les compétences générales sont remplacées par l'évaluation des
        // compétences par grille (tables `evaluation` / `evaluation_item`, créées par
        // schema.sql). Décision de l'utilisateur (05/12/2026, aucun poste n'a encore de
        // données) : validations générales supprimées. Les compétences restantes (propres aux
        // appareils) sont supprimées à leur tour par la migration 9 (lot G).
        let tx = conn.transaction().context("Migration 8 : begin")?;
        tx.execute_batch("DROP TABLE IF EXISTS competence_travailleur_general;")
            .context("Migration 8 : suppression des compétences générales")?;
        // Logo de l'en-tête des PDF (décision de l'utilisateur) : dans la base chiffrée.
        ajouter_colonne_si_absente(&tx, "etablissement", "logo", "BLOB")
            .context("Migration 8 : colonne etablissement.logo")?;
        ajouter_colonne_si_absente(
            &tx,
            "etablissement",
            "logo_mime",
            "TEXT CHECK(logo_mime IS NULL OR logo_mime IN ('image/png', 'image/jpeg'))",
        )
        .context("Migration 8 : colonne etablissement.logo_mime")?;
        // Comme les migrations 5 à 7 : version 8 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 8 : lecture de user_version")?;
        if version_courante >= 7 {
            tx.pragma_update(None, "user_version", 8i64)
                .context("Migration 8 : user_version")?;
        }
        tx.commit().context("Migration 8 : commit")?;
    }

    if user_version < 9 {
        // Migration 9 (lot G) : les compétences par appareil sont remplacées par une date de
        // formation par couple travailleur ↔ appareil (table `formation_appareil`, créée par
        // schema.sql). Décision de l'utilisateur (05/12/2026, aucun poste n'a encore de
        // données) : anciennes tables supprimées sans conversion.
        let tx = conn.transaction().context("Migration 9 : begin")?;
        tx.execute_batch(
            "DROP TABLE IF EXISTS competence_travailleur;
             DROP TABLE IF EXISTS appareil_competence_ref;
             DROP TABLE IF EXISTS competence_ref;",
        )
        .context("Migration 9 : suppression des compétences par appareil")?;
        // Comme les migrations 5 à 8 : version 9 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 9 : lecture de user_version")?;
        if version_courante >= 8 {
            tx.pragma_update(None, "user_version", 9i64)
                .context("Migration 9 : user_version")?;
        }
        tx.commit().context("Migration 9 : commit")?;
    }

    if user_version < 10 {
        // Migration 10 (lot H) : date de mise en service des appareils ; rapports PDF rattachés
        // aux contrôles qualité, vérifications techniques, pannes et maintenances préventives
        // (`document.entity_type` : CHECK élargi, table reconstruite si besoin). Les tables
        // `panne`, `maintenance_preventive`, `vt_interne_grille`, `vt_interne_item` et les
        // délais de rappel des appareils sont créés par schema.sql.
        let tx = conn.transaction().context("Migration 10 : begin")?;
        ajouter_colonne_si_absente(&tx, "appareil", "date_mise_en_service", "TEXT")
            .context("Migration 10 : colonne appareil.date_mise_en_service")?;
        elargir_types_document(&tx).context("Migration 10 : types de document")?;
        // Comme les migrations 5 à 9 : version 10 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 10 : lecture de user_version")?;
        if version_courante >= 9 {
            tx.pragma_update(None, "user_version", 10i64)
                .context("Migration 10 : user_version")?;
        }
        tx.commit().context("Migration 10 : commit")?;
    }

    if user_version < 11 {
        // Migration 11 (lot T) : plusieurs établissements, chacun avec ses propres délais
        // d'alerte par défaut (table `etablissement_delai_alerte`, créée par schema.sql). Les
        // délais déjà réglés (`habilitation_config`, un seul établissement jusqu'ici) sont
        // recopiés pour chaque établissement existant : rien n'est perdu ni modifié.
        let tx = conn.transaction().context("Migration 11 : begin")?;
        completer_delais_etablissements(&tx).context("Migration 11 : délais d'alerte par établissement")?;
        // Comme les migrations 5 à 10 : version 11 seulement si les migrations précédentes sont passées.
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 11 : lecture de user_version")?;
        if version_courante >= 10 {
            tx.pragma_update(None, "user_version", 11i64)
                .context("Migration 11 : user_version")?;
        }
        tx.commit().context("Migration 11 : commit")?;
    }

    if user_version < 12 {
        // Migration 12 (lot W2) : rappel de sauvegarde. La table `sauvegarde_suivi` et son
        // déclencheur sur `journal_acces` sont créés par schema.sql ; aucune donnée existante
        // n'est modifiée (aucune sauvegarde connue : rappel affiché jusqu'à la première).
        let tx = conn.transaction().context("Migration 12 : begin")?;
        tx.execute("INSERT OR IGNORE INTO sauvegarde_suivi (id, derniere_sauvegarde, modifications, modifications_sauvegardees) VALUES (1, NULL, 0, 0)", [])
            .context("Migration 12 : suivi des sauvegardes")?;
        let version_courante: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .context("Migration 12 : lecture de user_version")?;
        if version_courante >= 11 {
            tx.pragma_update(None, "user_version", 12i64)
                .context("Migration 12 : user_version")?;
        }
        tx.commit().context("Migration 12 : commit")?;
    }

    // Production : garantit un premier établissement (id=1) sur une base vide (requis par
    // FirstSetupModal). Lot T : seulement si la base n'en a aucun ; sinon un établissement n°1
    // supprimé reviendrait, vide, au lancement suivant.
    // Non exécuté en debug car le seed_demo insère lui-même la ligne avec INSERT OR IGNORE.
    #[cfg(not(debug_assertions))]
    creer_premier_etablissement(conn).context("Initialisation établissement id=1")?;

    #[cfg(debug_assertions)]
    {
        let is_empty = conn
            .query_row("SELECT COUNT(*) FROM etablissement", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) == 0;
        if is_empty {
            conn.execute_batch(SEED_DEMO).context("Échec du seed de démonstration")?;
        }
    }
    // Lot T : un établissement sans ses délais d'alerte (premier lancement, établissement créé
    // par un import) reçoit ceux du modèle ; ses délais déjà réglés ne sont jamais modifiés.
    completer_delais_etablissements(conn).context("Délais d'alerte des établissements")?;
    Ok(())
}

/// Tables de données dont chaque ligne créée, modifiée ou supprimée compte pour le rappel de
/// sauvegarde (lot W2). Les tables techniques (journal, registre, suivi) n'y sont pas.
pub(crate) const TABLES_SUIVIES: &[&str] = &[
    "etablissement", "travailleur", "habilitation", "habilitation_config", "etablissement_delai_alerte",
    "appareil", "evaluation", "evaluation_item", "travailleur_appareil", "formation_appareil",
    "verification_technique", "panne", "maintenance_preventive", "vt_interne_grille", "vt_interne_item",
    "controle_qualite", "document",
];

/// Compteur d'écritures du rappel de sauvegarde (0 sans ligne de suivi).
pub(crate) fn compteur_suivi(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COALESCE((SELECT modifications FROM sauvegarde_suivi WHERE id = 1), 0)", [], |r| r.get(0))
}

/// Une fiche et ses lignes réécrites en entier (items d'une évaluation, d'une grille) comptent
/// pour une seule écriture : le compteur relu avant (`avant`) gagne au plus 1.
pub(crate) fn compter_une_ecriture(conn: &Connection, avant: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE sauvegarde_suivi SET modifications = ?1 + 1 WHERE id = 1 AND modifications > ?1 + 1",
        [avant],
    )
    .map(|_| ())
}

/// Retire `trg_suivi_<table>_i/_u/_d` (avant les migrations).
pub(crate) fn retirer_declencheurs_suivi(conn: &Connection) -> rusqlite::Result<()> {
    for t in TABLES_SUIVIES {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS trg_suivi_{t}_i; DROP TRIGGER IF EXISTS trg_suivi_{t}_u; DROP TRIGGER IF EXISTS trg_suivi_{t}_d;"
        ))?;
    }
    Ok(())
}

/// (Re)crée `trg_suivi_<table>_i/_u/_d`. Une mise à jour ne compte que si une colonne autre
/// que `updated_at` change : la mise à jour de `updated_at` par son propre déclencheur (et une
/// écriture sans changement) ne compte pas. Noms de tables et de colonnes venant du schéma.
pub(crate) fn creer_declencheurs_suivi(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    let maj = "UPDATE sauvegarde_suivi SET modifications = modifications + 1 WHERE id = 1;";
    for t in TABLES_SUIVIES {
        let mut colonnes: Vec<String> = Vec::new();
        {
            let mut st = tx.prepare(&format!("PRAGMA table_info(\"{t}\")"))?;
            for c in st.query_map([], |r| r.get::<_, String>(1))? {
                colonnes.push(c?);
            }
        }
        if colonnes.is_empty() {
            // Table suivie absente (renommée par une migration ?) : erreur plutôt qu'un oubli muet.
            anyhow::bail!("Table suivie absente : {t}");
        }
        let change = colonnes
            .iter()
            .filter(|c| c.as_str() != "updated_at")
            .map(|c| format!("NEW.\"{c}\" IS NOT OLD.\"{c}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS trg_suivi_{t}_i; DROP TRIGGER IF EXISTS trg_suivi_{t}_u; DROP TRIGGER IF EXISTS trg_suivi_{t}_d;
             CREATE TRIGGER trg_suivi_{t}_i AFTER INSERT ON \"{t}\" BEGIN {maj} END;
             CREATE TRIGGER trg_suivi_{t}_u AFTER UPDATE ON \"{t}\" WHEN {change} BEGIN {maj} END;
             CREATE TRIGGER trg_suivi_{t}_d AFTER DELETE ON \"{t}\" BEGIN {maj} END;"
        ))?;
    }
    tx.commit()?;
    Ok(())
}

/// Crée l'établissement n°1 (sans dénomination) seulement si la base n'a aucun établissement.
#[cfg_attr(debug_assertions, allow(dead_code))]
pub(crate) fn creer_premier_etablissement(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT OR IGNORE INTO etablissement (id, denomination) SELECT 1, '' WHERE NOT EXISTS (SELECT 1 FROM etablissement)",
        [],
    )
}

/// Ajoute à chaque établissement les délais d'alerte qui lui manquent, avec la valeur du modèle
/// (`habilitation_config`). Ne modifie jamais un délai déjà présent.
pub(crate) fn completer_delais_etablissements(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT OR IGNORE INTO etablissement_delai_alerte (etablissement_id, item_type, delai_alerte_mois) \
         SELECT e.id, c.item_type, c.delai_alerte_mois FROM etablissement e CROSS JOIN habilitation_config c",
        [],
    )
}

pub fn log_acces(conn: &Connection, operation: &str, entite: &str, entite_id: Option<i64>, champ_nir: bool) {
    let _ = journaliser(conn, operation, entite, entite_id, champ_nir);
}

/// Comme `log_acces`, mais l'échec de l'écriture du journal est renvoyé : à utiliser dans la
/// transaction d'une écriture qui ne doit jamais être validée sans sa trace (identifiants
/// seulement).
pub fn journaliser(conn: &Connection, operation: &str, entite: &str, entite_id: Option<i64>, champ_nir: bool) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO journal_acces (operation, entite, entite_id, champ_nir) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![operation, entite, entite_id, if champ_nir { 1i64 } else { 0i64 }],
    )
    .map(|_| ())
}

// ─────────────────────────────────────────────────────────────────────────────
// Commande Tauri
// ─────────────────────────────────────────────────────────────────────────────

// ─────────────────────────────────────────────────────────────────────────────
// Ouverture au démarrage
// ─────────────────────────────────────────────────────────────────────────────

/// Sérialise les appels à `startup_open_db` (le frontend peut l'appeler deux fois,
/// ex. React StrictMode ou bouton « Réessayer ») pour ne jamais ouvrir deux connexions.
/// Pris aussi par les commandes d'authentification et par la réinitialisation complète
/// (lot L) : une connexion ne peut jamais se terminer pendant un effacement.
#[derive(Default)]
pub struct StartupLock(pub tauri::async_runtime::Mutex<()>);

/// Vrai s'il faut ouvrir la DB dès le démarrage : seulement en mode legacy (aucun mode de
/// protection configuré), pour permettre l'activation, et si elle n'est pas déjà ouverte.
/// Avec Windows Hello ou TOTP, la DB reste fermée jusqu'à l'authentification.
fn should_open_at_startup(protected: bool, already_open: bool) -> bool {
    !protected && !already_open
}

/// Ouvre la DB au démarrage (mode legacy) hors du fil principal.
/// Appelée par le frontend une fois la fenêtre affichée : une lecture lente du magasin des
/// secrets ne fige donc pas l'interface, et un refus est affiché au lieu d'un blocage.
/// Idempotente : ne fait rien si la DB est déjà ouverte ou si un mode protégé est actif.
#[tauri::command]
pub async fn startup_open_db(
    app: tauri::AppHandle,
    db: tauri::State<'_, DbState>,
    lock: tauri::State<'_, StartupLock>,
) -> Result<(), String> {
    let _guard = lock.0.lock().await;
    if db.conn.lock().is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let conn = tauri::async_runtime::spawn_blocking(move || -> Result<Option<Connection>, String> {
        // Réinitialisation inachevée : signalée dès le démarrage (quel que soit le mode), avec
        // la possibilité de la terminer ; rien n'est lu ni ouvert.
        crate::reinitialisation::verifier_app(&handle).map_err(String::from)?;
        // Windows Hello, ou mode TOTP avec marqueur : aucune lecture du magasin des secrets (il
        // sera lu une fois, à la connexion).
        // Refus d'accès ou contenu illisible : erreur affichée avec « Réessayer », base fermée.
        let protected = handle.state::<crate::keychain::Keychain>().hello_actif()
            || crate::auth_totp::has_totp_checked(&handle.state::<crate::keychain::Keychain>())
                .map_err(|e| e.message())?;
        if !should_open_at_startup(protected, false) {
            return Ok(None);
        }
        // Lot W2 : base vide d'un premier lancement non terminé (clé gardée en mémoire seulement,
        // perdue à la fermeture) : effacée, au lieu d'être mise de côté à chaque démarrage.
        let magasin = handle.state::<std::sync::Arc<crate::protection_cle::MagasinProtege>>();
        if magasin.base_sans_methode_a_effacer() {
            magasin.effacer_base_sans_methode().map_err(|e| format!("Base du premier lancement : {}", e.0))?;
        }
        let conn = open_and_migrate(&handle).map_err(|e| format!("{e:#}"))?;
        // Base du premier lancement (clé encore en mémoire) : son en-tête est noté dans le
        // marqueur, pour ne jamais effacer au lancement suivant une autre base posée à sa place.
        magasin.noter_base_sans_methode();
        Ok(Some(conn))
    })
    .await
    .map_err(|e| format!("Échec de l'ouverture de la base : {e}"))??;

    if let Some(conn) = conn {
        let mut slot = db.conn.lock();
        if should_open_at_startup(false, slot.is_some()) {
            *slot = Some(conn);
        }
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_ouvre_la_db_seulement_en_mode_legacy_fermee() {
        assert!(should_open_at_startup(false, false));
        assert!(!should_open_at_startup(true, false), "mode protégé : DB fermée jusqu'à l'auth");
        assert!(!should_open_at_startup(false, true), "déjà ouverte : pas de seconde connexion");
        assert!(!should_open_at_startup(true, true));
    }

    fn create_test_db() -> Result<(Connection, tempfile::TempDir)> {
        let dir = tempfile::tempdir()?;
        let db_path = dir.path().join("test.db");
        let conn = Connection::open(&db_path)?;
        conn.execute_batch("PRAGMA key = 'test-key';")?;
        Ok((conn, dir))
    }

    #[test]
    fn temp_store_en_memoire_est_pose_et_relu() {
        let (conn, _dir) = create_test_db().unwrap();
        conn.execute_batch("PRAGMA temp_store = FILE;").unwrap();
        temp_store_en_memoire(&conn).unwrap();
        let valeur: i64 = conn.query_row("PRAGMA temp_store", [], |r| r.get(0)).unwrap();
        assert_eq!(valeur, 2);
    }

    #[test]
    fn temp_store_en_memoire_avant_lecture_d_une_base_a_mauvaise_cle() {
        // Le PRAGMA ne lit pas la base : une mauvaise clé reste détectée plus tard (NOTADB).
        let (conn, dir) = create_test_db().unwrap();
        conn.execute_batch("CREATE TABLE t (x INTEGER);").unwrap();
        drop(conn);
        let autre = Connection::open(dir.path().join("test.db")).unwrap();
        autre.execute_batch("PRAGMA key = 'autre';").unwrap();
        temp_store_en_memoire(&autre).unwrap();
        assert!(autre.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_err());
    }

    #[test]
    fn test_migrations_create_expected_tables() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");

        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type='table' AND name NOT LIKE 'sqlite_%' \
                 ORDER BY name",
            )
            .expect("Failed to prepare statement");

        let tables: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .expect("Failed to query tables")
            .filter_map(|r| r.ok())
            .collect();

        let expected_tables = vec![
            "appareil",
            "controle_qualite",
            "cq_generation_suspendue",
            "document",
            "etablissement",
            "etablissement_delai_alerte",
            "evaluation",
            "evaluation_item",
            "formation_appareil",
            "habilitation",
            "habilitation_config",
            "journal_acces",
            "maintenance_preventive",
            "panne",
            "registre_traitement",
            "sauvegarde_suivi",
            "travailleur",
            "travailleur_appareil",
            "verification_technique",
            "vt_interne_grille",
            "vt_interne_item",
        ];

        assert_eq!(tables, expected_tables, "Tables mismatch");
    }

    #[test]
    fn test_view_v_prochaine_verification_exists() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");

        let exists = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='view' AND name='v_prochaine_verification'")
            .expect("prepare")
            .exists([])
            .expect("exists");

        assert!(exists, "View v_prochaine_verification should exist");
    }

    #[test]
    fn test_generate_db_key_is_64_hex_chars() {
        let key = generate_db_key();
        assert_eq!(key.len(), 64);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_generate_db_key_is_random() {
        let k1 = generate_db_key();
        let k2 = generate_db_key();
        assert_ne!(k1, k2);
    }

    #[test]
    fn test_migration_3_remplace_le_trigger_et_nettoie_les_doublons() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");

        // Simule une base v1.0 : ancien trigger (sans drapeau), user_version 2,
        // un CQ externe avec 3 internes du trigger + 3 partiels de l'ancien formulaire.
        conn.execute_batch(
            "DROP TRIGGER trg_generer_cq_internes;
             CREATE TRIGGER trg_generer_cq_internes AFTER INSERT ON controle_qualite
             WHEN NEW.type = 'externe' BEGIN
                 INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (NEW.appareil_id, 'partiel_interne', date(NEW.date_echeance, '+3 months'), NEW.id, 'planifie');
                 INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (NEW.appareil_id, 'complet_interne', date(NEW.date_echeance, '+6 months'), NEW.id, 'planifie');
                 INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (NEW.appareil_id, 'partiel_interne', date(NEW.date_echeance, '+9 months'), NEW.id, 'planifie');
             END;
             PRAGMA user_version = 2;
             INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT OR IGNORE INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (1, 1, 'App', 0);
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
                 VALUES (100, 1, 'externe', '2026-06-10', '2026-06-10', 'realise');
             INSERT INTO controle_qualite (appareil_id, type, date_echeance, controle_externe_id, statut) VALUES
                 (1, 'partiel_interne', date('2026-06-10', '+90 days'),  100, 'planifie'),
                 (1, 'partiel_interne', date('2026-06-10', '+180 days'), 100, 'planifie'),
                 (1, 'partiel_interne', date('2026-06-10', '+270 days'), 100, 'planifie');",
        ).unwrap();
        let count = |conn: &Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM controle_qualite WHERE controle_externe_id = 100", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(count(&conn), 6);

        run_migrations(&mut conn).expect("Failed to re-run migrations");

        assert_eq!(count(&conn), 3, "doublons du formulaire supprimés");
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
        let sql: String = conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = 'trg_generer_cq_internes'",
            [], |r| r.get(0),
        ).unwrap();
        assert!(sql.contains("cq_generation_suspendue"), "trigger remplacé par la version de schema.sql");

        // Ré-exécution : rien ne bouge.
        run_migrations(&mut conn).expect("Failed to re-run migrations");
        assert_eq!(count(&conn), 3);
    }

    /// Version finale après `run_migrations` : migration 4 (lot A), 5 (lot D), 6 (lot B) puis 7 (lot E).
    const VERSION_ATTENDUE: i64 = 12;

    /// Base antérieure au lot D : table `etablissement` sans les colonnes de la migration 5.
    fn base_v3_sans_colonnes_lot_d(conn: &mut Connection) {
        run_migrations(conn).expect("Failed to run migrations");
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE etablissement_v3 (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, denomination TEXT NOT NULL,
                 statut_juridique TEXT, siret TEXT CHECK(siret IS NULL OR length(siret) = 14),
                 adresse TEXT, code_postal TEXT, ville TEXT, telephone TEXT, email TEXT,
                 site_internet TEXT, kbis_chemin TEXT,
                 created_at TEXT NOT NULL DEFAULT (datetime('now')),
                 updated_at TEXT NOT NULL DEFAULT (datetime('now')));
             INSERT INTO etablissement_v3 (id, denomination, siret, kbis_chemin)
                 SELECT id, denomination, siret, kbis_chemin FROM etablissement;
             DROP TABLE etablissement;
             ALTER TABLE etablissement_v3 RENAME TO etablissement;
             UPDATE etablissement SET denomination = 'Clinique v3' WHERE id = 1;
             PRAGMA foreign_keys = ON;
             PRAGMA user_version = 3;",
        )
        .unwrap();
    }

    fn colonnes(conn: &Connection, table: &str) -> Vec<String> {
        conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn test_migration_5_ajoute_les_colonnes_sans_perte() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        base_v3_sans_colonnes_lot_d(&mut conn);
        assert!(!colonnes(&conn, "etablissement").contains(&"irsn_date_envoi".to_string()));

        run_migrations(&mut conn).expect("migration 5");

        let cols = colonnes(&conn, "etablissement");
        for col in ETABLISSEMENT_COLONNES_V5 {
            assert!(cols.contains(&col.to_string()), "colonne {col} ajoutée");
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
        let (denom, num): (String, Option<String>) = conn
            .query_row("SELECT denomination, numero_enregistrement FROM etablissement WHERE id = 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(denom, "Clinique v3", "données existantes conservées");
        assert_eq!(num, None, "nouvelles colonnes vides");
    }

    #[test]
    fn test_migration_5_idempotente_sur_base_neuve() {
        // Base neuve : schema.sql crée déjà les colonnes, la migration ne doit pas échouer.
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        conn.execute_batch("PRAGMA user_version = 3;").unwrap();
        run_migrations(&mut conn).expect("migration 5 sur colonnes déjà présentes");
        run_migrations(&mut conn).expect("ré-exécution");
        let n = colonnes(&conn, "etablissement")
            .iter()
            .filter(|c| c.as_str() == "irsn_date_echeance")
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn test_migration_5_passe_en_version_5_apres_la_migration_4() {
        // Base déjà en version 4 (lot A appliqué) : la migration 5 s'exécute une fois et
        // conserve les données ; les exécutions suivantes ne changent rien.
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        base_v3_sans_colonnes_lot_d(&mut conn);
        conn.execute_batch("PRAGMA user_version = 4;").unwrap();
        run_migrations(&mut conn).expect("migration 5");
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
        conn.execute(
            "UPDATE etablissement SET numero_enregistrement = 'CODEP-1', irsn_date_envoi = '2026-01-15' WHERE id = 1",
            [],
        )
        .unwrap();
        run_migrations(&mut conn).expect("ré-exécution");
        let (denom, num, envoi): (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT denomination, numero_enregistrement, irsn_date_envoi FROM etablissement WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(denom, "Clinique v3");
        assert_eq!(num.as_deref(), Some("CODEP-1"));
        assert_eq!(envoi.as_deref(), Some("2026-01-15"));
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
    }

    #[test]
    fn test_migration_7_ajoute_le_numero_de_dosimetrie_operationnelle_sans_perte() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base en version 6 sans la colonne du lot E (ni les déclencheurs du lot W2).
        retirer_declencheurs_suivi(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO etablissement (denomination) VALUES ('Etab v6');
             INSERT INTO travailleur (etablissement_id, nom, prenom, numero_porteur_dosimetrie_passive)
                 VALUES (last_insert_rowid(), 'Dupont', 'Jean', 'P-42');
             ALTER TABLE travailleur DROP COLUMN numero_dosimetrie_operationnelle;
             PRAGMA user_version = 6;",
        )
        .unwrap();
        assert!(!colonnes(&conn, "travailleur").contains(&"numero_dosimetrie_operationnelle".to_string()));

        run_migrations(&mut conn).expect("migration 7");

        assert!(colonnes(&conn, "travailleur").contains(&"numero_dosimetrie_operationnelle".to_string()));
        let (passif, op): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT numero_porteur_dosimetrie_passive, numero_dosimetrie_operationnelle FROM travailleur WHERE nom = 'Dupont'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(passif.as_deref(), Some("P-42"), "numéro passif conservé");
        assert_eq!(op, None, "nouvelle colonne vide");
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
    }

    #[test]
    fn test_migration_7_idempotente_sur_base_neuve() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        conn.execute_batch("PRAGMA user_version = 6;").unwrap();
        run_migrations(&mut conn).expect("migration 7 sur colonne déjà présente");
        run_migrations(&mut conn).expect("ré-exécution");
        let n = colonnes(&conn, "travailleur")
            .iter()
            .filter(|c| c.as_str() == "numero_dosimetrie_operationnelle")
            .count();
        assert_eq!(n, 1);
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
    }

    /// Anciennes tables des compétences (versions 7 et 8), absentes de schema.sql depuis le
    /// lot G : recréées pour simuler une base existante.
    const ANCIENNES_TABLES_COMPETENCES: &str = "
        CREATE TABLE competence_ref (
            id INTEGER PRIMARY KEY AUTOINCREMENT, libelle TEXT NOT NULL, ordre INTEGER NOT NULL UNIQUE,
            description TEXT, propre_appareil INTEGER NOT NULL DEFAULT 1, duree_validite_mois INTEGER,
            duree_alerte_mois INTEGER NOT NULL DEFAULT 3);
        CREATE TABLE appareil_competence_ref (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            appareil_id INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
            competence_ref_id INTEGER NOT NULL REFERENCES competence_ref(id) ON DELETE CASCADE,
            UNIQUE(appareil_id, competence_ref_id));
        CREATE TABLE competence_travailleur (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            travailleur_id INTEGER NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE,
            appareil_id INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
            competence_ref_id INTEGER NOT NULL REFERENCES competence_ref(id) ON DELETE CASCADE,
            date_validation TEXT, validated INTEGER NOT NULL DEFAULT 0, date_peremption TEXT,
            UNIQUE(travailleur_id, appareil_id, competence_ref_id));
        CREATE INDEX idx_ct_travailleur ON competence_travailleur(travailleur_id);
        INSERT INTO competence_ref (id, libelle, ordre, propre_appareil) VALUES (1, 'Générale', 1, 0), (2, 'Appareil', 2, 1);";

    fn compte_sql(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn test_migrations_8_et_9_suppriment_toutes_les_competences_depuis_une_base_v7() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base en version 7 : compétence 1 générale (validation générale, lien hérité vers un
        // appareil, validation par appareil), compétence 2 propre à l'appareil et validée.
        conn.execute_batch(ANCIENNES_TABLES_COMPETENCES).unwrap();
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab v7');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (900, 1, 'Dupont', 'Jean');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (900, 1, 'Arceau');
             CREATE TABLE competence_travailleur_general (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 travailleur_id INTEGER NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE,
                 competence_ref_id INTEGER NOT NULL REFERENCES competence_ref(id) ON DELETE CASCADE,
                 date_validation TEXT, date_peremption TEXT,
                 validated INTEGER NOT NULL DEFAULT 0, UNIQUE(travailleur_id, competence_ref_id));
             INSERT INTO competence_travailleur_general (travailleur_id, competence_ref_id, validated) VALUES (900, 1, 1);
             INSERT INTO appareil_competence_ref (appareil_id, competence_ref_id) VALUES (900, 1), (900, 2);
             INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated) VALUES (900, 900, 1, 1), (900, 900, 2, 1);
             PRAGMA user_version = 7;",
        )
        .unwrap();
        run_migrations(&mut conn).expect("migrations 8 et 9");
        for table in ["competence_travailleur_general", "competence_travailleur", "appareil_competence_ref", "competence_ref"] {
            assert_eq!(compte_sql(&conn, &format!("SELECT COUNT(*) FROM sqlite_master WHERE name = '{table}'")), 0, "{table}");
        }
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE name = 'idx_ct_travailleur'"), 0);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE name = 'formation_appareil'"), 1);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM travailleur WHERE id = 900"), 1, "travailleur gardé");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM appareil WHERE id = 900"), 1, "appareil gardé");
        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM pragma_table_info('etablissement') WHERE name IN ('logo', 'logo_mime')"), 2);
        // schema.sql rejoué à chaque ouverture : les anciennes tables ne reviennent pas.
        run_migrations(&mut conn).expect("ré-exécution idempotente");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%competence%'"), 0);
    }

    #[test]
    fn test_migration_9_depuis_une_base_v8_supprime_les_competences_et_garde_le_reste() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        conn.execute_batch(ANCIENNES_TABLES_COMPETENCES).unwrap();
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab v8');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (900, 1, 'Dupont', 'Jean');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (900, 1, 'Arceau');
             INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (900, 900);
             INSERT INTO competence_travailleur (travailleur_id, appareil_id, competence_ref_id, validated, date_validation) VALUES (900, 900, 2, 1, '2026-01-01');
             PRAGMA user_version = 8;",
        )
        .unwrap();
        run_migrations(&mut conn).expect("migration 9");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%competence%'"), 0);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM travailleur_appareil WHERE travailleur_id = 900"), 1, "affectation gardée");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id = 900"), 0, "aucune conversion : à former");
        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
    }

    #[test]
    fn test_migration_10_depuis_une_base_v9_ajoute_la_mise_en_service_et_elargit_les_documents() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base v9 : `document` à l'ancien CHECK, appareil sans date de mise en service.
        retirer_declencheurs_suivi(&conn).unwrap();
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab v9');
             INSERT INTO appareil (id, etablissement_id, designation, annee_mise_en_service) VALUES (900, 1, 'Arceau', 2019);
             DROP TABLE document;
             CREATE TABLE document (
                 id             INTEGER PRIMARY KEY AUTOINCREMENT,
                 entity_type    TEXT    NOT NULL CHECK(entity_type IN ('etablissement', 'travailleur', 'appareil')),
                 entity_id      INTEGER NOT NULL,
                 type_document  TEXT    NOT NULL,
                 nom_fichier    TEXT    NOT NULL,
                 chemin_relatif TEXT    NOT NULL,
                 uploaded_at    TEXT    NOT NULL DEFAULT (datetime('now'))
             );
             INSERT INTO document (id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at)
                 VALUES (7, 'etablissement', 1, 'kbis', 'k.pdf', 'documents/k.pdf', '2026-01-01 10:00:00');
             ALTER TABLE appareil DROP COLUMN date_mise_en_service;
             PRAGMA user_version = 9;",
        )
        .unwrap();
        run_migrations(&mut conn).expect("migration 10");
        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM pragma_table_info('appareil') WHERE name = 'date_mise_en_service'"), 1);
        assert_eq!(compte_sql(&conn, "SELECT annee_mise_en_service FROM appareil WHERE id = 900"), 2019, "année gardée");
        assert_eq!(
            compte_sql(&conn, "SELECT COUNT(*) FROM document WHERE id = 7 AND chemin_relatif = 'documents/k.pdf' AND uploaded_at = '2026-01-01 10:00:00'"),
            1,
            "document gardé avec son id et son horodatage"
        );
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('preventive', 1, 'rapport', 'r.pdf', 'documents/r.pdf')",
            [],
        )
        .expect("nouveau type de document accepté");
        // Idempotente : rejouée, rien ne change.
        conn.execute_batch("PRAGMA user_version = 9;").unwrap();
        run_migrations(&mut conn).expect("migration 10 rejouée");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM document"), 2);
    }

    #[test]
    fn test_migration_10_conserve_la_sequence_des_ids_de_document() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base v9 : documents 8 à 20 supprimés (séquence 20, plus grand id restant 7).
        conn.execute_batch(
            "DROP TABLE document;
             CREATE TABLE document (
                 id             INTEGER PRIMARY KEY AUTOINCREMENT,
                 entity_type    TEXT    NOT NULL CHECK(entity_type IN ('etablissement', 'travailleur', 'appareil')),
                 entity_id      INTEGER NOT NULL,
                 type_document  TEXT    NOT NULL,
                 nom_fichier    TEXT    NOT NULL,
                 chemin_relatif TEXT    NOT NULL,
                 uploaded_at    TEXT    NOT NULL DEFAULT (datetime('now'))
             );
             INSERT INTO document (id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES (20, 'etablissement', 1, 'kbis', 'k.pdf', 'documents/k.pdf');
             UPDATE document SET id = 7 WHERE id = 20;
             PRAGMA user_version = 9;",
        )
        .unwrap();
        run_migrations(&mut conn).expect("migration 10");
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES ('preventive', 1, 'rapport', 'r.pdf', 'documents/r.pdf')",
            [],
        )
        .unwrap();
        assert_eq!(conn.last_insert_rowid(), 21, "aucun id déjà attribué n'est réutilisé");
    }

    #[test]
    fn test_migrations_rejouees_depuis_v4_sans_anciennes_tables_arrivent_en_version_9() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Anciennes tables des compétences absentes : les migrations 5 à 9 passent quand même.
        conn.execute_batch("PRAGMA user_version = 4;").unwrap();
        run_migrations(&mut conn).expect("migrations 5 à 9");
        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
    }

    #[test]
    fn test_formation_appareil_unique_par_couple_et_supprimee_en_cascade() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (900, 1, 'Dupont', 'Jean');
             INSERT INTO appareil (id, etablissement_id, designation) VALUES (900, 1, 'Arceau');
             INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (900, 900, '2026-01-01');",
        )
        .unwrap();
        assert!(
            conn.execute("INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (900, 900, '2026-02-01')", [])
                .is_err(),
            "une seule date par couple"
        );
        assert!(
            conn.execute("INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (900, 900, NULL)", []).is_err(),
            "date obligatoire"
        );
        conn.execute("DELETE FROM appareil WHERE id = 900", []).unwrap();
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM formation_appareil WHERE travailleur_id = 900"), 0);
    }

    #[test]
    fn test_evaluation_cotation_controlee_et_suppression_en_cascade() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'E');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (900, 1, 'Dupont', 'Jean');
             INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille) VALUES (1, 900, '2026-12-05', 'g');",
        )
        .unwrap();
        assert!(
            conn.execute("INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (1, 'x', 's', 'l', 1, 'B')", [])
                .is_err(),
            "cotation hors A / E / N / NV refusée"
        );
        conn.execute("INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation) VALUES (1, 'x', 's', 'l', 1, 'A')", [])
            .unwrap();
        conn.execute("DELETE FROM travailleur", []).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM evaluation_item", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "évaluations supprimées avec le travailleur (ON DELETE CASCADE)");
    }

    #[test]
    fn test_ajouter_colonne_si_absente_remonte_les_erreurs() {
        let (conn, _dir) = create_test_db().expect("Failed to create test DB");
        assert!(ajouter_colonne_si_absente(&conn, "table_inexistante", "x", "TEXT").is_err());
    }

    #[test]
    fn test_migration_4_aligne_statut_et_date_des_cq() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");
        // Base v1.0.2 (user_version 3) avec des CQ hérités incohérents.
        conn.execute_batch(
            "PRAGMA user_version = 3;
             INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT OR IGNORE INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (900, 1, 'App', 0);
             INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, statut)
                 VALUES (900, 900, 'externe', '2020-01-15', '2020-01-15', 'realise');
             UPDATE controle_qualite SET statut = 'realise' WHERE controle_externe_id = 900 AND date_echeance = '2020-04-15';
             UPDATE controle_qualite SET date_realisation = '2020-07-10' WHERE controle_externe_id = 900 AND date_echeance = '2020-07-15';
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut)
                 VALUES (950, 900, 'externe', '2099-01-01', 'en_retard');",
        ).unwrap();
        let statut = |conn: &Connection, sql: &str| -> (String, Option<String>) {
            conn.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };

        run_migrations(&mut conn).expect("Failed to re-run migrations");

        assert_eq!(
            statut(&conn, "SELECT statut, date_realisation FROM controle_qualite WHERE controle_externe_id = 900 AND date_echeance = '2020-04-15'"),
            ("planifie".to_string(), None),
            "« Réalisé » sans date : re-saisissable",
        );
        assert_eq!(
            statut(&conn, "SELECT statut, date_realisation FROM controle_qualite WHERE controle_externe_id = 900 AND date_echeance = '2020-07-15'"),
            ("realise".to_string(), Some("2020-07-10".to_string())),
        );
        assert_eq!(statut(&conn, "SELECT statut, date_realisation FROM controle_qualite WHERE id = 950").0, "planifie");
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
    }

    // ── Migration 6 (lot B4) : dates héritées réécrites en ISO ──

    /// Base migrée (jeu de démonstration compris) + un travailleur 900 et ses lignes liées, un
    /// appareil 900 et ses contrôles, toutes les colonnes de date à `date` ; base remise en
    /// version 5.
    fn base_v5_avec_dates(date: &str) -> (Connection, tempfile::TempDir) {
        let (mut conn, dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");
        conn.execute_batch(
            "INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Etab');
             INSERT INTO travailleur (id, etablissement_id, nom, prenom) VALUES (900, 1, 'Martin', 'Anne');
             INSERT INTO habilitation (travailleur_id) VALUES (900);
             INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (900, 1, 'App', 0);
             INSERT INTO formation_appareil (id, travailleur_id, appareil_id, date_formation) VALUES (900, 900, 900, 'x');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (900, 900, 'annuelle_interne', 'x');
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (900, 900, 'partiel_interne', 'x', 'realise');
             INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille) VALUES (900, 900, 'x', 'manipulateur_ci_v1');
             INSERT INTO panne (id, appareil_id, type_panne, date_panne, constat) VALUES (900, 900, 'T', 'x', 'c');
             INSERT INTO maintenance_preventive (id, appareil_id, date_maintenance) VALUES (900, 900, 'x');
             INSERT INTO vt_interne_grille (verification_id, intervenant, salle, detecteur_marque, detecteur_type, detecteur_numero, detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode, dose_1m, dose_paravent, dose_poste_commande, dose_salle_reveil) VALUES (900, 'i', 's', 'm', 't', 'n', 'x', 'd', 1, 1, 'mo', 0, 0, 0, 0);
             PRAGMA user_version = 5;",
        )
        .unwrap();
        for (table, colonnes) in COLONNES_DATES {
            let (ligne, cle) = ligne_de_test(table);
            for col in *colonnes {
                conn.execute(&format!("UPDATE {table} SET {col} = ?1 WHERE {cle} = ?2"), rusqlite::params![date, ligne])
                    .unwrap();
            }
        }
        (conn, dir)
    }

    /// Ligne de `base_v5_avec_dates` dans `table` : (valeur, colonne de la clé).
    fn ligne_de_test(table: &str) -> (i64, &'static str) {
        match table {
            "etablissement" => (1, "id"),
            "habilitation" => (900, "travailleur_id"),
            "vt_interne_grille" => (900, "verification_id"),
            _ => (900, "id"),
        }
    }

    fn valeurs_colonnes_dates(conn: &Connection) -> Vec<(String, Option<String>)> {
        let mut valeurs = Vec::new();
        for (table, colonnes) in COLONNES_DATES {
            let (ligne, cle) = ligne_de_test(table);
            for col in *colonnes {
                let v: Option<String> = conn
                    .query_row(&format!("SELECT {col} FROM {table} WHERE {cle} = ?1"), [ligne], |r| r.get(0))
                    .unwrap();
                valeurs.push((format!("{table}.{col}"), v));
            }
        }
        valeurs
    }

    fn date_naissance_900(conn: &Connection) -> Option<String> {
        conn.query_row("SELECT date_naissance FROM travailleur WHERE id = 900", [], |r| r.get(0)).unwrap()
    }

    fn poser_date_naissance_900(conn: &Connection, valeur: &str) {
        conn.execute("UPDATE travailleur SET date_naissance = ?1 WHERE id = 900", [valeur]).unwrap();
    }

    #[test]
    fn migration_6_annee_en_tete_avec_barres_convertie_dans_toutes_les_colonnes() {
        let (mut conn, _dir) = base_v5_avec_dates("2016/11/02");

        run_migrations(&mut conn).expect("migration 6");

        for (colonne, valeur) in valeurs_colonnes_dates(&conn) {
            assert_eq!(valeur.as_deref(), Some("2016-11-02"), "{colonne}");
        }
    }

    #[test]
    fn migration_6_date_avec_heure_convertie() {
        let (mut conn, _dir) = base_v5_avec_dates("1976-04-12 00:00:00");

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("1976-04-12"));
    }

    #[test]
    fn migration_6_jj_mm_aaaa_convertie() {
        let (mut conn, _dir) = base_v5_avec_dates("02/11/2016");

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("2016-11-02"));
    }

    fn statut_cq(conn: &Connection, id: i64) -> (String, Option<String>) {
        conn.query_row("SELECT statut, date_realisation FROM controle_qualite WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
    }

    #[test]
    fn migration_6_cq_planifie_avec_date_heritee_passee_devient_realise() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");
        conn.execute("UPDATE controle_qualite SET statut = 'planifie', date_realisation = '15/03/2025' WHERE id = 900", [])
            .unwrap();

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(statut_cq(&conn, 900), ("realise".to_string(), Some("2025-03-15".to_string())));
    }

    #[test]
    fn migration_6_cq_en_retard_avec_echeance_heritee_future_redevient_planifie() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");
        conn.execute(
            "UPDATE controle_qualite SET statut = 'en_retard', date_realisation = NULL, date_echeance = '15/06/2099' WHERE id = 900",
            [],
        )
        .unwrap();

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(statut_cq(&conn, 900).0, "planifie");
    }

    #[test]
    fn migration_6_cq_non_converti_statut_inchange() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");
        conn.execute("UPDATE controle_qualite SET statut = 'planifie', date_realisation = '2025-03-15' WHERE id = 900", [])
            .unwrap();

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(statut_cq(&conn, 900).0, "planifie");
    }

    #[test]
    fn migration_6_passe_en_version_6() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");

        run_migrations(&mut conn).expect("migration 6");

        // Puis migration 7 (lot E) dans la même exécution.
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION_ATTENDUE);
    }

    #[test]
    fn migration_6_valeurs_iso_inchangees() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");

        run_migrations(&mut conn).expect("migration 6");

        for (colonne, valeur) in valeurs_colonnes_dates(&conn) {
            assert_eq!(valeur.as_deref(), Some("2016-11-02"), "{colonne}");
        }
    }

    // ── Lot B, revue données 1 : internes d'un externe converti ──

    /// Externe 901 (échéance `echeance_externe`) et son interne 950 (échéance ISO).
    fn externe_et_interne(conn: &Connection, echeance_externe: &str) {
        conn.execute_batch(
            "INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (901, 900, 'externe', '2025-03-15', 'planifie');
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (950, 900, 'partiel_interne', '2025-06-15', 901, 'realise');",
        )
        .unwrap();
        conn.execute("UPDATE controle_qualite SET date_echeance = ?1 WHERE id = 901", [echeance_externe]).unwrap();
    }

    #[test]
    fn convertir_dates_heritees_au_interne_d_un_externe_converti_dans_la_portee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        externe_et_interne(&conn, "15/03/2025");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert!(bilan.cq_convertis.contains(&901));
        assert!(bilan.cq_convertis.contains(&950));
    }

    #[test]
    fn convertir_dates_heritees_au_interne_d_un_externe_non_converti_hors_portee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        externe_et_interne(&conn, "2025-03-15");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert!(!bilan.cq_convertis.contains(&950));
    }

    // ── Lot B, revue données 2 : revalidation limitée, externe de référence, portée ──

    /// Appareil 900 : externe 901 à l'échéance `echeance_901` (ancien format possible) et
    /// externe 902 (2025-06-01) avec l'interne 960 « Réalisé » sans date à son jalon +3 mois ;
    /// génération automatique des internes suspendue.
    fn deux_externes_et_interne_960(conn: &Connection, echeance_901: &str) {
        conn.execute_batch(
            "INSERT INTO cq_generation_suspendue (id) VALUES (1);
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (901, 900, 'externe', '2025-03-15', 'planifie');
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (902, 900, 'externe', '2025-06-01', 'planifie');
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (960, 900, 'partiel_interne', '2025-09-01', 902, 'realise');
             DELETE FROM cq_generation_suspendue;",
        )
        .unwrap();
        conn.execute("UPDATE controle_qualite SET date_echeance = ?1 WHERE id = 901", [echeance_901]).unwrap();
    }

    #[test]
    fn convertir_dates_heritees_au_interne_d_un_autre_externe_du_meme_appareil_dans_la_portee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        deux_externes_et_interne_960(&conn, "2025/03/15");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert!(bilan.cq_convertis.contains(&901));
        assert!(bilan.cq_convertis.contains(&960));
    }

    #[test]
    fn convertir_dates_heritees_au_interne_d_un_autre_appareil_hors_portee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        conn.execute_batch(
            "INSERT INTO appareil (id, etablissement_id, designation, utilisation_partagee) VALUES (901, 1, 'Autre', 0);
             INSERT INTO cq_generation_suspendue (id) VALUES (1);
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, statut) VALUES (911, 901, 'externe', '2025-06-01', 'planifie');
             INSERT INTO controle_qualite (id, appareil_id, type, date_echeance, controle_externe_id, statut)
                 VALUES (961, 901, 'partiel_interne', '2025-09-01', 911, 'realise');
             DELETE FROM cq_generation_suspendue;",
        )
        .unwrap();
        externe_et_interne(&conn, "15/03/2025");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert!(!bilan.cq_convertis.contains(&961));
    }

    #[test]
    fn migration_6_interne_du_nouvel_externe_de_reference_repasse_planifie() {
        // Avant : « 2025/03/15 » se rangeait après « 2025-06-01 », 901 était la référence et la
        // migration 4 laissait 960 (ancien cycle). Converti, 902 devient la référence.
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");
        deux_externes_et_interne_960(&conn, "2025/03/15");

        run_migrations(&mut conn).expect("migration 6");

        let (statut, date): (String, Option<String>) = conn
            .query_row("SELECT statut, date_realisation FROM controle_qualite WHERE id = 960", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((statut.as_str(), date), ("planifie", None));
    }

    #[test]
    fn migration_6_date_avec_fuseau_garde_la_date_ecrite() {
        let (mut conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "1976-04-11T23:00:00.000Z");

        run_migrations(&mut conn).expect("migration 6");

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("1976-04-11"));
    }

    #[test]
    fn convertir_dates_heritees_null_inchangee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        conn.execute("UPDATE travailleur SET date_naissance = NULL WHERE id = 900", []).unwrap();

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn), None);
        assert_eq!(bilan, BilanDates::default());
    }

    #[test]
    fn convertir_dates_heritees_chaine_blanche_inchangee_non_comptee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "  ");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("  "));
        assert_eq!(bilan, BilanDates::default());
    }

    #[test]
    fn convertir_dates_heritees_valeur_illisible_inchangee_et_comptee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "12/04/76");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("12/04/76"));
        assert_eq!(bilan.laissees, vec![("travailleur.date_naissance".to_string(), 1)]);
    }

    #[test]
    fn convertir_dates_heritees_jour_impossible_inchange() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "31/02/2016");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("31/02/2016"));
        assert_eq!(bilan.converties, 0);
    }

    #[test]
    fn convertir_dates_heritees_forme_iso_impossible_inchangee_non_comptee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "2026-02-30");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("2026-02-30"));
        assert_eq!(bilan, BilanDates::default());
    }

    #[test]
    fn convertir_dates_heritees_annee_hors_bornes_inchangee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        poser_date_naissance_900(&conn, "1850/01/01");

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(date_naissance_900(&conn).as_deref(), Some("1850/01/01"));
        assert_eq!(bilan.laissees, vec![("travailleur.date_naissance".to_string(), 1)]);
    }

    #[test]
    fn convertir_dates_heritees_valeur_non_textuelle_inchangee() {
        let (conn, _dir) = base_v5_avec_dates("2016-11-02");
        // Colonne TEXT : seul un BLOB y garde un autre type que texte.
        conn.execute("UPDATE travailleur SET date_naissance = CAST('2016/11/02' AS BLOB) WHERE id = 900", []).unwrap();

        convertir_dates_heritees(&conn).unwrap();

        let type_: String =
            conn.query_row("SELECT typeof(date_naissance) FROM travailleur WHERE id = 900", [], |r| r.get(0)).unwrap();
        assert_eq!(type_, "blob");
    }

    #[test]
    fn convertir_dates_heritees_reexecution_ne_change_rien() {
        let (conn, _dir) = base_v5_avec_dates("2016/11/02");
        convertir_dates_heritees(&conn).unwrap();

        let bilan = convertir_dates_heritees(&conn).unwrap();

        assert_eq!(bilan, BilanDates::default());
        assert_eq!(date_naissance_900(&conn).as_deref(), Some("2016-11-02"));
    }

    #[test]
    fn convertir_dates_heritees_conserve_updated_at() {
        let (conn, _dir) = base_v5_avec_dates("2016/11/02");
        conn.execute_batch(
            "DROP TRIGGER trg_travailleur_updated;
             UPDATE travailleur SET updated_at = '2020-01-01 10:00:00' WHERE id = 900;
             CREATE TRIGGER trg_travailleur_updated AFTER UPDATE ON travailleur
             BEGIN UPDATE travailleur SET updated_at = datetime('now') WHERE id = NEW.id; END;",
        )
        .unwrap();

        convertir_dates_heritees(&conn).unwrap();

        let maj: String = conn.query_row("SELECT updated_at FROM travailleur WHERE id = 900", [], |r| r.get(0)).unwrap();
        assert_eq!(maj, "2020-01-01 10:00:00");
    }

    fn triggers_updated_at(conn: &Connection) -> Vec<String> {
        conn.prepare("SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'trg_%_updated' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn convertir_dates_heritees_recree_les_triggers_updated_at() {
        let (conn, _dir) = base_v5_avec_dates("2016/11/02");
        let avant = triggers_updated_at(&conn);

        convertir_dates_heritees(&conn).unwrap();

        assert_eq!(triggers_updated_at(&conn), avant);
    }

    #[test]
    fn colonnes_dates_couvre_toutes_les_colonnes_de_date_du_schema() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("Failed to run migrations");
        let mut schema: Vec<String> = conn
            .prepare(
                "SELECT m.name || '.' || c.name FROM sqlite_master m, pragma_table_info(m.name) c \
                 WHERE m.type = 'table' AND c.type = 'TEXT' AND (c.name LIKE '%date%' OR c.name LIKE '%echeance%') \
                 AND c.name NOT LIKE '%!_at' ESCAPE '!'",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        schema.sort();
        let mut declarees: Vec<String> =
            COLONNES_DATES.iter().flat_map(|(t, cols)| cols.iter().map(move |c| format!("{t}.{c}"))).collect();
        declarees.sort();

        assert_eq!(declarees, schema);
    }

    #[test]
    fn test_set_aside_unreadable_db_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"donnees chiffrees").unwrap();
        std::fs::write(dir.path().join("pcr.db-wal"), b"wal").unwrap();

        let kept = set_aside_unreadable_db(dir.path()).unwrap();

        assert!(!dir.path().join("pcr.db").exists(), "pcr.db doit être libéré");
        assert_eq!(std::fs::read(&kept).unwrap(), b"donnees chiffrees");
        let name = kept.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("pcr.db.illisible-"), "{name}");
        assert!(dir.path().join(format!("{name}-wal")).exists());
    }

    #[test]
    fn set_aside_unreadable_db_echec_message_sans_dossier() {
        let dir = tempfile::tempdir().unwrap();

        let message = format!("{:#}", set_aside_unreadable_db(dir.path()).unwrap_err());

        let dossier = dir.path().to_string_lossy().into_owned();
        assert!(message.contains("pcr.db.illisible-"), "{message}");
        assert!(!message.contains(&dossier), "chemin complet dans le message : {message}");
    }

    #[test]
    fn test_set_aside_unreadable_db_fails_without_db() {
        let dir = tempfile::tempdir().unwrap();
        assert!(set_aside_unreadable_db(dir.path()).is_err());
    }

    #[test]
    fn test_dbstate_get_returns_err_when_none() {
        let state = DbState { conn: Mutex::new(None) };
        assert!(state.get().is_err());
    }

    /// Compatibilité ascendante des bases clients : `tests/fixtures/pcr_v1_sqlcipher4.db` a été
    /// créée par la version 1.0.0 (rusqlite 0.31, SQLCipher 4.5.3) avec le schéma, les migrations
    /// et le jeu de démonstration, clé `fixture-key`. Toute montée de rusqlite / SQLCipher doit
    /// continuer à l'ouvrir et à la migrer sans perte.
    #[test]
    fn test_opens_database_created_by_v1_sqlcipher_4_5() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pcr.db");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pcr_v1_sqlcipher4.db"),
            &path,
        )
        .unwrap();

        // Mauvaise clé : la base reste illisible (le chiffrement est bien actif).
        let wrong = Connection::open(&path).unwrap();
        wrong.execute_batch("PRAGMA key = 'mauvaise-cle';").unwrap();
        assert!(wrong.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_err());
        drop(wrong);

        let mut conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA key = 'fixture-key';").unwrap();
        let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(integrity, "ok");
        let cipher_integrity: Vec<String> = conn
            .prepare("PRAGMA cipher_integrity_check")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(cipher_integrity.is_empty(), "cipher_integrity_check : {cipher_integrity:?}");

        // Les migrations de la version courante s'appliquent sur la base existante sans perte.
        run_migrations(&mut conn).expect("migrations sur base v1");
        let expected = [
            ("etablissement", 1),
            ("travailleur", 4),
            ("habilitation", 4),
            ("appareil", 2),
            ("verification_technique", 4),
            ("controle_qualite", 4),
        ];
        for (table, n) in expected {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, n, "nombre de lignes dans {table}");
        }
        // Migration 9 (lot G) : anciennes compétences supprimées sans conversion, aucune
        // formation créée à leur place.
        for ancienne in ["competence_travailleur", "appareil_competence_ref", "competence_ref"] {
            let existe: bool = conn
                .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [ancienne], |r| r.get(0))
                .unwrap();
            assert!(!existe, "table {ancienne} supprimée par la migration 9");
        }
        let formations: i64 = conn.query_row("SELECT COUNT(*) FROM formation_appareil", [], |r| r.get(0)).unwrap();
        assert_eq!(formations, 0, "aucune formation déduite des anciennes compétences");
        let fk: Vec<String> = conn
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(fk.is_empty(), "violations de clés étrangères : {fk:?}");
    }

    /// Seed de démonstration (lot G) : affectations, formations et le cas « À former »
    /// (travailleur 4, appareil 1) bien insérés.
    #[test]
    fn seed_demo_affectations_formations_et_un_a_former() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn).unwrap();
        let compter = |table: &str| -> i64 { conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap() };
        assert_eq!(compter("travailleur_appareil"), 4);
        assert_eq!(compter("formation_appareil"), 3);
        let a_former = crate::commands::formation::a_former(&conn, None).unwrap();
        assert_eq!(
            a_former,
            vec![crate::commands::formation::AFormer { travailleur_id: 4, appareil_id: 1 }],
            "seul le travailleur 4 est à former à l'appareil 1"
        );
    }

    /// Seed de démonstration (lot H) : date de mise en service, grille avec un item « À réaliser »,
    /// une panne et une maintenance préventive.
    #[test]
    fn seed_demo_lot_h_grille_panne_preventive() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn).unwrap();
        let compter = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(compter("SELECT COUNT(*) FROM appareil WHERE date_mise_en_service IS NULL"), 0);
        assert_eq!(compter("SELECT COUNT(*) FROM vt_interne_grille"), 1);
        assert_eq!(compter("SELECT COUNT(*) FROM vt_interne_item WHERE verification_id = 1"), 8);
        assert_eq!(compter("SELECT COUNT(*) FROM vt_interne_item WHERE cotation = 'AR'"), 1);
        assert_eq!(compter("SELECT COUNT(*) FROM panne"), 1);
        assert_eq!(compter("SELECT COUNT(*) FROM maintenance_preventive"), 1);
    }

    // ── Lot B, revue sécurité 1 : revalidation sans validation, point de sauvegarde ──

    #[test]
    fn convertir_dates_heritees_au_erreur_hors_transaction_annulee_et_triggers_restaures() {
        let (conn, _dir) = base_v5_avec_dates("2016/11/02");
        conn.execute_batch("ALTER TABLE formation_appareil RENAME TO formation_appareil_x;").unwrap();
        assert!(conn.is_autocommit());

        let resultat = convertir_dates_heritees(&conn);

        assert!(resultat.is_err());
        assert!(conn.is_autocommit());
        let triggers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name IN ('trg_etablissement_updated', 'trg_travailleur_updated', 'trg_habilitation_updated')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(triggers, 3);
        let naissance: String =
            conn.query_row("SELECT date_naissance FROM travailleur WHERE id = 900", [], |r| r.get(0)).unwrap();
        assert_eq!(naissance, "2016/11/02");
    }

    #[test]
    fn convertir_dates_heritees_au_succes_hors_transaction_point_de_sauvegarde_libere() {
        let (conn, _dir) = base_v5_avec_dates("2016/11/02");
        assert!(conn.is_autocommit());

        convertir_dates_heritees(&conn).unwrap();

        assert!(conn.is_autocommit());
        let naissance: String =
            conn.query_row("SELECT date_naissance FROM travailleur WHERE id = 900", [], |r| r.get(0)).unwrap();
        assert_eq!(naissance, "2016-11-02");
    }

    #[test]
    fn test_migration_12_depuis_une_base_v11_cree_le_suivi_sans_toucher_aux_donnees() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base v11 : pas encore de suivi des sauvegardes (ni ses déclencheurs).
        retirer_declencheurs_suivi(&conn).unwrap();
        conn.execute_batch(
            "DROP TABLE sauvegarde_suivi;
             INSERT INTO journal_acces (operation, entite) VALUES ('CREATION', 'travailleur');
             PRAGMA user_version = 11;",
        )
        .unwrap();
        let journal_avant = compte_sql(&conn, "SELECT COUNT(*) FROM journal_acces");

        run_migrations(&mut conn).expect("migration 12");

        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM journal_acces"), journal_avant);
        assert_eq!(compte_sql(&conn, "SELECT modifications FROM sauvegarde_suivi WHERE id = 1"), 0);
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sauvegarde_suivi WHERE derniere_sauvegarde IS NULL"), 1);
    }

    #[test]
    fn test_declencheurs_suivi_retires_pendant_les_migrations_puis_recrees() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        retirer_declencheurs_suivi(&conn).unwrap();
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'trg_suivi_%'"), 0);
        // Sans eux, une colonne peut être retirée (migration future).
        conn.execute_batch("ALTER TABLE travailleur DROP COLUMN numero_dosimetrie_operationnelle;").unwrap();
        conn.execute_batch("ALTER TABLE travailleur ADD COLUMN numero_dosimetrie_operationnelle TEXT;").unwrap();
        run_migrations(&mut conn).expect("deuxième exécution");
        assert_eq!(
            compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'trg_suivi_%'"),
            (TABLES_SUIVIES.len() * 3) as i64
        );
    }

    /// Tables techniques, jamais comptées par le rappel de sauvegarde.
    const TABLES_NON_SUIVIES: &[&str] =
        &["journal_acces", "sauvegarde_suivi", "registre_traitement", "cq_generation_suspendue", "sqlite_sequence"];

    #[test]
    fn test_toute_table_est_suivie_ou_technique() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap();
        let tables: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        for t in &tables {
            let suivie = TABLES_SUIVIES.contains(&t.as_str());
            let technique = TABLES_NON_SUIVIES.contains(&t.as_str());
            assert!(suivie != technique, "table {t} : à classer dans TABLES_SUIVIES ou TABLES_NON_SUIVIES (une seule)");
        }
        for t in TABLES_SUIVIES {
            assert!(tables.iter().any(|x| x == t), "table suivie absente : {t}");
        }
    }

    #[test]
    fn test_table_suivie_absente_refusee() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        retirer_declencheurs_suivi(&conn).unwrap();
        conn.execute_batch("ALTER TABLE panne RENAME TO panne_renommee;").unwrap();
        let e = creer_declencheurs_suivi(&mut conn).unwrap_err();
        assert!(e.to_string().contains("panne"), "{e}");
    }

    #[test]
    fn test_ecritures_automatiques_du_demarrage_non_comptees() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        assert!(compte_sql(&conn, "SELECT COUNT(*) FROM etablissement_delai_alerte") > 0);
        assert_eq!(compte_sql(&conn, "SELECT modifications FROM sauvegarde_suivi WHERE id = 1"), 0);
        run_migrations(&mut conn).expect("deuxième ouverture");
        assert_eq!(compte_sql(&conn, "SELECT modifications FROM sauvegarde_suivi WHERE id = 1"), 0);
    }

    #[test]
    fn test_declencheurs_recrees_apres_une_migration_en_echec() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        // Une vue au nom d'une table du schéma fait échouer SCHEMA (CREATE TABLE IF NOT EXISTS
        // ne la remplace pas, mais CREATE INDEX sur une vue échoue).
        conn.execute_batch("PRAGMA user_version = 11; DROP TABLE cq_generation_suspendue; CREATE VIEW cq_generation_suspendue AS SELECT 1 AS x;").unwrap();
        assert!(run_migrations(&mut conn).is_err());
        assert_eq!(
            compte_sql(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'trg_suivi_%'"),
            (TABLES_SUIVIES.len() * 3) as i64
        );
    }

    #[test]
    fn test_compter_une_ecriture_borne_a_un() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("migrations");
        let avant = compteur_suivi(&conn).unwrap();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'A', 'B')", []).unwrap();
        conn.execute("INSERT INTO travailleur (etablissement_id, nom, prenom) VALUES (1, 'C', 'D')", []).unwrap();
        compter_une_ecriture(&conn, avant).unwrap();
        assert_eq!(compteur_suivi(&conn).unwrap(), avant + 1);
        // Rien écrit : rien compté.
        let avant = compteur_suivi(&conn).unwrap();
        compter_une_ecriture(&conn, avant).unwrap();
        assert_eq!(compteur_suivi(&conn).unwrap(), avant);
    }

    #[test]
    fn test_migration_12_idempotente_et_compte_les_seules_ecritures() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        run_migrations(&mut conn).expect("deuxième exécution");
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM sauvegarde_suivi"), 1);
        let avant = compte_sql(&conn, "SELECT modifications FROM sauvegarde_suivi WHERE id = 1");
        // Le journal d'accès ne compte pas ; chaque ligne écrite dans une table de données compte.
        conn.execute_batch(
            "INSERT INTO journal_acces (operation, entite) VALUES ('LECTURE', 'travailleur');
             INSERT INTO journal_acces (operation, entite) VALUES ('CREATION', 'travailleur');
             INSERT INTO etablissement (denomination) VALUES ('Suivi');
             UPDATE etablissement SET denomination = 'Suivi 2' WHERE denomination = 'Suivi';
             DELETE FROM etablissement WHERE denomination = 'Suivi 2';",
        )
        .unwrap();
        assert_eq!(compte_sql(&conn, "SELECT modifications FROM sauvegarde_suivi WHERE id = 1"), avant + 3);
    }

    #[test]
    fn test_migration_11_recopie_les_delais_pour_chaque_etablissement_sans_perte() {
        let (mut conn, _dir) = create_test_db().expect("Failed to create test DB");
        run_migrations(&mut conn).expect("première exécution");
        // Base v10 : un seul jeu de délais (réglés par l'utilisateur), pas de table par établissement.
        conn.execute_batch(
            "DROP TABLE etablissement_delai_alerte;
             INSERT OR IGNORE INTO etablissement (id, denomination) VALUES (1, 'Clinique');
             INSERT INTO etablissement (id, denomination) VALUES (2, 'Cabinet');
             UPDATE habilitation_config SET delai_alerte_mois = 6 WHERE item_type = 'visite_medicale';
             UPDATE habilitation_config SET delai_alerte_mois = 3 WHERE item_type = 'controle_qualite';
             PRAGMA user_version = 10;",
        )
        .unwrap();
        run_migrations(&mut conn).expect("migration 11");
        assert_eq!(compte_sql(&conn, "PRAGMA user_version"), VERSION_ATTENDUE);
        for etab in [1, 2] {
            let delai = |item: &str| -> i64 {
                conn.query_row(
                    "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = ?1 AND item_type = ?2",
                    rusqlite::params![etab, item],
                    |r| r.get(0),
                )
                .unwrap()
            };
            assert_eq!((delai("visite_medicale"), delai("controle_qualite"), delai("vt_externe")), (6, 3, 3), "établissement {etab}");
        }
        // Un délai réglé ensuite n'est jamais remplacé par le modèle au lancement suivant.
        conn.execute("UPDATE etablissement_delai_alerte SET delai_alerte_mois = 9 WHERE etablissement_id = 2 AND item_type = 'visite_medicale'", []).unwrap();
        run_migrations(&mut conn).expect("relance");
        assert_eq!(
            compte_sql(&conn, "SELECT delai_alerte_mois FROM etablissement_delai_alerte WHERE etablissement_id = 2 AND item_type = 'visite_medicale'"),
            9
        );
        assert_eq!(compte_sql(&conn, "SELECT COUNT(*) FROM etablissement_delai_alerte"), 16);
    }

    #[test]
    fn suivi_present_seulement_si_la_table_existe() {
        let vide = Connection::open_in_memory().unwrap();
        assert!(!suivi_present(&vide), "migration échouée avant la table : pas de déclencheurs");
        let mut c = Connection::open_in_memory().unwrap();
        run_migrations(&mut c).unwrap();
        assert!(suivi_present(&c));
    }

    // ── Dossier copié depuis l'ancienne version macOS (revue W7) ──

    #[test]
    fn refuser_dossier_mac_dossier_sans_fichier_mac_accepte() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(refuser_dossier_mac(dir.path()), Ok(()));
    }

    #[test]
    fn refuser_dossier_mac_fichier_mac_present_refuse_sans_toucher_a_la_base() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mac_wrapped_db_key.bin"), [4u8; 97]).unwrap();
        std::fs::write(dir.path().join("pcr.db"), b"base du Mac").unwrap();

        assert_eq!(refuser_dossier_mac(dir.path()), Err(MESSAGE_DOSSIER_MAC));
        assert_eq!(std::fs::read(dir.path().join("pcr.db")).unwrap(), b"base du Mac");
        let noms: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!noms.iter().any(|n| n.starts_with("pcr.db.illisible-")), "{noms:?}");
    }

    #[test]
    fn refuser_dossier_mac_fichier_mac_est_un_dossier_refuse() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("mac_wrapped_db_key.bin")).unwrap();

        assert_eq!(refuser_dossier_mac(dir.path()), Err(MESSAGE_DOSSIER_MAC));
    }

    #[test]
    fn message_dossier_mac_oriente_vers_une_sauvegarde_chiffree() {
        assert!(MESSAGE_DOSSIER_MAC.contains("Rien n'a été modifié"));
        assert!(MESSAGE_DOSSIER_MAC.contains(".pcrexp"));
        assert!(MESSAGE_DOSSIER_MAC.contains("Réinitialiser l'application"));
        assert!(MESSAGE_DOSSIER_MAC.contains("efface définitivement"));
        assert!(MESSAGE_DOSSIER_MAC.contains("Sans le Mac ni sauvegarde"));
        assert!(MESSAGE_DOSSIER_MAC.contains('\n'), "étapes sur des lignes séparées");
    }

    /// Garde de source : le refus passe avant toute lecture des secrets et avant la mise de côté
    /// d'une base illisible (jamais une base vide à la place de celle du Mac).
    #[test]
    fn open_and_migrate_refuse_le_dossier_mac_avant_les_secrets_et_la_mise_de_cote() {
        let source = include_str!("db.rs");
        let debut = source.find("pub fn open_and_migrate(").unwrap();
        let corps = &source[debut..];
        let corps = &corps[..corps.find("\n}\n").unwrap()];

        let refus = corps.find("refuser_dossier_mac(").expect("refus du dossier Mac");
        assert!(refus < corps.find("open_db_keyring(").unwrap());
        assert!(refus < corps.find("set_aside_unreadable_db(").unwrap());
    }

    #[test]
    fn nom_journalisable_chemin_complet_nom_seul() {
        let chemin = std::path::Path::new("C:/Users/prenom.nom/AppData/Local/PCRManager/pcr.db.illisible-20261216-010203");

        assert_eq!(nom_journalisable(chemin), "pcr.db.illisible-20261216-010203");
    }
}
