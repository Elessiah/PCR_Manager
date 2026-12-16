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

La base SQLite est chiffrée au repos par SQLCipher 4 (crate `rusqlite` 0.43, feature `bundled-sqlcipher-vendored-openssl` : SQLCipher 4.20 et OpenSSL embarqués). Paramètres par défaut de SQLCipher 4, jamais modifiés par l'application : chaque page est chiffrée en AES-256-CBC et authentifiée par HMAC-SHA512 ; la clé de page est dérivée de la clé fournie par PBKDF2-HMAC-SHA512 (256 000 itérations). À chaque ouverture, la clé est appliquée par `PRAGMA key` avant tout accès.

**Clé de la base** : 32 octets aléatoires du système (`OsRng`), écrits en 64 caractères hexadécimaux (`db::generate_db_key`), jamais choisis par l'utilisateur ni écrits dans le code. Elle est rangée dans le trousseau (`secrets_v2`, modes legacy et TOTP) ou enveloppée par la clé du mode Mac (`mac_wrapped_db_key.bin`) : voir les sections suivantes et « Post-quantique ». Une base créée par la 1.0.0 (SQLCipher 4.5.3) s'ouvre toujours (test `test_opens_database_created_by_v1_sqlcipher_4_5`).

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

## Plusieurs établissements (lot T, 08/12/2026)

