# Sécurité

Ce document décrit les principes, mécanismes et bonnes pratiques de sécurité mis en place dans PCR Manager pour protéger les données sensibles de radioprotection.

## Principes

PCR Manager est une application entièrement locale, sans transmission réseau. Les données utilisateur ne quittent jamais le poste de travail. L'accès à l'application est contrôlé par authentification Passkey WebAuthn (biométrie ou PIN système), et la base de données est chiffrée au repos en AES-256 via SQLCipher. Chaque couche de protection s'appuie sur des primitives cryptographiques éprouvées et des mécanismes du système d'exploitation.

## Modèle de menace

| Menace | Mitigation |
|--------|-----------|
| Accès non autorisé à l'application | Passkey WebAuthn avec biométrie ou PIN système |
| Lecture du fichier `.db` en cas d'accès physique au disque | Chiffrement AES-256 via SQLCipher |
| Fuite réseau ou interception des données | Règle réseau (07/12/2026) : aucune bibliothèque récupérée sur le réseau, aucune donnée sensible envoyée, fonctionnement hors ligne ; réseau limité à la communication avec des appareils vérifiés utilisant les applications du système PCR Manager (envois réduits au minimum) et à l'authentification. Aujourd'hui aucun port n'est ouvert ; seul usage prévu : la saisie depuis le téléphone (lot P, conçu, pas encore implémenté), voir [saisie-telephone.md](./saisie-telephone.md) |
| Perte de données utilisateur | Sauvegardes manuelles du répertoire AppData ou export chiffré (Phase 2) |
| Accès physique au Mac sans le code (réinitialisation, lot L) | Peut **effacer** toutes les données (« Code perdu ? Réinitialiser l'application », mot `EFFACER`), jamais les **lire** ; décision de l'utilisateur (06/12/2026) : aucune autre protection, la confirmation évite seulement une erreur de manipulation |

## Authentification — Passkey WebAuthn

PCR Manager utilise la crate `webauthn-rs` version 0.5 (feature `danger-allow-state-serialisation`) pour l'implémentation côté serveur Tauri des flows WebAuthn standard.

### Flow d'enregistrement

L'enregistrement d'une Passkey suit deux étapes :

1. **Démarrage** : la commande `passkey_register_start` génère un défi (UUID utilisateur aléatoire) et retourne une `CreationChallengeResponse` que l'authenticateur traite.
2. **Finition** : la commande `passkey_register_finish` reçoit la réponse signée de l'authenticateur, vérifie la signature via `finish_passkey_registration`, et persiste le credential sérialisé en JSON dans la table `passkey` (colonnes : `credential_id`, `public_key`, `sign_count`, `label`, `created_at`).

L'état intermédiaire d'enregistrement (défis non consommés) est conservé en mémoire dans une `HashMap<String, PasskeyRegistration>` indexée par UUID (`reg_id`), valide pour une seule tentative. Cette sérialisation en mémoire (feature `danger-allow-state-serialisation`) est acceptable car l'état est volatil et consommé rapidement.

### Flow d'authentification

L'authentification se déroule en deux temps :

1. **Démarrage** : la commande `passkey_auth_start` charge tous les credentials de la table `passkey`, les désérialise, et invoque `start_passkey_authentication` pour générer un défi multi-credential.
2. **Finition** : la commande `passkey_auth_finish` reçoit la réponse signée, la vérifie via `finish_passkey_authentication`, et met à jour le `sign_count` et le timestamp `last_used_at` du credential utilisé.

L'état intermédiaire d'authentification est conservé en mémoire dans une `HashMap<String, PasskeyAuthentication>` indexée par UUID (`auth_id`), valide pour une seule tentative.

## Chiffrement de la base

La base SQLite est chiffrée au repos en AES-256 via SQLCipher (crate `rusqlite` 0.31, feature `bundled-sqlcipher-vendored-openssl`). SQLCipher fournit un chiffrement transparent : toutes les pages du fichier `.db` sont chiffrées et déchiffrées automatiquement. À chaque ouverture de la base de données, la clé est appliquée immédiatement via `PRAGMA key` avant d'accéder à toute table, sans intervention de l'utilisateur.

**Dérivation de la clé** : actuellement en phase de développement, la clé est statique. En production, elle devra être dérivée de manière sécurisée (voir section Bonnes pratiques opérationnelles).

## Trousseau macOS : une seule demande d'accès par connexion (lot I)

Module `src-tauri/src/keychain.rs`. En mode legacy et en mode TOTP, la clé SQLCipher et le secret
TOTP sont rangés dans **un seul élément** du trousseau : service `PCRManager`, compte `secrets_v2`,
contenu JSON `{"db_key": …, "totp_secret": …}`. Même API (`keyring`) et donc même classe
d'accessibilité et même liste de contrôle d'accès que les anciens éléments.

- **Lecture unique** : l'élément est lu au plus une fois par connexion puis gardé en mémoire
  (`Keychain`, état Tauri) ; le verrou est tenu pendant la lecture, deux appels simultanés ne
  provoquent qu'une demande. Les secrets sont effacés de la mémoire (`zeroize`) à la déconnexion
  et au verrouillage automatique quand la base est refermée (modes protégés) et à la libération.
  Ils ne sont jamais journalisés (`Debug` masqué, erreurs `keyring` sans le contenu), jamais
  renvoyés au frontend ni écrits sur disque.
- **Présence du TOTP sans lecture** : un fichier marqueur non secret `totp_actif` (dossier de
  l'application) indique qu'il faut demander le code ; l'ouverture de l'app ne lit alors pas le
  trousseau. Le marqueur ne vaut jamais « pas de TOTP » : s'il manque, l'élément est lu et son
  contenu fait foi (le marqueur est reposé) ; supprimer le marqueur ne fait donc pas sauter le code.
  Un refus d'accès ou un élément illisible laisse le code exigé (message `KEYCHAIN_DENIED`).
  Au démarrage sans marqueur, un refus ou un élément illisible affiche l'erreur avec « Réessayer »
  (base fermée) au lieu d'un écran de code jamais configuré.
  Activation : le secret généré par `totp_setup_start` reste en mémoire et n'est enregistré
  (élément puis marqueur, retour arrière si le marqueur échoue) qu'après un code confirmé ;
  `totp_setup_confirm` applique les mêmes limites de tentatives que la connexion. Révocation :
  marqueur puis élément (un arrêt entre les deux laisse toujours le code exigé).
- **Demandes par connexion** (avant → après) :

  | Mode | Avant | Après |
  |------|-------|-------|
  | Legacy (aucune protection) | 1 (clé DB ; le secret TOTP absent ne déclenche pas de demande) | 1 à l'ouverture |
  | TOTP | 1 à l'ouverture + 2 après le code (secret TOTP relu, clé DB) | 0 à l'ouverture, 1 après le code |
  | Mac Keychain (clé Secure Enclave) | déverrouillage, plus une lecture du secret TOTP par la page de connexion s'il existait | déverrouillage seulement (aucune lecture de l'élément) |

  Un code erroné ne relit pas le trousseau (secrets gardés en mémoire jusqu'à la déconnexion).
  Le mode iPhone décrit dans les anciens documents n'existe plus dans le code.
- **Migration (données conservées)** : au premier lancement, les anciens éléments
  `db_encryption_key` et `totp_secret` sont lus, l'élément combiné est écrit, **relu et comparé**,
  la clé est **vérifiée sur la base** (`db::key_opens_db`), et seulement ensuite les anciens
  éléments sont supprimés. Un fichier `trousseau_migration_en_cours` (posé avant l'écriture, retiré
  après la suppression) rend chaque étape reprenable après un arrêt brutal. Tout échec garde les
  anciens éléments et l'application continue avec eux ; un élément combiné dont la clé n'ouvre pas
  la base (SQLITE_NOTADB), ou illisible, est rétabli depuis l'ancien élément ; une base
  momentanément inaccessible (verrou, E/S) ne décide rien et la vérification est refaite plus tard ; une clé qui n'ouvre pas la base n'est jamais
  supprimée ; l'élément combiné n'est jamais supprimé par l'application. Un ancien élément n'est
  supprimé que si sa valeur est conservée à l'identique dans l'élément combiné (ancienne clé de base
  d'abord, ancien TOTP ensuite) et seulement après ouverture réussie d'une base `pcr.db` existante
  (base absente : rien n'est supprimé). Si la clé combinée n'ouvre pas la base et que l'ancienne
  clé ne peut pas être vérifiée (refus du trousseau, base occupée), la base reste fermée avec un
  message et rien n'est modifié ; de même, base occupée et ancienne clé différente de la clé
  combinée : base fermée (jamais de base mise de côté avec une clé non vérifiée), avec un message
  qui signale les deux clés différentes ; l'ancienne clé déjà lue pendant la même lecture n'est pas
  relue. Ancienne clé refusée : le message désigne l'élément `db_encryption_key` à autoriser
  (Trousseau d'accès), sans proposer de base vide (décision du 06/12/2026). Suppression refusée
  (y compris l'ancien TOTP quand aucune clé n'ouvre la base) : au plus 3 essais, puis les anciens éléments
  restent en place (aucune demande à chaque connexion). Un élément combiné illisible n'est jamais
  reconstruit sans TOTP quand le marqueur `totp_actif` est présent, et un élément combiné absent
  n'est jamais recréé sans TOTP depuis une ancienne clé restante quand ce marqueur est présent
  (base fermée, message) ; ce marqueur (que la 1.5.0 ne
  posait pas) est posé avant toute suppression d'un ancien élément TOTP. Quand le secret TOTP change
  (nouvelle configuration, révocation), un ancien élément TOTP différent est **réécrit avec le
  nouveau secret** (nouvelle configuration ; créé s'il manque alors que l'ancienne clé de base
  existe, pour qu'une 1.5.x réinstallée exige toujours un code) ou supprimé (révocation) ; si c'est
  impossible (refus du trousseau), la migration n'est plus marquée en cours, l'ancienne clé de
  base identique à celle de `secrets_v2` est supprimée et les anciens éléments sont déclarés
  périmés (fichier non secret `anciens_elements_perimes`) : ils ne servent plus jamais à
  reconstruire `secrets_v2` (base fermée avec un message), jamais de retour d'un secret remplacé
  ni de code qui disparaît. Un `secrets_v2` absent ou illisible alors que le marqueur `totp_actif`
  annonce le TOTP sans secret TOTP disponible : base fermée avec un message dédié, rien n'est
  écrit. Cette migration peut afficher
  quelques demandes une seule fois (lecture et suppression des anciens éléments).
- **Retour à la 1.5.0 non pris en charge** : la 1.5.0 ne connaît pas `secrets_v2`. Après la
  migration, réinstaller la 1.5.0 ouvrirait une base vide sans code TOTP (la base réelle serait mise
  de côté sous `pcr.db.illisible-*`, jamais supprimée). Réinstaller ensuite une version récente ne
  la rouvre **pas** automatiquement : la base créée par la 1.5.0 serait à son tour mise de côté et
  une base vide créée ; la base d'origine reste récupérable seulement en la renommant à la main en
  `pcr.db` (application fermée), sa clé étant toujours dans `secrets_v2`.
- **Signature** : une app non signée change d'identité à chaque version, ce qui efface
  « Toujours autoriser ». Signée avec un certificat auto-signé stable (voir
  [build-deploy.md](./build-deploy.md#signature-de-lapplication)), l'autorisation est conservée
  d'une version à l'autre. Le certificat devient alors la clé d'accès aux secrets : signature
  seulement pour une publication lancée depuis `main` et pour le commit du tag (jamais pour une
  PR, une autre branche ou une exécution manuelle de la CI), clé privée importée non exportable
  et réservée à `codesign`, `.p12` jamais copié dans le presse-papiers ni dans un dossier
  synchronisé. Limite : pendant le build d'une publication, le code des dépendances peut faire
  signer un autre programme par `codesign` (la clé reste non exportable mais le trousseau de
  signature est déverrouillé) ; d'où des dépendances verrouillées et revues.
- **Mémoire** : les secrets sont effacés de la mémoire à la déconnexion d'un mode protégé, à une
  déconnexion dont la vérification du mode échoue, et après trop de codes TOTP faux (blocage).
  Un secret TOTP en cours de configuration est abandonné au passage au déverrouillage Mac et ne
  peut jamais ouvrir une session quand un mode de protection existe déjà sans connexion. En mode
  Mac, configurer le TOTP ne génère pas de clé de base dans le trousseau (lecture et écriture en
  `MustExist`), sauf dans le cas hérité de la 1.5.0 où seul un ancien élément TOTP existe : une
  clé est alors générée mais jamais utilisée (la base du mode Mac s'ouvre avec la clé du Secure
  Enclave).

## Réinitialisation complète (lot L)

Module `src-tauri/src/reinitialisation.rs`, commande `reinitialiser_application(confirmation)`.
Décision de l'utilisateur (06/12/2026) : depuis l'écran de connexion, dans **tous** les modes
(TOTP, legacy / première configuration, déverrouillage Mac), et depuis l'écran de démarrage bloqué
(clé refusée, réinitialisation inachevée…), une action discrète « Code perdu ? Réinitialiser
l'application » efface toutes les données et le code, puis l'application revient à la première
configuration comme une installation neuve. C'est la **seule** façon de repartir d'une base vide :
une ancienne clé refusée garde toujours la connexion bloquée (décision du lot I).

- **Confirmation** : une fenêtre explique que tout est effacé définitivement (établissements,
  travailleurs, suivi médical, dosimétrie, appareils, contrôles, documents joints, code d'accès)
  et que seule une sauvegarde chiffrée faite auparavant permet de les retrouver ; le bouton n'est
  actif qu'après la saisie du mot `EFFACER`. Le mot est **revérifié côté Rust** (espaces autour
  tolérés, majuscules exigées). Commande appelable **sans authentification** (c'est le but) ;
  aucune limite de tentatives (décision de l'utilisateur). Elle ne renvoie et ne journalise
  aucune donnée : ses messages ne citent que les étapes en échec.
- **Effacé, dans cet ordre** : (1) marqueur `reinitialisation_en_cours` posé d'abord (s'il ne
  peut pas l'être, rien n'est effacé ; déjà présent sous n'importe quelle forme, il n'est pas
  réécrit ; créé en exclusif, sans jamais suivre un lien symbolique : aucune écriture hors du
  dossier de données) ; (2) session fermée, secret TOTP en attente et compteurs
  d'échecs effacés, base fermée, secrets du trousseau effacés de la mémoire (`zeroize`) ;
  (3) dossier `documents/` (documents joints et rapports **en clair** : en premier ; un lien
  symbolique est supprimé sans toucher sa cible) ; (4) `pcr.db`, `-wal`, `-shm`, `-journal` et
  les copies mises de côté `pcr.db.illisible-*` ; (5) éléments du trousseau `secrets_v2`,
  `db_encryption_key`, puis `totp_secret` seulement si `db_encryption_key` a été supprimé
  (invariant du lot I : jamais d'ancienne clé de base sans son ancien secret TOTP). Chaque
  suppression est répétée jusqu'à « absent » (doublons dans d'autres trousseaux) puis vérifiée
  par une relecture : un élément encore présent compte comme un échec, jamais comme effacé ; (6) clé Secure Enclave du mode Mac
  (`com.pcrmanager.mac.db-wrap`) ; (7) fichiers d'état `totp_actif`,
  `trousseau_migration_en_cours`, `anciens_elements_perimes`, `mac_wrapped_db_key.bin(.tmp)` et
  ceux de l'ancien mode iPhone `wrapped_db_key.bin(.tmp)`, `pairings_meta.json` — si un élément du trousseau
  n'a pas pu être supprimé, `totp_actif`, `anciens_elements_perimes` et
  `trousseau_migration_en_cours` sont conservés jusqu'à la relance (ils empêchent de
  reconstruire l'élément combiné sans code ou depuis des anciens éléments) ; (8) marqueur
  retiré **seulement si tout a réussi**. Les autres fichiers du dossier ne sont pas touchés ; le
  dossier n'est jamais le dossier courant par défaut (dossier introuvable : rien n'est effacé).
- **Reprise** : chaque étape est tentée même si une précédente échoue (refus du trousseau,
  fichier occupé) ; l'erreur liste les étapes non faites (dont, s'il y a lieu, « documents
  joints… stockés en clair ») et la réinitialisation peut être relancée (un élément déjà absent
  n'est pas une erreur). Tant que le marqueur existe, aucune base n'est ouverte ni créée
  (`db::open_and_migrate`) et le démarrage affiche « réinitialisation inachevée » avec l'action
  de réinitialisation : une réinitialisation partielle n'est jamais silencieuse, même après un
  arrêt brutal. Avant de retirer le marqueur, une vérification finale s'assure qu'il ne reste ni
  dossier `documents/`, ni fichier `pcr.db*`, ni fichier d'état effacé à l'étape 7. Le marqueur
  est lu « fermé par défaut » : une erreur de lecture autre que « absent » (ou un dossier de
  données introuvable) empêche toute ouverture de base, avec un message distinct « dossier de
  données pas accessible… Rien n'a été effacé » et « Réessayer » — jamais le message
  « réinitialisation inachevée », qui pousserait à tout effacer pour un simple problème d'accès.
- **Concurrence** : la réinitialisation, `startup_open_db` et les commandes d'authentification
  (`totp_setup_start`, `totp_login`, `totp_setup_confirm`, `totp_revoke`, `mac_auth_start`,
  `mac_se_activate`)
  prennent le même verrou (`StartupLock`) et refusent d'agir tant que le marqueur existe : une
  connexion commencée avant ne peut pas rouvrir la base ni authentifier la session après
  l'effacement, ni garder un secret TOTP en attente généré avant. Tant que le marqueur existe,
  aucune lecture du trousseau n'a lieu : le contrôle est refait dans `Keychain::load`, sous le
  verrou des secrets que l'effacement du trousseau prend aussi (un appel sans `StartupLock`, par
  exemple `totp_available` ou `logout`, qui attendait ce verrou trouve le marqueur et ne relit
  rien), et `has_totp_checked` répond « protégé » :
  aucune migration ne réécrit `secrets_v2` ni un fichier d'état depuis un ancien élément pas
  encore effacé, et aucune nouvelle configuration n'est proposée (`totp_setup_start` affiche
  alors le message de réinitialisation inachevée). Dossier de données introuvable ou illisible
  (aucune réinitialisation commencée) : le trousseau n'est ni lu ni écrit, aucun fichier d'état
  n'est écrit (jamais dans le dossier courant) et `totp_available` / `totp_setup_start` rendent
  le message « Rien n'a été effacé » au lieu d'inventer un mode TOTP. Le marqueur `totp_actif` n'est reposé par une lecture du trousseau que sous le
  verrou des secrets, que la réinitialisation prend pour vider le trousseau : il ne peut pas
  réapparaître après l'étape 7. Les écritures de documents se font sous le verrou de la base, que la
  réinitialisation attend avant de la fermer. La clé Secure Enclave est supprimée jusqu'à ce que
  macOS n'en trouve plus aucune (plusieurs clés de même étiquette possibles).
- Après réussite, l'interface est rechargée : le démarrage repart comme une installation neuve
  (nouvelle clé dans `secrets_v2`, base vide, choix de la protection).

## Stockage des fichiers

- **Base de données** : fichier `pcr.db` dans le répertoire de données de l'application (`app_local_data_dir()` déterminé via la crate `directories`), typiquement `%APPDATA%/PCR Manager/` sous Windows ou `~/Library/Application Support/PCR Manager/` sous macOS.
- **Documents** (K-Bis, PDFs) : stockés dans un sous-dossier `documents/` du même répertoire. La base de données conserve uniquement le chemin relatif de chaque document.
- **Rapports des contrôles et maintenances (lot H)** : les rapports PDF des contrôles qualité, des vérifications techniques, des pannes (bon d'intervention) et des maintenances préventives sont stockés **en clair** dans `documents/`, comme le K-bis. Décision confirmée explicitement par l'utilisateur (05/12/2026). Ils ne quittent le poste que par la sauvegarde chiffrée (format v4, tous les documents inclus) ou par « Enregistrer sous… », à l'endroit choisi par l'utilisateur. Le PDF de la grille de VT interne est généré en mémoire et enregistré seulement là où l'utilisateur le choisit (aucun fichier temporaire).
- **Contrôles des documents joints** : un rapport de contrôle ou de maintenance est uniquement un PDF (extension `.pdf` et signature `%PDF-`) ; tout autre document doit commencer par la signature de son format (PDF, JPG, PNG, DOC, DOCX), à l'ajout comme à l'import d'une sauvegarde (contrôle fait sur la copie dans `documents/`). Un chemin enregistré n'est accepté que sous la forme exacte `documents/<nom>` (ni sous-dossier, ni `..`, ni lien symbolique, ni dossier `documents/` remplacé par un lien) ; seul un fichier ordinaire PDF, JPG, PNG, DOC ou DOCX est ouvert avec l'application par défaut (jamais un exécutable ni un paquet d'application) ; un fichier source qui n'est pas un fichier ordinaire est refusé et la taille (50 Mo) est vérifiée aussi sur la copie. Les fichiers écrits avant la validation d'une transaction (import, ajout), comme ceux à supprimer après la validation (suppression ou remplacement d'un document, d'un travailleur, d'un établissement, d'un appareil, d'un contrôle ou d'une maintenance), sont notés dans un marqueur `documents/.ecritures-en-cours-<uuid>` (noms aléatoires seulement) : après un arrêt brutal, les fichiers notés qui ne sont plus référencés en base sont supprimés à l'ouverture suivante de la base (jamais pendant qu'une base est déjà ouverte). Les textes d'une vérification importée ne complètent une vérification de ce poste que s'ils respectent les bornes de la saisie ; une sauvegarde que l'import refuserait (taille, nombre de lignes ou de documents) n'est jamais exportée. La suppression d'un travailleur ou d'un établissement supprime aussi ses documents (lignes et fichiers).

## Surface IPC

L'application expose les commandes Tauri suivantes à la couche frontend :

- `passkey_register_start` : initie un enregistrement de Passkey
- `passkey_register_finish` : complète un enregistrement
- `passkey_auth_start` : initie une authentification
- `passkey_auth_finish` : complète une authentification
- `init_db` : exécute les migrations de base de données

Les paramètres et réponses de ces commandes sont validés par `webauthn-rs` avant d'être traités. Aucun port réseau n'est ouvert aujourd'hui (le serveur de saisie depuis le téléphone, lot P, n'en ouvrira un que pendant une session active : voir [saisie-telephone.md](./saisie-telephone.md)). La communication inter-processus se limite à l'appel de commandes Tauri depuis le webview vers le backend Rust, sans exposition à la surface d'attaque réseau. Pour une documentation complète des commandes, consulter [backend.md](./backend.md).

## Content Security Policy (webview)

La CSP du webview (`app.security.csp` dans `src-tauri/tauri.conf.json`) n'autorise que des ressources locales : `'self'`, les protocoles internes de Tauri (`ipc:`, `asset:` et leurs équivalents `http://ipc.localhost` / `https://asset.localhost`) et `data:` pour les images. Aucune origine distante n'y figure : les polices sont embarquées dans l'application (`src/fonts.css`, paquets `@fontsource`), plus aucun appel à Google Fonts. `src/test/offline-assets.test.ts` échoue si une source autre que `'self'`, `'unsafe-inline'`, `ipc:`, `asset:`, `data:` ou `http(s)://*.localhost` apparaît dans la CSP, ou si `index.html` ou une feuille `src/**/*.css` charge une ressource distante.

## RGPD

Les données utilisateur (dont numéros de sécurité sociale, données dosimétriques, informations médicales) restent exclusivement sur le poste de travail de l'administrateur radioprotection. Aucun transfert vers un serveur tiers, aucun hébergement déporté. Aucune obligation HDS (Hébergement de Données de Santé) n'est applicable. La conformité RGPD incombe au responsable de traitement (utilisateur de l'application) en tant que contrôleur unique. La suppression de toutes les données du poste s'effectue par la réinitialisation complète (voir ci-dessus), qui efface aussi les éléments du trousseau et les fichiers d'état.

## Bonnes pratiques opérationnelles

- **Sauvegardes** : effectuer régulièrement des sauvegardes manuelles du répertoire `%APPDATA%/PCR Manager/` (ou équivalent macOS) sur un support externe chiffré. Les sauvegardes doivent être stockées de manière sécurisée et chiffrée.
- **Mise à jour du système** : maintenir le système d'exploitation à jour pour bénéficier des derniers patches de sécurité et des mises à jour de l'authenticateur biométrique.
- **Perte de la Passkey** : en l'absence de mécanisme de récupération, la perte de la clé biométrique ou de l'authenticateur matériel rend la base inaccessible. Planifier une gestion des authenticateurs de secours au déploiement.
- **Clé de chiffrement DB** : en production, la clé de chiffrement doit être dérivée d'un secret utilisateur robuste (par ex. via PBKDF2 ou Argon2 à partir d'un mot de passe maître ou de la Passkey elle-même) et jamais en dur dans le code.

## Limitation et considérations futures

En phase 2, un mécanisme de récupération d'accès (recovery codes, second authenticateur) et une dérivation de clé robuste seront implémentés pour renforcer la sécurité opérationnelle.

## Liens

- [backend.md](./backend.md) — Liste des commandes Tauri et their signatures
- [database.md](./database.md) — Schéma de base de données et migrations
