# Backend Rust

## Crate & édition

**Tauri 2** — plateforme desktop multi-plateforme. **Rust 2021**.

Dépendances clés avec versions exactes :
- `tauri` 2 : runtime
- `rusqlite` 0.31 : accès SQLite avec features `bundled-sqlcipher-vendored-openssl`, `chrono`
- `serde` 1 : sérialisation JSON avec feature `derive`
- `chrono` 0.4 : dates avec feature `serde`
- `anyhow` 1 : gestion erreurs contextualisées
- `thiserror` 1 : derive Error pour types d'erreur
- `directories` 5 : localisation répertoires app OS
- `parking_lot` 0.12 : mutex performant (remplace std::sync::Mutex)
- `webauthn-rs` 0.5 : implémentation WebAuthn/Passkey avec feature `danger-allow-state-serialisation`
- `uuid` 1 : identifiants uniques avec features `v4`, `serde`
- `base64` 0.22 : encodage base64
- `url` 2 : parsing URL

## Organisation des modules

| Fichier | Rôle |
|---------|------|
| `main.rs` | Point d'entrée Tauri, builder, enregistrement commandes |
| `lib.rs` | Exports, commande `ping`, orchestration setup |
| `db.rs` | Ouverture connexion SQLite, migrations, type `DbState` |
| `reinitialisation.rs` | Réinitialisation complète depuis l'écran de connexion (lot L) |
| `keychain.rs` | Secrets (clé de la base, secret TOTP) : logique commune derrière le trait `SecretStore` |
| `secrets.rs` | Magasin réel selon la plateforme (lot W1) : Gestionnaire d'identifiants Windows, trousseau macOS ; point d'extension de W2 (TPM / Hello) |
| `fichiers_prives.rs` | Fichiers et dossiers privés (lot W1) : DACL protégée utilisateur + SYSTEM et refus des liens / jonctions sous Windows, `0600` / `0700` / `O_NOFOLLOW` sous Unix |
| `auth.rs` | Passkey WebAuthn registration/authentication, état `WebauthnState` |
| `models.rs` | Structs Serialize/Deserialize pour domaines (Établissement, Travailleur, Habilitation, etc.) |
| `commands/etablissement.rs` | CRUD établissements |
| `commands/travailleur.rs` | CRUD travailleurs |
| `commands/habilitation.rs` | Calcul habilitation avec logique metier |
| `commands/appareil.rs` | CRUD appareils |
| `commands/formation.rs` | Formation des travailleurs aux appareils (lot G) : une date par couple, `formations_ok` |
| `commands/evaluation.rs` | Évaluation des compétences par grille (lot F), enregistrement du PDF |
| `commands/etablissement_logo.rs` | Logo de l'établissement (en-tête des PDF) |
| `commands/verification.rs` | CRUD vérifications techniques |
| `commands/controle_qualite.rs` | CRUD contrôles qualité |
| `commands/document.rs` | Listing, upload, suppression documents |
| `commands/historique.rs` | Historique des contrôles (lot R) : lecture en un appel, enregistrement du PDF |

## État partagé

`DbState` enveloppe une connexion SQLite :

```rust
pub struct DbState {
    pub conn: Mutex<Connection>,
}
```

Type réel : `parking_lot::Mutex<rusqlite::Connection>`. Géré par `tauri::Builder::manage(DbState { ... })` dans `lib.rs::run()`.

Pattern d'accès dans les commandes :
```rust
let conn = state.conn.lock();  // acquiert verrou, retourne &Connection
// utiliser conn...
// drop implicite en fin de scope
```

État WebAuthn séparé `WebauthnState` gère défi-réponse intermédiaire en mémoire :
- `reg_states : HashMap<String, PasskeyRegistration>` → état de registration
- `auth_states : HashMap<String, PasskeyAuthentication>` → état d'authentification

## Pattern des commandes

Signature :
```rust
#[tauri::command]
pub async fn foo(
    input1: Type1,
    input2: Type2,
    state: tauri::State<'_, DbState>,
) -> Result<Output, String>
```

Toutes les commandes sont `async`. Erreurs converties en `String` :
```rust
conn.execute(...).map_err(|e| e.to_string())?
state.webauthn.start(...).map_err(|e| e.to_string())?
```