- Une seule base SQLCipher et un seul code pour tous les établissements (décision utilisateur) : aucun nouveau secret, aucun nouveau fichier en clair. Seul l'identifiant numérique de l'établissement actif est gardé dans le stockage local de la fenêtre (aucune donnée personnelle).
- **Isolement** : chaque commande de liste prend l'établissement actif et filtre côté Rust (jamais seulement dans l'interface) ; une mise à jour d'un travailleur ou d'un appareil d'un autre établissement n'écrit rien ; une affectation ou une formation entre deux établissements est refusée, y compris à l'import. Un message d'erreur ne cite jamais une donnée d'un autre établissement (ex. numéro de série en double).
- **Suppression d'un établissement** (`etablissement_delete`) : `ensure_authenticated`, dénomination revérifiée côté Rust, le dernier établissement refusé (la réinitialisation sert à tout effacer). Une seule transaction (cascade de toutes les tables) ; les fichiers des documents ne sont retirés qu'après la validation. Le journal d'accès reçoit une ligne `SUPPRESSION etablissement <id>`, sans dénomination ni autre donnée.
- `reinitialiser_application` efface toujours tout, tous établissements compris.
- **Import** : une ligne du fichier n'entre que dans l'établissement apparié par son nom ou choisi par l'utilisateur (« Fusionner dans » / « Créer »), choix revérifiés côté Rust. Une ligne rattachée à un établissement absent de la liste du fichier (fichier modifié) n'est écrite dans aucun établissement, et une fiche (travailleur, appareil) dont l'établissement est refusé, absent de la liste ou non renseigné n'est jamais reconnue dans une fiche existante : aucune de ses lignes liées (habilitations, évaluations, formations, affectations, contrôles, vérifications, pannes, maintenances, documents, délais) n'est écrite (revue sécurité du lot T, cycles 1 et 2). Seul cas gardé : un ancien fichier sans liste d'établissements sur un poste qui n'en a qu'un. L'analyse ne renvoie que les noms des établissements du poste et n'écrit rien. Défense en profondeur (cycle 3, `garde_import`) : pendant la transaction d'import, des déclencheurs temporaires font refuser par la base toute écriture (ajout, modification, suppression) d'une ligne dont l'établissement, déduit de son parent en base (travailleur, appareil, vérification, évaluation, contrôle, élément d'un document), n'est pas l'un de ceux choisis pour ce fichier : tout l'import est alors annulé. Un test vérifie que chaque table de la base est gardée ou déclarée sans établissement. Un appareil nouveau dont le numéro de série est déjà attribué sur le poste (décision 8) n'est pas importé, ni ses lignes liées, et il est signalé.
- **Dénomination** (création, fiche, « Créer » à l'import) : sans espaces autour, 500 caractères au plus, aucun caractère de contrôle, de mise en forme bidirectionnelle (U+202E…) ni sans largeur (U+200B à U+200D, U+2060, U+FEFF : deux noms qui s'affichent pareil), qui ferait afficher un nom autrement qu'il n'est écrit dans le sélecteur, la confirmation de suppression ou un PDF. Une dénomination enregistrée avant cette règle est affichée sans ces caractères (`denomination_affichable` : sélecteur, fiche, étapes de l'import, mot à taper pour la suppression, le même côté Rust et dans la fenêtre), et le nom d'un établissement du fichier montré à l'import aussi, borné à 500 caractères.

## Import de travailleurs depuis Excel (lot V, 08/12/2026)

- Lecture en Rust uniquement (`calamine` 0.40 sans fonctionnalités par défaut, `zip` 9 avec `deflate` seul ; aucun accès réseau). Le fichier choisi n'est que lu, jamais copié ni gardé : seules les lignes validées entrent dans la base SQLCipher.
- Bornes : `.xlsx` ou `.xls` reconnus à leur contenu (classeurs chiffrés refusés), 10 Mo, 2000 parties d'archive, 64 Mo décompressés au total (taille réellement décompressée, contre les « bombes zip »), 5000 lignes, 1 000 000 cellules lues, 1000 caractères par cellule ; analyse protégée contre les paniques.
- Ancien format `.xls` (décision utilisateur du 08/12/2026) : le fichier composé OLE est ouvert par la crate `cfb` 0.17 (déjà utilisée par `calamine`) ; seul le flux « Workbook » est lu (64 Mo au plus), un `.xlsx` chiffré (« EncryptionInfo ») ou un classeur avec FilePass (chiffré ou masqué XOR) est refusé. Avant l'analyseur, le flux est parcouru enregistrement par enregistrement, sans changer aucune position : enregistrement tronqué refusé ; 100 feuilles déclarées au plus et seule la première est gardée (les autres déclarations sont neutralisées : l'analyseur lirait chacune, même 100 fois la même position) ; elle doit commencer sur une limite d'enregistrement ; la longueur des jetons de chaque formule est mise à zéro et les noms définis sont neutralisés (le texte des formules n'est jamais produit : une formule fabriquée ne peut pas gonfler la mémoire ; seule la valeur calculée est lue) ; la table des textes partagés est mesurée comme l'analyseur la lit, et les cellules de la feuille qui la citent ne peuvent pas recopier plus de 16 000 000 caractères au total (l'analyseur copie le texte pour chaque cellule). L'analyseur ne reçoit qu'un fichier composé neuf contenant ce seul flux (ni macros ni autres flux), avec une limite de 2 000 000 cellules allouées. Tests : fichiers synthétiques construits dans les tests, tronqués et altérés au hasard sans panique. `cargo audit` (base locale du 08/12/2026) : aucun avis sur `calamine` 0.40 ni `cfb` 0.17 (RUSTSEC-2026-0436 et RUSTSEC-2026-0628, corrigés en 0.38 et 0.39).
- Limites acceptées : un `.xls` dont les valeurs calculées sont fausses (formules jamais recalculées) est lu tel quel, comme Excel l'a enregistré ; les copies internes de `calamine` (flux lu, feuilles gardées par l'analyseur, `.xlsx` comme `.xls`) ne sont pas atteignables et ne sont donc pas effacées avant d'être libérées (seulement en mémoire, jamais sur disque) ; le flux, le fichier composé reconstruit et la feuille rendue sont effacés.
- Commandes : `ensure_authenticated` (aussi après le dialogue), `state.get()?`, SQL paramétré ; seuls les travailleurs de l'établissement actif sont lus (doublons) ; l'établissement est revérifié côté Rust. L'analyse est gardée en mémoire 30 minutes (jeton aléatoire, usage unique, effacée à l'abandon) et l'application refait toute l'analyse dans la transaction : établissement changé, liste différente ou nombre attendu différent → refus, rien n'est écrit.
- Aucune donnée personnelle dans les messages : une erreur cite la ligne, la colonne (en-tête du modèle) et la raison, jamais la valeur ; le journal d'accès n'enregistre que l'action. Un fichier qui ne suit pas le modèle est refusé sans citer le texte trouvé, sauf s'il est lui-même un libellé du modèle (colonnes décalées) : sans ligne de groupes ou d'en-têtes, les lignes 1 et 2 sont des travailleurs (revue sécurité, cycle 1). Les valeurs lues sont effacées de la mémoire (`zeroize`) après usage.
- Fichier choisi : seulement un fichier ordinaire (ni dossier, ni tube nommé, ni périphérique, vérifié avant et après l'ouverture). L'analyse en attente est effacée de la mémoire à la déconnexion et à la réinitialisation, et n'est pas gardée si la session a été fermée pendant la lecture (revue sécurité, cycle 1). Le contrôle du conteneur `.xlsx` (bombe zip) est fait sous le même filet anti-panique que l'analyseur. Mémoire bornée : un `.xls` ne peut pas dépasser le fichier (10 Mo : `cfb` arrête les chaînes de secteurs qui bouclent ou se croisent) ; un `.xlsx`, 64 Mo décompressés, et au plus 2 000 000 textes partagés (environ 50 Mo s'ils sont tous vides ; revue sécurité, cycle 3).
- Textes recopiés bornés (revue sécurité, cycle 2) : dans un `.xlsx`, un même texte partagé peut être cité par un million de cellules sans être recopié par l'analyseur ; l'application ne le recopie plus non plus sans borne. Un texte de plus de 4 000 octets est « trop long » sans être parcouru, un texte des lignes 1 et 2 de plus de 256 octets n'est pas gardé, une cellule répétée à la même position des lignes 1 et 2 remplace la précédente, et les textes gardés (en-têtes et colonnes importées) ne dépassent pas 16 Mo au total (sinon : classeur anormal). Avant, un fichier de quelques dizaines de Ko arrêtait l'application faute de mémoire. Une panique de l'analyseur n'écrit pas son message (il pourrait reprendre un texte du fichier) ; les textes des lignes 1 et 2 (un travailleur, dans un fichier sans en-têtes) sont effacés de la mémoire. Test de garde : des valeurs piégées dans chacune des 26 colonnes et dans les lignes 1 et 2, en `.xlsx` et en `.xls`, n'apparaissent dans aucun message ni dans l'aperçu (hors nom et prénom de leur ligne).
- Recopies internes de l'analyseur bornées (revue sécurité, cycle 3) : à l'ouverture d'un `.xlsx`, `calamine` recopie pour chaque style (`xf`) le nom de police et le format de nombre cités, et pour chaque feuille déclarée le chemin du classeur suivi de celui de la feuille ; un nom ou un chemin d'1 Mo cité par des milliers d'éléments de quelques octets faisait allouer des dizaines de Go à partir d'un fichier de quelques Ko. Avant l'analyseur, toutes les parties XML sont lues avec la même bibliothèque (`quick-xml` 0.42, celle de `calamine`) et les mêmes réglages, et mesurées par majorant (toute balise comptée où qu'elle soit, longueur de la balise entière) : 100 000 éléments `xf`, `font`, `fill` ou `border` au plus (chacun), 2 000 000 textes partagés, 100 feuilles (comme le `.xls`), et 32 Mo au plus recopiés (styles × plus long nom de police et plus long format ; feuilles × deux fois le plus long chemin) ; sinon : classeur anormal. Dans un `.xls`, l'analyseur réserve pour le texte d'une cellule (Label, RString, résultat de formule String) la longueur annoncée (jusqu'à 65 535) et la garde : la longueur annoncée est ramenée aux octets présents (un texte réel en a toujours au moins autant). Tests : un test par vecteur, avec la mémoire allouée (analyseur compris, mesurée sur le fil du test) et la durée bornées.
- Bornes de bout en bout de ce que reçoit l'analyseur (revue sécurité, cycle 4 ; audit de `calamine` 0.40, `cfb` 0.17 et `zip` 9 : chaque allocation dont la taille ou le nombre vient du fichier a une borne, prise avant l'analyseur). **Calcul** : dans un `.xlsx`, les données compressées de toutes les parties ne peuvent pas dépasser la taille du fichier (lues sans décompresser) ; avant, 2 000 entrées du répertoire central citant les mêmes 10 Mo de blocs vides faisaient tout décompresser 2 000 fois (des minutes). Dans un `.xls`, au plus 8 192 enregistrements CONTINUE après les tables de textes partagés : l'analyseur les traite en temps quadratique (100 000 CONTINUE vides, 2 s ; un fichier de 10 Mo, une vingtaine de minutes). **Mémoire** : dans un `.xlsx`, au plus 100 000 noms définis, 100 000 liens et 100 000 formats de nombre (chacun ; 1 200 000 liens vides allouaient 236 Mo). Dans un `.xls`, seuls les enregistrements utiles à la lecture de la première feuille restent (début et fin, CONTINUE, page de code, calendrier, formats, styles, feuilles, textes partagés, dimensions, cellules et formules) ; les autres sont retirés (type neutre, positions inchangées) : ni noms définis, ni références externes, ni cellules fusionnées (une fusion qui annonçait plus de plages qu'elle n'en contenait faisait paniquer l'analyseur), ni formules partagées, ni dessins. Une ligne de nombres (MulRk) incohérente est refusée, et le texte d'un format de nombre est ramené aux octets présents. `cfb` valide les chaînes de secteurs (pas de boucle, pas de partage) et parcourt le répertoire sans récursion ; la mémoire d'un `.xls` reste proportionnelle au fichier. Limite acceptée : un seul texte partagé de 64 Mo dans un `.xlsx` peut faire allouer temporairement quelques fois sa taille (borné par la taille décompressée). `cargo audit --no-fetch` (base d'avis locale) : aucun avis sur `calamine`, `cfb`, `zip` ni `quick-xml`.
- Liste blanche de ce que reçoit l'analyseur (revue sécurité, cycle 5). **`.xlsx`** : l'analyseur ne reçoit plus le fichier, mais un classeur neuf reconstruit en mémoire (jamais sur disque, effacé après lecture) : `[Content_Types]`, liens et classeur générés (une seule feuille « Feuille1 », calendrier 1904 repris ; ni noms définis, ni liens externes, ni autres feuilles), styles réduits à la nature de chaque format de nombre (date, durée ou autre, classée exactement comme l'analyseur : format intégré 0, 14 ou 46 ; ni polices, ni textes de format), puis la table des textes partagés et la première feuille recopiées octet pour octet en comptant leurs balises (mémoire constante). Seules les parties citées (liens du paquet, classeur, ses liens, styles, textes partagés, première feuille) sont décompressées, chacune une seule fois (deux chemins vers la même entrée : refusé) et sous un budget commun de 64 Mo ; les autres (thème, images, macros, commentaires, liens externes, XML personnalisé…) ne sont jamais décompressées. Choix d'une reconstruction plutôt qu'un lecteur XML écrit pour l'occasion : la lecture des cellules, du texte riche et des dates reste celle, éprouvée, de `calamine`, qui ne voit plus que deux parties bornées. Les doublons d'attributs ne sont pas vérifiés (vérification quadratique). **`.xls`** : 2 000 000 textes partagés et 100 000 styles (XF) au plus, et tout enregistrement hors de la partie globale et de la première feuille est retiré (autres feuilles, ajouts après la fin). Tests : un classeur réel (deux feuilles, thème, styles complets, formats de date personnalisés, commentaires, dessin, lien externe, macros) lu comme avant, parité des formats avec l'analyseur, 60 parties inutiles de 32 Mo jamais décompressées, 5 000 travailleurs en mémoire et durée bornées.
- Compteur de balises sans angle mort (revue sécurité, cycle 6) : le compteur des parties recopiées compte le nom local d'un élément, quelle que soit la longueur de son préfixe (un préfixe de plus de 31 lettres cachait l'élément, alors que l'analyseur compare le nom local) ; un octet nul est refusé (jamais présent dans un XML en UTF-8 : il signale un encodage UTF-16 ou UTF-32, que le compteur ne lit pas). Un attribut énorme d'une petite partie lue (format de nombre de 60 Mo) est classé sans être recopié (124 Mo alloués avant, 64 après). Une partie malformée ou énorme que l'import n'utilise pas (thème, images…) reste ignorée sans être décompressée (choix du cycle 5, gardé : elle n'est jamais lue). Tests : préfixes longs, commentaires, CDATA, instructions et balises coupées entre deux morceaux ; parties en UTF-16 refusées ; classeurs d'autres logiciels (éléments préfixés, chemins absolus) lus comme ceux d'Excel.

## Stockage des fichiers

- **Base de données** : fichier `pcr.db` dans le répertoire de données de l'application (`app_local_data_dir()` déterminé via la crate `directories`), soit `%LOCALAPPDATA%\PCRManager\` sous Windows (dossier local, jamais itinérant : décision du 15/12/2026) ou `~/Library/Application Support/PCRManager/` sous macOS. Sous Windows, ce dossier et `documents/` sont privés (voir « Fichiers et dossiers privés sous Windows »).
- **Documents** (K-Bis, PDFs) : stockés dans un sous-dossier `documents/` du même répertoire. La base de données conserve uniquement le chemin relatif de chaque document.
- **Rapports des contrôles et maintenances (lot H)** : les rapports PDF des contrôles qualité, des vérifications techniques, des pannes (bon d'intervention) et des maintenances préventives sont stockés **en clair** dans `documents/`, comme le K-bis. Décision confirmée explicitement par l'utilisateur (05/12/2026). Ils ne quittent le poste que par la sauvegarde chiffrée (format v4, tous les documents inclus) ou par « Enregistrer sous… », à l'endroit choisi par l'utilisateur. Le PDF de la grille de VT interne est généré en mémoire et enregistré seulement là où l'utilisateur le choisit (aucun fichier temporaire).
- **Contrôles des documents joints** : un rapport de contrôle ou de maintenance est uniquement un PDF (extension `.pdf` et signature `%PDF-`) ; tout autre document doit commencer par la signature de son format (PDF, JPG, PNG, DOC, DOCX), à l'ajout comme à l'import d'une sauvegarde (contrôle fait sur la copie dans `documents/`). Un chemin enregistré n'est accepté que sous la forme exacte `documents/<nom>` (ni sous-dossier, ni `..`, ni lien symbolique, ni dossier `documents/` remplacé par un lien) ; seul un fichier ordinaire PDF, JPG, PNG, DOC ou DOCX est ouvert avec l'application par défaut (jamais un exécutable ni un paquet d'application) ; un fichier source qui n'est pas un fichier ordinaire est refusé et la taille (50 Mo) est vérifiée aussi sur la copie. Les fichiers écrits avant la validation d'une transaction (import, ajout), comme ceux à supprimer après la validation (suppression ou remplacement d'un document, d'un travailleur, d'un établissement, d'un appareil, d'un contrôle ou d'une maintenance), sont notés dans un marqueur `documents/.ecritures-en-cours-<uuid>` (noms aléatoires seulement) : après un arrêt brutal, les fichiers notés qui ne sont plus référencés en base sont supprimés à l'ouverture suivante de la base (jamais pendant qu'une base est déjà ouverte). Les textes d'une vérification importée ne complètent une vérification de ce poste que s'ils respectent les bornes de la saisie ; une sauvegarde que l'import refuserait (taille, nombre de lignes ou de documents) n'est jamais exportée. La suppression d'un travailleur ou d'un établissement supprime aussi ses documents (lignes et fichiers).

## Fichiers et dossiers privés sous Windows (lot W1, 15/12/2026)

Module `src-tauri/src/fichiers_prives.rs` (crate `windows`, API Win32 ; décisions de
l'utilisateur du 15/12/2026, « le plus moderne, le plus sécurisé »).

- **Dossier de l'application et `documents/`** : DACL **protégée** (l'héritage de
  `%LOCALAPPDATA%` est coupé) avec deux entrées seulement, contrôle total pour l'utilisateur
  courant (SID du jeton du processus) et pour `SYSTEM` (sauvegarde, BitLocker, antivirus) ; le
  groupe Administrateurs n'y figure plus. Posée au démarrage (`setup`), à la création du dossier
  avant l'ouverture de la base, et sur `documents/` et `sauvegardes-en-cours/` quand on y écrit.
  Héritée par tout fichier créé dedans (base SQLCipher, journaux SQLite, documents) et propagée
  au contenu existant par le système (entrées héritées remplacées). Déjà en place : rien n'est
  modifié. La DACL du dossier est posée d'un bloc (si cette pose échoue, rien n'est changé et
  l'échec est journalisé sans chemin) ; pendant la pose, le dossier est ouvert sans partage de
  suppression (ni renommé ni remplacé par une jonction avant la lecture de son contenu). La
  propagation du système ne traverse pas une jonction du contenu (vérifié par test). Si elle
  n'atteint pas un fichier (verrouillé, entrée de refus), elle est reprise au démarrage suivant :
  un fichier direct qui hérite encore d'un autre compte reçoit les droits du dossier (pas à chaque
  écriture, qui ouvrirait sinon tous les documents). Au démarrage, elle tourne dans un fil à part (la première
  propagation sur une installation existante ne retarde pas la fenêtre). Un
  administrateur peut toujours prendre possession du dossier : la protection vise les autres
  comptes standard et les processus d'autres utilisateurs.
- **Fichiers sensibles, temporaires ou « en cours »** du dossier de l'application (là où macOS crée en `0600`) : la même
  DACL privée (non héritable) est posée **par `CreateFileW` à la création** (aucun instant avec
  les droits hérités du dossier), en `CREATE_NEW` avec `FILE_FLAG_OPEN_REPARSE_POINT` (un
  fichier ou un lien déjà présent fait échouer la création). Concerne : documents écrits par
  l'import d'une sauvegarde et par l'ajout d'un document, sauvegardes en cours.
- **Liens et jonctions** (équivalent de `O_NOFOLLOW`) : les vérifications existantes
  (`symlink_metadata`) voient aussi les jonctions sous Windows ; à l'ouverture, les fichiers en
  cours et les documents relus pour l'export sont ouverts avec `FILE_FLAG_OPEN_REPARSE_POINT`
  puis refusés si l'objet ouvert est un lien ou une jonction (étiquette « substitut de nom ») ;
  un autre point d'analyse (déduplication, WOF, fichier d'un fournisseur cloud) est rouvert et
  accepté s'il s'agit du même fichier. La pose de la DACL d'un dossier refuse aussi un dossier remplacé
  par une jonction (jamais de DACL posée sur la cible).
