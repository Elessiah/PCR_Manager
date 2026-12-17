# Build & Déploiement

## Pré-requis

- **Node.js** 22.22.2+, 24.15+ ou ≥ 26 (requis par jsdom 31, react-router 8, Vitest 5 et ESLint 10 ; la CI utilise Node 24)
- **npm** ≥ 9.0.0
- **Rust** stable (installer via [rustup](https://rustup.rs/))
- Cible de build : Windows 11, installeur NSIS (.exe) avec WebView2 embarquée (le client macOS
  est abandonné : plus de .dmg depuis le lot W4)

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
    "targets": ["nsis"],
    "windows": {
      "webviewInstallMode": { "type": "offlineInstaller" }
    }
  }
}
```

Paramètres clés :
- **identifier** : `com.pcrmanager.app` (identifiant unique d'application)
- **productName** : `PCR Manager`
- **version** : `0.1.0`
- **Fenêtre** : 1280×800, redimensionnable
- **Cible de bundle** : NSIS (Windows) seulement
- **WebView2** : `webviewInstallMode: offlineInstaller` : l'installeur embarque l'installeur hors
  ligne de WebView2 (environ 130 Mo de plus, téléchargé par Tauri **au moment du build**, sur le
  poste de développement ou en CI). Jamais `downloadBootstrapper` ni `embedBootstrapper`, qui
  téléchargeraient WebView2 à l'installation (règle réseau). Gardé par
  `src/test/offline-assets.test.ts`. Pas de `minimumWebview2Version` non plus : pour une
  WebView2 déjà installée mais trop ancienne, l'installeur lancerait EdgeUpdate (réseau) ;
  l'écran de démarrage signale à la place une WebView2 plus ancienne que Chrome 130.
- **Installeur WebView2 en cache** : Tauri le télécharge une fois puis le garde dans un dossier
  de l'utilisateur (`%LOCALAPPDATA%\tauri\…`), sans vérifier de signature, et le réutilise à
  chaque build. Avant le build signé, `scripts/signature-windows.ps1 -Action Signer` vérifie la
  signature Authenticode de chaque copie en cache (statut `Valid`, éditeur
  « Microsoft Corporation ») et **s'arrête** sinon, ou si le cache est vide (lot W5). Il les
  vérifie de nouveau **après** le build (Tauri peut télécharger une autre copie pendant le build
  si celle qu'il attend manque) : une copie non valide supprime l'installeur signé produit et
  arrête le script ; un cache modifié est signalé. Limite
  restante : le fichier pourrait être remplacé entre la vérification et le build (il faut alors
  déjà un programme sous le compte de l'utilisateur) ; la CI ne produit qu'un installeur non
  signé, sans cette vérification.
- **Fenêtre** (lot W5) : `contentProtected: true` (exclue des captures d'écran dès sa
  création, réglable dans Paramètres › Écran) et `generalAutofillEnabled: false` ;
  `create: false` : la fenêtre est créée dans `setup` avec un environnement WebView2 qui
  n'envoie aucun rapport de plantage (`docs/security.md`) ; gardés par
  `src/test/durcissement-windows.test.ts`.
- **Installeur NSIS** (lot W5) : `installMode: perMachine` (installé dans `Program Files`,
  droits d'administrateur à l'installation et à la désinstallation) ; crochets
  `src-tauri/windows/hooks.nsh` : `ExcludedApplications\pcr-manager.exe = 1` (HKLM) et clé
  `LocalDumps\pcr-manager.exe` `DumpCount = 0` (aucun vidage mémoire local par Windows), avec
  `DumpType = 1` et un `DumpFolder` qui est un fichier vide sous `Program Files` (aucun dossier
  de vidages ne peut y être créé) ; tout est retiré à la désinstallation (avec l'exclusion
  HKCU du compte qui désinstalle), sauf mise à jour. Si le fichier ne peut pas être créé (ou si
  un dossier porte déjà ce nom), la clé `LocalDumps` n'est pas posée (sans elle, aucun vidage
  local). Désinstallation : la case
  « Supprimer les données de l'application » de Tauri est gardée, **décochée par défaut**
  (décision utilisateur) ; voir `docs/security.md` (ce qu'elle efface et n'efface pas).
  **Garder le dossier proposé** (`C:\Program Files\PCR Manager`) : la version publiée ne
  demande la confirmation de Windows (création du compteur de tentatives du TPM) que pour un
  exécutable situé dans `Program Files`, dossier que seul un administrateur peut modifier
  (`docs/security.md`) ; installée ailleurs, le code TOTP ne peut pas être configuré.
- **Chargement de `tbs.dll` en différé** (`src-tauri/build.rs`, `/DELAYLOAD:tbs.dll` +
  `delayimp.lib`, exécutable seul) : l'assistant élevé du compteur restreint d'abord la
  recherche des DLL à System32 (`SetDefaultDllDirectories`), puis charge `tbs.dll`.

## Configuration Vite

Fichier : `vite.config.ts`

- **Version** : Vite 8 (Rolldown), plugin React 6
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
3. Plus aucun installeur n'est construit par `release.yml` depuis le lot W4 (le `.dmg` macOS
   est retiré). L'installeur Windows signé est construit **en local** sur le PC de signature
   (`scripts/signature-windows.ps1 -Action Signer`, voir
   [Signature de l'application](#signature-de-lapplication)) depuis le tag, puis copié sur le
   Dell (clé USB). Le joindre à la GitHub Release (dépôt public) n'est pas nécessaire : s'il
   l'est, l'utilisateur le fait à la main (`gh release upload vX.Y.Z <installeur>`) ; il ne
   contient aucune donnée.

Ne pas modifier les numéros de version à la main : `scripts/check-versions.mjs`
(`node scripts/check-versions.mjs`) vérifie qu'ils sont identiques partout, et égaux au tag lors
d'une release.

### Builds intermédiaires

Windows (lot W1) : le job **Rust · Windows** (`windows-latest`) lance clippy (`-D warnings`),
`cargo test` (dont les tests des DACL et des jonctions) puis construit un installeur NSIS **non
signé** (artefact `pcr-manager-windows-nsis`, 14 jours ; jamais signé en CI, la clé ne quitte
pas le PC de signature). Depuis le 17/12/2026 (la 2.0.0 s'arrêtait au démarrage sur le Dell sans
qu'aucun test ne le voie), il lance aussi l'exécutable publié sur le runner jetable
(`scripts/test-demarrage-windows.ps1`) : la fenêtre principale et la vue WebView2 doivent être
créées et l'application rester en vie, sans boîte d'erreur. Le script refuse de tourner hors
d'un runner GitHub hébergé ou si un dossier de données PCR Manager existe (Tauri trouve ce
dossier par l'API des dossiers connus de Windows, pas par `LOCALAPPDATA` : un profil
temporaire ne l'isolerait pas). Il exécute aussi les fonctions de `signature-windows.ps1` sous
Windows PowerShell 5.1 (`src/test/signature-windows-ps.test.ts`).
OpenSSL se compile avec le Strawberry Perl du runner (`PERL`), sans NASM (`no-asm`). Le fuseau
du runner est mis sur Europe/Paris (`tzutil`). Toute la CI macOS est retirée (lots W1 et W4 :
clippy et tests Rust, build `.dmg`, binaire macOS de l'outil de diagnostic) ; les tests Rust
tournent aussi sous Linux, ainsi que clippy et les tests de `outils/diagnostic-telephone`.

### CI et changements de documentation seule

Le premier job de `ci.yml` (`changes`) liste les fichiers modifiés (PR : depuis la base de
fusion ; push sur `main` : depuis le commit précédent). Si **tous** sont de la documentation
(tout fichier sous `docs/`, et les `*.md` à la racine du dépôt ; un `.md` dans un autre
dossier compte comme du code), les jobs lourds (front, E2E, Rust, diagnostic)
sont sautés ; l'audit des dépendances tourne toujours. Dans le doute (diff impossible, liste
vide, exécution manuelle, PR dont la base n'est pas `main`, qui pourrait être reciblée
vers `main` sans nouveau run), tout est lancé ; l'exécution hebdomadaire lance les tests et
l'audit, sans CI OK (comme avant). Aucun build, test ni lint ne doit lire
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
pas concerné : un push sur `main` n'y lance que release-please.

### Configuration du dépôt (une fois)

- *Settings → General → Pull Requests* : « Allow squash merging » avec
  « Default commit message : Pull request title ».
- *Settings → Branches* : rendre **CI OK** et **Titre Conventional Commits** obligatoires sur `main`.
- Les PR ouvertes avec le `GITHUB_TOKEN` ne déclenchent pas la CI. Pour que la PR de release
  la passe (indispensable si CI OK est obligatoire), créer le secret `RELEASE_PLEASE_TOKEN` :
  PAT *fine-grained* limité au dépôt, permissions *Contents* et *Pull requests* en écriture.
- Signature : voir [Signature de l'application](#signature-de-lapplication).

### Signature de l'application

Lot W5 (décisions utilisateur du 15/12/2026) : l'installeur NSIS est signé **en local**, avec
un certificat **auto-signé** réservé à la signature de code. La CI ne construit qu'un NSIS non
signé. Toutes les étapes sont faites **par l'utilisateur** ; le script
`scripts/signature-windows.ps1` les automatise et accepte `-WhatIf` (simulation : rien n'est
créé, importé ni signé). Le certificat, sa clé, un éventuel `.pfx` et son mot de passe ne sont
**jamais** dans le dépôt.

**Certificat** : RSA **2048** dans le TPM (décision utilisateur du 16/12/2026 : la plupart des
TPM 2.0, firmware Intel PTT et AMD fTPM compris, refusent RSA 3072), SHA-256, usage étendu
« signature de code » (1.3.6.1.5.5.7.3.3) **seul**, pas une autorité (`basicConstraints`
CA=false), 3 ans. Clé **non exportable** dans le **TPM du PC de signature** (fournisseur
« Microsoft Platform Crypto Provider ») ; une clé matérielle (carte à puce, jeton PIV) n'est
pas gérée par le script. Seulement si ce PC n'a pas de TPM : clé logicielle **RSA 3072** (aucune limite
matérielle) exportée dans un `.pfx` chiffré (AES-256) gardé hors ligne (clé USB rangée),
puis retirée du PC dans tous les cas, même si l'export échoue (retrait relu : si la clé est
encore là, le script s'arrête en le disant, à supprimer à la main) ; le mot de passe du `.pfx` est
tapé deux fois et fait au moins 16 caractères (sinon rien n'est exporté). Le script vérifie
aussi que le certificat porte `basicConstraints` CA=false ; une erreur de création autre que
« algorithme non pris en charge » par le TPM est affichée telle quelle. Un TPM qui refuse même
RSA 2048 (TPM 1.2, puce désactivée) : la création s'arrête avec un message clair, sans rien
créer ni passer seule à une clé logicielle ; choisir alors `-SansTpm`.
RSA 2048 plutôt que 3072 est une limite acceptée (`security.md`). Le contrôle d'un certificat
(`ExporterPublic`, `ImporterSurDell`, `Signer`) exige RSA 2048 au moins pour une clé du TPM
ou une partie publique seule (`.cer`), RSA 3072 pour une clé logicielle (`.pfx`) ; un `.cer`
ne dit pas où vit la clé : sur le Dell, n'importer que celui exporté par `ExporterPublic`
(empreinte comparée). `Signer` vérifie aussi, comme la CI, que `tbs.dll` est chargée en
différé dans l'exécutable signé (`dumpbin /IMPORTS`, outils MSVC requis ; sinon installeur
supprimé, échec). Quiconque utilise
cette clé peut faire accepter n'importe quel programme sur le Dell : session Windows
verrouillée, BitLocker, compte non partagé.

1. **Créer** (PC de signature, PowerShell de l'utilisateur, une fois tous les 3 ans) :
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\signature-windows.ps1 -Action Creer -WhatIf
   powershell -ExecutionPolicy Bypass -File scripts\signature-windows.ps1 -Action Creer
   # sans TPM seulement : ... -Action Creer -SansTpm -Pfx E:\PCR-Manager-signature.pfx
   ```
   Le script affiche l'empreinte (SHA-1) ; la garder dans une **variable d'environnement locale**
   de l'utilisateur (jamais dans le dépôt) :
   `[Environment]::SetEnvironmentVariable('PCR_SIGNATURE_EMPREINTE', '<empreinte>', 'User')`.
   Vérification : `certutil -user -store My` (fournisseur « Microsoft Platform Crypto Provider »).
