# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Platform

**Windows 11 (Dell Vostro 16 5630).** Seule plateforme du client depuis le lot W (décision utilisateur du 15/12/2026, `docs/plan-migration-windows.md`) ; le code macOS a été retiré au lot W7 (seuls restent les lecteurs des anciens formats de sauvegarde, pour reprendre les données d'un Mac). Le code propre à Windows va derrière `#[cfg(target_os = "windows")]` ; les replis `cfg(not(target_os = "windows"))` ne servent qu'aux tests Rust sous Linux de la CI. Le frontend cible WebView2 (voir « Frontend pour WebView2 »).

## Données ultra sensibles — protection absolue

PCR Manager contient des **données ultra sensibles** : données de santé et de suivi médical des travailleurs exposés (visites médicales, aptitudes, dosimétrie), identifiants personnels (n° de sécurité sociale, ADELI/RPPS, n° de porteur de dosimètre), données d'établissement. **Tout doit être mis en œuvre pour les protéger.**

- **Format hors-ligne obligatoire** : l'application fonctionne sans internet ni serveur distant. Aucun cloud, aucune synchronisation en ligne, aucune télémétrie, aucun service tiers.
- **Règle réseau** (décision utilisateur du 07/12/2026) :
  - l'application n'utilise **jamais** le réseau pour récupérer des librairies ou des ressources (tout est embarqué) ;
  - elle n'envoie jamais de données sensibles et fonctionne entièrement hors ligne ;
  - le réseau ne sert qu'à deux choses : l'**authentification**, et la communication avec des **appareils vérifiés** (appairés) qui utilisent les applications du système PCR Manager, par exemple la saisie depuis le téléphone (`docs/saisie-telephone.md`) ;
  - même dans ces cas, n'envoyer que le strict minimum de données.
- **Échanges entre postes uniquement par sauvegardes chiffrées** : export / import de fichiers de sauvegarde chiffrés protégés par un code. Jamais de donnée en clair hors de la base SQLCipher (fichiers, logs, messages d'erreur, presse-papiers, exports non chiffrés).
- Ne jamais affaiblir le chiffrement (SQLCipher, enveloppes Windows Hello / TPM, élément du Gestionnaire d'identifiants Windows, sauvegardes `.pcrexp`), l'authentification (Windows Hello, code TOTP) ou `ensure_authenticated`.
- **Prêt pour le post-quantique** (décision utilisateur du 07/12/2026). Les données de santé doivent rester confidentielles pendant des décennies : la menace « collecter maintenant, déchiffrer plus tard » compte.
  - **Symétrique et hachage** : AES-256 (GCM), clés de 256 bits, SHA-256 au minimum, dérivation lente et robuste pour les codes de sauvegarde.
  - **Échange de clés et chiffrement asymétrique** (ECDH / ECIES, canal du téléphone, TLS) : mode **hybride** classique + ML-KEM-768 (FIPS 203) partout où les deux bouts le permettent. C'est la priorité, avant les signatures.
  - **Signatures** (ECDSA) : ML-DSA (FIPS 204) en hybride quand c'est possible. Priorité moindre, car une signature ne peut pas être cassée après coup pour lire des données.
  - **Jamais** de post-quantique seul à la place du classique, jamais d'algorithme non normalisé, et jamais de retrait ni d'affaiblissement de la cryptographie classique pour ajouter le post-quantique.
  - **Limites de Windows** : ni le TPM 2.0, ni Windows Hello, ni la cryptographie du système ne fournissent d'algorithme post-quantique ; les enveloppes Hello / TPM de la clé de la base restent classiques (limite acceptée au lot W3, la couche symétrique est en AES-256-GCM / HKDF-SHA256). Tout post-quantique passe par des implémentations en Rust embarquées (crates maintenues, vecteurs officiels en tests, MSRV vérifiée). L'hybride ML-KEM-768 est reporté au lot P (saisie depuis le téléphone, en pause), seul échange de clés par le réseau. Côté téléphone, une implémentation embarquée si Web Crypto ne fournit pas ML-KEM. Aucune bibliothèque n'est chargée par le réseau.
  - Ce qui reste classique faute de support est écrit dans `docs/security.md` comme limite acceptée, avec la raison.
  - **Agilité** : chaque format chiffré (sauvegardes, clés enveloppées, messages) porte une version d'algorithme, pour migrer plus tard sans perte de données.
- **Toute demande allant à l'encontre de ces règles** (ajouter un serveur, une API en ligne, une synchronisation cloud, un export en clair, des logs de données personnelles, retirer un chiffrement…) : **demander à l'utilisateur une confirmation explicite** en rappelant le risque, avant toute modification. Ne jamais l'appliquer sur une simple demande implicite.

## Commands

### Development
```bash
npm run tauri:dev        # Full Tauri dev (backend + frontend HMR)
npm run dev              # Vite frontend only (no Rust backend)
npm run dev:remote       # Same mock preview, reachable from another PC via Tailscale only
```

`dev:remote` (`scripts/dev-remote.mjs`) écoute uniquement sur l'adresse Tailscale de ce PC (100.64.0.0/10) et refuse de démarrer sans Tailscale. Ne jamais exposer l'aperçu sur `0.0.0.0` ni via un tunnel public (ngrok, Cloudflare…).

### Dev auth bypass (browser-only mode)

`npm run dev` démarre le frontend Vite sur `http://localhost:1420` **sans backend Rust**.

**Stratégie** : `vite.config.ts` aliase `@tauri-apps/api/core` → `src/lib/tauri-proxy.ts` quand `mode !== 'production'`. Le proxy :
- Si `window.__TAURI_INTERNALS__` existe (contexte `tauri:dev`) → délègue à l'invoke natif.
- Sinon (browser pur) → appelle `devMockInvoke()` dans `src/lib/__mocks__/dev-data.ts`.

**Comportement du mock** :
- `session_check` retourne `{ authenticated: true }` → l'utilisateur est directement authentifié, aucun code TOTP requis.
- `methodes_connexion` ne renvoie aucune méthode active → la LoginPage passe en mode « première configuration », mais `AuthContext` bypasse via `session_check`.
- Toutes les commandes CRUD (travailleur, appareil, habilitation, compétence…) sont gérées avec un **store in-memory stateful** : les créations/modifications/suppressions persistent pendant la session browser.
- Au rechargement de la page, le store repart de zéro (état vide sauf l'établissement par défaut).

**Pour les tests E2E Puppeteer** : lancer `npm run dev`, puis piloter via Puppeteer sur `http://localhost:1420`. L'authentification est automatiquement bypassée.

### Build
```bash
# REQUIRED: Strawberry Perl must be used — Git Bash Perl is incomplete and causes OpenSSL to fail
PERL="C:/Strawberry/perl/bin/perl.exe" npx tauri build
```
If you see an error like `Could not find Perl` or OpenSSL fails to configure, this is the fix.

### Tests
```bash
npm run test:run         # Vitest single pass
npm test                 # Vitest watch mode
npm run test:coverage    # Coverage report

# Rust tests
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml db::tests         # single module
cargo test --manifest-path src-tauri/Cargo.toml keychain::tests
cargo test --manifest-path src-tauri/Cargo.toml reinitialisation::tests
```

### Lint / Typecheck
```bash
npm run lint
npm run typecheck
```

## Architecture

**Tauri 2** desktop app — React 19 + TypeScript frontend, Rust backend, SQLCipher database.

```
src/                    React frontend (Vite)
  lib/api.ts            All Tauri IPC calls (invoke wrappers)
  pages/                Route-level components
  components/           Reusable UI components
src-tauri/
  src/
    lib.rs              App entry: plugin setup, .setup(), invoke_handler![]
    db.rs               DB state, migrations (schema.sql + PRAGMA user_version), opening
    auth_windows.rs     Windows Hello login, login methods, lock on sleep / Win+L / idle
    auth_totp.rs        TOTP login and setup, session, ensure_authenticated
    keychain.rs         Combined secrets element `secrets_v2` (DB key + TOTP secret), legacy migration
    secrets.rs          Secret store: Windows Credential Manager
    protection_cle.rs   Versioned Hello / TPM wrapping of the secrets (lot W2)
    protection_windows.rs  TPM (CNG Platform Crypto Provider) and Windows Hello calls
    compteur_tpm.rs     TPM NV counter for failed TOTP codes
    durcissement.rs     Windows hardening (WebView2 environment, Crashpad, autofill; lot W5)
    fichiers_prives.rs  Private DACLs, no link / junction followed
    reinitialisation.rs Full reset (« EFFACER »), lot L
    models.rs           Shared Rust structs
    validators.rs       Input validation helpers
    commands/           One file per domain (établissement, travailleur, etc.)
docs/                   Architecture, security, DB schema, testing, build-deploy guides
```

## Critical Patterns

### DB access in commands
**Always** use `state.get()?` — never `state.conn.lock()`:
```rust
pub async fn my_command(state: tauri::State<'_, DbState>) -> Result<_, String> {
    let conn = state.get()?;   // Returns MappedMutexGuard<Connection>; errors if DB not open
    // use conn...
}
```
`DbState.conn` is `Mutex<Option<Connection>>`. It is `None` until a login (Windows Hello or TOTP code) unwraps the DB key, or until the first-launch setup opens it. `state.get()` returns an error that propagates to the frontend when called before auth.

### Auth guard
Every data command must start with:
```rust
ensure_authenticated(&session)?;
```
This checks the in-memory session flag (`SessionState.authenticated`, set by `hello_login`, `totp_login` or the first-launch setup; cleared by `logout` and the lock on sleep / Win+L / 15 min idle).

**Commandes sans session : liste exhaustive** (lots L, W2 et W7 ; audit du 16/12/2026, décision utilisateur : ne garder que le strictement nécessaire, chaque commande surveillée). Aucune ne renvoie de donnée personnelle, de clé de la base ni de chemin ; seule `totp_setup_start` rend un secret, le nouveau secret TOTP à scanner, au premier lancement seulement (gardé en mémoire jusqu'à la confirmation) :
- `session_check` : rend seulement le booléen `authenticated` ; nécessaire à chaque chargement de la WebView pour savoir s'il faut l'écran de connexion.
- `methodes_connexion` : rend seulement des booléens (méthodes actives et disponibles, TPM) et l'état du compteur ; nécessaire à l'écran de connexion.
- `hello_login`, `totp_login` : ce sont les connexions (Windows Hello ; code TOTP avec tentative comptée avant vérification, blocage et compteur monotone du TPM).
- `hello_activer`, `totp_setup_start`, `totp_setup_confirm` : **premier lancement seulement** (aucune méthode active ni ancien code TOTP du lot W1, un doute compte comme protégé) ; sinon session et confirmation récente exigées.
- `startup_open_db` : ouvre la base seulement quand aucune méthode n'existe (premier lancement), ne rend rien ; sans effet sur une installation protégée.
- `compteur_totp_creer` : fait créer par Windows (invite UAC) le compteur d'échecs du TPM, ne lit ni ne rend rien ; sans session seulement au premier lancement ou quand un code TOTP est configuré (jamais pour Windows Hello seul), une demande à la fois, pause de 10 s après un échec (sauf exécutable hors de Program Files : refus immédiat, aucune invite affichée).
- `logout` : ne fait que fermer la session et la base et vider la mémoire (ne peut que retirer des droits) ; appelée aussi par le verrouillage quand la session est peut-être déjà fermée.
- `reinitialiser_application` (`src-tauri/src/reinitialisation.rs`, lot L) : sert quand le code ou Windows Hello est perdu. Elle ne fait qu'**effacer** (base, documents, élément du Gestionnaire d'identifiants Windows, clés Windows Hello et TPM, fichiers d'état) après vérification côté Rust du mot tapé « EFFACER ». Elle ne lit, ne renvoie, n'exporte et ne journalise jamais aucune donnée. Ce n'est pas une faille : un accès physique permet d'effacer, pas de lire.

Ne jamais ajouter d'autre commande sans authentification ni élargir celles-ci. La liste est figée par le test Rust `tests_commandes_sans_session` (`lib.rs`) : toute commande enregistrée dont la première instruction n'est pas `ensure_authenticated(&session)?` (ou `verrou_captures_authentifie`, qui la fait) le fait échouer ; seuls peuvent la précéder des commentaires, des `use`, le verrou de réinitialisation et `refuser_si_inachevee`. Ce test lit le source : il complète la relecture, il ne la remplace pas.

### Adding a Tauri command
1. Write `#[tauri::command]` function in `commands/<domain>.rs`
2. Add it to `invoke_handler![]` in `lib.rs`
3. Add an `invoke("command_name", args)` wrapper in `src/lib/api.ts`

### Frontend pour WebView2 (Windows 11)
L'interface s'affiche dans **WebView2** (Chromium Edge, mis à jour par Windows ; lot W4, décision utilisateur du 15/12/2026).
- **Cible** : `build.target` vient de `build-target.ts` (`['es2024', 'chrome130']`) ; ne pas la changer sans décision. `src/test/build-target.test.ts` la garde et vérifie que le bundle n'appelle aucune API plus récente que Chrome 130 (Oxc, le transformateur de Vite 8, transforme la syntaxe, pas les API) : étendre sa liste si une API récente apparaît. WebView2 est le runtime « Evergreen » : Windows le met à jour (Windows Update / service de mise à jour d'Edge) ; l'installeur ne l'installe que s'il manque, et une machine restée longtemps sans mises à jour peut garder une version ancienne, d'où la marge de la cible.
- **CSP stricte** (`tauri.conf.json`, aucune origine distante) et **ressources embarquées** (polices locales, aucun CDN) : gardées par `src/test/offline-assets.test.ts`.
- **Installeur** : `bundle.windows.webviewInstallMode = offlineInstaller` (WebView2 embarquée dans l'installeur, jamais de bootstrapper qui télécharge), gardé par le même test.
- L'écran de démarrage (`public/splash.js`) affiche la raison exacte d'un échec de chargement et la version de WebView2 : la demander à l'utilisateur plutôt que deviner.

## Security Model

Lot W2 (décisions utilisateur du 14-15/12/2026) ; détail dans `docs/security.md`, « Clé de la base sous Windows ».

- **Clé de la base** : 32 octets aléatoires (SQLCipher), rangés avec le secret TOTP dans le contenu combiné `secrets_v2` (`keychain.rs`, `secrets.rs`). Ce contenu n'est jamais stocké en clair : l'ancien élément `secrets_v2` du Gestionnaire d'identifiants Windows (DPAPI seul, lot W1) est migré puis supprimé après ouverture réussie de la base ; le contenu est enveloppé (`protection_cle.rs`, format versionné « PCRW » v1) par
  - **Windows Hello** (`cle_hello.bin`) : signature Hello d'un défi aléatoire stocké → HKDF-SHA256 → clé AES-256-GCM, elle-même enveloppée par une clé **non exportable du TPM** (CNG « Microsoft Platform Crypto Provider ») ;
  - **code TOTP** (`cle_totp.bin`) : clé non exportable du TPM ; refusé sans TPM (fournisseur logiciel en développement seulement, `debug_assertions`). Le compteur d'échecs est un compteur NV monotone du TPM (`compteur_tpm.rs`).
- Les deux méthodes peuvent être actives, chacune suffit ; il en reste toujours au moins une. Changer de méthode exige la session et une confirmation par la méthode actuelle.
- **Aucun code de récupération** : en cas de perte, « EFFACER » (`reinitialiser_application`) puis import d'une sauvegarde chiffrée `.pcrexp`.
- **Verrouillage** à la mise en veille et à Win+L par le backend (`auth_windows.rs`), et après 15 min sans clavier ni souris par un minuteur du frontend (`src/hooks/useAutoLogout.ts`, `INACTIVITY_TIMEOUT_MS`, qui appelle le verrouillage depuis la WebView : il dépend donc d'une WebView vivante) : session fermée, base refermée.
- **Dossier de données copié depuis un Mac** (`mac_wrapped_db_key.bin`) ou base sans clé connue sur ce PC : refus explicite avant toute lecture des secrets, toute configuration et tout effacement (`reinitialisation::verifier_dossier`, dans `Keychain::etat_reinitialisation`, appelée sous le verrou des secrets par `Keychain::load` et sans ce verrou par `has_totp_checked` ; aussi au début de `migrer_au_demarrage` ; `LoadError::DossierMac` / `BaseSansCle` / `PremierLancementInterrompu`) ; jamais de base vide à la place, rien n'est modifié sans EFFACER.
- **Données** : `%LOCALAPPDATA%\PCRManager` (dossier local, DACL privée, `fichiers_prives.rs`) ; BitLocker (XTS-AES-256) recommandé.
- **Anciens formats** : les lecteurs des sauvegardes `PCREXP01` à `PCREXP03` (y compris celles d'un Mac) sont conservés ; les anciens modes macOS (trousseau, `mac_wrapped_db_key.bin`) et iPhone (`wrapped_db_key.bin`, `pairings_meta.json`) n'ont plus de code, leurs fichiers éventuels sont seulement effacés par la réinitialisation.

## Gestion des lots (mode manager `/pcr-manager`)

Quand une session pilote le travail (commande `/pcr-manager`), elle est **manager** : elle ne code pas elle-même, elle orchestre des agents.

- **Liste de travail** : `TODO.md` à la racine (cases à cocher groupées par lot, « décision requise » sous l'item). Un lot = une branche + un worktree `C:/work/PCR_Manager/.claude/worktrees/<lot>` (node_modules = jonction vers celui du worktree manager). Le worktree manager reste détaché sur `origin/main` ; on n'y code jamais.
- **Un agent en arrière-plan à la fois par branche**, chacun lancé avec un fichier de prompt écrit dans le scratchpad ; rapports courts. Modèles : Opus pour l'implémentation, Rust/migrations, sécurité ; Sonnet pour les revues UI et petits lots ; jamais Haiku.
- **Pipeline d'un lot** :
  1. **impl** : implémentation + UN `/code-review <branche> focus: correctness` ; push de la branche, pas de PR.
  2. **Cycles de revue**, un agent neuf par cycle et par type : **UI/UX** (si un écran change), **data-integrity** (migration, SQL, import/export, calcul d'échéance réglementaire), **sécurité** (toujours, en dernier). Cycle 1 = toute la branche ; cycles suivants = seulement le diff depuis le cycle précédent. **Pas de limite de cycles** : on continue tant qu'un cycle trouve une erreur MAJEURE (faille de sécurité / confidentialité, perte ou corruption de données, mauvaise échéance ou mauvais statut dans un usage normal, crash — avec un scénario concret). Chaque finding est corrigé, mineurs compris, avec des tests.
  3. **Pas de double correction** : avant de corriger, relire les notes des cycles précédents ; ne jamais re-corriger, annuler ou inverser une correction antérieure ni une décision utilisateur — noter « conflit avec cycle N ».
  4. Le **dernier** agent ouvre la PR (titre conventionnel en français), obtient la CI verte (tous les fuseaux), merge en squash et fait le **nettoyage complet** (`rmdir` de la jonction node_modules d'abord, `git worktree remove`, `prune`, suppression des branches locale et distante).
- **Règles portées par chaque prompt** : `/code-review` jamais avec `--comment` (aucun commentaire sur les PR) ; tests via les skills `unit-tests-skills` ; frontend dans la cible WebView2 (voir « Frontend pour WebView2 ») ; CI locale complète avant chaque push (typecheck, tsc e2e, lint, Vitest, build, E2E si un parcours change ; clippy + cargo test si Rust change, avec `PERL=C:/Strawberry/perl/bin/perl.exe` et `CARGO_TARGET_DIR=C:/work/PCR_Manager-target`) ; merge de `origin/main` dans la branche (jamais de rebase ni de force-push) ; scripts avec `timeout` ; arrêter tout processus lancé ; vérifications navigateur sur un `vite` dédié en mode mock, dans un onglet à soi (passer son `tabId` à chaque appel) ; ne jamais toucher les données réelles (`%LOCALAPPDATA%\PCRManager`, `%APPDATA%\PCRManager`, éléments « PCRManager » du Gestionnaire d'identifiants Windows, clés Hello / TPM de l'application) ni les worktrees d'autres sessions ; un refus de permission n'est jamais contourné : l'agent s'arrête et le signale.
- **Décisions** : les choix produit / réglementaires (Code du travail, Code de la santé publique, UX, ambiguïtés du cahier des charges) reviennent à l'utilisateur ; ne jamais inventer un fait réglementaire, écrire « décision requise ». Décisions consignées dans `TODO.md` et en mémoire.
- **Branches après merge** : dès qu'une PR est mergée (lot ou non, y compris release-please), supprimer sa branche distante (`git push origin --delete <branche>`) et locale (`git branch -D <branche>`), puis `git fetch --prune` et `git worktree prune`. Le worktree associé est retiré s'il n'est plus utilisé par une session active (`rmdir` de la jonction node_modules d'abord) ; ne jamais retirer le worktree d'une autre session en cours. Une branche sans PR n'est supprimée qu'après avoir vérifié que son contenu est dans `main` ou avec l'accord de l'utilisateur.
- **Merges et releases** : chaque merge de PR se fait avec l'accord explicite de l'utilisateur (PR par PR) ; une PR de release (release-please, `chore(release): …`) ne se merge que quand l'utilisateur le dit ; les PR dependabot ne se touchent que sur demande.
- **Fin de fenêtre** : aucun agent ne tourne à l'heure de pause annoncée par l'utilisateur (arrêt 20 min avant) ; le manager re-détache son worktree sur `origin/main` et écrit l'état dans la mémoire du projet pour la session suivante.
- Communication : réponses courtes, en anglais ; quand l'utilisateur écrit en français, la réponse commence par la traduction anglaise de son message.