- **Durabilité** : `File::sync_all` appelle `FlushFileBuffers` sous Windows (`F_FULLFSYNC` sous
  macOS) ; un document ajouté est maintenant synchronisé avant son enregistrement en base, comme
  ceux de l'import. La sauvegarde enregistrée est écrite dans un temporaire synchronisé puis
  renommée par `MoveFileExW` avec `MOVEFILE_WRITE_THROUGH` (rendu une fois le renommage écrit
  sur le disque) ; sous Unix, le dossier parent est synchronisé.
- **Ouverture d'un document** : `<dossier Windows>\explorer.exe "<chemin>"` (application par
  défaut ; chemin absolu de l'exécutable par `GetSystemWindowsDirectoryW` (jamais le dossier Windows
  privé d'une session Bureau à distance), chemin reconstruit avec des `\` ; jamais un `explorer.exe`
  posé à côté de l'application ; argument construit sans perte depuis le chemin), jamais
  `cmd /c start` (un `&`, `^` ou `%` du chemin serait interprété par `cmd.exe`).
- **Secrets** (`secrets.rs`) : sous Windows, Gestionnaire d'identifiants (identifiant générique
  `secrets_v2.PCRManager`, DPAPI de la session), choisi explicitement, écrit en persistance
  **locale** (`CRED_PERSIST_LOCAL_MACHINE`) : jamais recopié par un profil itinérant ni vers un
  autre poste du domaine (`keyring` écrit en `CRED_PERSIST_ENTERPRISE`, itinérant) ; un
  identifiant déjà écrit en itinérant passe en local à sa première lecture, **sans réécrire son
  secret** (`CRED_PRESERVE_CREDENTIAL_BLOB` : une valeur plus récente écrite par une autre instance
  n'est jamais remplacée ; un échec laisse l'identifiant intact) ; jamais pendant la relecture de
  contrôle d'une réinitialisation (qui ne fait qu'effacer). Le secret lu est effacé de la mémoire
  rendue par le système avant sa libération, et un contenu au-delà de 2 560 octets est refusé avec
  une erreur claire. Limite acceptée : un profil itinérant partagé par deux postes n'a jamais été un
  usage prévu (une seule base par poste, transfert par sauvegarde chiffrée) ; avec l'ancienne
  persistance, chaque poste remplaçait déjà la clé de l'autre. Ce n'est **pas** la
  protection finale : le lot W2 enveloppe la clé de la base par le TPM avec Windows Hello ou le
  code TOTP, branché sur le même trait `SecretStore`.
- **Limites acceptées (W1)** : le refus des liens et jonctions porte sur le dernier nom du
  chemin ; un dossier parent (`documents/`, `sauvegardes-en-cours/`) remplacé par une jonction
  entre sa vérification et l'ouverture serait suivi (comme `O_NOFOLLOW` sous macOS). Il faut
  pour cela un programme qui tourne déjà sous le compte de l'utilisateur, seul autorisé par la
  DACL à modifier le dossier. La sauvegarde chiffrée enregistrée par l'utilisateur garde les
  droits du dossier choisi (pas de DACL privée), pour rester importable depuis un autre poste ; les fichiers enregistrés par l'utilisateur à l'emplacement de son
  choix (PDF, « Enregistrer sous… », modèle Excel) gardent les droits du dossier choisi ; un
  partage réseau ou une clé FAT/exFAT peut ignorer la DACL du temporaire de sauvegarde (contenu
  toujours chiffré). Les DACL nomment le SID du compte : si le profil Windows est recréé (nouveau
  SID) ou si le dossier est recopié tel quel vers un autre compte ou un autre poste, l'application
  ne peut plus le lire ; un administrateur le récupère (`takeown /r` puis `icacls /reset /t`).
  Le seul transfert prévu entre postes reste la sauvegarde chiffrée. Durcissement complémentaire
  (indexation, vidages mémoire) : lot W5, section suivante.
  Si la DACL d'un dossier ne peut pas être posée (par exemple dossier dont un administrateur est
  propriétaire), l'application continue avec les droits existants (hérités de
  `%LOCALAPPDATA%`, déjà réservé au compte) et seul le journal le signale, sans chemin
  (décision utilisateur W1-Q2 : rien n'est changé si la pose échoue) ; l'utilisateur n'est pas
  prévenu à l'écran.

## Durcissement propre à Windows (lot W5, 15/12/2026)

Code : `src-tauri/src/durcissement.rs` (appelé au démarrage dans `lib.rs`), crochets de
l'installeur `src-tauri/windows/hooks.nsh`, configuration `tauri.conf.json`. Aucun chemin ni
aucune donnée n'est journalisé ; un échec ne bloque pas l'application, sauf pour
l'environnement WebView2 et les réglages de saisie automatique (échec fermé, voir plus bas).

- **Rapports d'erreurs Windows (WER)** : au démarrage, `WerAddExcludedApplication` (compte
  courant, HKCU) exclut `pcr-manager.exe` des rapports, et `WerSetFlags(NOHEAP)` retire le tas
  d'un éventuel vidage. L'installeur (par machine, donc administrateur) pose
  `HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\ExcludedApplications\pcr-manager.exe = 1`
  (exclusion pour tous les comptes) et
  `HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe\DumpCount = 0`.
  Cette clé par application active les vidages locaux de l'exécutable si Windows ne lit pas 0
  comme « aucun » (revue W5) : par sécurité, `DumpType = 1` (le plus petit format) et
  `DumpFolder = <Program Files>\PCR Manager\vidages-desactives`, qui est un **fichier vide**
  posé par l'installeur (revue de sécurité W5, cycle 1) : aucun compte, pas même le service WER
  (SYSTEM), ne peut y créer de dossier ni y écrire un vidage (avant, un dossier absent pouvait
  être créé par WER avec les droits hérités de `Program Files`, lisibles par tous les comptes).
  À la désinstallation (sauf mise à jour) : les deux valeurs HKLM, l'exclusion HKCU du compte
  qui désinstalle et le fichier sont retirés (l'exclusion HKCU d'un autre compte qui a lancé
  l'application reste : une valeur sans donnée, au seul nom `pcr-manager.exe` ; de même si
  l'élévation se fait avec un autre compte administrateur, HKCU étant alors le sien). Échec
  fermé (revue de sécurité W5, cycle 2) : si le fichier ne peut pas être créé, ou si un
  dossier existe déjà à ce nom, la clé `LocalDumps` de l'exécutable n'est pas posée (et une
  ancienne est retirée) : sans clé `LocalDumps`, Windows n'écrit aucun vidage local. Si WER
  repliait malgré tout sur son dossier par défaut, l'application supprime au démarrage les
  vidages `pcr-manager.exe.*.dmp` de `%LOCALAPPDATA%\CrashDumps` (fichiers ordinaires, jamais
  à travers un lien, jamais ceux d'un autre programme). Effet à confirmer sur le Dell (plan
  §5) ; s'il reste un vidage, retirer la clé (décision requise).
- **WebView2** : remplissage automatique (`generalAutofillEnabled: false` dans la configuration,
  puis `IsGeneralAutofillEnabled`), enregistrement des mots de passe (`IsPasswordAutosaveEnabled`)
  et contrôle de réputation SmartScreen (`IsReputationCheckingRequired`, appel réseau)
  désactivés sur la vue et vérifiés par relecture, au premier tour de la boucle d'événements
  (avant toute saisie possible). **Échec fermé** (revue de sécurité W5, cycle 2) : si un réglage
  ne peut pas être posé ou relu (WebView2 trop ancienne, par exemple), un message s'affiche et
  l'application s'arrête ; tous les champs texte de l'interface portent
  `autocomplete="off"` (composants `Input` / `Textarea` par défaut), gardé par
  `src/test/durcissement-windows.test.ts`. Les arguments de WebView2 par défaut de Tauri
  (`msSmartScreenProtection` désactivé) sont gardés.
- **Captures d'écran** : la fenêtre est créée exclue des captures (`contentProtected`, soit
  `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`) ; le choix de l'utilisateur (Paramètres ›
  Écran, activé par défaut) est réappliqué au démarrage et à chaque changement, vérifié par
  `GetWindowDisplayAffinity` ; l'application sur le fil de la fenêtre lit le **dernier** état
  voulu, si bien qu'une demande restée en file après un délai dépassé (5 s) n'applique jamais
  un état abandonné, et un échec remet l'état enregistré. Seul l'état « captures autorisées » est enregistré, par un fichier
  vide `captures_ecran_autorisees` (aucune donnée personnelle) : absent, illisible, dossier ou
  lien, la fenêtre reste exclue. « EFFACER » le supprime et réexclut la fenêtre. Commandes
  `captures_ecran_etat` / `captures_ecran_definir` (session exigée, vérifiée de nouveau une fois
  le verrou du réglage pris : une commande en attente derrière « EFFACER » ne réécrit jamais le
  marqueur ; le dossier de l'application n'est jamais recréé par ce réglage).
  `captures_ecran_etat` relit l'affinité de la fenêtre (pas seulement le fichier) et réapplique
  le réglage si elle diffère (échec au démarrage) ; s'il ne peut pas l'être : erreur affichée.
  **Limite acceptée** (revue W5) : un programme qui tourne sous le compte de l'utilisateur peut
  créer le marqueur (captures autorisées aux lancements suivants), retirer l'affinité en
  s'injectant dans le processus ou lire l'écran autrement ; aucun état gardé hors de la base ne
  peut l'en empêcher, comme pour le TOTP (« protège contre une personne au clavier, pas contre
  un logiciel malveillant du compte »). Le réglage est visible dans Paramètres › Écran.
  L'appareil photo d'un téléphone n'est évidemment pas concerné.