2. **Exporter la partie publique** : `... -Action ExporterPublic -Sortie E:\` écrit
   `PCR-Manager-signature.cer` (aucune clé privée).
3. **Importer sur le Dell** (PowerShell « Exécuter en tant qu'administrateur ») :
   `... -Action ImporterSurDell -Cer E:\PCR-Manager-signature.cer -WhatIf`, puis sans
   `-WhatIf`. Le script refuse un fichier avec clé privée ou non conforme, affiche l'empreinte
   (à comparer à celle du PC de signature) et l'importe dans « Autorités de certification
   racines de confiance » (`Cert:\LocalMachine\Root`) et « Éditeurs approuvés »
   (`Cert:\LocalMachine\TrustedPublisher`). Sans le script :
   `Import-Certificate -FilePath E:\PCR-Manager-signature.cer -CertStoreLocation Cert:\LocalMachine\Root`
   puis la même commande avec `Cert:\LocalMachine\TrustedPublisher`.
4. **Signer** (PC de signature, depuis le tag de la version) : d'abord un build non signé
   (`npx tauri build --bundles nsis`) si le cache WebView2 est vide, puis
   `... -Action Signer` (`-Pfx E:\…pfx` dans le cas sans TPM : importé le temps de la
   signature, retiré ensuite). Le script vérifie l'installeur WebView2 en cache (Authenticode
   Microsoft, échec fermé), contrôle le certificat (RSA 2048 au moins dans le TPM, 3072 pour une clé logicielle, SHA-256, usage seul, validité),
   lance `npx tauri build --bundles nsis` avec `certificateThumbprint` passé par un fichier de
   configuration temporaire dans `src-tauri/target` (ignoré par git, supprimé ensuite), puis
   vérifie que `pcr-manager.exe` et l'installeur de la version de `tauri.conf.json` (dans
   `CARGO_TARGET_DIR` s'il est posé) portent bien ce certificat (statut
   `UnknownError` normal sur le PC de signature si la racine n'y est pas approuvée).
   `tauri.conf.json` garde `certificateThumbprint: null` et **aucun `timestampUrl`** : pas
   d'horodatage en ligne (aucun appel réseau), d'où le renouvellement avant expiration.
5. **Contrôle sur le Dell** : `Get-AuthenticodeSignature <installeur>` et
   `Get-AuthenticodeSignature "C:\Program Files\PCR Manager\pcr-manager.exe"` renvoient
   `Valid` (plan §5).

**Signature sur le Dell** (procédure choisie par l'utilisateur le 17/12/2026, à la place du PC de
signature ci-dessus) : aucun outil de développement sur le Dell, seulement Windows PowerShell
5.1. Le certificat est créé dans le **TPM du Dell** et l'installeur **non signé** est signé par
`Set-AuthenticodeSignature`, puis l'exécutable installé l'est à son tour (l'installeur signé
contient un `pcr-manager.exe` non signé).

**Seul installeur admis : l'artefact `pcr-manager-windows-nsis` d'un run vert de la CI lancé sur
le tag de la version** (Actions › CI › « Run workflow », « Use workflow from » = le tag `vX.Y.Z`,
ou `gh workflow run ci.yml --ref vX.Y.Z` ; artefact gardé 14 jours). Ce run (job « Rust ·
Windows ») fait les contrôles que `-Action Signer` fait sur le PC de signature : signature
Authenticode Microsoft de l'installeur WebView2 embarqué (`-Action VerifierWebView2`, échec
fermé), `tbs.dll` en chargement différé, démarrage réel de l'application ; il affiche l'empreinte
SHA-256 de l'installeur (journal de l'étape « Empreinte SHA-256 de l'installeur non signé » et
résumé du run). Jamais un build du PC de développement ni un artefact d'un autre run : ces
contrôles n'y sont pas faits.

1. **Créer** (PowerShell **normal** de l'utilisateur, pas en administrateur) :
   `... -Action Creer -WhatIf`, puis `... -Action Creer` ; noter l'empreinte affichée et la
   poser pour l'utilisateur :
   `[Environment]::SetEnvironmentVariable('PCR_SIGNATURE_EMPREINTE', '<empreinte>', 'User')`.
   **Ouvrir un nouveau PowerShell normal** (la variable n'est pas visible dans celui déjà
   ouvert), puis `... -Action ExporterPublic -Sortie $env:USERPROFILE\Documents` (partie
   publique seule).
2. **Approuver** (PowerShell « Exécuter en tant qu'administrateur ») :
   `... -Action ImporterSurDell -Cer $env:USERPROFILE\Documents\PCR-Manager-signature.cer`
   (empreinte comparée à celle de l'étape 1).
3. **Signer l'installeur** (PowerShell **normal** : la clé est dans le TPM au nom de
   l'utilisateur ; un PowerShell administrateur ne la trouve pas, erreur « Aucun fournisseur
   n'a été spécifié pour le magasin ou l'objet »). D'abord comparer l'empreinte SHA-256 du
   fichier copié à celle affichée par le run de la CI ; **différente : ne pas signer** (fichier
   modifié ou d'un autre run) :
   ```powershell
   (Get-FileHash .\PCR.Manager_X.Y.Z_x64-setup.exe).Hash   # identique à celle du run de la CI
   $cert = Get-Item Cert:\CurrentUser\My\<empreinte>
   Set-AuthenticodeSignature -FilePath .\PCR.Manager_X.Y.Z_x64-setup.exe -Certificate $cert -HashAlgorithm SHA256
   Get-AuthenticodeSignature .\PCR.Manager_X.Y.Z_x64-setup.exe   # Status : Valid
   ```
   Aucun `-TimestampServer` (aucun appel réseau, d'où le renouvellement avant expiration).
   Puis installer.
4. **Signer l'exécutable installé** : PCR Manager fermé. Dans le PowerShell **normal**, signer
   une **copie** (le dossier `C:\Program Files\PCR Manager` n'est modifiable qu'en
   administrateur) dans un dossier local non synchronisé (pas `Documents`, que OneDrive peut
   déplacer ou synchroniser) et noter son empreinte SHA-256 :
   ```powershell
   $copie = Join-Path $env:LOCALAPPDATA 'Temp\pcr-manager.exe'
   Copy-Item "C:\Program Files\PCR Manager\pcr-manager.exe" $copie
   Set-AuthenticodeSignature -FilePath $copie -Certificate $cert -HashAlgorithm SHA256
   Get-AuthenticodeSignature $copie   # Valid
   (Get-FileHash $copie).Hash
   ```
   Puis, en **administrateur**, remettre la copie en place et vérifier que c'est bien elle :
   ```powershell
   Copy-Item C:\Users\<utilisateur>\AppData\Local\Temp\pcr-manager.exe "C:\Program Files\PCR Manager\pcr-manager.exe" -Force
   (Get-FileHash "C:\Program Files\PCR Manager\pcr-manager.exe").Hash   # identique à l'étape précédente
   Get-AuthenticodeSignature "C:\Program Files\PCR Manager\pcr-manager.exe"   # Valid
   ```
   Supprimer ensuite la copie. À refaire après chaque installation ou mise à jour.
5. **Limites** (acceptées, `security.md`) : la clé de signature vit dans le TPM du poste qui
   contient les données ; `uninstall.exe` reste **non signé** (NSIS l'écrit à l'installation à
   partir de l'installeur : il ne peut être signé qu'au build, par la commande de signature de
   Tauri, et `Set-AuthenticodeSignature` le refuse après coup, « n'est pas une application
   Win32 valide ») ; les contrôles de `-Action Signer` (WebView2, `tbs.dll`) sont faits par le
   runner GitHub de la CI, pas sur un poste de l'utilisateur, et seule l'empreinte SHA-256
   relie ce run au fichier signé.

**Renouvellement** (avant l'expiration affichée à la création, 3 ans ; numéros d'étape de la
procédure du PC de signature, ceux de la signature sur le Dell entre parenthèses) : créer un
nouveau certificat (étape 1 ; Dell : 1, après avoir retiré ou laissé expirer l'ancien du magasin),
l'importer sur le Dell (étape 3 ; Dell : 2), re-signer et réinstaller la version courante
(étape 4 ; Dell : 3 et 4), puis retirer l'ancien
certificat du Dell (`Remove-Item Cert:\LocalMachine\Root\<ancienne empreinte>` et de même dans
`TrustedPublisher`). Sans horodatage, une signature n'est plus valide après l'expiration du
certificat.

**Contrôle intelligent des applications (Smart App Control)** : il peut bloquer un exécutable
signé par un certificat auto-signé (il s'appuie sur la réputation Microsoft et les autorités
publiques, pas sur les racines ajoutées par l'utilisateur). À **tester sur le Dell** par
l'utilisateur (Sécurité Windows › Contrôle d'applications et du navigateur) : état
(« Activé », « Évaluation », « Désactivé ») et comportement de l'installeur signé. La décision
(le laisser, ou le désactiver, ce qui est définitif sans réinstallation de Windows) revient à
l'utilisateur ; aucun agent ni l'application n'y touche.

L'ancienne signature macOS (secrets `APPLE_*`, `build-macos.yml`) est retirée avec la CI macOS
au lot W4 : les secrets `APPLE_*` du dépôt ne servent plus et peuvent être supprimés par le
propriétaire.

## Distribution

### Windows

L'installeur NSIS (`*.exe`) :
- Double-clic pour installer dans `Program Files`
- Démarrage des menus Windows
- Intégration classique Windows

**Signature** : installeur et `pcr-manager.exe` signés en local par le certificat auto-signé
du lot W5 (voir [Signature de l'application](#signature-de-lapplication)) ; les builds de la CI
ne sont pas signés.

**Chiffrement du disque (recommandé, lot W3)** : BitLocker en **XTS-AES-256** sur le disque du
système. Windows 11 chiffre par défaut en XTS-AES-128 ; pour passer à 256 bits :

1. Stratégie de groupe (`gpedit.msc`) : Configuration ordinateur › Modèles d'administration ›
   Composants Windows › Chiffrement de lecteur BitLocker › « Choisir la méthode et la puissance
   de chiffrement des lecteurs » › Activé, XTS-AES 256 bits pour les lecteurs du système
   d'exploitation.
2. Un lecteur déjà chiffré garde sa méthode : l'utilisateur doit **désactiver puis réactiver**
   BitLocker (re-chiffrement complet, plusieurs heures) ; vérifier ensuite avec
   `manage-bde -status` (« Méthode de chiffrement : XTS-AES 256 »).
3. Clé de récupération imprimée, jamais envoyée dans le compte Microsoft.

Ces réglages sont faits par l'utilisateur, jamais par l'application.

## Stack technique

- **Frontend** : React 19 + TypeScript + Tailwind 4
- **Build** : Vite 8
- **Desktop** : Tauri 2
- **Backend Rust** : SQLCipher (SQLite chiffré), Serde, crate `windows` (TPM, Windows Hello)
- **Tests** : Vitest + Testing Library

## Liens

- [Backend & API](./backend.md)
- [Tests](./testing.md)
