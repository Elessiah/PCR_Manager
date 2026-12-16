# Base de données

## Aperçu

La base de données PCR Manager est une base SQLite chiffrée via **SQLCipher** avec AES-256. Le fichier `pcr.db` est stocké dans le répertoire local de l'application (`AppLocalDataDir`), résolu dynamiquement selon la plateforme (Windows : `AppData/PCR Manager/`, macOS : équivalent standard). L'accès à la connexion est synchronisé via un `Mutex`.

Les PRAGMA essentiels sont activés au schéma :
- `PRAGMA foreign_keys = ON` : applique les contraintes de clés étrangères
- `PRAGMA journal_mode = WAL` : Write-Ahead Logging pour performance et concurrence

## Migrations

Les migrations sont gérées par `run_migrations()` (`src-tauri/src/db.rs`) : `src/schema.sql` (idempotent, `IF NOT EXISTS`) est exécuté à chaque ouverture, puis les migrations numérotées s'appliquent selon `PRAGMA user_version`, chacune dans sa transaction. Une migration appliquée ne se modifie jamais : on en ajoute une nouvelle.

| Version | Contenu |
|---------|---------|
| 1 | `competence_travailleur.competence_ref_id` en `ON DELETE CASCADE` (recréation de la table). Table supprimée par la migration 9 : sans effet depuis, seule la version avance. |
| 2 | Colonnes `delai_alerte_*` de `habilitation` + table `habilitation_config` |
| 3 | Nettoyage des CQ internes en double créés par l'ancien formulaire (jamais un contrôle réalisé) |
| 4 | Statut ⇔ date des CQ hérités (`normaliser_statuts_cq`) : « Réalisé » sans date d'un interne du cycle courant, sur un jalon du trigger libre → `planifie` (observation « Ancienne saisie « Réalisé » sans date… » si vide), date passée sans statut → `realise`, `en_retard` avant l'échéance → `planifie`. Cas ambigus laissés tels quels et listés dans le journal (`[migration 4]`). Même normalisation en fin d'import, limitée aux lignes importées. |

Les évolutions de schéma suivantes sont appliquées par `run_migrations()` (db.rs) selon `PRAGMA user_version` :