- **Indexation Windows Search** : `FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` posé au démarrage (après
  la DACL du lot W1) sur `%LOCALAPPDATA%\PCRManager` et tout son contenu, dont `documents/`,
  `pcr.db` et le profil `EBWebView`, par handle ouvert sans suivre de lien
  (`FILE_FLAG_OPEN_REPARSE_POINT`, jonctions jamais traversées), puis relu ; profondeur bornée
  (32). Un fichier ajouté entre deux lancements est marqué au lancement suivant ; le dossier
  n'est de toute façon pas dans les emplacements indexés par défaut.
- **Aucun fichier temporaire en clair dans `%TEMP%`** (audit du 15/12/2026) : aucun appel à
  `temp_dir()` ni à `tempfile` hors des tests (`tempfile` est une dépendance de test) ; les
  fichiers « en cours » restent dans le dossier privé de l'application ; SQLite garde ses
  tables et tris temporaires en mémoire (`SQLITE_TEMP_STORE=2` de SQLCipher, plus
  `PRAGMA temp_store = MEMORY` posé et relu à chaque ouverture, `db::temp_store_en_memoire`) ;
  le frontend ne crée aucun fichier (pas de `createObjectURL` ni de téléchargement), les PDF et
  sauvegardes passent par Rust vers l'emplacement choisi. Seul l'installeur extrait l'installeur
  WebView2 de Microsoft dans `%TEMP%` à l'installation (aucune donnée).
