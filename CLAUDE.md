# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Platform

**Windows 11 (Dell Vostro 16 5630).** Code macOS conservé, inactif, jusqu'à W7 (décision utilisateur du 15/12/2026, lot W : `docs/plan-migration-windows.md`). Le code propre à Windows va derrière `#[cfg(target_os = "windows")]` ; le code macOS reste derrière `#[cfg(target_os = "macos")]` jusqu'à son retrait au lot W7. Les règles « Frontend compatible avec le WebKit des Mac anciens » restent en vigueur jusqu'au lot W4.

## Données ultra sensibles — protection absolue

PCR Manager contient des **données ultra sensibles** : données de santé et de suivi médical des travailleurs exposés (visites médicales, aptitudes, dosimétrie), identifiants personnels (n° de sécurité sociale, ADELI/RPPS, n° de porteur de dosimètre), données d'établissement. **Tout doit être mis en œuvre pour les protéger.**

- **Format hors-ligne obligatoire** : l'application fonctionne sans internet ni serveur distant. Aucun cloud, aucune synchronisation en ligne, aucune télémétrie, aucun service tiers.
- **Règle réseau** (décision utilisateur du 07/12/2026) :
  - l'application n'utilise **jamais** le réseau pour récupérer des librairies ou des ressources (tout est embarqué) ;
  - elle n'envoie jamais de données sensibles et fonctionne entièrement hors ligne ;
  - le réseau ne sert qu'à deux choses : l'**authentification**, et la communication avec des **appareils vérifiés** (appairés) qui utilisent les applications du système PCR Manager, par exemple la saisie depuis le téléphone (`docs/saisie-telephone.md`) ;
  - même dans ces cas, n'envoyer que le strict minimum de données.
