use crate::db::DbState;
use crate::models::Document;
use crate::auth_totp;
use std::path::{PathBuf, Path};
use uuid::Uuid;
use chrono;
use tauri::Manager;

/// Chemin absolu d'un document à partir de son chemin relatif enregistré : exactement
/// `documents/<nom de fichier>` (jamais de sous-dossier, de `..`, de chemin absolu), et jamais
/// un lien symbolique (un lien planté dans `documents/` n'est ni lu, ni copié, ni ouvert).
pub(crate) fn resolve_safe_document_path(base: &Path, chemin_relatif: &str) -> Result<PathBuf, String> {
    const INVALIDE: &str = "Chemin de document invalide";
    if chemin_relatif.is_empty() || chemin_relatif.contains('\0') || chemin_relatif.contains('\\') {
        return Err(INVALIDE.to_string());
    }
    let path = Path::new(chemin_relatif);
    let composants: Vec<std::path::Component> = path.components().collect();
    let nom_valide = |c: &std::path::Component| matches!(c, std::path::Component::Normal(n) if !n.to_string_lossy().starts_with('.'));
    let fichier = match composants.as_slice() {
        [std::path::Component::Normal(dossier), fichier] if dossier.to_string_lossy() == "documents" && nom_valide(fichier) => {
            fichier.as_os_str()
        }
        _ => return Err(INVALIDE.to_string()),
    };
    if dossier_documents_lien(base) {
        return Err(INVALIDE.to_string());
    }
    // Reconstruit composant par composant : séparateurs natifs (`\\` sous Windows), jamais le
    // `/` enregistré, que l'explorateur Windows pourrait mal interpréter.
    let abs = base.join("documents").join(fichier);
    if std::fs::symlink_metadata(&abs).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(INVALIDE.to_string());
    }
    Ok(abs)
}

/// Vrai si `documents/` est un lien symbolique : jamais suivi (aucun fichier lu, écrit, ouvert
/// ni supprimé hors du dossier de l'application).
fn dossier_documents_lien(base: &Path) -> bool {
    std::fs::symlink_metadata(base.join("documents")).is_ok_and(|m| m.file_type().is_symlink())
}

/// Taille maximale d'un document ajouté (50 Mo).
const TAILLE_MAX_DOCUMENT: u64 = 50 * 1024 * 1024;

fn validate_source_path(p: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(p);
    let canonical = std::fs::canonicalize(&path)
        .map_err(|e| { eprintln!("[ERR] canonicalize: {}", e); "Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.".to_string() })?;
    if canonical.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::path::Prefix;
        if let Some(std::path::Component::Prefix(p)) = canonical.components().next()
            && matches!(p.kind(), Prefix::UNC(_, _) | Prefix::DeviceNS(_)) {
                return Err("Chemin réseau non autorisé".to_string());
            }
    }
    // Fichier ordinaire seulement (jamais un tube nommé ou un périphérique : la copie
    // bloquerait toutes les commandes).
    if !std::fs::metadata(&canonical).is_ok_and(|m| m.is_file()) {
        return Err("Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.".to_string());
    }
    if std::fs::metadata(&canonical).map(|m| m.len()).unwrap_or(0) > TAILLE_MAX_DOCUMENT {
        return Err("Le fichier dépasse la taille maximale de 50 Mo. Réduisez-le (ex. PDF compressé ou scan en plus basse résolution) avant de l'ajouter.".to_string());
    }
    let ext_low = canonical.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !crate::validators::EXTENSIONS_DOCUMENT.contains(&ext_low.as_str()) {
        return Err("Type de fichier non accepté : choisissez un PDF, une image (JPG, PNG) ou un document Word (DOC, DOCX).".to_string());
    }
    if !canonical.exists() {
        return Err("Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.".to_string());
    }
    Ok(canonical)
}

fn delete_document_record(tx: &rusqlite::Transaction, id: i64) -> Result<String, String> {
    let chemin_relatif: String = tx
        .query_row("SELECT chemin_relatif FROM document WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .map_err(|e| { eprintln!("[ERR] {}", e); "Une erreur est survenue".to_string() })?;
    tx.execute("DELETE FROM document WHERE id = ?1", [id])
        .map_err(|e| { eprintln!("[ERR] {}", e); "Une erreur est survenue".to_string() })?;
    crate::db::journaliser(tx, "SUPPRESSION", "document", Some(id), false)
        .map_err(|e| { eprintln!("[ERR] {}", e); "Une erreur est survenue".to_string() })?;
    Ok(chemin_relatif)
}

/// Document à enregistrer (fichier déjà copié dans `documents/`).
struct NouveauDocument<'a> {
    entity_type: &'a str,
    entity_id: i64,
    type_document: &'a str,
    nom_fichier: &'a str,
    chemin_relatif: &'a str,
}

const ERR_REMPLACEMENT: &str =
    "Le document à remplacer est introuvable : il a peut-être déjà été retiré. Rechargez la page puis réessayez.";

/// Vérifie la cible puis insère le document ; avec `remplace`, retire l'ancien dans la même
/// transaction, uniquement s'il appartient à la même entité et au même type. Renvoie le
/// document créé et le chemin relatif de l'ancien fichier, à supprimer après validation.
fn enregistrer_document(
    conn: &mut rusqlite::Connection,
    doc: &NouveauDocument,
    remplace: Option<i64>,
) -> Result<(Document, Option<String>), String> {
    let erreur = |e: rusqlite::Error| {
        eprintln!("[ERR] document: {}", e);
        "Impossible d'enregistrer le document".to_string()
    };
    let tx = conn.transaction().map_err(erreur)?;
    crate::validators::valider_cible_document(&tx, doc.entity_type, doc.entity_id, doc.type_document)?;

    let ancien_chemin = match remplace {
        Some(old_id) => Some(
            tx.query_row(
                "SELECT chemin_relatif FROM document                  WHERE id = ?1 AND entity_type = ?2 AND entity_id = ?3 AND type_document = ?4",
                rusqlite::params![old_id, doc.entity_type, doc.entity_id, doc.type_document],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| ERR_REMPLACEMENT.to_string())?,
        ),
        None => None,
    };

    tx.execute(
        "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![doc.entity_type, doc.entity_id, doc.type_document, doc.nom_fichier, doc.chemin_relatif],
    )
    .map_err(crate::validators::db_err(
        "Impossible d'enregistrer le document",
        "ce document est déjà enregistré.",
        "l'élément auquel rattacher le document n'existe plus. Rechargez la page.",
    ))?;
    let id = tx.last_insert_rowid();
    crate::db::journaliser(&tx, "CREATION", "document", Some(id), false).map_err(erreur)?;

    if let Some(old_id) = remplace {
        let n = tx
            .execute(
                "DELETE FROM document WHERE id = ?1 AND entity_type = ?2 AND entity_id = ?3 AND type_document = ?4",
                rusqlite::params![old_id, doc.entity_type, doc.entity_id, doc.type_document],
            )
            .map_err(erreur)?;
        if n != 1 {
            return Err(ERR_REMPLACEMENT.to_string());
        }
        crate::db::journaliser(&tx, "SUPPRESSION", "document", Some(old_id), false).map_err(erreur)?;
    }

    let uploaded_at = horodatage_document(&tx, id);
    if let Some(ancien) = &ancien_chemin {
        noter_suppressions(&tx, std::slice::from_ref(ancien));
    }
    tx.commit().map_err(erreur)?;
    Ok((
        Document {
            id,
            entity_type: doc.entity_type.to_string(),
            entity_id: doc.entity_id,
            type_document: doc.type_document.to_string(),
            nom_fichier: doc.nom_fichier.to_string(),
            chemin_relatif: doc.chemin_relatif.to_string(),
            uploaded_at,
        },
        ancien_chemin,
    ))
}