Enregistrement dans `lib.rs` via `tauri::generate_handler![...]`.

## Trousseau (`keychain.rs`, lot I)

`keychain::Keychain` (état Tauri, créé dans `setup` sans aucune lecture) détient l'accès au
trousseau (`SecretStore`, réel : `KeyringStore`, choisi par plateforme dans `secrets.rs` :
Gestionnaire d'identifiants sous Windows, trousseau sous macOS), le dossier de l'application et une sonde
`db::key_opens_db`. Les secrets (`Secrets { db_key, totp_secret }`) sont lus au plus une fois puis
gardés en mémoire :

- `with_secrets(Creation, f)` : lecture si besoin (`CreateIfMissing` génère la clé d'une première
  installation ; `MustExist` → `LoadError::NotFound`) ; migration des anciens éléments au passage ;
- `update(f)` : écriture, relecture, comparaison ; ancien contenu réécrit en cas d'échec ;
- `forget()` : efface la mémoire (déconnexion d'un mode protégé) ;
- `totp_marker()` / `set_totp_marker()` : marqueur non secret `totp_actif`.

`auth_totp::has_totp(&Keychain)` ne lit pas le trousseau si le marqueur est présent
(`has_totp_checked` rend l'erreur, utilisée par `startup_open_db`). Les commandes lisent le
trousseau dans `spawn_blocking`. Le secret d'une configuration TOTP en cours est gardé dans
`SessionState.pending_totp` jusqu'à `totp_setup_confirm`.
`db::open_db_keyring` prend la clé dans `Keychain`. Les tests utilisent un trousseau factice
(`keychain::tests::FakeStore`, compteur de lectures) : jamais le trousseau réel.

Commandes concernées (toutes asynchrones, hors fil principal, car elles peuvent lire le
trousseau) : `startup_open_db`, `totp_available` (sans lecture en mode Mac Keychain),
`totp_setup_start`, `totp_setup_confirm`, `totp_login`, `totp_revoke`, `logout`,
`mac_se_activate`. Leurs paramètres côté frontend sont inchangés.

## Réinitialisation complète (`reinitialisation.rs`, lot L)

`reinitialiser_application(confirmation: String) -> Result<(), String>` : **sans authentification**
(code perdu), exige le mot `EFFACER` (vérifié côté Rust), efface base, copies mises de côté,
documents, éléments du trousseau (`Keychain::effacer_elements`), clé Secure Enclave
(`auth_mac::supprimer_cle_secure_enclave`) et fichiers d'état, derrière le marqueur
`reinitialisation_en_cours` (voir [security.md](./security.md#réinitialisation-complète-lot-l)).
Tant que ce marqueur existe, `open_and_migrate` et `startup_open_db` refusent d'ouvrir la base.
Wrapper frontend : `api.reinitialisation.executer(confirmation)` ; composant
`src/modules/auth/ReinitialisationApplication.tsx` (écran de connexion et écran de démarrage bloqué).

## Commandes Tauri publiques

### Utilitaires & DB

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `ping` | — | `&'static str` ("pong") |
| `init_db` | `state: DbState` | `Result<(), String>` |

### Auth Passkey (WebAuthn)

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `passkey_register_start` | `state: WebauthnState` | `Result<CreationChallengeResponse, String>` |
| `passkey_register_finish` | `reg_id: String, response: RegisterPublicKeyCredential, state: WebauthnState, db: DbState` | `Result<JsonValue, String>` |
| `passkey_auth_start` | `state: WebauthnState, db: DbState` | `Result<RequestChallengeResponse, String>` |
| `passkey_auth_finish` | `auth_id: String, response: PublicKeyCredential, state: WebauthnState, db: DbState` | `Result<JsonValue, String>` |

### Établissements

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `etablissement_list` | `state: DbState` | `Result<Vec<Etablissement>, String>` |
| `etablissement_get` | `id: i64, state: DbState` | `Result<Etablissement, String>` |
| `etablissement_create` | `denomination: String, statut_juridique?: String, ..., state: DbState` | `Result<i64, String>` |
| `etablissement_update` | `id: i64, denomination: String, ..., state: DbState` | `Result<(), String>` |
| `etablissement_delete` | `id: i64, state: DbState` | `Result<(), String>` |

### Travailleurs

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `travailleur_list` | `state: DbState` | `Result<Vec<Travailleur>, String>` |
| `travailleur_get` | `id: i64, state: DbState` | `Result<Travailleur, String>` |
| `travailleur_create` | `etablissement_id: i64, nom: String, prenom: String, ..., state: DbState` | `Result<i64, String>` |
| `travailleur_update` | `id: i64, etablissement_id: i64, nom: String, prenom: String, ..., state: DbState` | `Result<(), String>` |
| `travailleur_delete` | `id: i64, state: DbState` | `Result<(), String>` |
| `travailleur_import_excel_analyser` | `etablissement_id: i64` (choix du `.xlsx` ou `.xls` par le dialogue natif) | `Result<Option<ApercuImportTravailleurs>, String>` (`None` si annulé ; rien n'est écrit) |
| `travailleur_import_excel_appliquer` | `jeton: String, etablissement_id: i64, attendus: usize` | `Result<usize, String>` (analyse refaite, une transaction) |
| `travailleur_import_excel_abandonner` | — | `Result<(), String>` |
| `travailleur_import_excel_modele` | — (dialogue d'enregistrement natif) | `Result<bool, String>` (`false` si annulé) |

### Habilitation

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `habilitation_compute` | `travailleur_id: i64, state: DbState` | `Result<HabilitationStatus, String>` |

Retourne `HabilitationStatus { statut: "validee" \| "partielle" \| "non_validee", details: HabilitationDetails }`.

### Appareils

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `appareil_list` | `state: DbState` | `Result<Vec<Appareil>, String>` |
| `appareil_get` | `id: i64, state: DbState` | `Result<Appareil, String>` |
| `appareil_create` | `etablissement_id: i64, designation: String, ..., state: DbState` | `Result<i64, String>` |
| `appareil_update` | `id: i64, etablissement_id: i64, designation: String, ..., state: DbState` | `Result<(), String>` |
| `appareil_delete` | `id: i64, state: DbState` | `Result<(), String>` |

`appareil_create` / `appareil_update` reçoivent `date_mise_en_service` (AAAA-MM-JJ, facultative, jamais future) ; `annee_mise_en_service` en est déduite.

### Maintenances et VT interne (lot H)

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `panne_list` / `preventive_list` | — | `Result<Vec<Panne \| MaintenancePreventive>, String>` |
| `panne_create` / `panne_update` | `appareil_id` (création) ou `id`, `type_panne`, `date_panne`, `constat` | `Result<i64 \| (), String>` |
| `preventive_create` / `preventive_update` | `appareil_id` ou `id`, `date_maintenance`, `constat?`, `intervenant?` | `Result<i64 \| (), String>` |
| `panne_delete` / `preventive_delete` | `id` | `Result<(), String>` (documents joints supprimés) |
| `vt_interne_grille_list` | — | `Result<Vec<VtInterneGrille>, String>` |
| `vt_interne_grille_create` | `appareil_id`, `grille`, `observations: Option<String>` | `Result<i64, String>` (crée la vérification `annuelle_interne` et sa grille ; observations facultatives, 2 000 caractères au plus) |
| `vt_interne_grille_update` | `verification_id`, `grille`, `observations: Option<String>` | `Result<(), String>` (un item resté AR garde sa réalisation ; les observations sont remplacées : `null` ou vide les efface, notes d'import comprises) |
| `vt_interne_ar_fait` | `item_id`, `date`, `commentaire?` | `Result<(), String>` |
| `vt_interne_pdf_enregistrer` | `verification_id`, `nom_fichier`, `file_b64` | `Result<bool, String>` (boîte d'enregistrement ; `false` si annulée ; contenu PDF vérifié) |
| `document_save_as` | `id` | `Result<bool, String>` (« Enregistrer sous… » ; `false` si annulé) |

Toutes commencent par `ensure_authenticated` ; création, modification et suppression écrites dans `journal_acces` (identifiants seulement). `habilitation_alerte_propagate` accepte aussi `controle_qualite`, `vt_interne` et `vt_externe` (délais par établissement, 1 à 120 mois).

### Sauvegardes chiffrées (lot S, format `PCREXP03`)

La fenêtre n'échange jamais le contenu d'une sauvegarde en une fois : seulement un identifiant
(32 caractères hexadécimaux, jamais un chemin) et des tranches du fichier **chiffré**. Fichiers en
cours dans `sauvegardes-en-cours/` du dossier de l'application (chiffrés, `0600`), supprimés à la
fermeture, à l'opération suivante, au démarrage et par la réinitialisation. Détails du format :
[security.md](./security.md#sauvegardes-par-morceaux--pcrexp03-lot-s-07122026).

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `data_export_encrypted` | — | `{ code, fichier, taille, documents_manquants, documents_trop_volumineux, documents_exclus }` (sauvegarde écrite au fil de l'eau dans le dossier de l'application) |
| `save_export_file` | `fichier`, `dest_path` | chemin enregistré (recopie au fil de l'eau, enregistrement sûr du lot Q) |
| `data_export_abandonner` | `fichier` | sauvegarde préparée supprimée |
| `data_import_fichier_debut` | — | identifiant du fichier transmis (fichiers d'import précédents supprimés) |
| `data_import_fichier_ajouter` | `fichier`, `morceau` (base64, 16 Mo au plus avant encodage) | ajout en fin de fichier |
| `data_import_fichier_abandonner` | `fichier` | fichier transmis supprimé |
| `data_import_analyser` | `fichier`, `code` | conflits (rien n'est écrit ; fichier lu en entier et authentifié) |
| `data_import_encrypted` | `fichier`, `code`, choix… | rapport d'import (tout ou rien ; fichier transmis supprimé après un import réussi) |

Toutes commencent par `ensure_authenticated` ; la dérivation Argon2id et la lecture se font sur un
fil bloquant sans le verrou de la base, la session est revérifiée ensuite et pendant la lecture.

### Historique des contrôles (lot R)

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `historique_controles` | `appareil_id: Option<i64>` (`null` : tous) | `Result<HistoriqueControles, String>` : appareils (par désignation), CQ, VT, grilles, pannes, préventives (par appareil puis du plus récent au plus ancien) et les seuls documents de ces lignes, en un appel (lecture seule) ; pour un appareil, grilles et documents sont filtrés en SQL (`vt_interne::lister_grilles_appareil`) |
| `historique_pdf_enregistrer` | `nom_fichier`, `file_b64` | `Result<bool, String>` (boîte d'enregistrement ; `false` si annulée ; en-tête `%PDF-` et 20 Mo au plus vérifiés ; aucun fichier temporaire ; journal : `LECTURE historique_pdf`, sans contenu) |

Les deux commencent par `ensure_authenticated` et passent par `state.get()?`. Un appareil supprimé n'a plus d'historique (ON DELETE CASCADE). Aucune migration.

### Formation aux appareils (lot G)

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `formation_set` | `travailleur_ids: Vec<i64>, appareil_id: i64, date_formation: String` | `Result<(), String>` (tout ou rien ; assigne l'appareil s'il ne l'est pas ; remplace la date) |
| `formation_delete` | `travailleur_id: i64, appareil_id: i64` | `Result<(), String>` |
| `formation_list_for_travailleur` | `travailleur_id: i64` | `Result<Vec<FormationAppareil>, String>` (appareils retirés compris) |
| `formation_list_for_appareil` | `appareil_id: i64` | `Result<Vec<AffectationFormation>, String>` (travailleurs affectés, date ou `null` ; puis formés non affectés, `affecte: false`) |
| `formation_a_former` | — | `Result<Vec<AFormer>, String>` (appareils assignés sans date) |
| `formation_count_for_appareil` | `appareil_id: i64` | `Result<i64, String>` (formations supprimées avec l'appareil) |

### Évaluations (lot F)

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `evaluation_create` | `travailleur_id, date_evaluation, items: Vec<{code, cotation}>, brouillon` | `Result<Evaluation, String>` |
| `evaluation_update` | `id, date_evaluation, items, brouillon` | `Result<Evaluation, String>` |
| `evaluation_delete` | `id` | `Result<(), String>` |
| `evaluation_list_for_travailleur` | `travailleur_id` | `Result<Vec<Evaluation>, String>` (plus récente d'abord) |
| `evaluation_dernieres` | — | `Result<Vec<EvaluationResume>, String>` (dernière évaluation terminée de chaque travailleur) |
| `evaluation_pdf_enregistrer` | `evaluation_id, nom_fichier, file_b64` | `Result<bool, String>` (boîte d'enregistrement ; `false` si annulée ; refusé pour un brouillon ou un contenu non PDF) |
| `etablissement_logo_get` / `_set` / `_delete` | `etablissement_id` (+ `file_b64`) | logo PNG/JPEG, 512 Ko et 4000 × 4000 px au plus |

Toutes commencent par `ensure_authenticated` ; création, modification et suppression d'une évaluation sont écrites dans `journal_acces`.

### Vérifications techniques

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `verification_list` | `state: DbState` | `Result<Vec<VerificationTechnique>, String>` |
| `verification_get` | `id: i64, state: DbState` | `Result<VerificationTechnique, String>` |
| `verification_create` | `appareil_id: i64, type_: String, date_realisation: String, ..., state: DbState` | `Result<i64, String>` |
| `verification_update` | `id: i64, appareil_id: i64, type_: String, ..., state: DbState` | `Result<(), String>` |
| `verification_delete` | `id: i64, state: DbState` | `Result<(), String>` |

### Contrôles qualité

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `controle_qualite_list` | `state: DbState` | `Result<Vec<ControleQualite>, String>` |
| `controle_qualite_get` | `id: i64, state: DbState` | `Result<ControleQualite, String>` |
| `controle_qualite_create` | `appareil_id: i64, type_: String, date_echeance: String, statut: String, ..., state: DbState` | `Result<i64, String>` |
| `controle_qualite_update` | `id: i64, appareil_id: i64, type_: String, ..., state: DbState` | `Result<(), String>` |
| `controle_qualite_delete` | `id: i64, state: DbState` | `Result<(), String>` |

### Documents

| Commande | Entrée | Sortie |
|----------|--------|--------|
| `document_list` | `state: DbState` | `Result<Vec<Document>, String>` |
| `document_get` | `id: i64, state: DbState` | `Result<Document, String>` |
| `document_upload` | `app_handle: AppHandle, entity_type: String, entity_id: i64, type_document: String, nom_fichier: String, source_path: String, state: DbState` | `Result<Document, String>` |
| `document_delete` | `id: i64, state: DbState` | `Result<(), String>` |

## Auth Passkey

**Registration flow** :
1. `passkey_register_start()` → génère défi WebAuthn, stocke état en mémoire avec UUID `reg_id`
2. Client effectue opération biométrique/PIN
3. `passkey_register_finish(reg_id, response)` → vérifie, sérialise credential en JSON, insère en DB table `passkey` (colonnes : `credential_id` base64, `public_key` JSON, `sign_count`, `label`)

**Authentication flow** :
1. `passkey_auth_start()` → charge credentials de DB, génère défi, stocke état avec UUID `auth_id`
2. Client effectue opération biométrique/PIN
3. `passkey_auth_finish(auth_id, response)` → vérifie challenge, met à jour `sign_count` et `last_used_at` en DB

État intermédiaire : stocké en mémoire dans `WebauthnState` (HashMaps), généré par session WebAuthn, nettoyé après consommation.

## Gestion d'erreurs

À la frontière IPC (Tauri) : `Result<T, String>` — erreurs sérialisées JSON.

Internes :
- Erreurs DB : `rusqlite::Error` → `.map_err(|e| e.to_string())`
- Erreurs WebAuthn : `webauthn_rs::WebauthnError` → `.map_err(|e| e.to_string())`
- Erreurs contextualisées : `anyhow::Error` (avec `.context()`)
- Erreurs métier : `thiserror::Error` derive sur enums si besoin

Pas de panic en mode production — conversions String systématiques.

## Liens

- [database.md](./database.md) — schéma, tables, vues, migrations
- [frontend.md](./frontend.md) — intégration API via wrapper `api.ts`
- [security.md](./security.md) — WebAuthn, isolation d'état, SQLCipher