- **Échanges entre postes uniquement par sauvegardes chiffrées** : export / import de fichiers de sauvegarde chiffrés protégés par un code. Jamais de donnée en clair hors de la base SQLCipher (fichiers, logs, messages d'erreur, presse-papiers, exports non chiffrés).
- Ne jamais affaiblir le chiffrement (SQLCipher, ECIES, clés dans le Secure Enclave / Trousseau), l'authentification iPhone ou `ensure_authenticated`.
- **Prêt pour le post-quantique, dans la mesure du possible avec le vieux Mac** (décision utilisateur du 07/12/2026). Les données de santé doivent rester confidentielles pendant des décennies : la menace « collecter maintenant, déchiffrer plus tard » compte.
  - **Symétrique et hachage** : AES-256 (GCM), clés de 256 bits, SHA-256 au minimum, dérivation lente et robuste pour les codes de sauvegarde.
  - **Échange de clés et chiffrement asymétrique** (ECDH / ECIES, canal du téléphone, TLS) : mode **hybride** classique + ML-KEM-768 (FIPS 203) partout où les deux bouts le permettent. C'est la priorité, avant les signatures.
  - **Signatures** (ECDSA) : ML-DSA (FIPS 204) en hybride quand c'est possible. Priorité moindre, car une signature ne peut pas être cassée après coup pour lire des données.
  - **Jamais** de post-quantique seul à la place du classique, jamais d'algorithme non normalisé, et jamais de retrait ni d'affaiblissement de la cryptographie classique pour ajouter le post-quantique.
  - **Limites du Mac** : macOS Catalina (10.15) ne fournit aucun algorithme post-quantique (TLS du système, CryptoKit, Web Crypto de Safari 13), et le Secure Enclave ne gère que P-256. Il faut donc des implémentations en Rust embarquées (crates maintenues, vecteurs officiels en tests, MSRV et macOS 10.15 vérifiés). Côté téléphone, une implémentation embarquée si Web Crypto ne fournit pas ML-KEM. Aucune bibliothèque n'est chargée par le réseau.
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
- `mac_auth_available` et `totp_available` retournent `false` → la LoginPage passe en mode "setup", mais `AuthContext` bypasse via `session_check`.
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
cargo test --manifest-path src-tauri/Cargo.toml auth_iphone::tests
cargo test --manifest-path src-tauri/Cargo.toml ecies::tests
```

### Lint / Typecheck
```bash
npm run lint
npm run typecheck
```

## Architecture

**Tauri 2** desktop app — React 18 + TypeScript frontend, Rust backend, SQLCipher database.

```
src/                    React frontend (Vite)
  lib/api.ts            All Tauri IPC calls (invoke wrappers)
  pages/                Route-level components
  components/           Reusable UI components
src-tauri/
  src/
    lib.rs              App entry: plugin setup, .setup(), invoke_handler![]
    db.rs               DB state, migrations, key management
    auth_iphone.rs      Wi-Fi pairing & auth protocol (QR code + HTTP local + ECIES key-wrapping)
    ecies.rs            ECIES-P256-HKDF-SHA256-AES256GCM (encrypt only)
    models.rs           Shared Rust structs
    validators.rs       Input validation helpers
    commands/           One file per domain (établissement, travailleur, etc.)
  migrations/           SQL migration files (V1–V8)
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
`DbState.conn` is `Mutex<Option<Connection>>`. It is `None` until iPhone authentication delivers the DB key (iPhone mode). `state.get()` returns an error that propagates to the frontend when called before auth.

### Auth guard
Every data command must start with:
```rust
ensure_authenticated(&session)?;
```
This checks the in-memory session token (set after iPhone challenge verification).

**Seule exception : `reinitialiser_application`** (`src-tauri/src/reinitialisation.rs`, lot L, décision utilisateur du 06/12/2026). Elle s'exécute sans `ensure_authenticated`, car elle sert quand le code est perdu. Elle ne fait qu'**effacer** (base, documents, éléments du Trousseau, clé Mac, fichiers d'état) après vérification côté Rust du mot tapé « EFFACER ». Elle ne lit, ne renvoie, n'exporte et ne journalise jamais aucune donnée. Ce n'est pas une faille : un accès physique permet d'effacer, pas de lire. Ne jamais ajouter d'autre commande sans authentification ni élargir celle-ci.

### Adding a Tauri command
1. Write `#[tauri::command]` function in `commands/<domain>.rs`
2. Add it to `invoke_handler![]` in `lib.rs`
3. Add an `invoke("command_name", args)` wrapper in `src/lib/api.ts`

### Frontend compatible avec le WebKit des Mac anciens
L'interface s'affiche dans le WebKit **du système** (WKWebView), avec la version de Safari installée sur le Mac, pas un navigateur récent. Les Mac des utilisateurs peuvent être anciens : un bundle trop moderne ne se charge pas du tout (vu en v1.2.0 : `SyntaxError: Invalid character: '#'`, écran de démarrage bloqué). Navigateurs Chromium, Vitest et `npm run dev` ne révèlent PAS ce problème.
- **Cible Safari 13** : `build.target` vient de `build-target.ts` (`['es2019', 'safari13']`) ; ne jamais le relever ni le retirer. esbuild transforme la **syntaxe** (champs privés `#x`, `?.`, `??`…), pas les **API**.
- **API interdites sans repli** (absentes de Safari 13) : `BigInt` (et littéraux `123n`), `Array.prototype.at`, `structuredClone`, `Object.hasOwn`, `findLast`, `toSorted`/`toReversed`/`with`, `Object.groupBy`, `Promise.any`/`withResolvers`, `WeakRef`, `AbortSignal.timeout`, `Intl.Segmenter`, `String.prototype.replaceAll` (Safari 13.1). En cas de doute, vérifier sur caniuse (« Safari 13 ») et écrire l'équivalent simple (ex. `mod97` chiffre par chiffre dans `src/lib/formats.ts` au lieu de `BigInt`).
- **Aussi interdits** (Safari 13.1, macOS Catalina) : `crypto.randomUUID`, `Element.replaceChildren`, `new EventTarget`, `requestSubmit`, `<dialog>`/`showModal`, `Blob.text/arrayBuffer/stream`, `Intl.ListFormat/DisplayNames/RelativeTimeFormat`, `dateStyle`/`timeStyle`, `matchMedia(...).addEventListener` (utiliser `addListener`), **regex lookbehind** `(?<=`/`(?<!` (Safari 16.4 : tout le bundle échoue au chargement).
- **CSS** (non transformé, sauf `inset-*` de Tailwind) : pas d'`inset` écrit à la main (Safari 14.1, écrire `top/right/bottom/left`), pas de `:where()`/`:is()`/`:has()`/`:focus-visible` dans une liste de sélecteurs (toute la règle est ignorée ; `postcss-safari13.js` sépare celles du préambule Tailwind). `gap` sur un conteneur flex est ignoré avant Safari 14.1 : les classes `gap-*` sont compensées par `src/lib/flexGapPolyfill.ts` (installé dans `main.tsx`) ; en CSS écrit à la main, utiliser des marges.
- **Nouvelle dépendance frontend** : vérifier qu'elle n'utilise pas ces API au runtime (la syntaxe sera transformée, les API non).
- `src/test/build-target.test.ts` garde la cible ; `src/test/safari13-compat.test.ts` garde les API, regex et CSS ci-dessus (source et bundle produit) : l'étendre si une nouvelle API à risque apparaît. L'écran de démarrage (`public/splash.js`) affiche la raison exacte d'un échec de chargement : la demander à l'utilisateur plutôt que deviner.

## Security Model

### iPhone mode vs Legacy mode
Determined at startup by `db::has_wrapped_key(app)`:

- **Legacy mode** (`wrapped_db_key.bin` absent): DB key from macOS Keychain. DB opens immediately.
- **iPhone mode** (`wrapped_db_key.bin` present): DB key is ECIES-wrapped with the iPhone's P-256 Key Agreement public key. DB stays `None` until auth succeeds and the iPhone decrypts and returns the key.

Transition to iPhone mode happens in `activate_iphone_key_wrapping()`:
1. Generate random 32-byte DB key (`generate_db_key`)
2. ECIES-encrypt it with iPhone's `ka_public_key` → `wrapped_db_key.bin.tmp`
3. `PRAGMA rekey` on the open connection
4. Rename `.tmp` → `.bin` (atomic)

### ECIES bundle format
```
[eph_pub_x963 (65 bytes)] || [nonce AES-GCM (12 bytes)] || [ciphertext + GCM tag (N+16 bytes)]
```
HKDF-SHA256: `salt = eph_pub_bytes`, `info = "PCRManager-v1-db-key"`, 32-byte output key.

### `pairings_meta.json` (unencrypted bootstrap file)
Stores device names + signing public keys + KA public keys + auth counters.  
**Must be kept in sync with the `iphone_pairing` DB table** whenever pairings change.  
Used to verify ECDSA challenges before the DB is open.

## iPhone Auth Protocol (v2)

**Transport**: HTTP TCP local — Mac ouvre un port aléatoire, iPhone fait un POST vers `host:port` lu dans le QR. Mac et iPhone doivent être sur le même réseau Wi-Fi.

**Pairing** (QR scan sur iPhone):
- iPhone envoie `iphone_ka_public_key` (P-256 x963, base64url) dans le POST `/pair`
- Mac stocke dans `iphone_pairing.ka_public_key` et `pairings_meta.json`

**Authentication** (QR scan sur iPhone):
- QR contient `wrapped_key=<base64url>` (le bundle ECIES pour la clé KA de cet iPhone)
- iPhone déchiffre le bundle dans le Secure Enclave → obtient la clé DB → inclut `db_key` dans le POST `/auth`
- Mac vérifie la signature ECDSA, puis ouvre la DB via `db::open_and_migrate(app, Some(&db_key))`
- `DbState.conn` passe à `Some(conn)`, débloquant toutes les commandes de données

**iOS à implémenter** (repo séparé, non encore fait):
- Créer une `SecureEnclave.P256.KeyAgreement.PrivateKey` lors du pairing
- Envoyer `iphone_ka_public_key` dans le POST de pairing
- En auth : ECIES-déchiffrer le `wrapped_key` du QR, inclure `db_key` dans le POST (voir l'en-tête de `ecies.rs` pour le code CryptoKit équivalent)

## Gestion des lots (mode manager `/pcr-manager`)

Quand une session pilote le travail (commande `/pcr-manager`), elle est **manager** : elle ne code pas elle-même, elle orchestre des agents.

- **Liste de travail** : `TODO.md` à la racine (cases à cocher groupées par lot, « décision requise » sous l'item). Un lot = une branche + un worktree `C:/work/PCR_Manager/.claude/worktrees/<lot>` (node_modules = jonction vers celui du worktree manager). Le worktree manager reste détaché sur `origin/main` ; on n'y code jamais.
- **Un agent en arrière-plan à la fois par branche**, chacun lancé avec un fichier de prompt écrit dans le scratchpad ; rapports courts. Modèles : Opus pour l'implémentation, Rust/migrations, sécurité ; Sonnet pour les revues UI et petits lots ; jamais Haiku.
- **Pipeline d'un lot** :
  1. **impl** : implémentation + UN `/code-review <branche> focus: correctness` ; push de la branche, pas de PR.
  2. **Cycles de revue**, un agent neuf par cycle et par type : **UI/UX** (si un écran change), **data-integrity** (migration, SQL, import/export, calcul d'échéance réglementaire), **sécurité** (toujours, en dernier). Cycle 1 = toute la branche ; cycles suivants = seulement le diff depuis le cycle précédent. **Pas de limite de cycles** : on continue tant qu'un cycle trouve une erreur MAJEURE (faille de sécurité / confidentialité, perte ou corruption de données, mauvaise échéance ou mauvais statut dans un usage normal, crash — avec un scénario concret). Chaque finding est corrigé, mineurs compris, avec des tests.
  3. **Pas de double correction** : avant de corriger, relire les notes des cycles précédents ; ne jamais re-corriger, annuler ou inverser une correction antérieure ni une décision utilisateur — noter « conflit avec cycle N ».
  4. Le **dernier** agent ouvre la PR (titre conventionnel en français), obtient la CI verte (tous les fuseaux), merge en squash et fait le **nettoyage complet** (`rmdir` de la jonction node_modules d'abord, `git worktree remove`, `prune`, suppression des branches locale et distante).
- **Règles portées par chaque prompt** : `/code-review` jamais avec `--comment` (aucun commentaire sur les PR) ; tests via les skills `unit-tests-skills` ; frontend compatible Safari 13 (voir « Frontend compatible avec le WebKit des Mac anciens ») ; CI locale complète avant chaque push (typecheck, tsc e2e, lint, Vitest, build, E2E si un parcours change ; clippy + cargo test si Rust change, avec `PERL=C:/Strawberry/perl/bin/perl.exe` et `CARGO_TARGET_DIR=C:/work/PCR_Manager-target`) ; merge de `origin/main` dans la branche (jamais de rebase ni de force-push) ; scripts avec `timeout` ; arrêter tout processus lancé ; vérifications navigateur sur un `vite` dédié en mode mock, dans un onglet à soi (passer son `tabId` à chaque appel) ; ne jamais toucher les données réelles (Application Support, Trousseau, `scripts/reset-prod.ps1`) ni les worktrees d'autres sessions ; un refus de permission n'est jamais contourné : l'agent s'arrête et le signale.
- **Décisions** : les choix produit / réglementaires (Code du travail, Code de la santé publique, UX, ambiguïtés du cahier des charges) reviennent à l'utilisateur ; ne jamais inventer un fait réglementaire, écrire « décision requise ». Décisions consignées dans `TODO.md` et en mémoire.
- **Branches après merge** : dès qu'une PR est mergée (lot ou non, y compris release-please), supprimer sa branche distante (`git push origin --delete <branche>`) et locale (`git branch -D <branche>`), puis `git fetch --prune` et `git worktree prune`. Le worktree associé est retiré s'il n'est plus utilisé par une session active (`rmdir` de la jonction node_modules d'abord) ; ne jamais retirer le worktree d'une autre session en cours. Une branche sans PR n'est supprimée qu'après avoir vérifié que son contenu est dans `main` ou avec l'accord de l'utilisateur.
- **Merges et releases** : chaque merge de PR se fait avec l'accord explicite de l'utilisateur (PR par PR) ; une PR de release (release-please, `chore(release): …`) ne se merge que quand l'utilisateur le dit ; les PR dependabot ne se touchent que sur demande.
- **Fin de fenêtre** : aucun agent ne tourne à l'heure de pause annoncée par l'utilisateur (arrêt 20 min avant) ; le manager re-détache son worktree sur `origin/main` et écrit l'état dans la mémoire du projet pour la session suivante.
- Communication : réponses courtes, en anglais ; quand l'utilisateur écrit en français, la réponse commence par la traduction anglaise de son message.
