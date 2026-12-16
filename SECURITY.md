# Sécurité — PCR Manager

## 1. Architecture générale

PCR Manager est une application Tauri 2 pour Windows 11 (client macOS retiré au lot W7) de gestion des dossiers de radioprotection. L'interface s'affiche dans WebView2 et appelle le backend Rust par les commandes Tauri (aucun serveur local, aucun port ouvert). Les données résident dans une base SQLite chiffrée (SQLCipher) dans `%LOCALAPPDATA%\PCRManager` (dossier local à DACL privée). Aucune transmission cloud, aucune API tierce, aucune télémétrie. Détail complet : [docs/security.md](docs/security.md).

## 2. Authentification

**Méthodes** (lot W2) : **Windows Hello** (code PIN, visage ou empreinte) et / ou **code TOTP** (application d'authentification sur le téléphone). Les deux peuvent être actives, chacune suffit, il en reste toujours au moins une ; en changer exige la session et une confirmation par la méthode actuelle.

- **Windows Hello** : signature Hello d'un défi aléatoire stocké → HKDF-SHA256 → clé AES-256-GCM, enveloppée par une clé non exportable du TPM (`cle_hello.bin`).
- **TOTP** : RFC 6238 (HMAC-SHA1, 6 chiffres, 30 s) ; la clé de la base et le secret TOTP sont enveloppés par une clé non exportable du TPM (`cle_totp.bin`) ; refusé sans TPM. Compteur d'échecs dans un compteur NV monotone du TPM.
- **Aucun code de récupération** : en cas de perte, réinitialisation (« EFFACER ») puis import d'une sauvegarde chiffrée.

**Session** : drapeau en mémoire (`SessionState`), perdu à la fermeture ; verrouillage à la mise en veille, à Win+L et après 15 min d'inactivité (base refermée).

## 3. Chiffrement de la base de données

**Moteur** : SQLCipher 4 (crate `rusqlite`, feature `bundled-sqlcipher-vendored-openssl`), AES-256.

**Clé de chiffrement** :
- 32 octets aléatoires générés à la première ouverture, jamais en dur ni dérivés d'un mot de passe.
- Rangée avec le secret TOTP dans l'élément `secrets_v2` (service `PCRManager`) du Gestionnaire d'identifiants Windows, contenu enveloppé par Windows Hello et / ou le TPM (format versionné `PCRW`) ; lue au plus une fois par connexion (docs/security.md, lots I et W2).
- Appliquée à la connexion par `PRAGMA key` ; jamais écrite en clair sur le disque ni dans les journaux.

**Modes** : WAL activé (PRAGMA journal_mode = WAL) pour l'intégrité transactionnelle.

## 4. Protection des données sensibles

**Champs sensibles** (RGPD Art. 9 — données de catégorie spéciale) :
- `numero_securite_sociale` (NIR) : identifiant de sécurité sociale, base légale Code du travail L4451-1 et R4453-1
- `numero_porteur_dosimetrie_passive` : identifiant de suivi médical
- `numero_suivi_medical` : données de santé liées à la dosimétrie

**Protection** : Toutes les données résident dans la base SQLCipher chiffrée AES-256

**Validation à l'entrée** (validators.rs) :
- NSS : 15 caractères alphanumérique, format strict
- Email : présence de @ et . après domaine
- Date : ISO 8601 (`YYYY-MM-DD`)

## 5. Journalisation des accès (RGPD Art. 32)

**Table** : `journal_acces` (migration V8)

**Schéma** :
- `id` : clé primaire
- `horodatage` : timestamp automatique `datetime('now')`
- `operation` : LECTURE | CREATION | MODIFICATION | SUPPRESSION
- `entite` : nom de la table (ex: travailleur)
- `entite_id` : ID de la ligne accédée
- `champ_nir` : 1 si la requête concerne le NIR, 0 sinon

**Index** : `idx_ja_horodatage` sur horodatage

**Couverture** : Fonction `log_acces()` appelée pour chaque opération sur la table travailleur

**Accès au journal** : Commande Tauri `journal_acces_list` (authentification requise), retourne 500 derniers événements

**Chiffrement** : Journal stocké dans la même base SQLCipher (chiffrement transparent)

## 6. Registre des traitements CNIL (RGPD Art. 30)

**Table** : `registre_traitement` (migration V9)

**Traitement documenté** : `DOSIMETRIE_NIR`
- **Finalité** : Suivi dosimétrique des travailleurs exposés aux rayonnements ionisants
- **Base légale** : Code du travail Art. L4451-1 et R4453-1 (obligation légale employeur)
- **Catégories de données** : NIR, nom, prénom, date de naissance, catégorie réglementaire, données dosimétriques
- **Durée de conservation** : Durée d'emploi + 10 ans (Code du travail R4453-23)
- **Destinataires** : PCR (Personne Compétente en Radioprotection) uniquement
- **Mesures de sécurité** : Chiffrement AES-256 SQLCipher, accès authentifié, journal_acces

## 7. Contrôle d'accès

**Authentification requise** : toute commande Tauri qui lit ou modifie des données commence par `ensure_authenticated()` ; sans session, aucune requête n'atteint la base.

**Commandes sans session** : uniquement la connexion (`methodes_connexion`, `hello_login`, `totp_login`), la première configuration (`hello_activer`, `totp_setup_start`, `totp_setup_confirm`, `startup_open_db`, refusées ou sans effet dès qu'une méthode existe), la création du compteur d'échecs du TPM (`compteur_totp_creer`, premier lancement ou code TOTP configuré), deux commandes sans donnée (`session_check`, `logout`) et `reinitialiser_application` (efface seulement, après le mot « EFFACER »). Liste tenue à jour dans CLAUDE.md, « Auth guard ».

## 8. Isolation réseau

- Aucune requête réseau à l'exécution, aucun port ouvert : l'interface est embarquée et appelle le backend par l'IPC de Tauri ; CSP sans origine distante.
- Le réseau ne servira qu'à la saisie depuis le téléphone (lot P, en pause), sur un appareil appairé et avec un chiffrement de bout en bout.

## 9. Dépendances de sécurité

| Crate | Rôle |
|-------|------|
| rusqlite (SQLCipher) | Base chiffrée AES-256 |
| windows | TPM (CNG « Microsoft Platform Crypto Provider »), Windows Hello, Gestionnaire d'identifiants, DACL |
| keyring | Interface du magasin des secrets (sous Windows : Gestionnaire d'identifiants à persistance locale, `secrets.rs` ; magasin par défaut pour les tests Linux de la CI) |
| aes-gcm, hkdf, sha2 | Enveloppe Windows Hello, sauvegardes chiffrées |
| argon2 | Dérivation du code des sauvegardes `.pcrexp` |
| hmac, sha1 | Codes TOTP (RFC 6238) |
| zeroize | Effacement des secrets en mémoire |

## 10. Limitations connues et recommandations

**Application monoposte** : un seul opérateur (le PCR) par installation, pas de gestion multi-utilisateurs.

**Portabilité** : le fichier `pcr.db` copié seul est illisible ; la clé reste liée au TPM et au compte Windows du poste. Les échanges entre postes passent uniquement par les sauvegardes chiffrées `.pcrexp` (code de 16 caractères).

**Recommandation de sauvegarde** : faire régulièrement une sauvegarde chiffrée sur un support externe ; c'est le seul moyen de récupérer les données après la perte de Windows Hello ou du code TOTP.

**Journal non réplicable** : le `journal_acces` est local, non transmis. Conserver les sauvegardes si un historique durable est requis.

**Modèle de menace** : protection contre l'accès au poste sans Windows Hello ni code TOTP, et contre la copie du disque (TPM, BitLocker XTS-AES-256 recommandé). Pas de protection contre un programme malveillant qui tourne sous le compte de l'utilisateur : pendant une session ouverte quelle que soit la méthode, et **à tout moment en mode TOTP** (la clé TPM qui protège `cle_totp.bin` ne demande aucun code, ce programme peut lui faire déchiffrer la clé de la base sans le code TOTP, application fermée ou verrouillée). Seul Windows Hello demande une vérification de l'utilisateur à chaque déchiffrement ; avec les deux méthodes actives, la protection est celle de la plus faible (TOTP). Voir docs/security.md, « Limites acceptées ».