/// Premiers octets d'un fichier (signature du format), vide si illisible.
fn debut_fichier(chemin: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut debut = Vec::with_capacity(8);
    if let Ok(f) = std::fs::File::open(chemin) {
        let _ = f.take(8).read_to_end(&mut debut);
    }
    debut
}

/// Copie le fichier source (déjà validé) dans `documents/` sous un nom aléatoire, enregistre
/// le document et, en cas de remplacement, supprime l'ancien fichier (chemin vérifié).
/// En cas d'échec, la copie est supprimée : aucun fichier orphelin.
fn importer_fichier_document(
    app_data_dir: &Path,
    conn: &mut rusqlite::Connection,
    source: &Path,
    cible: (&str, i64, &str),
    nom_fichier: &str,
    remplace: Option<i64>,
) -> Result<Document, String> {
    let (entity_type, entity_id, type_document) = cible;
    // Cible vérifiée avant toute copie (le contrôle est refait dans la transaction).
    crate::validators::valider_cible_document(conn, entity_type, entity_id, type_document)?;
    let docs_dir = app_data_dir.join("documents");
    std::fs::create_dir_all(&docs_dir).map_err(|e| { eprintln!("[ERR] dossier documents: {}", e); "Impossible de créer le dossier des documents de l'application. Vérifiez l'espace disque disponible.".to_string() })?;
    let ext = source.extension().and_then(|s| s.to_str()).unwrap_or("bin").to_lowercase();
    let uuid_name = format!("{}.{}", Uuid::new_v4(), ext);
    let dest_path = docs_dir.join(&uuid_name);
    let chemin_relatif = format!("documents/{}", uuid_name);
    let ecritures = EcrituresEnCours::commencer(app_data_dir, std::slice::from_ref(&chemin_relatif)).map_err(|e| { eprintln!("[ERR] marqueur documents: {}", e); "Impossible de copier le fichier dans l'application. Vérifiez qu'il reste de l'espace disque.".to_string() })?;
    let resultat = copier_et_enregistrer(app_data_dir, conn, source, &dest_path, &chemin_relatif, (entity_type, entity_id, type_document), nom_fichier, remplace, &ext);
    ecritures.terminer();
    resultat
}

/// Suite de `importer_fichier_document` (copie, contrôle du contenu, enregistrement) ; en cas
/// d'échec, la copie est supprimée.
#[allow(clippy::too_many_arguments)]
fn copier_et_enregistrer(
    app_data_dir: &Path,
    conn: &mut rusqlite::Connection,
    source: &Path,
    dest_path: &Path,
    chemin_relatif: &str,
    cible: (&str, i64, &str),
    nom_fichier: &str,
    remplace: Option<i64>,
    ext: &str,
) -> Result<Document, String> {
    let (entity_type, entity_id, type_document) = cible;
    if let Err(e) = copier_document_prive(source, dest_path) {
        eprintln!("[ERR] copie document: {:?}", e.kind());
        // Fichier peut-être partiellement copié.
        let _ = std::fs::remove_file(dest_path);
        return Err("Impossible de copier le fichier dans l'application. Vérifiez qu'il n'est pas ouvert dans un autre logiciel et qu'il reste de l'espace disque.".to_string());
    }
    // Contenu vérifié sur la copie (celle qui sera ouverte), jamais sur la source qui peut
    // encore changer : rapport PDF uniquement, signature du format pour tout fichier.
    if let Err(e) = crate::validators::valider_contenu_document(entity_type, ext, &debut_fichier(dest_path)) {
        let _ = std::fs::remove_file(dest_path);
        return Err(e);
    }
    // Taille vérifiée aussi sur la copie : la source a pu grossir depuis sa validation.
    if std::fs::metadata(dest_path).map_or(true, |m| m.len() > TAILLE_MAX_DOCUMENT) {
        let _ = std::fs::remove_file(dest_path);
        return Err("Le fichier dépasse la taille maximale de 50 Mo. Réduisez-le (ex. PDF compressé ou scan en plus basse résolution) avant de l'ajouter.".to_string());
    }

    let doc = NouveauDocument { entity_type, entity_id, type_document, nom_fichier, chemin_relatif };
    match enregistrer_document(conn, &doc, remplace) {
        Ok((document, ancien_chemin)) => {
            if let Some(ancien) = ancien_chemin
                && let Ok(abs) = resolve_safe_document_path(app_data_dir, &ancien)
            {
                let _ = std::fs::remove_file(abs);
            }
            Ok(document)
        }
        Err(e) => {
            let _ = std::fs::remove_file(dest_path);
            Err(e)
        }
    }
}

/// Copie `source` dans `dest`, fichier neuf privé (Unix 0600, Windows DACL protégée posée à la
/// création, sans suivre un lien à son nom) rendu durable (`sync_all`, soit `FlushFileBuffers` sous
/// Windows) avant l'enregistrement en base : après une coupure de courant, jamais une ligne
/// `document` vers un fichier vide ou tronqué.
fn copier_document_prive(source: &Path, dest: &Path) -> std::io::Result<()> {
    let mut entree = std::fs::File::open(source)?;
    let mut sortie = crate::fichiers_prives::creer_fichier_prive(dest)?;
    std::io::copy(&mut entree, &mut sortie)?;
    sortie.sync_all()
}

/// Préfixe des marqueurs d'écriture de documents non encore validée en base.
const PREFIXE_MARQUEUR: &str = ".ecritures-en-cours-";

/// Fichiers de documents écrits avant la validation de la transaction qui les enregistre
/// (import d'une sauvegarde, ajout d'un document) : leurs chemins relatifs (noms aléatoires,
/// aucune donnée personnelle) sont notés dans un marqueur de `documents/` avant l'écriture et
/// le marqueur est retiré une fois la transaction validée ou annulée. Arrêt brutal entre les
/// deux : `nettoyer_ecritures_interrompues` supprime à l'ouverture suivante de la base les
/// fichiers notés qu'aucun document ne référence (jamais de fichier en clair laissé hors base).
pub(crate) struct EcrituresEnCours {
    marqueur: PathBuf,
}

/// Noms des marqueurs encore tenus par une écriture de ce processus (`EcrituresEnCours` non
/// encore disparue) : `nettoyer_ecritures_interrompues` ne les touche pas. Sans cela, une
/// reconnexion (déconnexion automatique puis nouvelle authentification, base rouverte) pendant
/// la lecture d'une longue sauvegarde supprimerait les documents déjà préparés, et l'import
/// validé ensuite laisserait des lignes sans fichier (revue data-integrity 1, lot S).
static MARQUEURS_TENUS: std::sync::Mutex<Vec<std::ffi::OsString>> = std::sync::Mutex::new(Vec::new());

fn marqueurs_tenus() -> std::sync::MutexGuard<'static, Vec<std::ffi::OsString>> {
    // Verrou empoisonné (panique d'un autre fil) : la liste reste utilisable.
    MARQUEURS_TENUS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl EcrituresEnCours {
    pub(crate) fn commencer(base: &Path, chemins: &[String]) -> std::io::Result<Self> {
        let dossier = base.join("documents");
        std::fs::create_dir_all(&dossier)?;
        if dossier_documents_lien(base) {
            return Err(std::io::Error::other("dossier des documents invalide"));
        }
        // Documents en clair : dossier privé (Windows : DACL protégée héritée par chaque fichier).
        crate::fichiers_prives::proteger_dossier_ou_journaliser(&dossier, "des documents");
        let nom = std::ffi::OsString::from(format!("{PREFIXE_MARQUEUR}{}", Uuid::new_v4()));
        let marqueur = dossier.join(&nom);
        // Tenu AVANT sa création : un nettoyage concurrent ne le voit jamais sans protection
        // (retiré de la liste par `Drop`, y compris si l'écriture du marqueur échoue).
        marqueurs_tenus().push(nom);
        let ecritures = Self { marqueur };
        std::fs::write(&ecritures.marqueur, chemins.join("\n"))?;
        Ok(ecritures)
    }

    /// Ajoute `chemins` au marqueur AVANT la création de leurs fichiers (documents d'une
    /// sauvegarde par morceaux, écrits au fil de la lecture : lot S). Plusieurs chemins peuvent
    /// être réservés d'un coup (une seule synchronisation du disque) : un chemin noté dont le
    /// fichier n'est jamais créé est sans effet au nettoyage.
    pub(crate) fn ajouter(&mut self, chemins: &[String]) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&self.marqueur)?;
        let lignes: String = chemins.iter().map(|c| format!("\n{c}")).collect();
        f.write_all(lignes.as_bytes())?;
        f.flush()?;
        // Sur le disque avant la création du fichier : après une coupure de courant, aucun
        // document en clair sans sa ligne de marqueur (revue de correction lot S).
        f.sync_data()
    }

    /// Transaction validée ou annulée (fichiers déjà supprimés) : marqueur retiré.
    pub(crate) fn terminer(self) {
        let _ = std::fs::remove_file(&self.marqueur);
    }
}