- **Installeur** : NSIS par machine (`installMode: perMachine`, dans `Program Files`, droits
  d'administrateur à l'installation). La case « Supprimer les données de l'application » du
  désinstalleur de Tauri est gardée, décochée par défaut (décision utilisateur). Cochée, elle
  supprime `%LOCALAPPDATA%\PCRManager` **du compte qui lance la désinstallation** (si un autre
  compte administrateur la lance, les données de l'utilisateur restent), par une suppression
  ordinaire (pas d'effacement sûr ; BitLocker protège le disque) et sans toucher aux clés TPM ni
  à la clé Windows Hello : pour tout effacer, lancer d'abord « EFFACER » dans l'application.
- **Signature** : voir `build-deploy.md` (certificat auto-signé réservé à la signature de code,
  clé RSA 2048 non exportable dans le TPM du PC de signature, signature locale sans horodatage
  en ligne, signature Authenticode de l'installeur WebView2 en cache vérifiée avant).
  **Limite acceptée** (décision utilisateur du 16/12/2026) : RSA 2048 et non 3072, car la
  plupart des TPM 2.0 (firmware Intel PTT, AMD fTPM) ne créent pas de clé RSA 3072. RSA 2048
  reste admis pour la signature de code (environ 112 bits de sécurité classique) ; une
  signature ne protège aucune donnée et ne peut pas être « déchiffrée plus tard », et la clé
  non exportable dans le TPM vaut mieux qu'une clé 3072 logicielle copiable. Le certificat dure
  3 ans ; au renouvellement, passer à 3072 si le TPM le permet. Sans TPM (`-SansTpm`) : clé
  logicielle RSA 3072. La règle « 3072 pour une clé logicielle » n'est vérifiable que sur le
  PC de signature : sur le Dell, un `.cer` ne dit pas où vit la clé, seuls RSA 2048 au moins et
  l'empreinte (à comparer) sont contrôlés.

## Clé de la base sous Windows : Windows Hello et TPM (lot W2, 15/12/2026)

Code : `src-tauri/src/protection_cle.rs` (logique, testée avec un faux protecteur en mémoire),
`protection_windows.rs` (CNG et `KeyCredentialManager`), `auth_windows.rs` (commandes,
verrouillage). Le module se branche en décorateur du point d'extension `SecretStore` du lot W1 :
l'élément combiné `secrets_v2` (clé de la base + secret TOTP) n'est plus jamais écrit dans le
Gestionnaire d'identifiants (DPAPI seul), mais enveloppé dans un fichier par méthode active.

- **Code TOTP** (`cle_totp.bin`) : une clé RSA 2048 **non exportable** du TPM (« Microsoft
  Platform Crypto Provider », nom `PCRManager-cle-totp`) enveloppe en RSA-OAEP-SHA256 une clé
  AES-256-GCM aléatoire, qui chiffre le contenu. Sans TPM, la méthode est refusée.
- **Windows Hello** (`cle_hello.bin`) : un défi aléatoire de 32 octets (non secret, dans le
  fichier) est signé par la clé Hello (`KeyCredentialManager`, nom `PCRManager`, vérification de
  l'utilisateur : code PIN, visage ou empreinte). KEK = HKDF-SHA256(signature, sel de 32 octets,
  `PCRManager-win-hello-v1`) chiffre le contenu en AES-256-GCM, et le résultat est enveloppé une
  seconde fois par une autre clé TPM non exportable (`PCRManager-cle-hello`). Le lien est donc
  cryptographique (sans la signature Hello, pas de clé), pas seulement une demande de
  consentement. L'activation signe deux fois le même défi : une signature instable (RSA-PSS
  aléatoire) est refusée, puis le fichier est relu et déchiffré avant d'être gardé.
- **Attestation** : une clé Hello purement logicielle (« attestation non prise en charge ») est
  refusée ; si l'attestation est momentanément indisponible, l'activation est acceptée avec un
  avertissement (la couche TPM reste là).
- **Format versionné** : `PCRW` | version `1` | algorithme (`1` TPM, `2` Hello) | … ; l'en-tête
  entier est la donnée authentifiée (AAD) de chaque couche AES-GCM : tout octet modifié est refusé.
- **Les deux méthodes peuvent être actives** : chacune suffit pour ouvrir la base, la
  protection vaut alors celle de la plus faible. Il reste toujours au moins une méthode active
  (refusé côté Rust ; retirer Hello exige que le code TOTP déchiffre vraiment la clé). Ajouter,
  retirer ou reconfigurer une méthode exige d'être connecté et une confirmation par une méthode
  active (valable 2 minutes, consommée seulement par une opération réussie ; pour le code TOTP,
  prise au début de la configuration, avant le QR code). Une confirmation par Hello ne touche pas
  aux secrets de la session (une annulation ne déconnecte rien). Activer Hello déjà actif est
  refusé (la nouvelle clé Hello rendrait l'ancien fichier illisible).
- **Migration** : un ancien `secrets_v2` du Gestionnaire d'identifiants (W1, DPAPI seul) avec
  TOTP est ré-enveloppé par le TPM dès le démarrage, avant l'écran de connexion ; l'ancien
  élément n'est supprimé qu'après écriture, relecture et ouverture réussie de la base (schéma du
  lot I). Sans TPM, l'ancien code reste proposé (marqueur `totp_actif`) et rien n'est perdu.
  Au premier lancement, tant qu'aucune méthode n'est choisie, la clé reste en mémoire seulement
  et un marqueur non secret (`base_sans_methode`) est posé : si l'application est fermée avant le
  choix, la base créée (vide : aucune connexion n'était possible) est effacée au démarrage
  suivant, jamais une base dont la clé est connue.
- **Pas de code de récupération** (décision W2) : si Hello ou le TPM change (carte mère, TPM
  effacé, compte Windows recréé), la clé ne se déchiffre plus. Un message clair l'explique ; la
  base reste sur le disque, jamais supprimée ; seule issue : réinitialiser (« EFFACER ») puis
  importer la dernière sauvegarde chiffrée. D'où le rappel de sauvegarde des Paramètres (30 jours
  ou 50 créations, modifications ou suppressions).
- **Verrouillage** : immédiat à la mise en veille (`PBT_APMSUSPEND`) et au verrouillage de la
  session Windows (Win+L, `WTS_SESSION_LOCK`), détectés par Rust (repli côté interface : dérive
  du minuteur de plus de 60 s) ; après 15 min sans clavier ni souris ; au retour après 30 min d'application réduite. La base est fermée, les secrets en
  mémoire effacés (`zeroize`) et la clé Hello dérivée oubliée. Une saisie non enregistrée reste
  **en mémoire seulement** (jamais `localStorage`, `sessionStorage`, IndexedDB ni disque), cachée
  derrière l'écran de verrouillage et retrouvée après la reconnexion ; fermer l'application la
  perd.
- **Réinitialisation** : efface aussi les deux fichiers, les clés TPM et la clé Hello ; le mot
  « EFFACER » reste exigé et rien n'est lu ni renvoyé.
- **Fournisseur logiciel** : le fournisseur CNG logiciel (« Microsoft Software Key Storage
  Provider ») n'est utilisé qu'en développement (`debug_assertions`, poste sans TPM) ; un test
  vérifie qu'il ne peut pas servir en version publiée.
- **Commandes de connexion sans session ouverte** (lot W2, en plus de `reinitialiser_application`) :
  `methodes_connexion` (rend seulement les méthodes actives et disponibles, aucune donnée ni
  secret lu), `hello_login` et `totp_login` (ce sont les connexions), `totp_setup_*` et
  `hello_activer` au **premier lancement seulement** (aucune méthode active, aucun ancien
  élément DPAPI portant un code TOTP, pas de mode Mac : sinon session et confirmation récente
  exigées), `compteur_totp_creer` (crée seulement le compteur d'échecs du TPM avec la
  confirmation de Windows, ne lit ni ne rend aucune donnée ; sans session, permis seulement au
  premier lancement ou quand un code TOTP est configuré, jamais pour Windows Hello seul ; voir
  « Compteur d'échecs TOTP »). La règle de CLAUDE.md sera réécrite au lot W7 (nettoyage de la
  documentation macOS).
- **Chaque méthode suffit seule** : avec Hello et TOTP actifs, un `cle_totp.bin` illisible
  n'empêche pas la connexion par Hello (copie déchiffrée par Hello utilisée) ; rien n'est
  supprimé. Hello n'est pas activé tant que le code TOTP d'une installation W1 est encore dans
  l'ancien élément DPAPI (migration d'abord). L'ancien élément resté après une migration non
  vérifiée (base occupée) est retiré à la connexion suivante, après vérification (lot I).
- **Compteur d'échecs TOTP** (décisions utilisateur du 15/12/2026) : **compteur monotone du
  TPM** (index NV de type compteur `0x01304352`, `compteur_tpm.rs`, commandes TPM 2.0 envoyées
  par TBS). Chaque tentative augmente d'abord le compteur, **avant la vérification du code** ;
  si le compteur est indisponible (TPM absent, TBS refusé, index qui n'est pas un compteur), la
  vérification est refusée (jamais de repli logiciel, le mode TOTP exige déjà un TPM). Échecs =
  valeur du compteur − référence ; la référence (valeur au dernier succès) est rangée dans
  `echecs_totp.bin` (dossier privé, format `PCRW` algorithme 3, AES-256-GCM sous une clé
  enveloppée par la clé TPM `PCRManager-echecs-totp`). Le compteur ne recule jamais : remettre
  une ancienne copie de la référence donne plus d'échecs, pas moins ; supprimer l'index et le
  recréer ne le fait pas reculer (le TPM part de la plus grande valeur connue), mais un
  administrateur qui supprime l'index **et** la référence remet les échecs à zéro (index neuf :
  référence posée à sa valeur) ; il est hors du modèle (voir plus bas). Référence
  absente alors que le code est configuré, illisible ou plus haute que le compteur : 9 échecs
  (attente la plus longue, 300 s), donc la supprimer ne fait gagner aucun temps. À partir de 5
  échecs, attente de 30 s doublée jusqu'à 300 s ; au lancement suivant, la première tentative
  impose d'abord l'attente due aux échecs déjà comptés. Remise à zéro : référence mise à la
  valeur du compteur après un code juste ; « EFFACER » efface la référence et sa clé TPM, et
  **garde l'index** (le supprimer exigerait des droits d'administrateur ; il ne recule jamais) :
  la configuration suivante du code réutilise l'index s'il est exactement le nôtre et repart de
  sa valeur actuelle (aucune élévation). Aucune donnée personnelle
  ne passe par le TPM. Une seule vérification de code à la fois (connexion, confirmation,
  configuration). Le code est comparé en temps constant, sans copie du code attendu dans une
  chaîne. Code TOTP d'une installation du lot W1 migré au démarrage : la référence est posée
  tout de suite (aucun échec), pas d'attente de 5 min à la première connexion. Référence
  absente sur un TPM neuf (compteur sous 9) : le compteur est d'abord augmenté jusqu'à 9.
  `TPM_RC_NV_RATE` : nouvel essai après 1 s (au plus ~5 s), les autres avertissements après
  100 ms. **Création de l'index par un assistant élevé** (décision utilisateur du 16/12/2026) :
  TBS refuse `TPM2_NV_DefineSpace` à un processus non élevé (`TPM_E_COMMAND_BLOCKED`,
  0x80280400, constaté sur le Dell le 15/12/2026 ; `NV_Increment`/`NV_Read` passent).
  L'application ne crée donc jamais l'index elle-même. À la configuration du code (ou à la
  connexion d'une installation du lot W1 qui a un code sans index), l'interface explique que
  Windows va demander une confirmation, puis `compteur_totp_creer` relance l'exécutable de
  l'application par `ShellExecuteExW` (verbe « runas » : invite UAC, ou identifiants d'un
  administrateur sur un compte standard) avec **un seul argument fixe**
  (`--pcr-creer-compteur-tpm`, `assistant_compteur.rs`). Dans ce mode, `main` s'arrête avant
  Tauri : aucune fenêtre, aucune base, aucun fichier lu ou écrit, aucun journal, aucune donnée
  reçue de l'appelant (index et attributs sont des constantes ; tout autre argument, ou un
  argument interne `--pcr-…` inconnu, est refusé avec un code de sortie). L'assistant crée
  l'index (owner, AUTHWRITE | AUTHREAD | NO_DA, type compteur, SHA-256, sans politique,
  8 octets) et sort. L'application non élevée ne croit pas le code de sortie : elle **relit la
  zone publique** et n'utilise l'index que s'il est exactement conforme (seul TPMA_NV_WRITTEN
  peut s'ajouter) ; un index déjà présent avec d'autres attributs, une politique, un autre
  algorithme ou une autre taille est refusé, jamais réutilisé (message clair). Refus de l'invite
  ou compte non administrateur : message clair, code TOTP non configuré, Windows Hello intact,
  rien d'écrit. Un index neuf pose la référence d'un code déjà configuré (migration W1 : aucune
  attente) ; un index réutilisé ne la pose jamais ; aucun code configuré, ou réinitialisation
  commencée pendant la demande (même terminée, génération relue sous le verrou) : rien n'est
  écrit. Après un refus ou un échec, nouvelle demande refusée pendant 10 s (pas d'invites UAC
  enchaînées par un appel répété). Référence d'un code migré du lot W1 posée sur un fil à part
  sous le verrou de démarrage (jamais de commande du TPM sur le fil principal). Augmentation
  jusqu'à 9 sur un TPM neuf : au plus 9 commandes, la valeur doit monter à chaque fois, sinon
  compteur indisponible (jamais de boucle sans fin). Une seule demande à la fois ; sans session,
  la création n'est permise que pour la première configuration ou une installation avec code
  TOTP. Le message « compteur pas encore créé » reste le repli à la connexion. Le TOTP n'est
  jamais disponible sans TPM (repli logiciel de développement compris).
  **Modèle de menace de l'assistant** : un administrateur peut tout (supprimer l'index, effacer
  le TPM, lire la mémoire) ; il est hors du modèle, comme pour BitLocker. Un programme
  malveillant sous le compte de l'utilisateur, non élevé : il peut lancer lui-même l'assistant,
  ce qui ne fait qu'afficher une invite UAC et créer au plus le même index (aucune donnée, aucun
  effet sur les échecs déjà comptés) ; il peut afficher sa propre invite UAC à tout moment, avec
  ou sans PCR Manager (l'invite montre le programme et l'éditeur : à vérifier par
  l'utilisateur) ; il ne peut ni supprimer l'index ni le faire reculer, ni en créer un faux
  (création réservée à un processus élevé). S'il peut remplacer l'exécutable de l'application
  (installation dans un dossier de l'utilisateur), l'invite UAC lancerait son code élevé : c'est
  le cas général de toute élévation d'un programme modifiable par l'utilisateur. Même cas pour
  une DLL déposée dans le dossier de l'exécutable (par exemple `tbs.dll`, qui n'est pas une
  « KnownDLL »). **Fermé par le lot W5** : installation par machine (`installMode:
  "perMachine"`, `C:\Program Files\PCR Manager`, dossier hérité de Program Files que seuls les
  administrateurs, SYSTEM et TrustedInstaller peuvent modifier) ; la version publiée ne lance
  l'invite UAC que si son propre exécutable (`current_exe`, chemin court 8.3 développé) est
  dans un dossier placé **directement** dans Program Files (dossier connu
  `FOLDERID_ProgramFiles`, jamais une variable d'environnement ; préfixe comparé par composant,
  `.` et `..` refusés, sous-dossier plus profond refusé : un dossier d'éditeur tiers peut être
  ouvert en écriture aux utilisateurs) **et** si ce dossier comme l'exécutable ont pour
  propriétaire SYSTEM, Administrateurs ou TrustedInstaller et ne donnent aucun droit de
  modification (écriture, ajout, suppression, renommage, DACL, propriétaire, droits génériques)
  à un autre compte, ni sur l'objet ni en entrée héritable (sinon chaque fichier déposé
  ensuite dans le dossier, DLL comprise, l'hériterait ; seul CREATOR OWNER y est admis) (DACL
  relue, entrées autres qu'autorisation simple ou refus rejetées) ; Program Files lui-même
  passe le même contrôle (jamais supposé protégé). Chaque objet (Program Files, dossier,
  exécutable) est contrôlé sur une poignée gardée ouverte sans partage en suppression jusqu'au
  retour de `ShellExecuteExW` : ni renommage ni remplacement pendant l'invite UAC, et c'est le
  chemin long contrôlé, non le chemin brut, qui est lancé ;
  sinon message clair, aucune invite et pas de pause de 10 s (`assistant_compteur::
  emplacement_protege`, `protection_windows::emplacement_installe`, contrôle levé seulement en
  développement). Propriétaire exigé : SYSTEM, Administrateurs ou TrustedInstaller ; si
  l'UAC est désactivé ou si la stratégie « propriétaire par défaut des objets créés par les
  administrateurs » vaut « créateur de l'objet », les fichiers installés appartiennent au
  compte de l'administrateur et le code TOTP ne peut pas être configuré (échec fermé, message
  « réinstaller dans Program Files » trompeur) : garder l'UAC activé (réglage par défaut).
  L'assistant restreint la recherche des DLL à System32
  (`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`, sinon il sort sans rien faire)
  avant de charger `tbs.dll`, chargée en différé (`build.rs`, contrôlé par `dumpbin` dans la
  CI et par le script de signature sur l'exécutable signé, échec fermé). **Cas restant** : les DLL
  importées normalement par l'exécutable (hors KnownDLLs) sont toujours cherchées d'abord dans
  son dossier, avant `main` ; ce dossier n'étant modifiable qu'en administrateur (hors du
  modèle), il n'y a plus de cas non élevé. Un administrateur qui installe dans un dossier que
  l'utilisateur peut modifier (par exemple `C:\PCR Manager`) ne peut pas configurer le code
  TOTP (invite refusée), ce qui reste sûr. Limites acceptées : l'index est créé avec l'autorisation vide de la
  hiérarchie propriétaire (vérifiée sur le Dell : `ownerAuthSet` = 0) ; un programme qui tourne sous le compte de l'utilisateur peut
  fabriquer une référence (clé publique du TPM) comme il peut déchiffrer `cle_totp.bin` — hors
  du modèle du TOTP (personne au clavier).
- **Confirmation pour configurer le code TOTP** : prise au début de la configuration, valable
  10 minutes (`DUREE_CONFIG_TOTP`, le temps de scanner le QR code) ; expirée, le secret en attente
  est effacé et une nouvelle confirmation est exigée.
- **Verrouillage côté interface** : l'application est cachée immédiatement, avant toute réponse
  du backend ; sans réponse de `methodes_connexion` en 3 s, l'installation est considérée
  protégée et la base est fermée.
- **Effacement en mémoire** : les contrôles du contenu combiné (présence du code TOTP, clé de la
  base) lisent une structure effacée à sa libération, jamais un `serde_json::Value` ; un contenu
  déchiffré non UTF-8 ne laisse pas de copie ; la signature Windows Hello (qui dérive la KEK) est
  effacée du tableau et du tampon WinRT. Une activation Hello qui échoue après la création de la
  clé (signature annulée, erreur du TPM) retire la clé Hello et la clé TPM.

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
- **Audit des dépendances Rust** : `cargo audit` (lu depuis `src-tauri/`, exceptions dans `src-tauri/.cargo/audit.toml`, chacune justifiée). Depuis le 09/12/2026, aucune exception : les avis RUSTSEC-2026-0194 / -0195 sur `quick-xml` 0.39 (déni de service sur un XML malveillant), autrefois ignorés, sont corrigés en passant `plist` à 1.10.5 (utilisé par Tauri, `quick-xml` 0.42) et `wayland-scanner` à 0.31.11 (Linux seulement, `quick-xml` 0.41) ; `quick-xml` 0.39 n'est plus dans `Cargo.lock`. Attention : l'ancienne exception disait `plist` utilisé seulement à la compilation, c'était inexact. Le crate `tauri` lui-même en dépend et, sur macOS, relit à l'exécution le `Info.plist` du paquet de l'application (pour relancer l'application) ; aucune donnée externe n'est analysée, mais un avis futur sur `plist` ou `quick-xml` ne peut pas être ignoré au motif « compilation seulement ».
- **Clé de chiffrement DB** : en production, la clé de chiffrement doit être dérivée d'un secret utilisateur robuste (par ex. via PBKDF2 ou Argon2 à partir d'un mot de passe maître ou de la Passkey elle-même) et jamais en dur dans le code.

