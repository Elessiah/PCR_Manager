# PCR Manager : fiche du Dell et plan de passage du client macOS vers Windows (14/12/2026)

Rien n'a été exécuté ni modifié. Réponse de l'utilisateur : la migration concerne **le logiciel client PCR_Manager** (avant : vieux macOS / WebKit Safari 13), qui doit tourner sur ce Dell avec une pile récente et une sécurité retravaillée. Il ne s'agit pas de migrer le poste de développement.

## 1. Fiche du PC

**Sûr** (étiquette + manuel Dell) : Dell **Vostro 16 5630** (Reg Model P117F, Reg Type **P117F006**, cité tel quel dans le manuel Dell). Année 2023. Chargeur 19,5 V × 3,34 A, soit **65 W**, prise ronde 4,5 mm.

**Probable** (manuel Dell et fiches revendeurs) :
- Intel Core 13e génération, i5-1335U, i5-1340P ou i7-1360P. L'**i7-1355U n'est pas confirmé** pour ce modèle.
- Graphique Iris Xe (ou UHD selon la RAM), RTX 2050 4 Go en option.
- **RAM LPDDR5-4800 soudée**, impossible à faire évoluer. 8 ou 16 Go sont confirmés ; le 32 Go est contesté.
- **1 seul SSD M.2**, en 2230 ou 2280, NVMe PCIe 4.0.
- Ports : 1 Thunderbolt 4 (DisplayPort + alimentation), 2 USB-A 3.2 Gen 1, HDMI 1.4, RJ-45, lecteur SD, prise jack.
- Batterie 4 cellules de 54 Wh. Environ 1,9 kg.

