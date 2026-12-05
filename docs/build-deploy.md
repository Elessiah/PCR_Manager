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

Chaque exécution de la CI (PR et `main`) produit aussi un `.dmg` téléchargeable dans les
artefacts du run (*Actions → CI → run → Artifacts*, conservé 90 jours).

### Configuration du dépôt (une fois)

- *Settings → General → Pull Requests* : « Allow squash merging » avec
  « Default commit message : Pull request title ».
- *Settings → Branches* : rendre **CI OK** et **Titre Conventional Commits** obligatoires sur `main`.
- Les PR ouvertes avec le `GITHUB_TOKEN` ne déclenchent pas la CI. Pour que la PR de release
  la passe (indispensable si CI OK est obligatoire), créer le secret `RELEASE_PLEASE_TOKEN` :
  PAT *fine-grained* limité au dépôt, permissions *Contents* et *Pull requests* en écriture.
- Signature et notarisation Apple : secrets `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`,
  `KEYCHAIN_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`.
  Sans eux, le `.dmg` n'est pas signé : au premier lancement, clic droit → *Ouvrir*.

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
- Signature de code non configurée par défaut
- Notarisation Apple non configurée par défaut

## Stack technique

- **Frontend** : React 18 + TypeScript + Tailwind
- **Build** : Vite 7
- **Desktop** : Tauri 2
- **Backend Rust** : SQLCipher (SQLite chiffré), Serde, WebAuthn
- **Tests** : Vitest + Testing Library

## Liens

- [Backend & API](./backend.md)
- [Tests](./testing.md)