## Limitation et considérations futures

En phase 2, un mécanisme de récupération d'accès (recovery codes, second authenticateur) et une dérivation de clé robuste seront implémentés pour renforcer la sécurité opérationnelle.

## Post-quantique (lot Q, 07/12/2026)

Règle : `CLAUDE.md`, « Prêt pour le post-quantique, dans la mesure du possible avec le vieux Mac ».

### La menace : « collecter maintenant, déchiffrer plus tard »

Un attaquant peut copier aujourd'hui un fichier chiffré (sauvegarde `.pcrexp` envoyée par erreur,
disque copié, échange réseau enregistré) et attendre un ordinateur quantique capable de casser la
cryptographie asymétrique classique (ECDH, ECDSA, RSA : algorithme de Shor). Les données de santé
des travailleurs doivent rester confidentielles pendant des décennies : tout ce qui protège des
données stockées ou transmises par un échange de clés classique est donc exposé à long terme.
Le chiffrement symétrique et les hachages ne sont qu'affaiblis (algorithme de Grover : sécurité
divisée par deux en bits) : AES-256 et SHA-256 gardent une marge suffisante.

### Inventaire (vérifié dans le code le 07/12/2026)

Classement : **(a)** déjà résistant (symétrique 256 bits, hachage) ; **(b)** hybride possible
maintenant ; **(c)** limite acceptée, avec la raison.

| Usage | Algorithmes | Classe | Commentaire |
|-------|-------------|--------|-------------|
| Base SQLCipher (`pcr.db`) | AES-256-CBC, HMAC-SHA512 par page, PBKDF2-HMAC-SHA512 (256 000 itérations) sur une clé aléatoire de 256 bits | (a) | La clé n'est pas un mot de passe : sa dérivation n'a pas à être lente. Format SQLCipher 4 : en-tête et paramètres gérés par SQLCipher (version portée par la bibliothèque, base 1.0.0 toujours lue). |
| Clé de la base, modes legacy et TOTP (trousseau, `secrets_v2` ; anciens éléments `db_encryption_key`, `totp_secret`) | Rangement par macOS (trousseau de session) | (c) | Algorithmes du trousseau choisis par macOS, hors de portée de l'application (à vérifier : chiffrement du fichier de trousseau sous Catalina). Le contenu JSON porte sa version dans le nom du compte (`secrets_v2`). |
| Clé de la base, mode Mac (`mac_wrapped_db_key.bin`) | ECIES d'Apple `kSecKeyAlgorithmECIESEncryptionCofactorVariableIVX963SHA256AESGCM` avec une clé **P-256 du trousseau** (`com.pcrmanager.mac.db-wrap`, Touch ID ou mot de passe macOS) | (c) **limite acceptée** (décision du 07/12/2026) | Seul usage **actuel** d'asymétrique sur une donnée stockée. Malgré son nom dans le code (« Secure Enclave »), la clé est créée sans `kSecAttrTokenIDSecureEnclave` : c'est une clé logicielle du trousseau (compatible avec tous les Mac). Un attaquant qui copie le disque (fichier enveloppé + base + trousseau) et disposera d'un ordinateur quantique pourrait retrouver la clé de la base. Selon l'en-tête `SecKey.h` d'Apple, cette variante ECIES utilise AES-GCM **128 bits** avec une clé P-256 (à vérifier sur le Mac) : sous la règle AES-256. Le fichier ne porte pas de version, mais il est reconnaissable (sortie ECIES d'Apple : point éphémère non compressé de 65 octets commençant par `0x04`) : une future version pourra le relire et le remplacer sans perte. Laissé tel quel : voir « Limites acceptées ». |
| Sauvegarde chiffrée `.pcrexp` (`export_import.rs`) | Argon2id v1.3 (code de 16 caractères, 10 pour une sauvegarde plus ancienne) → AES-256-GCM, sel 128 bits, nonce 96 bits aléatoires | (a) | Corrigé par le lot Q (Q2) : format versionné `PCREXP02` (voir ci-dessous). Le maillon faible n'est ni AES ni le quantique, mais l'entropie du code : ≈ 79 bits avec 16 caractères (décision du 07/12/2026), contre ≈ 49,5 bits avec 10. |
| Secret TOTP | HMAC-SHA1 (RFC 6238, 6 chiffres, 30 s), secret de 160 bits aléatoires dans le trousseau | (c) | Authentification seulement (aucune donnée chiffrée) : un code expire en 30 s, rien à déchiffrer plus tard ; HMAC-SHA1 reste sûr comme fonction pseudo-aléatoire. SHA-1 imposé par la compatibilité des applications d'authentification (`algorithm=SHA1` dans le QR) ; **SHA-1 gardé par choix** (décision du 07/12/2026) : voir « Limites acceptées ». |
| Réinitialisation (lot L) | Aucune cryptographie | — | Efface seulement (base, documents, éléments du trousseau, clé du mode Mac, fichiers d'état). |
| Logo de l'établissement | Dans la base SQLCipher | (a) | Jamais en fichier en clair. |
| Documents joints et rapports (`documents/`) | **Aucun chiffrement par l'application** | (c) | En clair sur le disque par décision de l'utilisateur (05/12/2026) ; protection laissée au chiffrement du disque de macOS (FileVault). Chiffrés dans la sauvegarde `.pcrexp`. |
| PDF et fichiers « Enregistrer sous… » | Aucun chiffrement | (c) | Écrits en clair à l'endroit choisi par l'utilisateur (décisions antérieures). |
| Aléa | `OsRng` (générateur du système, crate `rand` 0.9 / `getrandom`), `uuid` v4 | (a) | Clés, sels, nonces, codes, noms de documents. |
| Ancien protocole iPhone (`auth_iphone.rs`, `ecies.rs`, P-256 + HKDF + AES-GCM, serveur HTTP local) | — | Retiré | Vérifié : supprimés par `71aab32` avec les crates `p256`, `sha2`, `hkdf` ; plus aucun code ECIES en Rust (seul reste l'appel ECIES d'Apple du mode Mac). `docs/auth-iphone-architecture.md` et la section « iPhone Auth Protocol » de `CLAUDE.md` décrivent ce code disparu. |
| Outil de diagnostic du téléphone (lot P1, `outils/diagnostic-telephone/`) | TLS 1.3 et 1.2 par `rustls` 0.23 avec le fournisseur `ring` (échange X25519, P-256 ou P-384) ; autorité et certificat ECDSA P-256 / SHA-256 (`rcgen`) ; empreintes SHA-256 ; Web Crypto testé côté téléphone (SHA-256, AES-GCM, ECDH P-256, HKDF) | (c) pour l'outil | L'outil ne transporte **aucune donnée** : rien à protéger à long terme. Vérifié dans les sources de `rustls` 0.23.48 : le fournisseur `ring` n'a aucun échange post-quantique ; seul le fournisseur `aws-lc-rs` offre `X25519MLKEM768` et `SECP256R1MLKEM768` (hybrides). |
| Saisie depuis le téléphone (lot P, conçue, non implémentée) | TLS + chiffrement de bout en bout ECDH P-256 / HKDF-SHA-256 / AES-256-GCM | (b) | Le lot P3 doit intégrer l'échange hybride P-256 + ML-KEM-768 décrit dans [saisie-telephone.md](./saisie-telephone.md#54-post-quantique--échange-de-clés-hybride-version-2-du-protocole). |

### Sauvegardes chiffrées : formats versionnés (Q2)

Fichier `.pcrexp` = base64( version (8 octets) ‖ sel (16) ‖ nonce (12) ‖ chiffré AES-256-GCM avec
étiquette de 16 octets ). La version fixe à elle seule tous les algorithmes et paramètres : un
fichier ne choisit jamais ses paramètres (un fichier piégé ne peut pas imposer une dérivation
démesurée).

| Version | Écrite par | Dérivation du code | Données associées AES-GCM |
|---------|-----------|--------------------|---------------------------|
| `PCREXP01` | jusqu'à la 1.6 | Argon2id v1.3, 19 Mio, 2 passes, 1 voie (valeurs par défaut de la crate `argon2` 0.5, figées dans le code) | aucune |
| `PCREXP02` | lot Q (1.7) | Argon2id v1.3, 64 Mio, 3 passes, 4 voies (RFC 9106 § 4, second jeu recommandé, pour une mémoire limitée) | en-tête complet (version, sel, nonce) |
| `PCREXP03` | depuis le lot S | identique à `PCREXP02` | en-tête complet (version, paramètres, sel, préfixe de nonce, taille des morceaux), pour chaque morceau |

- L'import lit les deux versions (fixtures `src-tauri/tests/fixtures/sauvegarde_pcrexp01.pcrexp`,
  produite par le code d'avant le lot Q, et `sauvegarde_pcrexp02.pcrexp`) ; une version
  `PCREXP` suivie d'un numéro supérieur est refusée avec « version plus récente », une version
  abîmée avec « pas un export valide », sans rien modifier.
- Une sauvegarde `PCREXP02` n'est pas lisible par une version antérieure au lot Q (refus « pas un
  export valide », aucune donnée modifiée) : mettre à jour les deux postes.

### Sauvegardes par morceaux : `PCREXP03` (lot S, 07/12/2026)

Seul format écrit depuis le lot S (`src-tauri/src/commands/sauvegarde_flux.rs`). Aucune limite de
taille totale : la sauvegarde n'est jamais tenue en mémoire en entier, elle est écrite et lue au
fil de l'eau, et chaque document passe directement de son fichier au flux chiffré (et
inversement).

- **Fichier** (octets bruts) : en-tête de 47 octets en clair — `PCREXP03` ‖ Argon2id m, t, p
  (3 × 4 octets) ‖ sel (16) ‖ préfixe de nonce (7) ‖ taille des morceaux (4) — puis des morceaux
  chiffrés de 64 Kio + étiquette GCM de 16 octets (le dernier plus court). Les paramètres de
  l'en-tête doivent être exactement ceux de la version (64 Mio, 3, 4 ; 64 Kio), sinon « pas un
  export valide » sans aucune dérivation : un fichier piégé n'impose jamais son coût.