**Faux ou non confirmé chez Gemini** :
- écran 2.5K 120 Hz (seulement vu sur l'Inspiron 16 5630, un autre modèle) ;
- Bluetooth 5.3 (le manuel indique 5.2) ;
- batterie de 41 Wh ;
- version Wi-Fi 6 ou 6E ;
- lecteur d'empreinte, TPM 2.0, caméra IR.

Pour obtenir la configuration exacte, l'utilisateur saisit lui-même le Service Tag sur dell.com/support, ou lance en local :
- `Get-CimInstance Win32_Processor, Win32_PhysicalMemory, Win32_DiskDrive, Win32_VideoController` ;
- `Get-Tpm` ;
- `systeminfo` ;
- `dxdiag`.

## 2. Ce qu'il faut changer dans le code (état relevé en lecture seule)

- `Cargo.toml` : `security-framework` seulement sous macOS. `keyring = "2"` est déjà multiplateforme (Gestionnaire d'identifiants sous Windows, protégé par DPAPI, sans TPM).
- `keychain.rs` (trousseau macOS), `auth_mac.rs`, `auth_totp.rs`, `db.rs`, `reinitialisation.rs`, `document.rs`, `export_import.rs` et `sauvegarde_flux.rs` contiennent du code propre à macOS, comme `F_FULLFSYNC`.
- `tauri.conf.json` : la cible `nsis` existe déjà, sans certificat de signature.
- Frontend : `build-target.ts` (Safari 13), `postcss-safari13.js`, `flexGapPolyfill.ts`, `safari13-compat.test.ts`.
- La doc CLAUDE.md est en retard : `auth_iphone.rs` et `ecies.rs` n'existent plus.

## 3. Décisions de l'utilisateur (14/12/2026)

1. **Client macOS abandonné**, pas de version Mac en parallèle. CLAUDE.md passe à « Windows 11 », et les règles Safari 13 et Trousseau disparaissent avec le code macOS.
2. **App téléphone** (lot P) : mise de côté. On n'y touche pas.
3. **Connexion** : Windows Hello **et** TOTP proposés tous les deux, au choix, modifiable dans les Paramètres.
4. **Signature de code : auto-signature retenue.** Le logiciel ne restera que sur ce Dell. Aucun certificat payant (voir W5).
5. **Compatibilité des données de l'ancienne version macOS obligatoire** (voir W6).

## 4. Plan ordonné (un lot = une branche, selon le pipeline habituel)

### W0. Prérequis sur le Dell (fait par l'utilisateur)
- Mises à jour Windows 11 Pro et BIOS Dell à jour.
- **TPM 2.0 actif**, Secure Boot actif.
- **BitLocker** activé, clé de récupération imprimée et **non envoyée dans le compte Microsoft**.
- **BitLocker en XTS-AES-256** recommandé (lot W3) : stratégie de groupe puis re-chiffrement par l'utilisateur (désactiver puis réactiver BitLocker), procédure dans `docs/build-deploy.md`.
- Compte local standard, pas administrateur, pour l'usage courant.
- **Aucune synchronisation OneDrive** du dossier Documents ni des dossiers de PCR Manager.
- Historique du presse-papiers et presse-papiers cloud désactivés (Win+V).
- WebView2 Evergreen présent (fourni avec Windows 11).

### W1. Socle multiplateforme (Rust)
- Mettre `cfg(target_os)` partout, avec un module `secrets` et deux implémentations : `keychain_mac` et `secrets_windows`.
- Remplacer `F_FULLFSYNC` par `FlushFileBuffers`.
- Chemins sous `%LOCALAPPDATA%\PCRManager` (dossier local, jamais itinérant ni synchronisé : `app_local_data_dir()`, code actuel, décision du 15/12/2026), avec une ACL limitée à l'utilisateur et à SYSTEM.
- CI : ajouter `windows-latest` (clippy, cargo test, build NSIS).

### W2. Clé de la base sous Windows (sécurité)
- Clé SQLCipher de 256 bits **enveloppée par une clé non exportable du TPM** (CNG « Microsoft Platform Crypto Provider »).
- Déverrouillage par **Windows Hello** (`KeyCredentialManager`), lié cryptographiquement et pas seulement par une demande de consentement.
- Pas de simple DPAPI seul.
- Format enveloppé **versionné** (agilité), comme le prévoit CLAUDE.md.
- `reinitialisation_application` efface aussi ces éléments Windows. Le mot « EFFACER » reste exigé et aucune lecture n'est permise.
- **Choix de la méthode de connexion dans les Paramètres** : Windows Hello ou TOTP.
  - Le changement n'est possible qu'une fois connecté, et après confirmation par la méthode actuelle.
  - La clé de la base est ré-enveloppée pour la nouvelle méthode. Les anciens éléments ne sont supprimés qu'après relecture et ouverture de la base, en reprenant le schéma de migration du lot I.
  - Il reste toujours au moins une méthode active.
  - En mode TOTP, la clé de la base reste protégée par le TPM ou par DPAPI, jamais sur disque en clair.

### W3. Post-quantique sans les limites de Catalina
- Hybride **X25519 + ML-KEM-768** (crates Rust maintenues, vecteurs FIPS 203 en tests) pour tout échange de clés (canal téléphone si conservé).
- ML-DSA en hybride pour les signatures si utile.
- Le TPM ne gère pas le post-quantique : la protection au repos reste en AES-256-GCM, ce qui suffit.
- Mettre à jour la section « Limites acceptées » de `docs/security.md`.

### W4. Frontend « neuf »
- Cible WebView2 / Chromium récent : retirer la cible Safari 13, `postcss-safari13.js`, `flexGapPolyfill` et le test `safari13-compat`.
- Les remplacer par un test qui garde une cible minimale WebView2.
- Montées majeures des dépendances (React 19, Tailwind 4, react-router…) : lot séparé **W4b**, après W7 (décision utilisateur du 15/12/2026).
- Retirer toute la CI macOS (`build-macos.yml`, job macOS de l'outil de diagnostic) et l'outillage de développement propre au Mac (décision utilisateur du 15/12/2026).
- CSP stricte conservée.
- WebView2 en mode `offlineInstaller`, **jamais de bootstrapper qui télécharge**, pour respecter la règle réseau.

### W5. Durcissement propre à Windows
- Fait (15/12/2026) : détail dans `docs/security.md` (« Durcissement propre à Windows ») et `docs/build-deploy.md` (« Signature de l'application », script `scripts/signature-windows.ps1`). Choix retenus : RSA (pas ECDSA), 3 ans, clé non exportable dans le TPM du PC de signature, en RSA 2048 (décision utilisateur du 16/12/2026 : la plupart des TPM refusent RSA 3072 ; limite acceptée dans `security.md` ; RSA 3072 pour la clé logicielle sans TPM) ; capture d'écran exclue par défaut (Paramètres › Écran) ; saisie automatique de WebView2 désactivée ; vidages Crashpad de WebView2 jamais envoyés à Microsoft (environnement WebView2 en rapports personnalisés, revue de sécurité W5) mais écrits localement (limite acceptée, purgés au démarrage) ; installation par machine, qui ferme la limite du lot W2 (exécutable ou DLL remplacés avant l'invite UAC du compteur) : l'invite n'est demandée que pour un exécutable dans Program Files, l'assistant élevé ne charge ses DLL que depuis System32 (`tbs.dll` en différé) ; création de l'index TPM du compteur : invite UAC à la configuration du code TOTP (lot W2, décision du 16/12/2026), pas l'installeur.
- Pas de vidage mémoire WER de l'application (clé `LocalDumps` à 0 pour `pcr-manager.exe`).
- Fenêtre exclue des captures d'écran (`SetWindowDisplayAffinity`), en option.
- Pas de fichier temporaire en clair dans `%TEMP%`.
- Exclure le dossier de l'application de l'indexation Windows Search.
- Installeur NSIS **signé** avec un certificat **auto-signé**, réservé à la signature de code. Sa partie publique est importée dans « Autorités racines de confiance » et « Éditeurs approuvés » du Dell.
- La clé privée reste hors ligne (clé matérielle ou fichier chiffré). Quiconque la détient peut faire accepter n'importe quel programme sur ce Dell.
- Vérifier le Contrôle intelligent des applications (Smart App Control) : il peut bloquer un exécutable auto-signé. À tester.
- Certificat : **à usage unique « signature de code »**, clé RSA 2048 dans le TPM (décision du 16/12/2026), durée limitée (3 ans) et renouvellement noté dans `build-deploy.md`.
- Le certificat, sa clé et leur mot de passe ne sont **jamais dans le dépôt**. `certificateThumbprint` ou une variable d'environnement locale suffisent.
- Installation sur le Dell (par l'utilisateur, en administrateur) : `Import-Certificate` de la partie publique (`.cer`) dans `Cert:\LocalMachine\Root` et `Cert:\LocalMachine\TrustedPublisher`.
- Pas d'horodatage en ligne nécessaire : on renouvelle le certificat et on re-signe avant son expiration.
- Contrôle : `Get-AuthenticodeSignature` renvoie `Valid` sur l'installeur et sur `pcr-manager.exe`.

### W6. Reprise des données du client Mac
- **Uniquement par sauvegarde chiffrée** `PCREXP03`, protégée par code : export sur le Mac, transport (clé USB), import sur le Dell.
- Tests d'import croisé Mac → Windows sans perte, obligatoires depuis la 1.5.0.
- **Compatibilité garantie** :
  - le client Windows lit `PCREXP01`, `PCREXP02` et `PCREXP03` ;
  - il applique toutes les migrations de schéma depuis la 1.5.0, avec les documents joints et tous les établissements ;
  - les fixtures existantes passent dans la CI Windows ;
  - une fixture `PCREXP03` produite par la 1.9.0 macOS est ajoutée, **à partir des données de démonstration uniquement**.
- La base SQLCipher du Mac n'est **pas** transférable telle quelle, car sa clé est dans le Trousseau. Seule la sauvegarde chiffrée sert de passerelle.
- Garder le code d'import des anciens formats quand le code macOS est retiré.
- Jamais de copie de la base ni d'un fichier de l'application en clair.

### W7. Retrait du code macOS et documentation
Retirer `security-framework`, `keychain.rs` (partie macOS) et le reste du code macOS, **après** W6 (la cible `dmg`, la CI macOS et les règles Safari 13 sont déjà retirées au lot W4). Les lecteurs des anciens formats de sauvegarde sont conservés.
Mettre à jour CLAUDE.md, `security.md`, `build-deploy.md` et `testing.md` (protocole iPhone, trousseau, textes de plateforme).

Fait (16/12/2026) : voir la ligne W7 de `TODO.md`.

## 5. Checklist sur le Dell
- [ ] Installeur signé : SmartScreen ne bloque pas, rien n'est téléchargé à l'installation (capture réseau vide).
- [ ] Premier lancement : clé de la base dans le TPM, Hello demandé, base illisible sans Hello. Vérifier aussi avec un autre compte Windows.
- [ ] Import de la **vraie** sauvegarde `PCREXP03` du Mac (1.9.0), faite à la main par l'utilisateur et jamais committée : nombres d'établissements, de travailleurs, de visites, de dosimétries, d'appareils et de documents joints, échéances et statuts identiques à ceux du Mac (la fixture de démonstration de la 1.9.0 est déjà vérifiée en CI Windows, lot W6).
- [ ] Aucune donnée en clair dans `%LOCALAPPDATA%` (hors `documents/`), `%APPDATA%`, `%TEMP%`, les journaux, l'Observateur d'événements, le presse-papiers ou les vidages mémoire.
- [ ] Documents joints (PDF, JPG, PNG, DOCX) : « Ouvrir » les affiche avec l'application par défaut (Photos, Word, lecteur PDF) malgré la DACL privée de `documents/` (lot W1).
- [ ] Mise en veille puis retour : session verrouillée.
- [ ] Windows Hello (lot W2) : au premier lancement, « Windows Hello (recommandé) » ouvre bien la demande Hello de Windows (code PIN, visage ou empreinte), au premier plan ; un deuxième lancement redemande Hello.
- [ ] TPM (lot W2) : `cle_totp.bin` / `cle_hello.bin` présents dans `%LOCALAPPDATA%\PCRManager`, plus d'élément `secrets_v2` dans le Gestionnaire d'identifiants ; `certutil -csp "Microsoft Platform Crypto Provider" -key` liste `PCRManager-cle-totp` / `PCRManager-cle-hello`.
- [ ] Création du compteur avec la confirmation de Windows (lot W2, décision du 16/12/2026) : à la première configuration du code TOTP, l'écran explique que Windows va demander une confirmation ; l'invite UAC apparaît **une seule fois** (programme « PCR Manager »), aucune fenêtre ni console ne s'ouvre en plus ; refuser l'invite : message clair, code non configuré, Windows Hello toujours utilisable ; recommencer et accepter : le QR code s'affiche. Une seconde configuration (Paramètres) ne redemande pas la confirmation.
- [ ] Le compteur survit à « EFFACER » : après « EFFACER », configurer à nouveau le code TOTP se fait **sans invite UAC** ; les tentatives restent comptées (5 codes faux : attente de 30 s).
- [ ] Compteur d'échecs TOTP (lot W2, compteur monotone du TPM) : configurer le code TOTP réussit (sinon noter le message et le code TPM affiché dans le journal ; le repli logiciel de développement ne couvre pas le TOTP) ; 3 codes faux puis fermer et relancer l'application : la tentative suivante compte 4 échecs ; 5 codes faux : attente de 30 s, gardée après un redémarrage ; supprimer `echecs_totp.bin` (application fermée) puis relancer : attente de 5 min, jamais moins ; un code juste remet à zéro. Contrôle en lecture : `Get-Tpm` (PowerShell administrateur) montre le TPM prêt ; aucune erreur TPM dans l'Observateur d'événements (journal « TPM-WMI »).
- [ ] Un autre compte Windows du Dell ne peut ni lire le dossier ni ouvrir la base (même en copiant les fichiers).
- [ ] Win+L puis retour : écran « Session verrouillée » ; reconnexion par Hello ou code TOTP.
- [ ] Saisie en cours (fiche travailleur ouverte et modifiée, non enregistrée) puis Win+L : après reconnexion, la saisie est retrouvée ; après fermeture de l'application, elle est perdue.
- [ ] Paramètres : ajout du code TOTP (confirmé par Hello), retrait de Hello (confirmé par le code), impossible de retirer la dernière méthode ; rappel de sauvegarde affiché, puis effacé après un export chiffré.
- [ ] Réinitialisation « EFFACER » : `echecs_totp.bin` et la clé TPM `PCRManager-echecs-totp` effacés ; après une nouvelle configuration du code TOTP, aucun échec ancien n'est compté.
- [ ] Réinitialisation « EFFACER » : fichiers `cle_*.bin`, clés TPM et clé Hello `PCRManager` effacés (vérifier avec `certutil` et dans les options de connexion de Windows).
- [ ] Réinitialisation « EFFACER » : tout est effacé, rien n'est lisible.
- [ ] Signature (lot W5) : certificat importé (`scripts/signature-windows.ps1 -Action ImporterSurDell`) dans `Cert:\LocalMachine\Root` et `Cert:\LocalMachine\TrustedPublisher` (empreinte identique à celle du PC de signature) ; `Get-AuthenticodeSignature` renvoie `Valid` sur l'installeur et sur `C:\Program Files\PCR Manager\pcr-manager.exe`.
- [ ] Contrôle intelligent des applications (lot W5) : noter son état (Sécurité Windows › Contrôle d'applications et du navigateur) et si l'installeur et l'application signés se lancent ; s'il bloque, ne rien changer et le signaler (décision de l'utilisateur).
- [ ] Installation par machine (lot W5) : demande d'administrateur, application dans `Program Files` ; `HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe` contient `DumpCount = 0`, `DumpType = 1` et `DumpFolder` (`vidages-desactives` est un fichier vide, pas un dossier) ; `...\Windows Error Reporting\ExcludedApplications` contient `pcr-manager.exe = 1` (HKLM et, après un lancement, HKCU) ; après désinstallation, ces valeurs et le fichier sont retirés ; la case « Supprimer les données de l'application » du désinstalleur est décochée par défaut. `icacls "C:\Program Files\PCR Manager"` : seuls Administrateurs, Système et TrustedInstaller ont le contrôle total, Utilisateurs en lecture et exécution seulement ; l'invite UAC du compteur (première configuration du code TOTP) affiche « PCR Manager » et l'éditeur du certificat, et « Afficher plus de détails » montre le chemin `C:\Program Files\PCR Manager\pcr-manager.exe`.
- [ ] Vidages mémoire (lot W5) : après un plantage de l'application (une « Fin de tâche » ne passe pas par WER et ne prouve rien), aucun fichier dans `%LOCALAPPDATA%\CrashDumps` (vérifier AVANT de relancer l'application, qui y supprime au démarrage les vidages de `pcr-manager.exe` ; s'il y en avait un : décision requise, retirer la clé `LocalDumps`), `C:\Program Files\PCR Manager\vidages-desactives` toujours un fichier vide, rien dans `%LOCALAPPDATA%\PCRManager\EBWebView\Crashpad\reports` (au plus tard après le lancement suivant), aucun rapport PCR Manager dans « Historique de fiabilité » ; données de diagnostic de Windows réglées sur « requises ».
- [ ] Saisie automatique (lot W5) : saisir un nom, une adresse et un e-mail dans les fiches, puis vérifier qu'aucune suggestion n'apparaît au champ suivant et qu'aucun de ces textes n'est dans `%LOCALAPPDATA%\PCRManager\EBWebView\Default\Web Data` (recherche de texte, application fermée) ; aucune proposition d'enregistrer un mot de passe.
- [ ] Captures d'écran (lot W5) : Outil Capture d'écran, Impr. écran et partage Teams montrent une fenêtre noire ou vide ; décocher Paramètres › Écran › « Masquer PCR Manager… » : la capture montre l'application ; le réglage est gardé après redémarrage ; « EFFACER » le remet à masqué.
- [ ] Indexation (lot W5) : Propriétés › Avancé de `%LOCALAPPDATA%\PCRManager`, `documents\` et d'un document : « Autoriser l'indexation du contenu… » décochée ; une recherche Windows d'un nom de travailleur ne renvoie rien.
- [ ] Fichiers temporaires (lot W5) : pendant un export chiffré, un import et l'ouverture d'un document, aucun nouveau fichier PCR Manager en clair dans `%TEMP%` (seul l'installeur WebView2 y passe à l'installation).
- [ ] CI verte sur Windows et sur macOS (si le Mac est gardé) : `cargo test`, `npm run test:run`, E2E, build.

## 6. Retour arrière
- Le client Mac reste en service, en lecture et écriture, jusqu'à la validation complète sur le Dell.
- La dernière sauvegarde chiffrée du Mac est conservée hors ligne.
- Si le Dell échoue : désinstaller, lancer « EFFACER » sur le Dell, et continuer sur le Mac.
- Chaque lot est revertable (squash merge).

## 7. Nettoyage de l'ancien Mac (après validation, sur décision de l'utilisateur)
1. Dernière sauvegarde chiffrée conservée.
2. Réinitialisation « EFFACER » dans l'application (base, documents, trousseau, clé Mac).
3. Désappairer les iPhones.
4. Effacement complet du Mac (« Effacer contenu et réglages » ou reformatage) avant sa réaffectation.
