# Build & Déploiement

## Pré-requis

- **Node.js** 22.13+, 24 ou ≥ 26 (requis par Vitest 5 et ESLint 10 ; la CI utilise Node 24)
- **npm** ≥ 9.0.0
- **Rust** stable (installer via [rustup](https://rustup.rs/))
- Cibles de build :
  - Windows : installeur NSIS (.exe)
  - macOS : disque d'installation (.dmg) — nécessite un runner macOS

## Scripts npm

| Script | Commande | Rôle |
|--------|----------|------|
| `dev` | `tauri dev` | Lance le serveur de développement Tauri avec hot reload |
| `build` | `tauri build` | Compile la webview et la binaire Rust en production |
| `preview` | `vite preview` | Prévisualise la build Vite localement |
| `typecheck` | `tsc --noEmit` | Vérification TypeScript sans émission |
| `lint` | `eslint src --report-unused-disable-directives --max-warnings 0` | Linting du code source |
| `test` | `vitest` | Lance Vitest en mode watch |
| `test:run` | `vitest run` | Exécute les tests une seule fois |
| `test:ui` | `vitest --ui` | Interface utilisateur Vitest |
| `test:coverage` | `vitest run --coverage` | Rapport de couverture de tests |

## Développement

### Lancer le serveur de développement

```bash
npm run dev
```

Cette commande exécute `tauri dev`, qui :
1. Lance Vite en serveur de développement sur `http://localhost:1420`
2. Charge la webview Tauri pointant vers ce serveur
3. Active le hot reload du code React lors des modifications
4. Recompile automatiquement la binaire Rust lors des modifications `src-tauri/`

### Configuration du dev server

- **Port** : `1420` (configuré dans `vite.config.ts`)
- **Strict port** : activé (le serveur échoue si le port est occupé)

## Build production

### Exécuter la build

```bash
npm run build
```

Processus :
1. **Compilation Vite** : transpile et empaquette la webview React dans `dist/`
2. **Compilation Rust** : compile la binaire Tauri en mode `release`
3. **Bundling** : génère les installeurs pour les cibles configurées

### Artefacts de sortie

- **Windows** : `src-tauri/target/release/bundle/nsis/PCR Manager_0.1.0_x64-setup.exe`
- **macOS** : `src-tauri/target/release/bundle/dmg/PCR Manager_0.1.0_x64.dmg`

## Configuration Tauri

Fichier : `src-tauri/tauri.conf.json`

```json
{
  "productName": "PCR Manager",
  "version": "0.1.0",
  "identifier": "com.pcrmanager.app",
  "build": {
    "frontendDist": "../dist",
    "devUrl": "http://localhost:1420",
    "beforeDevCommand": "npm run dev",
    "beforeBuildCommand": "npm run build"
  },
  "app": {
    "windows": [{
      "title": "PCR Manager",
      "width": 1280,
      "height": 800,
      "resizable": true
    }]
  },
  "bundle": {
    "active": true,
    "targets": ["nsis", "dmg"]
  }
}
```

Paramètres clés :
- **identifier** : `com.pcrmanager.app` (identifiant unique d'application)
- **productName** : `PCR Manager`
- **version** : `0.1.0`
- **Fenêtre** : 1280×800, redimensionnable
- **Cibles de bundle** : NSIS (Windows) et DMG (macOS)

## Configuration Vite

Fichier : `vite.config.ts`

- **Version** : Vite 7
- **Plugin React** : `@vitejs/plugin-react` pour JSX
- **Dev server** :
  - Port : `1420`
  - Strict port : oui
  - Clear screen : désactivé

## Configuration TypeScript

### tsconfig.json (application)

```json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "jsx": "react-jsx",
    "strict": true,
    "noEmit": true,
    "isolatedModules": true,
    "esModuleInterop": true,
    "skipLibCheck": true,
    "lib": ["ES2022", "DOM", "DOM.Iterable"]
  }
}
```

Paramètres clés :
- **target** : ES2022
- **module** : ESNext
- **jsx** : react-jsx
- **strict mode** : activé
- **moduleResolution** : Bundler

### tsconfig.node.json (configuration Vite)

Configurations spécifiques pour `vite.config.ts` (composite, ESNext, Bundler).

## Frontend seul

Pour compiler uniquement la webview (sans Tauri) :

```bash
npx vite build
```

Génère `dist/` pour un déploiement web pur.

## Versions et publication (automatiques)

La version suit [SemVer](https://semver.org/lang/fr/) et est calculée automatiquement par
[release-please](https://github.com/googleapis/release-please) à partir des messages de commit
de `main` ([Conventional Commits](https://www.conventionalcommits.org/fr/)).

| Préfixe du titre de PR (= commit sur `main`) | Effet sur la version |
|---|---|
| `fix: …` / `fix(scope): …` | correctif : 1.2.3 → 1.2.4 |
| `feat: …` | mineure : 1.2.3 → 1.3.0 |
| `feat!: …` ou pied `BREAKING CHANGE:` | majeure : 1.2.3 → 2.0.0 |
| `chore`, `ci`, `docs`, `test`, `refactor`, `build`, `style` | aucune release |

Les PR étant fusionnées en *squash*, **c'est le titre de la PR** qui compte : le workflow
« Titre de PR » (`.github/workflows/pr-title.yml`) le vérifie.

### Cycle de publication

1. À chaque push sur `main`, le workflow **Release** (`.github/workflows/release.yml`) ouvre ou met à
   jour la PR `chore(release): version X.Y.Z` : CHANGELOG.md et version alignée dans
   `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` et
   `src-tauri/tauri.conf.json`.
2. **Fusionner cette PR publie la version** : tag `vX.Y.Z` + GitHub Release avec les notes.
3. Le build macOS universel (`.github/workflows/build-macos.yml`) attache à la release :
   - `PCR-Manager_X.Y.Z_macOS-universal.dmg` ;
   - `PCR-Manager-macOS.dmg` (nom stable : le lien
     `https://github.com/Elessiah/PCR_Manager/releases/latest/download/PCR-Manager-macOS.dmg`
     pointe toujours sur la dernière version) ;
   - `SHA256SUMS.txt`.

Ne pas modifier les numéros de version à la main : `scripts/check-versions.mjs`
(`node scripts/check-versions.mjs`) vérifie qu'ils sont identiques partout, et égaux au tag lors
d'une release.

### Reconstruire l'installeur d'une release

*Actions → Release → Run workflow*, champ `rebuild-tag` = `vX.Y.Z` : reconstruit le `.dmg`
depuis le tag et remplace les fichiers de la release.

### Builds intermédiaires

Windows (lot W1) : le job **Rust · Windows** (`windows-latest`) lance clippy (`-D warnings`),
`cargo test` (dont les tests des DACL et des jonctions) puis construit un installeur NSIS **non
signé** (artefact `pcr-manager-windows-nsis`, 14 jours ; la signature arrive au lot W5).
OpenSSL se compile avec le Strawberry Perl du runner (`PERL`), sans NASM (`no-asm`). Le fuseau
du runner est mis sur Europe/Paris (`tzutil`). La CI Rust macOS (clippy, tests) est retirée ;
les tests Rust tournent aussi sous Linux, et le `.dmg` ci-dessous est encore construit
jusqu'au lot W5 / W7.

Chaque exécution de la CI (PR et `main`) qui touche du code produit aussi un `.dmg` **non signé**
téléchargeable dans les artefacts du run (*Actions → CI → run → Artifacts*, conservé 90 jours).

### CI et changements de documentation seule

Le premier job de `ci.yml` (`changes`) liste les fichiers modifiés (PR : depuis la base de
fusion ; push sur `main` : depuis le commit précédent). Si **tous** sont de la documentation
(tout fichier sous `docs/`, et les `*.md` à la racine du dépôt ; un `.md` dans un autre
dossier compte comme du code), les jobs lourds (front, E2E, Rust, diagnostic, build macOS)
sont sautés ; l'audit des dépendances tourne toujours. Dans le doute (diff impossible, liste
vide, exécution manuelle, PR dont la base n'est pas `main`, qui pourrait être reciblée
vers `main` sans nouveau run), tout est lancé ; l'exécution hebdomadaire lance les tests et
l'audit, sans build macOS ni CI OK (comme avant). Aucun build, test ni lint ne doit lire
`docs/` (maquettes comprises) ; sinon, le retirer de la liste. Le test
`src/test/docs-not-bundled.test.ts` échoue si un import, un `import.meta.glob`, une lecture
de fichier, un `include_str!` (`concat!` compris), une ressource Tauri, un lien symbolique,
`package.json`, un `Cargo.toml` ou un workflow pointe vers `docs/` ou un `.md` (il tourne
forcément, puisque cela change du code).

Sur `main`, un push de documentation seule n'est sauté que si le run de `ci.yml` (push sur
`main`) du commit précédent est terminé et réussi (lu avec la permission `actions: read`) ;
s'il a échoué, a été annulé, tourne encore ou manque, tout est relancé. On lit le run du
workflow lui-même, pas un check nommé « CI OK » qu'un autre workflow pourrait porter. Un push de documentation ne peut donc pas masquer un `main` cassé.

On ne filtre pas avec `paths-ignore` : le check obligatoire **CI OK** doit toujours rapporter.
Il échoue si le tri échoue, si un job échoue ou est annulé, ou si un job est sauté alors que
le changement touche du code. Si un `.md` venait à être lu au build ou à l'exécution, le
déplacer hors de la racine et de `docs/`, ou retirer `*.md` de la liste. Le workflow `release.yml` n'est
pas concerné : un push sur `main` n'y lance que release-please, et le `.dmg` n'est construit
que quand une release est créée.

### Configuration du dépôt (une fois)

- *Settings → General → Pull Requests* : « Allow squash merging » avec
  « Default commit message : Pull request title ».
- *Settings → Branches* : rendre **CI OK** et **Titre Conventional Commits** obligatoires sur `main`.
- Les PR ouvertes avec le `GITHUB_TOKEN` ne déclenchent pas la CI. Pour que la PR de release
  la passe (indispensable si CI OK est obligatoire), créer le secret `RELEASE_PLEASE_TOKEN` :
  PAT *fine-grained* limité au dépôt, permissions *Contents* et *Pull requests* en écriture.
- Signature : voir [Signature de l'application](#signature-de-lapplication). Sans secret, le
  `.dmg` n'est pas signé (comme avant).

### Signature de l'application

Décision (05/12/2026) : signature par un **certificat auto-signé** (gratuit), sans notarisation.

**Pourquoi** : macOS mémorise « Toujours autoriser » (accès au trousseau) pour l'identité de
l'application. Non signée, cette identité change à chaque version et la demande revient après
chaque mise à jour. Signée avec toujours le même certificat, l'identité (exigence désignée :
identifiant `PCRManager` + empreinte du certificat) reste la même d'une version à l'autre et
l'autorisation est conservée.

**Créer le certificat (une fois, sur votre Mac)** :

1. Ouvrir *Trousseau d'accès* → menu *Trousseau d'accès* → *Assistant de certification* →
   *Créer un certificat…*
2. Nom : par exemple `PCR Manager Signature` (ce nom sera `APPLE_SIGNING_IDENTITY`) ; type
   d'identité : *Racine auto-signée* ; type de certificat : *Signature de code* ; cocher
   *Me laisser ignorer les réglages par défaut* puis fixer une **longue validité** (par exemple
   3650 jours ou plus) : un nouveau certificat changerait l'identité et ferait revenir une demande.
3. Terminer l'assistant (réglages par défaut pour le reste). Le certificat et sa clé privée
   apparaissent dans le trousseau *session*.

**Exporter en .p12** : dans *Trousseau d'accès* → *Mes certificats*, clic droit sur
`PCR Manager Signature` → *Exporter…* → format *Échange d'informations personnelles (.p12)* →
choisir un mot de passe solide (ce sera `APPLE_CERTIFICATE_PASSWORD`).

**Le .p12 et son mot de passe sont la clé d'accès au trousseau** : toute app signée avec ce
certificat obtient, sans demande, les secrets de PCR Manager (clé de la base, secret TOTP) sur les
Mac où « Toujours autoriser » a été cliqué. Ne jamais l'envoyer par e-mail ou messagerie, ne
jamais le copier dans le presse-papiers (le presse-papiers universel le partage avec vos autres
appareils, les gestionnaires de presse-papiers le gardent).

À l'export, enregistrer le `.p12` dans un dossier **non synchronisé** : jamais sur le Bureau ni
dans Documents (souvent envoyés dans iCloud Drive par « Bureau et Documents », corbeille iCloud
gardée 30 jours), ni dans un dossier Dropbox / OneDrive. Le plus simple : créer un dossier
temporaire dans le Terminal, puis y enregistrer le `.p12` (dans la fenêtre d'export,
`Cmd` + `Maj` + `G` et coller le chemin affiché) :

```bash
DOSSIER=$(mktemp -d) && echo "$DOSSIER"
```

**Encoder en base64 dans un fichier** (même Terminal) :

```bash
base64 -i "$DOSSIER/PCR-Manager-Signature.p12" -o "$DOSSIER/PCR-Manager-Signature.b64"
```

Si l'outil `gh` est installé et connecté, le secret s'enregistre sans passer par le
presse-papiers :

```bash
gh secret set APPLE_CERTIFICATE --repo <propriétaire>/PCR_Manager < "$DOSSIER/PCR-Manager-Signature.b64"
```

Sinon, afficher le contenu dans le Terminal (`cat "$DOSSIER/PCR-Manager-Signature.b64"`), le
sélectionner, le coller dans le secret `APPLE_CERTIFICATE`, puis copier aussitôt un mot
quelconque pour remplacer le contenu du presse-papiers (ne pas ouvrir le fichier dans TextEdit,
qui en garde des versions enregistrées automatiquement).

**Ajouter les 3 secrets GitHub** (*Settings → Secrets and variables → Actions → New repository
secret*) :

| Secret | Valeur |
|--------|--------|
| `APPLE_CERTIFICATE` | le contenu du fichier `.b64` ci-dessus |
| `APPLE_CERTIFICATE_PASSWORD` | le mot de passe du .p12 |
| `APPLE_SIGNING_IDENTITY` | le nom exact du certificat (`PCR Manager Signature`) |

Puis supprimer le dossier temporaire (`rm -rf "$DOSSIER"`, sans passer par la corbeille) ;
conserver le certificat dans le trousseau (ou le .p12 dans un coffre chiffré) : le perdre oblige
à en créer un nouveau.

**Ce que fait la CI** (`.github/workflows/build-macos.yml`) : la signature n'a lieu que pour une
**publication** (workflow Release, publication ou reconstruction d'un tag) lancée depuis `main`,
et seulement si le commit construit est celui du tag ; **jamais pour une PR, une autre branche
ou une exécution manuelle de la CI** (leurs `.dmg` ne sont pas signés et leur code ne voit ni le
certificat ni les secrets `APPLE_*`). Avec ces trois secrets, le
certificat est importé (clé privée non exportable, utilisable par `codesign` seulement) dans un trousseau temporaire (mot de passe aléatoire si
`KEYCHAIN_PASSWORD` n'existe pas) **après** `npm ci` (les scripts d'installation des dépendances ne
voient ni secret ni trousseau déverrouillé ; en revanche le code des dépendances exécuté pendant
le build — vite et ses plugins, `build.rs` des crates — s'exécute avec le trousseau de signature
déverrouillé et, si la notarisation est activée, avec `APPLE_ID` / `APPLE_PASSWORD` : la clé
privée ne peut pas en être extraite, mais une dépendance compromise pourrait faire signer par
`codesign` un autre programme avec ce certificat, qui obtiendrait alors l'accès « Toujours
autoriser » aux secrets sur les postes ; d'où des dépendances verrouillées (`npm ci`,
`Cargo.lock`) et revues avant chaque publication), les variables `APPLE_*` ne sont données qu'à l'étape
de build (jamais dans `GITHUB_ENV`), l'app est signée (runtime renforcé) et l'exigence désignée est
affichée dans le journal (« Vérifier la signature »). La notarisation n'est activée que si
`APPLE_ID`, `APPLE_PASSWORD` et `APPLE_TEAM_ID` sont **tous** renseignés (compte Apple Developer
payant) ; sinon elle est sautée sans faire échouer le build. Sans aucun secret, build non signé
comme avant. À vérifier sur le premier build signé : l'étape « Vérifier la signature » doit
afficher `designated => identifier "PCRManager" and certificate root = H"…"`.

**Limites** :

- Gatekeeper ne connaît pas un certificat auto-signé : au **premier lancement** de chaque
  installation, il avertit toujours ; faire **clic droit → Ouvrir** (ou *Réglages Système →
  Confidentialité et sécurité → Ouvrir quand même*). Seuls un Developer ID (99 $/an) et la
  notarisation suppriment cet avertissement.
- Le certificat expire à la fin de sa validité : le renouveler change l'identité (une demande de
  trousseau de plus, puis de nouveau stable).

**Postes déjà installés, à la première version signée** : les éléments du trousseau ont été créés
par une version non signée ; macOS affiche donc **une dernière demande** (saisir le mot de passe
de la session puis **« Toujours autoriser »**). L'autorisation est alors enregistrée pour
l'identité signée et les versions suivantes, signées avec le même certificat, ne demandent plus
rien. (La migration du lot I vers l'élément unique peut, une seule fois, afficher quelques
demandes supplémentaires.)

## Distribution

### Windows

L'installeur NSIS (`*.exe`) :
- Double-clic pour installer dans `Program Files`
- Démarrage des menus Windows
- Intégration classique Windows

**Signature/Notarisation** : non configurées par défaut.

### macOS

Le disque d'installation (`*.dmg`) :
- Glisser-déposer dans Applications
- Signature de code : certificat auto-signé si les secrets sont configurés (voir
  [Signature de l'application](#signature-de-lapplication)) ; sinon non signé
- Notarisation Apple : seulement avec un compte Apple Developer (non utilisée)

## Stack technique

- **Frontend** : React 18 + TypeScript + Tailwind
- **Build** : Vite 7
- **Desktop** : Tauri 2
- **Backend Rust** : SQLCipher (SQLite chiffré), Serde, WebAuthn
- **Tests** : Vitest + Testing Library

## Liens

- [Backend & API](./backend.md)
- [Tests](./testing.md)