- **Chiffrement** : clé AES-256 = Argon2id du code (mêmes paramètres et même normalisation que
  `PCREXP02`) ; construction **STREAM** (Hoang, Reyhanitabar, Rogaway, Vizár, 2015) de la crate
  `aead` de RustCrypto, déjà présente avec `aes-gcm` (aucune nouvelle crate) : nonce de 96 bits =
  préfixe aléatoire (56 bits) ‖ numéro du morceau (32 bits) ‖ drapeau « dernier morceau ».
  Chaque nonce est unique pour une clé (clé propre au fichier par son sel aléatoire, compteur
  borné : la crate refuse de dépasser 2³² morceaux, soit 256 Tio). L'en-tête complet est la
  donnée associée de chaque morceau.
- **Ce qui est refusé** (tests `sauvegarde_flux::tests`) : octet modifié n'importe où, morceaux
  réordonnés, dupliqués ou retirés, fichier coupé à la frontière d'un morceau (le dernier restant
  n'a pas le drapeau), octets ajoutés après le dernier morceau, morceau pris dans une autre
  sauvegarde, en-tête modifié, mauvais code. Message : « code incorrect ou fichier modifié », ou
  « incomplet ou abîmé » quand le premier morceau s'authentifie mais pas la suite.
- **Retour à un ancien format** (revue sécurité 1, test `retour_a_un_ancien_format_refuse`) : une
  sauvegarde `PCREXP03` présentée comme `PCREXP02` garde la même clé si le sel est recopié
  (mêmes paramètres Argon2id), mais l'étiquette GCM de chaque morceau porte sur l'en-tête
  `PCREXP03` complet : avec l'en-tête `PCREXP02` (36 octets, autre version) rien ne
  s'authentifie. Présentée comme `PCREXP01`, la clé elle-même change (autres paramètres). Un
  fichier `PCREXP01` ou `PCREXP02` valide ne se fabrique qu'avec un code choisi par l'attaquant :
  il n'apprend rien d'une sauvegarde existante, comme au lot Q.
- **Contenu en clair** : suite de cadres (type, longueur sur 8 octets, contenu) : données (JSON
  gzip, sans les documents, 260 Mo au plus une fois décompressé), puis pour chaque document sa
  description, son contenu par tranches de 1 Mio au plus et une fin (ou « abandonné » s'il est
  devenu illisible pendant l'export), puis un cadre de fin obligatoire.
- **Bornes anti-abus** (le format n'en a pas besoin, l'import si) : 50 Mo par document (la
  limite d'un document ajouté dans l'application : un plus gros ne vient pas d'un export),
  100 000 documents (bien au-delà d'une installation réelle, borne le nombre de fichiers créés),
  description d'un document 64 Kio, et 256 Mio pour le poids en mémoire de toutes les
  descriptions ensemble (elles restent en mémoire jusqu'à la fin de l'import ; poids = octets
  plus 64 octets par valeur JSON, clés comprises, car 64 Kio de `[0,0,…]` occupent environ
  1 Mio une fois lus ; une description réelle pèse environ 1 Kio, 2 Kio au plus avec le plus long
  nom de fichier macOS). Ces bornes sont vérifiées aussi à l'export : une sauvegarde que l'import
  refuserait n'est jamais produite, l'export est refusé avec un message clair. Les données (JSON)
  sont bornées à 32 Mi valeurs JSON, comptées avant leur lecture (environ 1 Gio en mémoire au
  plus ; sans cette borne, 260 Mo de `[0,0,…]` en occuperaient plus de 4), dans tous les formats
  (`PCREXP01` à `03`) et à l'export. Les bornes sont vérifiées avant toute allocation. Un document de plus de 50 Mo n'est pas exporté et il est
  signalé (nom, élément, taille) ; jamais d'exclusion silencieuse ni de limite totale. Un
  document agrandi au-delà de 50 Mo pendant l'export est abandonné dans le flux et signalé de
  même (par son nom), sans être compté comme manquant. Les documents abandonnés comptent dans
  la borne des 100 000.
- **Mémoire bornée** : un morceau de 64 Kio en chiffrement, un tampon de lecture de document ;
  seules les données (sans les documents) sont en mémoire, comme avant. Le test
  `memoire_bornee_sur_plus_de_300_mo_de_documents` mesure le pic d'allocation pour une
  sauvegarde de plus de 300 Mo : moins de 8 Mio pour l'écriture des documents, et moins de
  8 Mio en plus des 64 Mio fixes de la dérivation Argon2id pour l'analyse et l'import. Cette
  dérivation (la même à l'export) ne dépend pas de la taille de la sauvegarde.
- **Import tout ou rien** : le contenu d'un document n'est écrit qu'une fois son morceau
  authentifié, et il n'est utilisé (référencé en base) qu'après l'authentification du dernier
  morceau, la validation de tout le contenu et celle de la transaction. Pendant la lecture, les
  documents sont écrits dans `documents/` (droits `0600`, sous Windows DACL privée, noms aléatoires que rien ne
  référence), sous un marqueur d'écritures en cours (`.ecritures-en-cours-*`) noté sur le disque
  avant chaque fichier, et supprimés si la suite du fichier est refusée, si l'import échoue, en
  cas de déconnexion ou de panique (suppression dans `Drop`). Après un arrêt brutal, ils sont
  supprimés à l'ouverture suivante de la base (après l'authentification : il faut la base pour
  savoir qu'aucun document ne les référence), pas dès le démarrage ; d'ici là ils restent dans
  `documents/`, comme les documents enregistrés (en clair, voir « Limites acceptées »). Un
  marqueur tenu par un import en cours n'est pas traité par une reconnexion pendant cet import ;
  un arrêt efface cette liste (en mémoire seulement), le marqueur est alors traité. Seuls les
  fichiers que la transaction validée référence sont gardés. L'analyse (première étape) lit tout
  le fichier sans rien écrire.
- **Fichiers en cours** : la sauvegarde préparée à l'export et le fichier transmis par la fenêtre
  à l'import sont dans `sauvegardes-en-cours/` du dossier de l'application (droits `0700` /
  `0600`, sous Windows DACL privée, nom aléatoire de 128 bits, aucun lien suivi : vérifié avant
  l'ouverture, puis `O_NOFOLLOW` sur macOS ou `FILE_FLAG_OPEN_REPARSE_POINT` et refus d'un point
  d'analyse sous Windows), **toujours chiffrés** ; supprimés quand la fenêtre se ferme ou que la page est
  quittée (même pendant un export ou une transmission), en cas d'échec (y compris un fil
  interrompu), à l'export ou à l'import suivant, après un import validé, au démarrage de
  l'application pour ceux d'une exécution précédente, et par la réinitialisation — jamais à une
  reconnexion, qui laisserait la fenêtre ouverte sans son fichier. Après une déconnexion, ils
  restent (chiffrés, code jamais rendu) jusqu'au démarrage suivant ou à l'opération suivante. Aucun contenu en clair n'est jamais écrit hors de `documents/` (où les
  documents sont déjà en clair, décision du 05/12/2026). La fenêtre n'échange que des tranches
  du fichier **chiffré** (4 Mo, en base64) et un identifiant, jamais un chemin.
- **Enregistrement** : recopie au fil de l'eau avec l'enregistrement sûr du lot Q (temporaire
  `O_EXCL` `0600` (sous Windows, droits hérités du dossier choisi), synchronisation `F_FULLFSYNC` avec repli ou
  `FlushFileBuffers`, renommage, fichier en lecture seule
  refusé).
- **Session** : revérifiée, à l'export comme à l'import et à l'analyse, après la dérivation,
  avant chaque document et tous les 16 Mio de documents ; à l'export, encore une fois après
  l'écriture (ni fichier ni code rendus après une déconnexion, fichier supprimé) ; à l'import,
  sous le verrou de la base avant d'écrire. Une déconnexion ou une réinitialisation pendant une
  longue opération n'écrit donc rien en base et ne rend rien à la fenêtre.
- **Mémoire effacée** : tampons des morceaux (chiffrement, déchiffrement, lecture des
  documents), données JSON et gzip, descriptions brutes et clé effacés (`zeroize`). Restent non
  effacés, comme pour `PCREXP02` : l'état interne du décompresseur gzip (tampon de 32 Kio et
  fenêtre), les valeurs JSON intermédiaires (descriptions comprises) et les 8 premiers octets de
  chaque document (contrôle de son format).
- **Compatibilité** : l'import lit toujours `PCREXP01` et `PCREXP02` (fixtures gardées, lues en
  entier, 225 Mo au plus comme avant) et `PCREXP03` (fixture `sauvegarde_pcrexp03.pcrexp`,
  base64 du fichier, un document joint). Une 1.7 refuse une sauvegarde `PCREXP03` avec « version
  plus récente » (aucune donnée modifiée) ; une 1.6 ou plus ancienne avec « pas un export
  valide », ou « trop volumineux » au-delà de 225 Mo : **mettre à jour les deux postes**.
- **Post-quantique** : rien d'asymétrique ; AES-256 garde 128 bits de sécurité face à Grover ; la
  version dans l'en-tête permet un futur format sans perte.
- Pourquoi ces paramètres : l'OWASP (*Password Storage Cheat Sheet*) donne 19 Mio / 2 passes comme
  **minimum** pour le hachage de mots de passe d'un serveur ; ici le secret est un code de 16
  caractères (10 pour une sauvegarde plus ancienne) et le fichier peut être attaqué hors ligne sans limite d'essais. Le jeu de la RFC 9106
  coûte environ 5 fois plus de calcul à l'attaquant (64 Mio × 3 passes au lieu de 19 Mio × 2) en
  restant supportable sur un Mac ancien (64 Mio de mémoire, de l'ordre d'une fraction de seconde ;
  0,1 s mesuré sur un PC de développement récent, à mesurer sur le Mac de l'utilisateur). La
  dérivation est faite une fois à l'export et deux fois à l'import (analyse puis import), sur un
  fil bloquant et sans tenir le verrou de la base (les autres écrans restent utilisables).
- Le code est tiré uniformément (tirage par rejet) : l'ancien tirage par modulo favorisait
  légèrement 8 des 31 symboles.
- **Pas de rabaissement de version** : réécrire l'en-tête d'un fichier `PCREXP02` en `PCREXP01`
  ne le fait pas lire avec les paramètres faibles. La version choisit les paramètres Argon2id et
  les données associées : la clé dérivée et l'authentification AES-GCM changent, le fichier est
  refusé (« code incorrect ou fichier modifié », test `en_tete_v2_authentifie`). Dans `PCREXP01`,
  le sel et le nonce, sans être des données associées, sont liés par la dérivation et par le nonce
  lui-même : les modifier fait aussi échouer le déchiffrement. Un attaquant ne peut fabriquer un
  fichier `PCREXP01` valide qu'avec un code qu'il a choisi lui-même : il n'apprend rien d'une
  sauvegarde existante.
- Clé dérivée nouvelle à chaque export (sel aléatoire de 128 bits) : un nonce de 96 bits
  aléatoire n'est jamais réutilisé avec la même clé.
- En mémoire : code, clé dérivée, contenu en clair (JSON, gzip) et clé de `PRAGMA rekey` sont
  effacés après usage (`zeroize`), au mieux : les valeurs JSON intermédiaires de la sauvegarde et
  la copie du code envoyée à la fenêtre (affichage, bouton « Copier ») ne le sont pas. Le code
  n'est jamais journalisé ni placé dans un message d'erreur ; il n'arrive dans le presse-papiers
  que par le bouton « Copier ».
- Session revérifiée après chaque dérivation Argon2id (faite sans le verrou de la base) : après
  une déconnexion ou une réinitialisation pendant ce temps, l'export ne rend ni fichier ni code
  et l'import n'écrit rien.
- Enregistrement du fichier (`ecrire_fichier_atomique`) : temporaire voisin au nom aléatoire,
  créé exclusivement (`O_EXCL`, aucun lien suivi) en `0600`, synchronisé sur disque puis renommé ;
  seul le contenu chiffré y est écrit. Un fichier remplacé garde ses droits ; un lien symbolique
  choisi dans la fenêtre d'enregistrement est suivi, comme avant (l'utilisateur choisit
  l'emplacement).
- Effet du quantique : aucun échange de clés asymétrique ; l'algorithme de Grover appliqué au code
  devrait évaluer Argon2id (64 Mio de mémoire) dans un circuit quantique, ce qui n'apporte pas de
  menace pratique supérieure au calcul classique. Le vrai levier est la longueur du code (voir
  ci-dessous).

### Code des sauvegardes : 16 caractères (décision du 07/12/2026)

- Les **nouvelles** sauvegardes ont un code de **16 caractères** (≈ 79 bits : 16 × log2 31), au
  lieu de 10 (≈ 49,5 bits) : même alphabet de 31 symboles (sans 0, O, 1, I, L), même tirage par
  rejet. Affiché par groupes de 4 : `XXXX-XXXX-XXXX-XXXX`.
- L'**import accepte toujours les anciens codes de 10 caractères** (`XXXXX-XXXXX`) : sauvegardes
  `PCREXP01`, et `PCREXP02` faites avec un code de 10 caractères avant ce changement (fixture
  `sauvegarde_pcrexp02.pcrexp`). La longueur saisie n'est jamais refusée, ni par l'écran ni par
  le Rust : c'est le déchiffrement qui dit si le code correspond au fichier. Tirets, espaces et
  minuscules sont ignorés à la saisie.
- Le format du fichier ne change pas avec le code (`PCREXP02`, puis `PCREXP03` au lot S) : seul le
  générateur du code change.

### Limites acceptées

- **macOS Catalina (10.15)** : aucun algorithme post-quantique dans le système (TLS du système,
  CryptoKit, Web Crypto de Safari 13) ; le Secure Enclave ne gère que P-256. Tout post-quantique
  devra donc venir de crates Rust embarquées (maintenues, vecteurs officiels FIPS 203 en tests,
  MSRV et compilation pour macOS 10.15 vérifiées, `cargo audit` propre).
- **Trousseau de macOS** : algorithmes choisis par macOS, hors de portée de l'application.
- **Documents joints en clair** (décision du 05/12/2026) : seul le chiffrement du disque les
  protège (FileVault sur macOS, BitLocker sous Windows, lot W0) ; sous Windows, la DACL privée
  de `documents/` les ferme aux autres comptes standard.
- **Anciennes sauvegardes** : une sauvegarde déjà écrite garde sa protection d'origine. Une
  sauvegarde `PCREXP01`, ou `PCREXP02` avec un code de 10 caractères (≈ 49,5 bits), est bien moins
  résistante à une recherche exhaustive hors ligne qu'une nouvelle (16 caractères, ≈ 79 bits) ;
  refaire un export ne renforce pas les copies déjà faites : les supprimer quand elles ne servent
  plus.
- **Mode Mac (`mac_wrapped_db_key.bin`) laissé tel quel** (décision du 07/12/2026). La clé de la
  base reste enveloppée par l'ECIES d'Apple avec une clé P-256 logicielle du trousseau.
  Raison : changer ce format touche à la clé de la base et ne se teste que sur un vrai Mac ; une
  erreur rendrait la base illisible. Risque restant : une personne qui copie aujourd'hui le disque
  entier (fichier enveloppé, base et trousseau) et qui disposera un jour d'un ordinateur quantique
  capable de casser P-256 pourrait retrouver la clé de la base, donc lire les données. Il faut
  pour cela la copie du disque **et** un tel ordinateur, qui n'existe pas aujourd'hui ;
  FileVault protège la copie d'un disque éteint. Selon l'en-tête `SecKey.h` d'Apple, cette
  variante ECIES chiffre en AES-GCM 128 bits avec une clé P-256 (à vérifier sur le Mac : l'en-tête
  n'est pas consultable depuis le poste de développement). Le fichier reste reconnaissable (premier
  octet `0x04`) : une version future pourra le relire et le remplacer sans perte si la décision
  change.
- **TOTP en HMAC-SHA1, gardé par choix** (décision du 07/12/2026) : le TOTP sert seulement à
  l'authentification, il ne chiffre aucune donnée stockée (un code expire en 30 s, rien à
  déchiffrer après coup), et SHA-1 est l'algorithme que toutes les applications
  d'authentification acceptent (`algorithm=SHA1` dans le QR). HMAC-SHA1 reste sûr comme fonction
  pseudo-aléatoire. Pas de passage à SHA-256.
- **Vidages Crashpad de WebView2** (lot W5) : en cas de plantage du moteur d'affichage,
  WebView2 peut écrire un vidage mémoire (contenu de la page, donc des données affichées) dans
  `%LOCALAPPDATA%\PCRManager\EBWebView\Crashpad\reports`. **Aucun envoi à Microsoft** : la
  fenêtre principale est créée par le code (`create: false` dans `tauri.conf.json`,
  `durcissement::creer_fenetre_principale`) avec un environnement WebView2 en
  `IsCustomCrashReportingEnabled = true` (revue de sécurité W5, cycle 1 :
  `WebviewWindowBuilder::with_environment`), mêmes arguments que wry par défaut ; si cet
  environnement ne peut pas être créé, l'application ne démarre pas (jamais de repli vers
  l'environnement par défaut). Aucun réglage connu ne désactive l'écriture locale : limite
  acceptée. Atténuation : le dossier est privé (DACL du lot W1), exclu de l'indexation, sur un
  disque BitLocker, et ce qu'une exécution précédente a laissé est supprimé au démarrage, sur
  le fil principal **avant** la création de la vue (rien ne tient alors ces fichiers) :
  `reports\*.dmp` et tout le contenu de `attachments`, `new`, `pending` et `completed`
  (fichiers ordinaires, jamais à travers un lien ou une jonction ; suppression ordinaire).
  À vérifier sur le Dell (plan §5).
- **Saisie automatique de WebView2** : désactivée au lot W5 (voir « Durcissement propre à
  Windows »). Les données qu'une version antérieure du lot W aurait enregistrées dans
  `EBWebView\Default\Web Data` restent jusqu'à « EFFACER » (aucune version publiée avant la fin
  du lot W).