impl Drop for EcrituresEnCours {
    /// Plus tenu : un marqueur resté sur le disque (écriture non terminée) est de nouveau traité
    /// par `nettoyer_ecritures_interrompues`.
    fn drop(&mut self) {
        if let Some(nom) = self.marqueur.file_name() {
            let mut tenus = marqueurs_tenus();
            if let Some(i) = tenus.iter().position(|n| n.as_os_str() == nom) {
                tenus.swap_remove(i);
            }
        }
    }
}

/// À l'ouverture de la base : supprime les fichiers notés par un marqueur d'écriture
/// interrompue (`EcrituresEnCours`) qu'aucun document ne référence, puis le marqueur. Seuls des
/// chemins de `documents/` sont supprimés, jamais en suivant un lien ; marqueur gardé si la
/// base ne peut pas être lue (nouvel essai à l'ouverture suivante).
pub(crate) fn nettoyer_ecritures_interrompues(base: &Path, conn: &rusqlite::Connection) {
    if dossier_documents_lien(base) {
        return;
    }
    let Ok(entrees) = std::fs::read_dir(base.join("documents")) else { return };
    for entree in entrees.flatten() {
        let nom = entree.file_name();
        if !nom.to_string_lossy().starts_with(PREFIXE_MARQUEUR) || !entree.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        // Écriture encore en cours dans ce processus (import long, base rouverte entre-temps) :
        // ses fichiers ne sont pas abandonnés.
        if marqueurs_tenus().contains(&nom) {
            continue;
        }
        let marqueur = entree.path();
        let Ok(contenu) = std::fs::read_to_string(&marqueur) else { continue };
        let mut lisible = true;
        for chemin in contenu.lines().filter(|l| !l.is_empty()) {
            match conn.query_row("SELECT EXISTS(SELECT 1 FROM document WHERE chemin_relatif = ?1)", [chemin], |r| r.get::<_, bool>(0)) {
                Ok(true) => {}
                Ok(false) => supprimer_fichiers_dans(base, &[chemin.to_string()]),
                Err(_) => lisible = false,
            }
        }
        if lisible {
            let _ = std::fs::remove_file(&marqueur);
        }
    }
}

/// Dossier des données de l'application (contient `documents/`).
pub(crate) fn dossier_application(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    app_handle.path().app_local_data_dir().map_err(|e| {
        eprintln!("[ERR] dossier de l'application: {}", e);
        "Impossible de localiser le dossier des documents de l'application.".to_string()
    })
}