| Version | Contenu |
|---------|---------|
| 5 | `etablissement` : colonnes `numero_enregistrement`, `enregistrement_date_echeance`, `irsn_date_envoi`, `irsn_date_echeance` (ajoutées seulement si absentes : sans effet sur une base neuve créée par `schema.sql`, aucune perte de données). Appliquée après la migration 4 ; `user_version` ne passe à 5 que si la base est en version 4. |
| 6 | Dates enregistrées dans un ancien format (versions antérieures, fichiers importés : « 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 »…) réécrites en ISO `AAAA-MM-JJ` (avec une heure, même suivie d'un fuseau « …T23:00:00Z », la date écrite est gardée : aucun calcul de fuseau, résultat identique quel que soit le fuseau du Mac, et date affichée avant la migration) dans toutes les colonnes de date (`COLONNES_DATES` dans db.rs : établissement, travailleur, habilitation, compétences, vérifications, contrôles qualité ; jamais les horodatages `created_at` / `updated_at`), par `convertir_dates_heritees` avec la règle unique `date_heritee_en_iso` (export_import.rs : `date_enregistree_iso` + `validate_date`). Une valeur déjà ISO, vide, NULL, non textuelle, illisible ou impossible (31/02, année hors 1900–2200) n'est jamais modifiée ni effacée ; seul le nombre de valeurs laissées par colonne est écrit dans le journal (`[migration 6]`, aucune valeur). `updated_at` est conservé (triggers retirés et recréés à l'identique dans la transaction). Les contrôles qualité dont une date a été convertie, et les internes des externes d'un appareil dont un externe a été converti (leur jalon et l'externe de référence du cycle dépendent de son échéance), repassent par `normaliser_statuts_cq_portee` (règles de la migration 4, limitées à ces lignes : la migration 4 n'avait pas pu lire leurs dates). Une compétence désactivée (`validated = 0`) dont la péremption convertie est à venir est revalidée seulement si la valeur écrite passait pour atteinte en comparaison de texte (`desactivee_par_comparaison_texte` : « 15/03/2027 » ≤ « 2026-12-01 ») : les anciennes versions la désactivaient à tort ; « 30/12/2027 » ou « 2027/03/15 » n'ont jamais été lues atteintes, une telle compétence désactivée l'a été pour une autre raison et reste désactivée (une invalidation à la main efface la péremption). Une compétence sans date de validation lisible et atteinte n'est jamais revalidée (`validation_atteinte`). Seule une vraie heure (`HH:MM[:SS[.f]]` ou fraction après une virgule, `AM`/`PM` facultatif, fuseau facultatif `Z`, `UTC`, `GMT` ou `±HH[[:]MM]`, chacun précédé au plus d'une espace) peut suivre la date : « 2016-11-02 2e passage » est illisible, laissée entière ; une valeur de plus de 64 caractères (blancs autour retirés) est illisible. La conversion s'exécute dans un point de sauvegarde (erreur : tout annulé, triggers restaurés). Idempotente ; `user_version` passe à 6 si la base est en version 5. L'import applique la même règle à toutes les dates du fichier dès sa lecture (`normaliser_dates_fichier`, analyse comprise, compétences désactivées à tort revalidées de même), une valeur illisible restant traitée comme avant. |
| 7 | `travailleur` : colonne `numero_dosimetrie_operationnelle` (n° attribué au travailleur par l'application de dosimétrie opérationnelle, lot E), ajoutée seulement si absente (sans effet sur une base neuve, aucune perte de données). `user_version` passe à 7 si la base est en version 6. |
| 8 | Lot F : compétences générales remplacées par l'évaluation des compétences par grille. Table `competence_travailleur_general` supprimée, compétences `propre_appareil = 0` supprimées avec leurs liens `appareil_competence_ref` et `competence_travailleur` (décision de l'utilisateur : aucune compatibilité gardée). Tables `evaluation` / `evaluation_item` créées par `schema.sql`. `etablissement` : colonnes `logo` (BLOB) et `logo_mime` (`image/png` ou `image/jpeg`), ajoutées seulement si absentes. `user_version` passe à 8 si la base est en version 7. |
| 10 | Lot H : colonne `appareil.date_mise_en_service` (AAAA-MM-JJ, ajoutée si absente) ; table `document` reconstruite (ids et horodatages conservés) pour accepter les rapports PDF rattachés à `controle_qualite`, `verification`, `panne` et `preventive`. Tables `panne`, `maintenance_preventive`, `vt_interne_grille` et `vt_interne_item` créées par `schema.sql` ; délais de rappel `controle_qualite` (2 mois), `vt_interne` (1) et `vt_externe` (3) ajoutés à `habilitation_config`. `user_version` passe à 10 si la base est en version 9. |
| 11 | Lot T (plusieurs établissements) : table `etablissement_delai_alerte` créée par `schema.sql` et remplie pour chaque établissement par `completer_delais_etablissements` (copie des valeurs de `habilitation_config`, `INSERT OR IGNORE` : rien n'est écrasé ni supprimé). `habilitation_config` reste en base comme modèle des établissements créés ensuite. `user_version` passe à 11 si la base est en version 10. |
| 12 | Lot W2 (rappel de sauvegarde) : table `sauvegarde_suivi` (une ligne : date de la dernière sauvegarde chiffrée enregistrée, compteur d'écritures et sa valeur à cette sauvegarde) et trigger `trg_sauvegarde_suivi_modification` créés par `schema.sql` ; ligne initiale `(1, NULL, 0, 0)` insérée si absente. Aucune donnée existante modifiée. `user_version` passe à 12 si la base est en version 11. |
| 9 | Lot G : les compétences par appareil sont remplacées par une date de formation par couple (travailleur, appareil). Tables `competence_travailleur`, `appareil_competence_ref` et `competence_ref` supprimées sans conversion (décision de l'utilisateur, 05/12/2026 : aucun poste n'a encore de données). Table `formation_appareil` créée par `schema.sql`. `user_version` passe à 9 si la base est en version 8. |

## Tables

### passkey

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| credential_id | TEXT | NOT NULL UNIQUE | Identifiant WebAuthn |
| public_key | BLOB | NOT NULL | Clé publique du credential |
| sign_count | INTEGER | NOT NULL DEFAULT 0 | Compteur de signature |
| label | TEXT | | Étiquette optionnelle (ex: "MacBook de papa") |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| last_used_at | TEXT | | Timestamp de dernière utilisation |

Stocke un credential Passkey unique pour l'authentification de l'utilisateur.

### etablissement

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| denomination | TEXT | NOT NULL | Nom de l'établissement |
| statut_juridique | TEXT | | Forme juridique |
| siret | TEXT | CHECK(length = 14) | SIRET (14 chiffres) |
| adresse | TEXT | | Adresse physique |
| code_postal | TEXT | | Code postal |
| ville | TEXT | | Ville |
| telephone | TEXT | | Numéro de téléphone |
| email | TEXT | | Adresse e-mail |
| site_internet | TEXT | | URL du site web |
| kbis_chemin | TEXT | | Chemin relatif du K-bis |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| updated_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de mise à jour |
| numero_enregistrement | TEXT | | Numéro d'enregistrement (100 caractères max.) — migration 5 |
| enregistrement_date_echeance | TEXT | | Échéance du numéro d'enregistrement (ISO AAAA-MM-JJ) — migration 5 |
| irsn_date_envoi | TEXT | | Date d'envoi de l'inventaire IRSN (ISO) — migration 5 |
| irsn_date_echeance | TEXT | | Échéance de l'inventaire IRSN (ISO, par défaut envoi + 1 an, postérieure à l'envoi) — migration 5 |
| logo | BLOB | | Logo imprimé en en-tête des PDF (PNG ou JPEG, 512 Ko et 4000 × 4000 px au plus, type vérifié sur le contenu) — migration 8 |
| logo_mime | TEXT | CHECK(IN ('image/png', 'image/jpeg')) | Type du logo — migration 8 |

Les PDF joints (K-bis, numéro d'enregistrement, inventaire IRSN) sont dans la table `document` (`entity_type = 'etablissement'`, `type_document` = `kbis`, `enregistrement` ou `inventaire_irsn`). Les quatre colonnes ci-dessus ne sont jamais modifiées par `etablissement_create`. La fiche les envoie avec `etablissement_update` (paramètre `echeances`) : informations administratives et échéances sont validées avant toute écriture puis enregistrées dans une seule transaction. Sans ce paramètre, `etablissement_update` les laisse intactes ; `etablissement_update_echeances` ne modifie qu'elles. Un document joint n'est accepté que pour un `type_document` autorisé (`validators::valider_cible_document`) et une entité existante ; « Remplacer » ne retire que le document de la même entité et du même type.

Représente un établissement géré par l'utilisateur, avec ses informations de contact et documents.

### travailleur

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| etablissement_id | INTEGER | NOT NULL REFERENCES etablissement(id) ON DELETE CASCADE | Établissement rattaché |
| nom | TEXT | NOT NULL | Nom |
| prenom | TEXT | NOT NULL | Prénom |
| sexe | TEXT | CHECK(IN ('M', 'F', 'Autre')) | Sexe |
| date_naissance | TEXT | | Date de naissance |
| lieu_naissance | TEXT | | Lieu de naissance |
| pays_naissance | TEXT | | Pays de naissance |
| fonction | TEXT | CHECK(IN ('Cardiologue', 'Cardiologue_liberal', 'MERM', 'Infirmier')) | Fonction professionnelle |
| date_debut_activite | TEXT | | Date de début d'activité |
| categorie_reglementaire | TEXT | CHECK(IN ('A', 'B')) | Catégorie réglementaire |
| numero_adeli_rpps | TEXT | | Numéro ADELI/RPPS |
| email | TEXT | | Adresse e-mail |
| telephone | TEXT | | Numéro de téléphone |
| numero_securite_sociale | TEXT | | Numéro de sécurité sociale (sensible) |
| numero_porteur_dosimetrie_passive | TEXT | | N° du travailleur chez le fournisseur des dosimètres passifs (sensible) ; saisi sur la fiche ou à l'inscription à la dosimétrie passive ; au plus 50 caractères (une ancienne valeur plus longue reste enregistrable inchangée) ; à l'import, valeur invalide jamais reprise (laissée vide) ; travailleur déjà en base : repris seulement si la base n'en a pas (différent : signalé) |
| numero_suivi_medical | TEXT | | Numéro de suivi médical (sensible) |
| numero_dosimetrie_operationnelle | TEXT | | N° du travailleur dans l'application de dosimétrie opérationnelle (sensible, migration 7) ; saisi sur la fiche ou à l'inscription à la dosimétrie opérationnelle ; au plus 50 caractères ; exporté / importé (absent d'une ancienne sauvegarde : NULL ; valeur invalide jamais reprise ; travailleur déjà en base : repris seulement si la base n'en a pas, différent : signalé) |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| updated_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de mise à jour |

Professionnel rattaché à un établissement. Les colonnes sensibles (SSN, dosimétrie, suivi médical) sont chiffrées au niveau fichier par SQLCipher.

### habilitation

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| travailleur_id | INTEGER | NOT NULL UNIQUE REFERENCES travailleur(id) ON DELETE CASCADE | Travailleur (1:1) |
| dosimetrie_passive_date | TEXT | | Date d'inscription à la dosimétrie passive (NULL = non inscrit ; aucune échéance, lot E ; jamais dans le futur ; à l'import, reprise seulement si la base n'en a pas) |
| dosimetrie_operationnelle_date | TEXT | | Date d'inscription à la dosimétrie opérationnelle (NULL = non inscrit ; aucune échéance, lot E ; jamais dans le futur ; à l'import, reprise seulement si la base n'en a pas) |
| formation_rp_travailleurs_date | TEXT | | Date de formation (renouvellement 3 ans) |
| formation_rp_patients_date | TEXT | | Date de formation patients (renouvellement 7 ans) |
| visite_medicale_date | TEXT | | Date de visite médicale |
| updated_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de mise à jour |

Synthétise les autorisations d'un travailleur. Le statut (valide, expirant, expiré) est calculé dynamiquement ; seules les dates de complétion sont stockées. Les dosimétries n'ont pas d'échéance (lot E) : les colonnes `delai_alerte_dosimetrie_passive` / `delai_alerte_dosimetrie_op` et les lignes `dosimetrie_*` de `habilitation_config` sont conservées (anciennes bases, anciennes sauvegardes) mais ne sont plus lues ni écrites.

### etablissement_delai_alerte (lot T)

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| etablissement_id | INTEGER | NOT NULL REFERENCES etablissement(id) ON DELETE CASCADE | Établissement |
| item_type | TEXT | NOT NULL | Item (même liste que `habilitation_config`) |
| delai_alerte_mois | INTEGER | NOT NULL | Délai d'alerte par défaut de cet établissement |

Clé primaire (`etablissement_id`, `item_type`). Chaque établissement a ses propres délais d'alerte par défaut (habilitations et rappels des appareils) ; `habilitation_config` n'est plus que le modèle copié à la création d'un établissement (création, import, migration 11). Toutes les commandes de liste (travailleurs, appareils, vérifications, contrôles, maintenances, grilles VT, documents, formations à faire, dernières évaluations, historique) prennent l'`etablissement_id` actif et ne renvoient que ses données ; une affectation ou une formation entre deux établissements est refusée (et une ancienne, d'avant le lot T, est gardée mais n'apparaît dans aucun établissement). Supprimer un établissement (`etablissement_delete`) efface toutes ses données par `ON DELETE CASCADE` et ses documents (fichiers retirés après la validation de la transaction).

### sauvegarde_suivi (lot W2)

Une seule ligne (`id = 1`). `derniere_sauvegarde` : horodatage UTC (`AAAA-MM-JJ HH:MM:SS`) de la **préparation** de la dernière sauvegarde chiffrée enregistrée (`save_export_file` réussi, `commands::parametres::noter_sauvegarde`), NULL si aucune ; `modifications` : nombre de lignes créées, modifiées ou supprimées dans les tables de données (déclencheurs `trg_suivi_<table>_i/_u/_d` sur établissement, travailleur, habilitation, délais, appareils, affectations, formations, évaluations, vérifications, pannes, maintenances, grilles, contrôles qualité, documents : toute écriture compte, journalisée ou non ; une opération sur plusieurs lignes compte chaque ligne, sauf l'enregistrement d'une évaluation ou d'une grille de vérification interne avec ses items (création, modification, import) qui compte pour une seule écriture (`db::compter_une_ecriture`) ; les écritures automatiques de l'ouverture (premier établissement, délais d'alerte, démo) ne comptent pas (déclencheurs créés après elles, et recréés même si une migration échoue, si `sauvegarde_suivi` existe) ; toute nouvelle table doit être classée suivie ou technique (test `test_toute_table_est_suivie_ou_technique`), une table suivie absente est une erreur ; déclencheurs recréés à chaque ouverture par `db::creer_declencheurs_suivi` d'après `PRAGMA table_info` : une mise à jour ne compte que si une colonne autre que `updated_at` change, donc jamais en double avec les déclencheurs `updated_at` ; l'ancien déclencheur sur `journal_acces` est supprimé) ; `modifications_sauvegardees` : ce total au moment de la préparation de cette sauvegarde (écart = écritures non sauvegardées). Un fichier préparé plus tôt n'est compté que s'il est plus récent que la dernière sauvegarde notée. Import d'une sauvegarde chiffrée (`data_import_encrypted`, `commands::parametres::noter_import`, décision du 15/12/2026) : les lignes importées ne comptent pas (compteur remis à 0 : `modifications_sauvegardees = modifications`) et `derniere_sauvegarde` devient la date du fichier importé (`exported_at` en UTC ; illisible ou future : maintenant). Déclencheurs recréés après une migration échouée seulement si la table existe. Date et jours affichés en heure locale. La page Paramètres (`sauvegarde_etat`) affiche un rappel non bloquant après 30 jours ou 50 écritures. Jamais exportée ni importée (état du poste) ; aucune donnée personnelle.

### evaluation

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| travailleur_id | INTEGER | NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE | Travailleur évalué |
| date_evaluation | TEXT | NOT NULL | Date de l'évaluation (ISO AAAA-MM-JJ, jamais dans le futur) |
| grille | TEXT | NOT NULL | Version de la grille utilisée |
| brouillon | INTEGER | NOT NULL DEFAULT 0 CHECK(IN (0, 1)) | Brouillon (items non tous cotés) |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| UNIQUE(travailleur_id, date_evaluation) | | | Deux évaluations du même travailleur à la même date sont refusées |

Évaluation des compétences par grille (lot F, migration 8). Exigée pour tout travailleur ayant au moins un appareil : la dernière évaluation terminée (les brouillons ne comptent nulle part) donne le résultat « Habilité au poste » (tous les items « A ») ou « Non habilité au poste : n items à acquérir ». Création, modification et suppression sont écrites dans `journal_acces`. Exportée et importée dans les sauvegardes chiffrées (clé d'import : travailleur + date).

### evaluation_item

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| evaluation_id | INTEGER | NOT NULL REFERENCES evaluation(id) ON DELETE CASCADE | Évaluation |
| code | TEXT | NOT NULL | Code de l'item de la grille |
| section | TEXT | NOT NULL | Section de la grille (libellé gardé tel qu'évalué) |
| libelle | TEXT | NOT NULL | Libellé de l'item (gardé tel qu'évalué) |
| ordre | INTEGER | NOT NULL | Ordre d'affichage |
| cotation | TEXT | NOT NULL CHECK(IN ('A', 'E', 'N', 'NV')) | Acquis / En cours / Non acquis / Non vu |
| UNIQUE(evaluation_id, code) | | | |

Cotations d'une évaluation : 14 items en 3 sections pour une évaluation terminée, un sous-ensemble pour un brouillon.

### appareil

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| etablissement_id | INTEGER | NOT NULL REFERENCES etablissement(id) ON DELETE CASCADE | Établissement propriétaire |
| designation | TEXT | NOT NULL | Nom de l'appareil |
| marque | TEXT | | Marque fabricante |
| modele | TEXT | | Modèle |
| numero_serie | TEXT | | Numéro de série |
| type | TEXT | CHECK(IN ('Fixe', 'Deplacable')) | Type (fixe ou déplaçable) |
| annee_mise_en_service | INTEGER | | Année de mise en service, déduite par le backend de `date_mise_en_service` (le formulaire ne la demande plus) |
| date_mise_en_service | TEXT | | Date de mise en service (AAAA-MM-JJ, jamais dans le futur ; lot H, migration 10). Sans contrôle saisi : 1ʳᵉ VT interne à +1 an, VT externe à +3 ans, CQ externe à +12 mois |
| lieu_utilisation | TEXT | | Localisation |
| utilisation_partagee | INTEGER | NOT NULL DEFAULT 0 CHECK(IN (0, 1)) | Utilisé par plusieurs travailleurs |
| tension_nominale_kv | REAL | | Tension nominale (kV) |
| intensite_maximale_ma | REAL | | Intensité maximale (mA) |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| updated_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de mise à jour |

Équipement radiologique rattaché à un établissement, avec caractéristiques techniques.

### formation_appareil

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| travailleur_id | INTEGER | NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE | Travailleur formé |
| appareil_id | INTEGER | NOT NULL REFERENCES appareil(id) ON DELETE CASCADE | Appareil |
| date_formation | TEXT | NOT NULL | Date de la formation à l'appareil (ISO AAAA-MM-JJ, jamais dans le futur) |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |
| UNIQUE(travailleur_id, appareil_id) | | | Une seule date par couple : une nouvelle saisie remplace la précédente |

Formation d'un travailleur à un appareil (lot G, migration 9), sans échéance. Tout appareil assigné (`travailleur_appareil`) sans ligne ici est « À former » et rend l'habilitation « Partielle » (`formations_ok`). Enregistrer une formation pour un appareil non assigné l'assigne au travailleur (affectation écrite dans `journal_acces`) ; retirer l'appareil garde la date. Supprimée avec le travailleur ou l'appareil (la suppression et chaque formation emportée sont écrites dans `journal_acces`, dans la transaction de la suppression : si le journal ne peut pas être écrit, rien n'est supprimé). Saisie, modification et effacement écrits dans `journal_acces` (identifiants seulement, même transaction : pas d'écriture sans sa trace). Exportée et importée dans les sauvegardes chiffrées (`formations_appareils`, clé d'import : travailleur + appareil).

### verification_technique

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| appareil_id | INTEGER | NOT NULL REFERENCES appareil(id) ON DELETE CASCADE | Appareil inspecté |
| type | TEXT | NOT NULL CHECK(IN ('annuelle_interne', 'triennale_externe')) | Type de vérification |
| date_realisation | TEXT | NOT NULL | Date d'exécution |
| realise_par | TEXT | | Responsable de l'inspection |
| organisme | TEXT | | Organisme certificateur |
| observations | TEXT | | Notes d'inspection |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |

Vérifie l'état technique annuel (interne) ou triennal (externe) d'un appareil. Une seule VT interne par appareil et par jour. Une VT interne est saisie avec la grille (`vt_interne_grille`) ou en saisie simple (date + rapport PDF facultatif). Création, modification et suppression écrites dans `journal_acces` (identifiants seulement).

### vt_interne_grille / vt_interne_item (lot H)

Grille d'une VT interne (`verification_id` clé primaire, `ON DELETE CASCADE`) : intervenant, salle, détecteur (marque, type, numéro, date d'étalonnage), réglages (distance, kV > 0, mA > 0, mode), quatre débits de dose en µSv/h (≥ 0) ; tout est obligatoire. `vt_interne_item` : une cotation `C` / `NC` / `AR` par item (`UNIQUE(verification_id, code)`, 8 items). Un item `AR` est clos par `ar_fait_le` (date, ni future ni avant la vérification) et `ar_commentaire` facultatif, ou par la VT interne suivante.

### panne / maintenance_preventive (lot H)

`panne` : `type_panne` (100 caractères au plus), `date_panne` (jamais future), `constat` obligatoire (2000 au plus) ; plusieurs pannes le même jour permises. `maintenance_preventive` : `date_maintenance` obligatoire, `constat` et `intervenant` facultatifs. Toutes deux `ON DELETE CASCADE` sur l'appareil, sans effet sur son statut ; création, modification et suppression écrites dans `journal_acces` (identifiants seulement). Exportées et importées dans la sauvegarde chiffrée v4 (clé d'import : appareil + date, + type de panne sans casse ni blancs ; différence : valeur de ce poste gardée par défaut).

### controle_qualite

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| appareil_id | INTEGER | NOT NULL REFERENCES appareil(id) ON DELETE CASCADE | Appareil contrôlé |
| type | TEXT | NOT NULL CHECK(IN ('externe', 'partiel_interne', 'complet_interne')) | Type de contrôle |
| date_realisation | TEXT | | Date d'exécution (NULL si planifié) |
| date_echeance | TEXT | NOT NULL | Date cible |
| controle_externe_id | INTEGER | REFERENCES controle_qualite(id) | Contrôle parent (pour internes) |
| organisme | TEXT | | Organisme testeur |
| realise_par | TEXT | | Responsable |
| statut | TEXT | NOT NULL DEFAULT 'planifie' CHECK(IN ('planifie', 'realise', 'en_retard')) | État |
| observations | TEXT | | Observations |
| created_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp de création |

Contrôle de qualité avec suivi de l'état. Insertion d'un contrôle `externe` déclenche le trigger `trg_generer_cq_internes`.

### document

| Nom | Type | Contraintes | Description |
|-----|------|-------------|-------------|
| id | INTEGER | PRIMARY KEY AUTOINCREMENT | Identifiant unique |
| entity_type | TEXT | NOT NULL CHECK(IN ('etablissement', 'travailleur', 'appareil', 'controle_qualite', 'verification', 'panne', 'preventive')) | Type d'entité |
| entity_id | INTEGER | NOT NULL | Identifiant de l'entité |
| type_document | TEXT | NOT NULL | Classification (ex: 'kbis', 'formation', 'controle') |
| nom_fichier | TEXT | NOT NULL | Nom du fichier |
| chemin_relatif | TEXT | NOT NULL | Chemin relatif dans AppData |
| uploaded_at | TEXT | NOT NULL DEFAULT (datetime('now')) | Timestamp d'ajout, en UTC (converti en date locale à l'affichage) |

Indexe les documents téléchargés (PDFs, certifications, etc.) avec chemins relatifs au répertoire de l'application. Lot H : un rapport PDF par contrôle ou maintenance (`type_document` = `rapport`, ou `bon_intervention` pour une panne), remplaçable ; sans rapport, l'action « Rapport manquant » apparaît. Supprimer un appareil, un contrôle ou une maintenance supprime ses lignes `document` et leurs fichiers. Tous les documents sont inclus dans la sauvegarde chiffrée (v4).

## Vues

### v_prochaine_verification

Expose les échéances de vérification technique par appareil et type :

```sql
SELECT
    vt.appareil_id,
    vt.type,
    MAX(vt.date_realisation) AS derniere_date,
    CASE vt.type
        WHEN 'annuelle_interne'   THEN date(MAX(vt.date_realisation), '+1 year')
        WHEN 'triennale_externe'  THEN date(MAX(vt.date_realisation), '+3 years')
    END AS prochaine_echeance
FROM verification_technique vt
GROUP BY vt.appareil_id, vt.type
```

Champs : `appareil_id`, `type`, `derniere_date`, `prochaine_echeance`.

## Triggers

### Mise à jour automatique de `updated_at`

Quatre triggers maintiennent l'horodatage ISO 8601 sur UPDATE :

```sql
CREATE TRIGGER trg_etablissement_updated
    AFTER UPDATE ON etablissement
    BEGIN
        UPDATE etablissement SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER trg_travailleur_updated
    AFTER UPDATE ON travailleur
    BEGIN
        UPDATE travailleur SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER trg_appareil_updated
    AFTER UPDATE ON appareil
    BEGIN
        UPDATE appareil SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER trg_habilitation_updated
    AFTER UPDATE ON habilitation
    BEGIN
        UPDATE habilitation SET updated_at = datetime('now') WHERE id = NEW.id;
    END;
```

### Génération automatique des contrôles qualité internes

À l'insertion d'un contrôle `externe`, le trigger `trg_generer_cq_internes` crée trois contrôles `partiel_interne` et `complet_interne` aux écheances J+90, J+180, J+270 :

```sql
CREATE TRIGGER trg_generer_cq_internes
    AFTER INSERT ON controle_qualite
    WHEN NEW.type = 'externe'
    BEGIN
        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             date(NEW.date_echeance, '+3 months'), NEW.id, 'planifie');

        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'complet_interne',
             date(NEW.date_echeance, '+6 months'), NEW.id, 'planifie');

        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             date(NEW.date_echeance, '+9 months'), NEW.id, 'planifie');
    END;
```

## Conventions

**Dates** — Format ISO 8601 en TEXT (`YYYY-MM-DD` ou `YYYY-MM-DDTHH:MM:SSZ`). Générées via `datetime('now')`.

**Booléens** — Représentés par INTEGER 0 (faux) ou 1 (vrai), validés par CHECK.

**Clés primaires** — `INTEGER PRIMARY KEY AUTOINCREMENT` sur toutes les tables.

**Clés étrangères** — `ON DELETE CASCADE` systématique pour les entités enfants (travailleur → établissement, appareil → établissement, etc.). Seul `controle_externe_id` dans `controle_qualite` est sans CASCADE (auto-référence optionnelle).

## Chiffrement

La base est sécurisée via **SQLCipher** avec AES-256. La clé est définie à l'ouverture de la connexion (`db.rs` ligne 24) via `PRAGMA key = 'CHANGEME_DEV_KEY'`. En production, cette clé doit être dérivée depuis les credentials de l'utilisateur (voir [security.md](./security.md) pour les détails d'authentification Passkey et dérivation de clé).

Les données sensibles de la table `travailleur` (SSN, numéros de dosimétrie, suivi médical) sont chiffrées au niveau du fichier `.db` par SQLCipher ; aucun chiffrement applicatif supplémentaire n'est requis.

## Liens

- [backend.md](./backend.md) — Commandes Tauri et opérations de base de données
- [security.md](./security.md) — Authentification Passkey, gestion des clés, conformité