- **Enveloppes Windows Hello et TPM classiques** (lot W3, 15/12/2026) : RSA-OAEP du TPM et
  signature Hello (RSA) ne sont pas post-quantiques, et le TPM 2.0 ne propose aucun algorithme
  post-quantique. Raison de l'acceptation : ces enveloppes ne quittent jamais le poste ; pour les
  attaquer il faut le disque **et** la clé non exportable du TPM de ce poste (qui ne sort pas de la
  puce), et le disque entier est chiffré par BitLocker (XTS-AES-256 recommandé, `build-deploy.md`).
  La couche symétrique (AES-256-GCM, HKDF-SHA256) est déjà de force post-quantique.
- **Hybride X25519 + ML-KEM-768 reporté au lot P** (décision W3) : aucun échange de clés ne
  passe par le réseau tant que la saisie depuis le téléphone est en pause ; aucune crate
  post-quantique n'est ajoutée avant ce besoin.
- **Code TOTP** : protège contre une personne au clavier (sans le téléphone, pas de connexion),
  **pas** contre un programme malveillant qui tourne sous le compte de l'utilisateur (il peut
  demander au TPM de déchiffrer `cle_totp.bin`, la clé TPM ne demandant pas de code). Windows
  Hello demande au contraire une vérification de l'utilisateur à chaque déchiffrement. Avec les
  deux méthodes actives, la protection est celle de la plus faible (TOTP).
- **Signatures ECDSA** (certificats du lot P) : une signature ne se casse pas après coup pour lire
  des données ; ML-DSA en hybride seulement si iOS l'accepte (à vérifier en P2/P3).

### Décisions de l'utilisateur (07/12/2026)

1. **Mode Mac (`mac_wrapped_db_key.bin`)** : laissé tel quel, limite acceptée (voir « Limites
   acceptées »). L'enveloppe hybride ECIES + ML-KEM-768 et le rangement simple dans le trousseau
   ne sont pas faits.
2. **Code de sauvegarde** : 16 caractères pour les nouvelles sauvegardes, anciens codes de 10
   caractères toujours acceptés à l'import (voir « Code des sauvegardes : 16 caractères »).
3. **TOTP** : reste en SHA-1, par choix (voir « Limites acceptées »).

### Ce que le lot P3 doit faire

- Échange de clés **hybride P-256 + ML-KEM-768** dans le chiffrement de bout en bout, avec une
  version de protocole (voir [saisie-telephone.md](./saisie-telephone.md#54-post-quantique--échange-de-clés-hybride-version-2-du-protocole)) ;
  jamais ML-KEM seul, jamais de repli silencieux vers le classique seul.
- **TLS hybride** si possible : `rustls` avec le fournisseur `aws-lc-rs` (`X25519MLKEM768`,
  `SECP256R1MLKEM768`) au lieu de `ring` ; compilation pour macOS 10.15, MSRV et `cargo audit` à
  vérifier en P2/P3, ainsi que la prise en charge de ces groupes par Safari sur l'iPhone (le
  groupe réellement négocié peut être journalisé par l'outil de diagnostic, sans donnée).
- Crates ML-KEM candidates à évaluer en P3 (pure Rust de préférence, vecteurs FIPS 203 en
  tests) : à choisir alors, rien n'est ajouté par le lot Q.

## Liens

- [backend.md](./backend.md) — Liste des commandes Tauri et their signatures
- [database.md](./database.md) — Schéma de base de données et migrations