/// Supprime (dans la transaction de l'appelant) les documents dont l'élément de rattachement
/// n'existe plus — appareil, contrôle, vérification, panne ou maintenance supprimés, y compris
/// en cascade —, et renvoie les chemins de leurs fichiers, à supprimer APRÈS validation
/// (`supprimer_fichiers_documents`). Un chemin encore utilisé par un autre document est gardé.
pub(crate) fn purger_documents_orphelins(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<String>> {
    let orphelins: Vec<(i64, String)> = conn
        .prepare(
            "SELECT id, chemin_relatif FROM document d WHERE NOT CASE d.entity_type \
               WHEN 'etablissement' THEN EXISTS(SELECT 1 FROM etablissement WHERE id = d.entity_id) \
               WHEN 'travailleur' THEN EXISTS(SELECT 1 FROM travailleur WHERE id = d.entity_id) \
               WHEN 'appareil' THEN EXISTS(SELECT 1 FROM appareil WHERE id = d.entity_id) \
               WHEN 'controle_qualite' THEN EXISTS(SELECT 1 FROM controle_qualite WHERE id = d.entity_id) \
               WHEN 'verification' THEN EXISTS(SELECT 1 FROM verification_technique WHERE id = d.entity_id) \
               WHEN 'panne' THEN EXISTS(SELECT 1 FROM panne WHERE id = d.entity_id) \
               WHEN 'preventive' THEN EXISTS(SELECT 1 FROM maintenance_preventive WHERE id = d.entity_id) \
               ELSE 1 END",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut chemins = Vec::new();
    for (id, chemin) in orphelins {
        crate::db::journaliser(conn, "SUPPRESSION", "document", Some(id), false)?;
        conn.execute("DELETE FROM document WHERE id = ?1", [id])?;
        let encore_utilise: bool =
            conn.query_row("SELECT EXISTS(SELECT 1 FROM document WHERE chemin_relatif = ?1)", [&chemin], |r| r.get(0))?;
        if !encore_utilise && !chemins.contains(&chemin) {
            chemins.push(chemin);
        }
    }
    noter_suppressions(conn, &chemins);
    Ok(chemins)
}

/// Fichiers à supprimer après la validation de la transaction en cours (`conn`) : notés AVANT
/// la validation dans un marqueur de `documents/` (dossier de la base). Arrêt brutal entre la
/// validation et la suppression : `nettoyer_ecritures_interrompues` les supprime à l'ouverture
/// suivante, s'ils ne sont plus référencés (transaction annulée : gardés). Le marqueur est retiré
/// à cette ouverture (noms aléatoires seulement). Base en mémoire (tests) : rien n'est noté.
pub(crate) fn noter_suppressions(conn: &rusqlite::Connection, chemins: &[String]) {
    if chemins.is_empty() {
        return;
    }
    let Some(base) = conn.path().filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent()) else { return };
    if let Err(e) = EcrituresEnCours::commencer(base, chemins) {
        eprintln!("[document] marqueur des suppressions : {:?}", e.kind());
    }
}

/// Supprime les fichiers de documents (chemins relatifs vérifiés : jamais hors de `documents/`).
/// Un fichier déjà absent est ignoré.
pub(crate) fn supprimer_fichiers_dans(base: &Path, chemins: &[String]) {
    for chemin in chemins {
        if let Ok(abs) = resolve_safe_document_path(base, chemin) {
            let _ = std::fs::remove_file(abs);
        }
    }
}

/// Comme `supprimer_fichiers_dans`, dans le dossier de l'application.
pub(crate) fn supprimer_fichiers_documents(app_handle: &tauri::AppHandle, chemins: &[String]) {
    if chemins.is_empty() {
        return;
    }
    if let Ok(base) = dossier_application(app_handle) {
        supprimer_fichiers_dans(&base, chemins);
    }
}

/// Nom de fichier proposé à l'enregistrement : sans séparateur de chemin, caractère de contrôle
/// ni caractère interdit par le Finder ; 120 caractères au plus ; jamais vide.
pub(crate) fn nom_fichier_sur(nom: &str, defaut: &str) -> String {
    let propre: String = nom
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let propre = propre.trim().trim_start_matches('.').trim().to_string();
    let propre: String = propre.chars().take(120).collect();
    if propre.is_empty() { defaut.to_string() } else { propre }
}

/// « Enregistrer sous… » (lot H) : copie le fichier d'un document là où l'utilisateur le
/// choisit (fenêtre d'enregistrement du système). Renvoie `false` si l'utilisateur annule.
#[tauri::command]
pub async fn document_save_as(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<bool, String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let (chemin_relatif, nom_fichier): (String, String) = {
        let conn = state.get()?;
        conn.query_row("SELECT chemin_relatif, nom_fichier FROM document WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|_| "Document introuvable : il a peut-être été supprimé. Rechargez la page.".to_string())?
    };
    let source = resolve_safe_document_path(&dossier_application(&app_handle)?, &chemin_relatif)?;
    if !source.is_file() {
        return Err("Le fichier de ce document est introuvable dans l'application. Ajoutez-le à nouveau.".to_string());
    }
    let handle = rfd::AsyncFileDialog::new()
        .set_file_name(nom_fichier_sur(&nom_fichier, "document.pdf"))
        .save_file()
        .await;
    let Some(handle) = handle else { return Ok(false) };
    // La fenêtre a pu rester ouverte longtemps : session vérifiée à nouveau avant la copie.
    crate::auth_totp::ensure_authenticated(&session)?;
    std::fs::copy(&source, handle.path()).map_err(|e| {
        // Ni le chemin ni le nom de fichier dans la trace.
        eprintln!("[document] enregistrer sous : {:?}", e.kind());
        "Impossible d'enregistrer le document à cet emplacement. Vérifiez que vous avez les droits d'écriture sur ce dossier et qu'il reste de l'espace disque.".to_string()
    })?;
    if let Ok(conn) = state.get() {
        crate::db::log_acces(&conn, "LECTURE", "document", Some(id), false);
    }
    Ok(true)
}

#[tauri::command]
pub async fn document_list(etablissement_id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Vec<Document>, String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_documents_etablissement(&conn, etablissement_id).map_err(|e| e.to_string())
}

/// Condition SQL « le document `d` appartient à l'établissement `?1` » (lot T) : rattaché à
/// l'établissement lui-même, à l'un de ses travailleurs ou appareils, ou à un contrôle, une
/// vérification, une panne ou une maintenance de l'un de ses appareils.
pub(crate) const DOCUMENT_DE_L_ETABLISSEMENT: &str = "CASE d.entity_type \
    WHEN 'etablissement' THEN d.entity_id = ?1 \
    WHEN 'travailleur' THEN d.entity_id IN (SELECT id FROM travailleur WHERE etablissement_id = ?1) \
    WHEN 'appareil' THEN d.entity_id IN (SELECT id FROM appareil WHERE etablissement_id = ?1) \
    WHEN 'controle_qualite' THEN d.entity_id IN (SELECT c.id FROM controle_qualite c JOIN appareil a ON a.id = c.appareil_id WHERE a.etablissement_id = ?1) \
    WHEN 'verification' THEN d.entity_id IN (SELECT v.id FROM verification_technique v JOIN appareil a ON a.id = v.appareil_id WHERE a.etablissement_id = ?1) \
    WHEN 'panne' THEN d.entity_id IN (SELECT p.id FROM panne p JOIN appareil a ON a.id = p.appareil_id WHERE a.etablissement_id = ?1) \
    WHEN 'preventive' THEN d.entity_id IN (SELECT m.id FROM maintenance_preventive m JOIN appareil a ON a.id = m.appareil_id WHERE a.etablissement_id = ?1) \
    ELSE 0 END";

/// Documents d'un établissement (lot T : jamais ceux d'un autre établissement).
pub(crate) fn lister_documents_etablissement(conn: &rusqlite::Connection, etablissement_id: i64) -> rusqlite::Result<Vec<Document>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT d.id, d.entity_type, d.entity_id, d.type_document, d.nom_fichier, d.chemin_relatif, d.uploaded_at \
         FROM document d WHERE {DOCUMENT_DE_L_ETABLISSEMENT} ORDER BY d.id"
    ))?;
    let documents = stmt
        .query_map([etablissement_id], |row| {
            Ok(Document {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                type_document: row.get(3)?,
                nom_fichier: row.get(4)?,
                chemin_relatif: row.get(5)?,
                uploaded_at: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(documents)
}

#[tauri::command]
pub async fn document_get(id: i64, session: tauri::State<'_, auth_totp::SessionState>, state: tauri::State<'_, DbState>) -> Result<Document, String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let mut stmt = conn
        .prepare("SELECT id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at FROM document WHERE id = ?1")
        .map_err(|e| e.to_string())?;

    let document = stmt
        .query_row([id], |row| {
            Ok(Document {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                type_document: row.get(3)?,
                nom_fichier: row.get(4)?,
                chemin_relatif: row.get(5)?,
                uploaded_at: row.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;

    Ok(document)
}

#[tauri::command]
pub async fn document_upload(
    app_handle: tauri::AppHandle,
    entity_type: String,
    entity_id: i64,
    type_document: String,
    nom_fichier: String,
    source_path: String,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Document, String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let app_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?;
    let source = validate_source_path(&source_path)?;
    let mut conn = state.get()?;
    let document = importer_fichier_document(
        &app_data_dir,
        &mut conn,
        &source,
        (&entity_type, entity_id, &type_document),
        &nom_fichier,
        None,
    )?;
    // Ni chemin ni nom de fichier dans la trace : ils contiennent souvent des noms de personnes.
    eprintln!("[AUDIT] document_upload id={} entity_type={} type={}", document.id, entity_type, type_document);
    Ok(document)
}

#[tauri::command]
pub async fn document_delete(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    eprintln!("[AUDIT] document_delete id={}", id);
    let mut conn = state.get()?;

    let tx = conn.transaction()
        .map_err(|e| { eprintln!("[ERR] {}", e); "Une erreur est survenue".to_string() })?;
    let chemin_relatif = delete_document_record(&tx, id)?;
    noter_suppressions(&tx, std::slice::from_ref(&chemin_relatif));
    tx.commit()
        .map_err(|e| { eprintln!("[ERR] {}", e); "Une erreur est survenue".to_string() })?;

    drop(conn);

    let app_local_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?;
    if let Ok(abs_path) = resolve_safe_document_path(&app_local_data_dir, &chemin_relatif) {
        let _ = std::fs::remove_file(&abs_path);
    }

    Ok(())
}

/// `uploaded_at` tel qu'enregistré par SQLite (`datetime('now')`, UTC) : la valeur renvoyée
/// au front est la même que celle relue ensuite par `document_list_for_entity`.
fn horodatage_document(conn: &rusqlite::Connection, id: i64) -> String {
    conn.query_row("SELECT uploaded_at FROM document WHERE id = ?1", [id], |row| row.get(0))
        .unwrap_or_else(|_| chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string())
}

#[tauri::command]
pub async fn document_list_for_entity(
    entity_type: String,
    entity_id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<Document>, String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    lister_documents_entite(&conn, &entity_type, entity_id).map_err(|e| e.to_string())
}

/// Documents d'une entité, du plus récent au plus ancien. `uploaded_at` est à la seconde :
/// à horodatage égal, le plus grand id (le dernier inséré) passe en premier, comme dans le
/// mock `dev-data.ts` (la fiche affiche le premier document de chaque type).
pub fn lister_documents_entite(
    conn: &rusqlite::Connection,
    entity_type: &str,
    entity_id: i64,
) -> rusqlite::Result<Vec<Document>> {
    let mut stmt = conn.prepare(
        "SELECT id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at FROM document WHERE entity_type = ?1 AND entity_id = ?2 ORDER BY uploaded_at DESC, id DESC",
    )?;
    let documents = stmt
        .query_map(rusqlite::params![entity_type, entity_id], |row| {
            Ok(Document {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                type_document: row.get(3)?,
                nom_fichier: row.get(4)?,
                chemin_relatif: row.get(5)?,
                uploaded_at: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(documents)
}

#[tauri::command]
pub async fn document_pick_and_upload(
    app_handle: tauri::AppHandle,
    entity_type: String,
    entity_id: i64,
    type_document: String,
    replace_document_id: Option<i64>,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<Option<Document>, String> {
    crate::auth_totp::ensure_authenticated(&session)?;

    let file = rfd::AsyncFileDialog::new()
        .add_filter("PDF", &["pdf"])
        .pick_file()
        .await;

    let file = match file {
        Some(f) => f,
        None => return Ok(None),
    };

    let source = validate_source_path(&file.path().to_string_lossy())?;
    let nom_fichier = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document.pdf")
        .to_string();

    let app_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?;
    let mut conn = state.get()?;
    let document = importer_fichier_document(
        &app_data_dir,
        &mut conn,
        &source,
        (&entity_type, entity_id, &type_document),
        &nom_fichier,
        replace_document_id,
    )?;
    eprintln!(
        "[AUDIT] document_pick_and_upload id={} entity_type={} entity_id={} type={} remplace={:?}",
        document.id, entity_type, entity_id, type_document, replace_document_id
    );
    Ok(Some(document))
}

#[tauri::command]
pub async fn document_open(
    app_handle: tauri::AppHandle,
    id: i64,
    session: tauri::State<'_, auth_totp::SessionState>,
    state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    crate::auth_totp::ensure_authenticated(&session)?;
    let conn = state.get()?;
    let chemin_relatif: String = conn
        .query_row("SELECT chemin_relatif FROM document WHERE id = ?1", [id], |row| row.get(0))
        .map_err(|_| "Document introuvable : il a peut-être été supprimé. Rechargez la page.".to_string())?;

    let app_local_data_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?;
    let abs_path = resolve_safe_document_path(&app_local_data_dir, &chemin_relatif)?;
    drop(conn);
    verifier_ouvrable(&abs_path)?;

    open_with_system_default(&abs_path)
}

/// Seul un fichier ordinaire d'un type de document accepté (PDF, JPG, PNG, DOC, DOCX) est
/// confié à l'application par défaut du système : jamais un exécutable, un script ni un paquet
/// d'application (un `.command` ou un `.app` serait lancé, pas affiché).
fn verifier_ouvrable(chemin: &Path) -> Result<(), String> {
    let ext = chemin.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !crate::validators::EXTENSIONS_DOCUMENT.contains(&ext.as_str()) {
        return Err("Ce type de fichier ne peut pas être ouvert depuis l'application.".to_string());
    }
    if !std::fs::symlink_metadata(chemin).is_ok_and(|m| m.is_file()) {
        return Err("Le fichier de ce document est introuvable dans l'application. Ajoutez-le à nouveau.".to_string());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn open_with_system_default(path: &std::path::Path) -> Result<(), String> {
    // `explorer.exe` ouvre le fichier avec l'application par défaut, sans passer par `cmd.exe`
    // (`&`, `^` ou `%` d'un chemin n'y sont jamais interprétés). Chemin absolu de l'exécutable
    // (jamais un `explorer.exe` posé à côté de l'application) ; argument construit depuis le
    // `OsStr` (sans perte) et toujours entre guillemets (un chemin Windows n'en contient jamais) :
    // une virgule n'y est pas un séparateur.
    use std::os::windows::process::CommandExt;
    let explorateur = explorateur_systeme().ok_or_else(|| "Impossible d'ouvrir le fichier : dossier Windows introuvable.".to_string())?;
    std::process::Command::new(explorateur)
        .raw_arg(argument_entre_guillemets(path)?)
        .spawn()
        .map_err(|e| format!("Impossible d'ouvrir le fichier : {}", e))?;
    Ok(())
}

/// `<dossier Windows du système>\explorer.exe` (`GetSystemWindowsDirectoryW` : jamais le dossier
/// Windows privé d'une session Bureau à distance, ni une variable d'environnement, ni le `PATH`).
#[cfg(target_os = "windows")]
fn explorateur_systeme() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut tampon = vec![0u16; 1024];
    // SAFETY: tampon de la taille annoncée.
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(Some(&mut tampon)) } as usize;
    if n == 0 || n >= tampon.len() {
        return None;
    }
    let dossier = std::path::PathBuf::from(std::ffi::OsString::from_wide(&tampon[..n]));
    dossier.is_absolute().then(|| dossier.join("explorer.exe"))
}

/// `"<chemin>"` construit depuis le `OsStr` ; un guillemet dans le chemin est refusé.
#[cfg(target_os = "windows")]
fn argument_entre_guillemets(path: &std::path::Path) -> Result<std::ffi::OsString, String> {
    use std::os::windows::ffi::OsStrExt;
    if path.as_os_str().encode_wide().any(|c| c == u16::from(b'"')) {
        return Err("Impossible d'ouvrir le fichier : chemin invalide.".to_string());
    }
    let mut argument = std::ffi::OsString::from("\"");
    argument.push(path.as_os_str());
    argument.push("\"");
    Ok(argument)
}

#[cfg(target_os = "macos")]
fn open_with_system_default(path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map_err(|e| format!("Impossible d'ouvrir le fichier : {}", e))?;
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn open_with_system_default(_path: &std::path::Path) -> Result<(), String> {
    Err("Ouverture non supportée sur cette plateforme".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_explorateur_par_chemin_absolu_du_systeme() {
        let e = explorateur_systeme().unwrap();
        assert!(e.is_absolute(), "{e:?}");
        assert!(e.ends_with("explorer.exe"));
        assert!(e.is_file(), "{e:?}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_argument_entre_guillemets_sans_perte() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let a = argument_entre_guillemets(std::path::Path::new(r"C:\Doc s\a&b,c^%x%.pdf")).unwrap();
        assert_eq!(a, std::ffi::OsString::from("\"C:\\Doc s\\a&b,c^%x%.pdf\""));
        // Demi-paire UTF-16 isolée gardée telle quelle (jamais remplacée comme par `display()`).
        let mut large: Vec<u16> = std::ffi::OsStr::new(r"C:\d\").encode_wide().collect();
        large.push(0xD800);
        let chemin = std::path::PathBuf::from(std::ffi::OsString::from_wide(&large));
        let a = argument_entre_guillemets(&chemin).unwrap();
        assert!(a.encode_wide().any(|c| c == 0xD800));
        assert!(argument_entre_guillemets(std::path::Path::new("C:\\a\"b")).is_err());
    }

    #[test]
    fn resolve_safe_document_path_separateurs_natifs() {
        let base = std::path::Path::new("base");
        let abs = resolve_safe_document_path(base, "documents/a.pdf").unwrap();
        assert_eq!(abs, base.join("documents").join("a.pdf"));
        #[cfg(target_os = "windows")]
        assert!(!abs.as_os_str().to_string_lossy().contains('/'), "{abs:?}");
    }

    fn db_documents() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique')", []).unwrap();
        conn
    }

    fn inserer(conn: &rusqlite::Connection, entity_type: &str, entity_id: i64, type_document: &str, chemin: &str) -> i64 {
        conn.execute(
            "INSERT INTO document (entity_type, entity_id, type_document, nom_fichier, chemin_relatif) VALUES (?1, ?2, ?3, 'f.pdf', ?4)",
            rusqlite::params![entity_type, entity_id, type_document, chemin],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn nouveau<'a>(type_document: &'a str, chemin: &'a str) -> NouveauDocument<'a> {
        NouveauDocument { entity_type: "etablissement", entity_id: 1, type_document, nom_fichier: "n.pdf", chemin_relatif: chemin }
    }

    fn nb_documents(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM document", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn test_enregistrer_document_remplace_le_document_de_la_meme_section() {
        let mut conn = db_documents();
        let ancien = inserer(&conn, "etablissement", 1, "inventaire_irsn", "documents/a.pdf");
        let (doc, chemin) = enregistrer_document(&mut conn, &nouveau("inventaire_irsn", "documents/b.pdf"), Some(ancien)).unwrap();
        assert_eq!(chemin.as_deref(), Some("documents/a.pdf"));
        assert_eq!(doc.chemin_relatif, "documents/b.pdf");
        assert_eq!(nb_documents(&conn), 1);
    }

    #[test]
    fn test_enregistrer_document_refuse_de_remplacer_un_document_d_une_autre_section() {
        let mut conn = db_documents();
        let kbis = inserer(&conn, "etablissement", 1, "kbis", "documents/k.pdf");
        let err = enregistrer_document(&mut conn, &nouveau("inventaire_irsn", "documents/b.pdf"), Some(kbis)).unwrap_err();
        assert_eq!(err, ERR_REMPLACEMENT);
        assert_eq!(nb_documents(&conn), 1, "rien d'inséré, le K-bis est conservé");
    }

    #[test]
    fn test_enregistrer_document_refuse_de_remplacer_le_document_d_une_autre_entite() {
        let mut conn = db_documents();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (2, 'Autre')", []).unwrap();
        let autre = inserer(&conn, "etablissement", 2, "inventaire_irsn", "documents/x.pdf");
        assert!(enregistrer_document(&mut conn, &nouveau("inventaire_irsn", "documents/b.pdf"), Some(autre)).is_err());
        assert_eq!(nb_documents(&conn), 1);
    }

    #[test]
    fn test_enregistrer_document_remplacement_introuvable_n_insere_rien() {
        let mut conn = db_documents();
        assert!(enregistrer_document(&mut conn, &nouveau("kbis", "documents/b.pdf"), Some(999)).is_err());
        assert_eq!(nb_documents(&conn), 0);
    }

    #[test]
    fn test_enregistrer_document_refuse_une_cible_inconnue() {
        let mut conn = db_documents();
        let doc = NouveauDocument { entity_type: "etablissement", entity_id: 999, type_document: "kbis", nom_fichier: "n.pdf", chemin_relatif: "documents/b.pdf" };
        assert!(enregistrer_document(&mut conn, &doc, None).is_err());
        assert!(enregistrer_document(&mut conn, &nouveau("x", "documents/b.pdf"), None).is_err());
        assert_eq!(nb_documents(&conn), 0);
    }

    #[test]
    fn test_importer_fichier_document_remplace_et_supprime_l_ancien_fichier() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("documents")).unwrap();
        std::fs::write(base.path().join("documents/ancien.pdf"), b"a").unwrap();
        let source = base.path().join("source.pdf");
        std::fs::write(&source, b"%PDF-1.4 b").unwrap();
        let mut conn = db_documents();
        let ancien = inserer(&conn, "etablissement", 1, "enregistrement", "documents/ancien.pdf");
        let doc = importer_fichier_document(base.path(), &mut conn, &source, ("etablissement", 1, "enregistrement"), "source.pdf", Some(ancien)).unwrap();
        assert!(!base.path().join("documents/ancien.pdf").exists());
        assert!(base.path().join(&doc.chemin_relatif).exists());
        assert_eq!(std::fs::read(base.path().join(&doc.chemin_relatif)).unwrap(), b"%PDF-1.4 b");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(base.path().join(&doc.chemin_relatif)).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        #[cfg(target_os = "windows")]
        {
            assert!(crate::fichiers_prives::fichier_prive_pour_test(&base.path().join(&doc.chemin_relatif)));
            assert!(crate::fichiers_prives::dossier_prive_pour_test(&base.path().join("documents")));
        }
        assert_eq!(nb_documents(&conn), 1);
    }

    #[test]
    fn test_importer_fichier_document_echec_ne_laisse_aucun_fichier() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("documents")).unwrap();
        std::fs::write(base.path().join("documents/k.pdf"), b"k").unwrap();
        let source = base.path().join("source.pdf");
        std::fs::write(&source, b"%PDF-1.4 b").unwrap();
        let mut conn = db_documents();
        let kbis = inserer(&conn, "etablissement", 1, "kbis", "documents/k.pdf");
        assert!(importer_fichier_document(base.path(), &mut conn, &source, ("etablissement", 1, "enregistrement"), "source.pdf", Some(kbis)).is_err());
        assert!(base.path().join("documents/k.pdf").exists(), "le K-bis n'est pas supprimé");
        let fichiers = std::fs::read_dir(base.path().join("documents")).unwrap().count();
        assert_eq!(fichiers, 1, "la copie refusée est supprimée");
    }

    #[test]
    fn test_importer_fichier_document_ne_supprime_pas_hors_du_dossier() {
        // Chemin enregistré hostile : jamais résolu hors de `documents/`.
        let base = tempfile::tempdir().unwrap();
        let dehors = base.path().join("dehors.pdf");
        std::fs::write(&dehors, b"x").unwrap();
        let source = base.path().join("source.pdf");
        std::fs::write(&source, b"%PDF-1.4 b").unwrap();
        let mut conn = db_documents();
        let ancien = inserer(&conn, "etablissement", 1, "kbis", "documents/../dehors.pdf");
        importer_fichier_document(base.path(), &mut conn, &source, ("etablissement", 1, "kbis"), "source.pdf", Some(ancien)).unwrap();
        assert!(dehors.exists());
    }

    #[test]
    fn test_validate_source_path_nominal() {
        let temp_file = tempfile::Builder::new()
            .suffix(".pdf")
            .tempfile()
            .expect("Failed to create temp file");
        let path_str = temp_file.path().to_str().unwrap();
        let result = validate_source_path(path_str);
        assert!(result.is_ok());
        let canonical = result.unwrap();
        assert!(canonical.exists());
    }

    #[test]
    fn test_validate_source_path_rejects_nonexistent() {
        let result = validate_source_path("/nonexistent/path/to/file.txt");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.");
    }

    #[test]
    fn test_validate_source_path_rejects_dotdot() {
        let result = validate_source_path("../../../etc/passwd");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Fichier introuvable ou inaccessible. Vérifiez qu'il existe toujours à cet emplacement.");
    }

    #[test]
    fn test_delete_document_record_returns_chemin() {
        let mut conn = db_documents();
        let id = inserer(&conn, "etablissement", 1, "kbis", "documents/test.txt");

        let tx = conn.transaction().expect("Failed to start transaction");
        let chemin = delete_document_record(&tx, id).expect("Failed to delete");
        tx.commit().expect("Failed to commit");

        assert_eq!(chemin, "documents/test.txt");
        assert_eq!(nb_documents(&conn), 0);
        assert_eq!(journal(&conn), vec![("SUPPRESSION".to_string(), id)], "suppression manuelle tracée (id seul)");
    }

    #[test]
    fn test_enregistrer_document_journalise_creation_et_remplacement() {
        let mut conn = db_documents();
        let ancien = inserer(&conn, "etablissement", 1, "kbis", "documents/a.pdf");
        let (doc, _) = enregistrer_document(&mut conn, &nouveau("kbis", "documents/b.pdf"), Some(ancien)).unwrap();
        assert_eq!(journal(&conn), vec![("CREATION".to_string(), doc.id), ("SUPPRESSION".to_string(), ancien)]);
    }

    #[test]
    fn test_enregistrer_document_refus_ne_journalise_rien() {
        let mut conn = db_documents();
        let autre = inserer(&conn, "etablissement", 1, "inventaire_irsn", "documents/a.pdf");
        assert!(enregistrer_document(&mut conn, &nouveau("kbis", "documents/b.pdf"), Some(autre)).is_err());
        assert!(journal(&conn).is_empty(), "transaction annulée : aucune trace d'un document non enregistré");
    }

    fn journal(conn: &rusqlite::Connection) -> Vec<(String, i64)> {
        conn.prepare("SELECT operation, entite_id FROM journal_acces WHERE entite = 'document' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn test_lister_documents_entite_departage_par_id() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE document(id INTEGER PRIMARY KEY, entity_type TEXT, entity_id INTEGER,
                 type_document TEXT, nom_fichier TEXT, chemin_relatif TEXT, uploaded_at TEXT);
             INSERT INTO document VALUES
                 (1, 'etablissement', 1, 'kbis', 'ancien.pdf', 'a', '2026-11-30 10:00:00'),
                 (2, 'etablissement', 1, 'kbis', 'nouveau.pdf', 'b', '2026-11-30 10:00:00'),
                 (3, 'etablissement', 1, 'inventaire_irsn', 'irsn.pdf', 'c', '2026-11-29 09:00:00'),
                 (4, 'etablissement', 2, 'kbis', 'autre.pdf', 'd', '2026-12-01 09:00:00');",
        )
        .unwrap();
        let ids: Vec<i64> = lister_documents_entite(&conn, "etablissement", 1)
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids, vec![2, 1, 3], "même seconde : le dernier inséré d'abord ; autre entité exclue");
    }

    #[test]
    fn test_horodatage_document_relit_la_valeur_utc_stockee() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE document(id INTEGER PRIMARY KEY, uploaded_at TEXT NOT NULL DEFAULT (datetime('now')));
             INSERT INTO document(id, uploaded_at) VALUES (1, '2026-11-30 23:30:00');
             INSERT INTO document(id) VALUES (2);",
        )
        .unwrap();
        assert_eq!(horodatage_document(&conn, 1), "2026-11-30 23:30:00");
        let stocke: String = conn
            .query_row("SELECT uploaded_at FROM document WHERE id = 2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(horodatage_document(&conn, 2), stocke, "même valeur (UTC) que la base");
    }

    #[test]
    fn test_delete_document_record_unknown_id() {
        let mut conn = rusqlite::Connection::open_in_memory()
            .expect("Failed to open in-memory DB");
        conn.execute(
            "CREATE TABLE document(id INTEGER PRIMARY KEY, chemin_relatif TEXT)",
            [],
        )
        .expect("Failed to create table");

        let tx = conn.transaction().expect("Failed to start transaction");
        let result = delete_document_record(&tx, 999);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_source_path_rejects_unknown_extension() {
        let temp_file = tempfile::Builder::new()
            .suffix(".exe")
            .tempfile()
            .expect("Failed to create temp file");
        let path_str = temp_file.path().to_str().unwrap();
        let result = validate_source_path(path_str);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Type de fichier non accepté"));
    }

    #[test]
    fn test_validate_source_path_allows_pdf() {
        let temp_file = tempfile::Builder::new()
            .suffix(".pdf")
            .tempfile()
            .expect("Failed to create temp file");
        let path_str = temp_file.path().to_str().unwrap();
        let result = validate_source_path(path_str);
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_source_path_allows_jpg() {
        let temp_file = tempfile::Builder::new()
            .suffix(".jpg")
            .tempfile()
            .expect("Failed to create temp file");
        let path_str = temp_file.path().to_str().unwrap();
        let result = validate_source_path(path_str);
        assert!(result.is_ok());
    }

    #[test]
    fn test_resolve_safe_document_path_accepts_nominal() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "documents/abc.pdf");
        assert!(result.is_ok());
        let resolved = result.unwrap();
        assert_eq!(resolved, base.join("documents").join("abc.pdf"));
    }

    #[test]
    fn test_resolve_safe_document_path_rejects_parent_dir() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "../../etc/passwd");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Chemin de document invalide");
    }

    #[test]
    fn test_resolve_safe_document_path_rejects_absolute_path() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "/etc/passwd");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Chemin de document invalide");
    }

    #[test]
    fn test_resolve_safe_document_path_rejects_missing_documents_prefix() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "other/abc.pdf");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Chemin de document invalide");
    }

    #[test]
    fn test_resolve_safe_document_path_rejects_empty() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Chemin de document invalide");
    }

    #[test]
    fn test_resolve_safe_document_path_rejects_nul_byte() {
        let base = PathBuf::from("/app/data");
        let result = resolve_safe_document_path(&base, "documents/file\0.pdf");
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Chemin de document invalide");
    }

    #[test]
    fn test_resolve_safe_document_path_refuse_sous_dossier_et_documents_non_premier() {
        let base = PathBuf::from("/app/data");
        assert!(resolve_safe_document_path(&base, "documents/a/b.pdf").is_err());
        assert!(resolve_safe_document_path(&base, "x/documents/b.pdf").is_err());
        assert!(resolve_safe_document_path(&base, "documents").is_err());
    }

    #[test]
    fn test_resolve_safe_document_path_refuse_fichier_cache_et_antislash() {
        let base = PathBuf::from("/app/data");
        assert!(resolve_safe_document_path(&base, "documents/.ecritures-en-cours-x").is_err());
        assert!(resolve_safe_document_path(&base, "documents\\a.pdf").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn test_resolve_safe_document_path_refuse_lien_symbolique() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("documents")).unwrap();
        std::fs::write(base.path().join("secret"), b"x").unwrap();
        std::os::unix::fs::symlink(base.path().join("secret"), base.path().join("documents/l.pdf")).unwrap();
        std::fs::write(base.path().join("documents/r.pdf"), b"%PDF-").unwrap();
        assert!(resolve_safe_document_path(base.path(), "documents/l.pdf").is_err());
        assert!(resolve_safe_document_path(base.path(), "documents/r.pdf").is_ok());
    }

    fn marqueurs(base: &Path) -> usize {
        std::fs::read_dir(base.join("documents"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(PREFIXE_MARQUEUR))
            .count()
    }

    #[test]
    fn test_nettoyer_ecritures_interrompues_supprime_les_fichiers_non_references() {
        let base = tempfile::tempdir().unwrap();
        let conn = db_documents();
        let chemins = vec!["documents/garde.pdf".to_string(), "documents/orphelin.pdf".to_string()];
        drop(EcrituresEnCours::commencer(base.path(), &chemins).unwrap());
        std::fs::write(base.path().join("documents/garde.pdf"), b"%PDF-").unwrap();
        std::fs::write(base.path().join("documents/orphelin.pdf"), b"%PDF-").unwrap();
        inserer(&conn, "etablissement", 1, "kbis", "documents/garde.pdf");

        nettoyer_ecritures_interrompues(base.path(), &conn);

        assert!(base.path().join("documents/garde.pdf").exists());
        assert!(!base.path().join("documents/orphelin.pdf").exists());
        assert_eq!(marqueurs(base.path()), 0);
    }

    /// Base rouverte (reconnexion) pendant une écriture encore en cours de ce processus : son
    /// marqueur et ses fichiers sont laissés ; une fois l'écriture disparue sans `terminer`
    /// (arrêt), le nettoyage suivant les traite.
    #[test]
    fn nettoyer_ecritures_interrompues_laisse_une_ecriture_encore_tenue() {
        let base = tempfile::tempdir().unwrap();
        let conn = db_documents();
        let mut tenue = EcrituresEnCours::commencer(base.path(), &[]).unwrap();
        tenue.ajouter(&["documents/prepare.pdf".to_string()]).unwrap();
        std::fs::write(base.path().join("documents/prepare.pdf"), b"%PDF-").unwrap();

        nettoyer_ecritures_interrompues(base.path(), &conn);
        assert!(base.path().join("documents/prepare.pdf").exists());
        assert_eq!(marqueurs(base.path()), 1);

        drop(tenue);
        nettoyer_ecritures_interrompues(base.path(), &conn);
        assert!(!base.path().join("documents/prepare.pdf").exists());
        assert_eq!(marqueurs(base.path()), 0);
    }

    #[test]
    fn test_ecritures_en_cours_terminer_retire_le_marqueur() {
        let base = tempfile::tempdir().unwrap();
        let ecritures = EcrituresEnCours::commencer(base.path(), &["documents/a.pdf".to_string()]).unwrap();
        assert_eq!(marqueurs(base.path()), 1);
        ecritures.terminer();
        assert_eq!(marqueurs(base.path()), 0);
    }

    #[test]
    fn test_nettoyer_ecritures_interrompues_ignore_un_chemin_hors_du_dossier() {
        let base = tempfile::tempdir().unwrap();
        let conn = db_documents();
        std::fs::write(base.path().join("dehors.pdf"), b"x").unwrap();
        drop(EcrituresEnCours::commencer(base.path(), &["documents/../dehors.pdf".to_string()]).unwrap());

        nettoyer_ecritures_interrompues(base.path(), &conn);

        assert!(base.path().join("dehors.pdf").exists());
    }

    #[test]
    fn test_importer_fichier_document_rapport_non_pdf_refuse_sans_fichier() {
        let base = tempfile::tempdir().unwrap();
        let source = base.path().join("source.pdf");
        std::fs::write(&source, b"PK\x03\x04 macro").unwrap();
        let mut conn = db_documents();
        conn.execute_batch(
            "INSERT INTO appareil (id, etablissement_id, designation) VALUES (10, 1, 'Arceau');
             INSERT INTO verification_technique (id, appareil_id, type, date_realisation) VALUES (5, 10, 'triennale_externe', '2026-01-01');",
        )
        .unwrap();

        let err = importer_fichier_document(base.path(), &mut conn, &source, ("verification", 5, "rapport"), "source.pdf", None).unwrap_err();

        assert!(err.contains("PDF"));
        assert_eq!(std::fs::read_dir(base.path().join("documents")).unwrap().count(), 0, "ni copie ni marqueur");
        assert_eq!(nb_documents(&conn), 0);
    }

    // ── Sécurité cycle 2 ─────────────────────────────────────────────────────

    /// Base enregistrée dans `base/pcr.db` (comme celle de l'application).
    fn db_fichier(base: &Path) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(base.join("pcr.db")).unwrap();
        conn.execute_batch(include_str!("../schema.sql")).unwrap();
        conn.execute("INSERT INTO etablissement (id, denomination) VALUES (1, 'Clinique')", []).unwrap();
        conn
    }

    #[test]
    fn noter_suppressions_validee_puis_arret_brutal_fichier_supprime_a_l_ouverture() {
        let base = tempfile::tempdir().unwrap();
        let mut conn = db_fichier(base.path());
        std::fs::create_dir_all(base.path().join("documents")).unwrap();
        std::fs::write(base.path().join("documents/kbis.pdf"), b"%PDF-").unwrap();
        inserer(&conn, "etablissement", 1, "kbis", "documents/kbis.pdf");
        let tx = conn.transaction().unwrap();
        tx.execute("DELETE FROM document", []).unwrap();

        noter_suppressions(&tx, &["documents/kbis.pdf".to_string()]);
        tx.commit().unwrap();
        assert_eq!(marqueurs(base.path()), 1);
        nettoyer_ecritures_interrompues(base.path(), &conn);

        assert!(!base.path().join("documents/kbis.pdf").exists());
        assert_eq!(marqueurs(base.path()), 0);
    }

    #[test]
    fn noter_suppressions_transaction_annulee_fichier_garde() {
        let base = tempfile::tempdir().unwrap();
        let mut conn = db_fichier(base.path());
        std::fs::create_dir_all(base.path().join("documents")).unwrap();
        std::fs::write(base.path().join("documents/kbis.pdf"), b"%PDF-").unwrap();
        inserer(&conn, "etablissement", 1, "kbis", "documents/kbis.pdf");
        let tx = conn.transaction().unwrap();
        tx.execute("DELETE FROM document", []).unwrap();

        noter_suppressions(&tx, &["documents/kbis.pdf".to_string()]);
        drop(tx);
        nettoyer_ecritures_interrompues(base.path(), &conn);

        assert!(base.path().join("documents/kbis.pdf").exists());
        assert_eq!(marqueurs(base.path()), 0);
    }

    #[test]
    fn noter_suppressions_base_en_memoire_rien_ecrit() {
        let conn = db_documents();

        noter_suppressions(&conn, &["documents/a.pdf".to_string()]);

        assert_eq!(conn.path(), Some(""));
    }

    #[test]
    fn purger_documents_orphelins_base_fichier_suppressions_notees() {
        let base = tempfile::tempdir().unwrap();
        let conn = db_fichier(base.path());
        inserer(&conn, "travailleur", 99, "aptitude", "documents/orphelin.pdf");

        let chemins = purger_documents_orphelins(&conn).unwrap();

        assert_eq!(chemins, ["documents/orphelin.pdf"]);
        assert_eq!(marqueurs(base.path()), 1);
    }

    #[test]
    fn resolve_safe_document_path_dossier_documents_lien_refuse() {
        let base = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&base.path().join("documents"), ailleurs.path());

        assert!(resolve_safe_document_path(base.path(), "documents/a.pdf").is_err());
    }

    #[test]
    fn nettoyer_ecritures_interrompues_dossier_lien_rien_supprime() {
        let base = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        std::fs::write(ailleurs.path().join(format!("{PREFIXE_MARQUEUR}x")), "documents/a.pdf").unwrap();
        std::fs::write(ailleurs.path().join("a.pdf"), b"%PDF-").unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&base.path().join("documents"), ailleurs.path());

        nettoyer_ecritures_interrompues(base.path(), &db_documents());

        assert!(ailleurs.path().join("a.pdf").exists());
    }

    #[test]
    fn ecritures_en_cours_commencer_dossier_lien_erreur() {
        let base = tempfile::tempdir().unwrap();
        let ailleurs = tempfile::tempdir().unwrap();
        crate::fichiers_prives::lien_dossier_pour_test(&base.path().join("documents"), ailleurs.path());

        assert!(EcrituresEnCours::commencer(base.path(), &["documents/a.pdf".to_string()]).is_err());
        assert_eq!(std::fs::read_dir(ailleurs.path()).unwrap().count(), 0);
    }

    #[test]
    fn verifier_ouvrable_pdf_ordinaire_ok() {
        let base = tempfile::tempdir().unwrap();
        let pdf = base.path().join("a.pdf");
        std::fs::write(&pdf, b"%PDF-").unwrap();

        assert!(verifier_ouvrable(&pdf).is_ok());
    }

    #[test]
    fn verifier_ouvrable_extension_command_refuse() {
        let base = tempfile::tempdir().unwrap();
        let script = base.path().join("a.command");
        std::fs::write(&script, b"echo").unwrap();

        assert!(verifier_ouvrable(&script).unwrap_err().contains("type de fichier"));
    }

    #[test]
    fn verifier_ouvrable_dossier_avec_extension_pdf_refuse() {
        let base = tempfile::tempdir().unwrap();
        let dossier = base.path().join("paquet.pdf");
        std::fs::create_dir(&dossier).unwrap();

        assert!(verifier_ouvrable(&dossier).unwrap_err().contains("introuvable"));
    }

    #[cfg(unix)]
    #[test]
    fn verifier_ouvrable_lien_refuse() {
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join("cible.pdf"), b"%PDF-").unwrap();
        std::os::unix::fs::symlink(base.path().join("cible.pdf"), base.path().join("lien.pdf")).unwrap();

        assert!(verifier_ouvrable(&base.path().join("lien.pdf")).is_err());
    }

    #[test]
    fn validate_source_path_dossier_refuse() {
        let base = tempfile::tempdir().unwrap();
        let dossier = base.path().join("scan.pdf");
        std::fs::create_dir(&dossier).unwrap();

        assert!(validate_source_path(dossier.to_str().unwrap()).unwrap_err().contains("introuvable"));
    }
}
