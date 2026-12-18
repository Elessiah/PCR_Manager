// @vitest-environment node
// Lot W5 (décisions utilisateur du 15/12/2026) : durcissement Windows et signature locale.
// Garde la configuration de Tauri, les crochets de l'installeur NSIS, le script de signature et
// l'absence de saisie automatique sur les champs de l'interface.
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect } from 'vitest';

const ROOT = resolve(__dirname, '../..');
const lire = (chemin: string) => readFileSync(resolve(ROOT, chemin), 'utf-8');

interface ConfigTauri {
  app: {
    windows: Array<{
      label?: string;
      create?: boolean;
      contentProtected?: boolean;
      generalAutofillEnabled?: boolean;
      additionalBrowserArgs?: string;
    }>;
  };
  bundle: {
    targets: string[];
    windows: {
      certificateThumbprint: string | null;
      digestAlgorithm: string;
      timestampUrl?: string;
      tsp?: boolean;
      signCommand?: unknown;
      nsis?: { installMode?: string; installerHooks?: string };
    };
  };
}
const CONFIG = JSON.parse(lire('src-tauri/tauri.conf.json')) as ConfigTauri;
const HOOKS = lire('src-tauri/windows/hooks.nsh');
const SCRIPT = lire('scripts/signature-windows.ps1');

describe('tauri.conf.json (lot W5)', () => {
  it('fenetre_exclueDesCapturesDesSaCreation', () => {
    expect(CONFIG.app.windows).toHaveLength(1);
    expect(CONFIG.app.windows[0].contentProtected).toBe(true);
  });

  it('fenetre_creeeParLeCodeAvecUnEnvironnementSansRapportsDePlantage', () => {
    // Créée dans `setup` (durcissement::creer_fenetre_principale) avec
    // IsCustomCrashReportingEnabled : aucun rapport de plantage envoyé à Microsoft.
    expect(CONFIG.app.windows[0].label).toBe('main');
    expect(CONFIG.app.windows[0].create).toBe(false);
    const durcissement = lire('src-tauri/src/durcissement.rs');
    expect(durcissement).toContain('options.set_is_custom_crash_reporting_enabled(true);');
    expect(durcissement).toContain('let environnement = windows_impl::environnement_webview2(&dossier)');
    expect(durcissement).toContain('constructeur.with_environment(environnement)');
    // Correctif du 17/12/2026 : COM en STA avant la création (sinon CO_E_NOTINITIALIZED).
    expect(durcissement).toMatch(/fn environnement_webview2\([\s\S]*?\n {8}initialiser_com_sta\(\)\?;/);
    expect(lire('src-tauri/src/lib.rs')).toContain('durcissement::creer_fenetre_principale(app)?;');
  });

  it('fenetre_echecDuDossierMontreUnMessageFixe', () => {
    // Revue de sécurité du lot W-fix : un échec du dossier local (avant l'environnement)
    // fermait l'application sans rien afficher. Message fixe, sans chemin.
    const durcissement = lire('src-tauri/src/durcissement.rs');
    const message = durcissement.indexOf('.inspect_err(|_| windows_impl::message_erreur(MESSAGE_DOSSIER_ECHEC))?;');
    const environnement = durcissement.indexOf('let environnement = windows_impl::environnement_webview2(&dossier)');

    expect(durcissement.indexOf('std::fs::create_dir_all(&d)')).toBeGreaterThan(-1);
    expect(message).toBeGreaterThan(durcissement.indexOf('std::fs::create_dir_all(&d)'));
    expect(environnement).toBeGreaterThan(message);
  });

  it('fenetre_saisieAutomatiqueDeWebView2Desactivee', () => {
    expect(CONFIG.app.windows[0].generalAutofillEnabled).toBe(false);
  });

  it('fenetre_argumentsWebView2ParDefautGardes', () => {
    // Remplacer les arguments par défaut de wry réactiverait SmartScreen (appel réseau).
    expect(CONFIG.app.windows[0].additionalBrowserArgs).toBeUndefined();
  });

  it('signature_sansHorodatageEnLigneNiEmpreinteDansLeDepot', () => {
    expect(CONFIG.bundle.windows.timestampUrl).toBeUndefined();
    expect(CONFIG.bundle.windows.tsp).toBeUndefined();
    expect(CONFIG.bundle.windows.signCommand).toBeUndefined();
    expect(CONFIG.bundle.windows.certificateThumbprint).toBeNull();
    expect(CONFIG.bundle.windows.digestAlgorithm).toBe('sha256');
  });

  it('nsis_installationParMachineAvecCrochets', () => {
    expect(CONFIG.bundle.targets).toEqual(['nsis']);
    expect(CONFIG.bundle.windows.nsis?.installMode).toBe('perMachine');
    expect(CONFIG.bundle.windows.nsis?.installerHooks).toBe('./windows/hooks.nsh');
  });
});

describe('crochets NSIS (lot W5)', () => {
  it('hooks_poseLocalDumpsDumpCountZeroPourLExecutable', () => {
    expect(HOOKS).toMatch(
      /!macro NSIS_HOOK_POSTINSTALL[\s\S]*WriteRegDWORD HKLM "SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\LocalDumps\\pcr-manager\.exe" "DumpCount" 0[\s\S]*!macroend/,
    );
  });

  it('hooks_vidagesReduitsEtDirigesVersUnFichierALaPlaceDuDossier', () => {
    const postInstall = HOOKS.slice(HOOKS.indexOf('!macro NSIS_HOOK_POSTINSTALL'), HOOKS.indexOf('!macro NSIS_HOOK_POSTUNINSTALL'));
    expect(postInstall).toContain('LocalDumps\\pcr-manager.exe" "DumpType" 1');
    expect(postInstall).toContain('LocalDumps\\pcr-manager.exe" "DumpFolder" "$INSTDIR\\vidages-desactives"');
    // Un FICHIER vide occupe le chemin, posé avant la clé : aucun dossier de vidages ne peut y
    // être créé (pas même par le service WER).
    expect(postInstall).toMatch(/FileOpen \$0 "\$INSTDIR\\vidages-desactives" w\s+\$\{IfNot\} \$\{Errors\}\s+FileClose \$0/);
    expect(postInstall.indexOf('FileOpen')).toBeLessThan(postInstall.indexOf('"DumpFolder"'));
    expect(HOOKS).not.toMatch(/CreateDirectory/i);
  });

  it('hooks_fichierImpossibleOuDossierExistant_cleLocalDumpsNonPoseeEtRetiree', () => {
    const postInstall = HOOKS.slice(HOOKS.indexOf('!macro NSIS_HOOK_POSTINSTALL'), HOOKS.indexOf('!macro NSIS_HOOK_POSTUNINSTALL'));
    const cle = 'HKLM "SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\LocalDumps\\pcr-manager.exe"';
    // Dossier déjà présent à ce nom : aucun FileOpen (le chemin resterait un dossier).
    expect(postInstall).toMatch(/\$\{IfNot\} \$\{FileExists\} "\$INSTDIR\\vidages-desactives\\\*\.\*"\s+ClearErrors\s+FileOpen/);
    // « fichier » noté seulement après un FileOpen réussi ; état gardé dans $1 (IfErrors efface
    // le drapeau d'erreur), $1 sauvegardé puis rendu.
    expect(postInstall).toMatch(/StrCpy \$1 "echec"[\s\S]*FileClose \$0\s+StrCpy \$1 "fichier"/);
    expect(postInstall).toMatch(/Push \$1[\s\S]*Pop \$1\s+!macroend/);
    // Sinon : clé retirée, jamais posée.
    const echec = postInstall.slice(postInstall.indexOf('${If} $1 != "fichier"'), postInstall.indexOf('${Else}', postInstall.indexOf('${If} $1 != "fichier"')));
    expect(echec).toContain(`DeleteRegKey ${cle}`);
    expect(echec).not.toMatch(/WriteReg/);
    const succes = postInstall.slice(postInstall.indexOf('${Else}', postInstall.indexOf('${If} $1 != "fichier"')));
    for (const valeur of ['"DumpCount" 0', '"DumpType" 1', '"DumpFolder"']) expect(succes).toContain(valeur);
    // Aucune écriture LocalDumps hors de la branche « fichier ».
    const avant = postInstall.slice(0, postInstall.indexOf('${If} $1 != "fichier"'));
    expect(avant.split('\n').filter((l) => !l.trim().startsWith(';')).join('\n')).not.toContain('LocalDumps');
  });

  it('hooks_exclusionWerDeTousLesComptesPoseeEtRetiree', () => {
    const [postInstall, postUninstall] = HOOKS.split('!macro NSIS_HOOK_POSTUNINSTALL');
    const cle = 'SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\ExcludedApplications" "pcr-manager.exe"';
    expect(postInstall).toContain(`WriteRegDWORD HKLM "${cle} 1`);
    expect(postUninstall).toMatch(/\$UpdateMode <> 1/);
    expect(postUninstall).toContain(`DeleteRegValue HKLM "${cle}`);
    // Exclusion posée au démarrage par l'application (WerAddExcludedApplication, HKCU).
    expect(postUninstall).toContain(`DeleteRegValue HKCU "${cle}`);
    expect(postUninstall).toContain('Delete "$INSTDIR\\vidages-desactives"');
  });

  it('hooks_ecrituresDuRegistreLimiteesAPcrManager', () => {
    const ecritures = [...HOOKS.matchAll(/^\s*(?:WriteReg\w+|DeleteReg\w+)\s+(\w+)\s+"([^"]+)"(?:\s+"([^"]*)")?/gm)];
    expect(ecritures.length).toBeGreaterThan(0);
    for (const [, , cle, valeur] of ecritures) {
      expect(`${cle}|${valeur ?? ''}`).toMatch(/pcr-manager\.exe/);
    }
  });

  it('hooks_retireLaCleALaDesinstallationSaufMiseAJour', () => {
    expect(HOOKS).toMatch(
      /!macro NSIS_HOOK_POSTUNINSTALL[\s\S]*\$UpdateMode <> 1[\s\S]*DeleteRegKey HKLM "SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\LocalDumps\\pcr-manager\.exe"[\s\S]*!macroend/,
    );
  });

  it('hooks_aucunTelechargementNiSuppressionDeDonnees', () => {
    expect(HOOKS).not.toMatch(/NSISdl|inetc|https?:\/\//i);
    // Jamais de suppression récursive ni de dossier de données (seulement le fichier posé
    // par l'installeur et le dossier d'installation s'il est vide).
    expect(HOOKS).not.toMatch(/RMDir\s+\/r|\$LOCALAPPDATA|\$APPDATA|\$PROFILE/i);
    const suppressions = [...HOOKS.matchAll(/^\s*(Delete|RMDir)\s+(.+)$/gm)].map((m) => `${m[1]} ${m[2].trim()}`);
    expect(suppressions).toEqual(['Delete "$INSTDIR\\vidages-desactives"', 'RMDir "$INSTDIR"']);
  });
});

describe('scripts/signature-windows.ps1 (lot W5)', () => {
  it('script_certificatRsa2048DansLeTpmSha256TroisAns', () => {
    // Décision utilisateur du 16/12/2026 : RSA 2048 dans le TPM (RSA 3072 refusé par la plupart
    // des TPM 2.0) ; clé logicielle (-SansTpm) en RSA 3072 ; contrôle d'un certificat : 2048 au moins.
    expect(SCRIPT).toContain('$TailleCleTpm = 2048');
    expect(SCRIPT).toContain('$TailleCleLogicielle = 3072');
    expect(SCRIPT).toContain('$TailleCleMinimale = 2048');
    expect(SCRIPT).toContain('$tailleCle = if ($SansTpm) { $TailleCleLogicielle } else { $TailleCleTpm }');
    expect(SCRIPT).toContain('KeyLength         = $tailleCle');
    expect(SCRIPT).toContain('$rsa.KeySize -lt $minimum');
    // Clé privée logicielle (ou fournisseur illisible) : 3072 exigé ; 2048 seulement dans le TPM ou pour un .cer.
    expect(SCRIPT).toContain('if ($certificat.HasPrivateKey -and (Get-FournisseurCle $certificat) -ne $FournisseurTpm) { $minimum = $TailleCleLogicielle }');
    expect(SCRIPT).toContain("HashAlgorithm     = 'SHA256'");
    expect(SCRIPT).toContain('$DureeAnnees = 3');
  });

  it('script_usageSignatureDeCodeSeulEtPasUneAutorite', () => {
    expect(SCRIPT).toContain("$OidSignatureCode = '1.3.6.1.5.5.7.3.3'");
    expect(SCRIPT).toContain('"2.5.29.37={text}$OidSignatureCode"');
    expect(SCRIPT).toContain("'2.5.29.19={critical}{text}ca=false'");
    // Contrôlé après création (et avant tout import) : un seul basicConstraints, CA=false.
    expect(SCRIPT).toContain("$contraintes = @($certificat.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.19' })");
    expect(SCRIPT).toContain('$contraintes.Count -ne 1 -or $contraintes[0].CertificateAuthority');
    expect(SCRIPT).not.toMatch(/^\s*Type\s*=\s*'CodeSigningCert'/m);
  });

  it('script_cleNonExportableDansLeTpmParDefaut', () => {
    expect(SCRIPT).toContain("$FournisseurTpm = 'Microsoft Platform Crypto Provider'");
    expect(SCRIPT).toMatch(/\$exportable = if \(\$SansTpm\) \{ 'Exportable' \} else \{ 'NonExportable' \}/);
    expect(SCRIPT).toContain('-CryptoAlgorithmOption AES256_SHA256');
  });

  it('script_simulationWhatIfEtEmpreinteParVariableLocale', () => {
    expect(SCRIPT).toContain('[CmdletBinding(SupportsShouldProcess = $true)]');
    expect(SCRIPT).toContain("$VariableEmpreinte = 'PCR_SIGNATURE_EMPREINTE'");
    expect(SCRIPT).not.toMatch(/^\s*\$[A-Za-z]+\s*=\s*'[0-9A-Fa-f]{40}'/m);
  });

  it('script_aucunHorodatageNiAppelReseau', () => {
    expect(SCRIPT).not.toMatch(/timestamp|https?:\/\/|Invoke-WebRequest|Invoke-RestMethod|\/tr\s|\/t\s/i);
  });

  it('script_verifieWebView2AvantLaSignatureEtEchoueFerme', () => {
    const signer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-Signer'));
    expect(signer.indexOf('Invoke-VerifierWebView2')).toBeGreaterThan(-1);
    expect(signer.indexOf('Invoke-VerifierWebView2')).toBeLessThan(signer.indexOf('npx tauri build'));
    expect(SCRIPT).toContain("$signature.Status -ne 'Valid'");
    expect(SCRIPT).toContain("$EditeurWebView2 = 'CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US'");
  });

  it('script_importSurLeDellDansRacineEtEditeursApprouves', () => {
    expect(SCRIPT).toContain("'Cert:\\LocalMachine\\Root', 'Cert:\\LocalMachine\\TrustedPublisher'");
    expect(SCRIPT).toContain('$certificat.HasPrivateKey');
  });

  it('script_echecDuTpmSansRepliSilencieuxVersUneCleExportable', () => {
    expect(SCRIPT).toContain('le TPM de ce PC refuse de créer une clé RSA $tailleCle non exportable');
    // Conseil « TPM » seulement pour NTE_NOT_SUPPORTED ; toute autre erreur est rendue telle quelle.
    expect(SCRIPT).toContain('if ($e.HResult -eq 0x80090029) { return $true }');
    expect(SCRIPT).toContain('if ($SansTpm -or -not (Test-ErreurNonPriseEnCharge $_.Exception)) { throw }');
    // Jamais de taille codée en dur ni de second essai avec un autre fournisseur ou une autre taille.
    expect(SCRIPT).not.toMatch(/KeyLength\s*=\s*\d/);
    expect(SCRIPT.match(/New-SelfSignedCertificate @parametres/g)).toHaveLength(1);
  });

  it('script_pfxExporteAvecUnMotDePasseConfirmeEtCleToujoursRetiree', () => {
    const creer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-Creer'), SCRIPT.indexOf('function Invoke-ExporterPublic'));
    expect(SCRIPT).toContain("if ($premier.Length -lt 16) { Stop-Erreur");
    expect(SCRIPT).toContain("if (-not $identiques) { Stop-Erreur");
    expect(SCRIPT).toContain('ZeroFreeGlobalAllocUnicode($a)');
    // Export dans un try, clé logicielle retirée dans le finally quoi qu'il arrive.
    expect(creer).toMatch(/try \{\s+\$motDePasse = Read-MotDePassePfx\s+Export-PfxCertificate[\s\S]*?\} finally \{[\s\S]*?\$restants = @\(Remove-CertificatsDuMagasin @\(\$certificat\.Thumbprint\)\)/);
    // Retrait vérifié : clé encore là -> erreur, jamais « retirée » annoncé.
    const fin = creer.slice(creer.indexOf('} finally {'));
    expect(fin.indexOf('if ($restants.Count -gt 0)')).toBeLessThan(fin.indexOf('retirée de ce PC'));
    expect(fin).toContain('Stop-Erreur ("la clé EXPORTABLE');
    expect(creer).not.toMatch(/Read-Host -AsSecureString/);
  });

  it('motDePassePfx_seuilSeizeCaracteres_controleAvantLaComparaison', () => {
    const lecture = SCRIPT.slice(SCRIPT.indexOf('function Read-MotDePassePfx'), SCRIPT.indexOf('function Invoke-Creer'));
    expect(lecture).toContain('if ($premier.Length -lt 16)');
    expect(lecture).not.toMatch(/Length -lt (?!16\))\d+/);
    expect(lecture.indexOf('$premier.Length -lt 16')).toBeLessThan(lecture.indexOf('SecureStringToGlobalAllocUnicode'));
    expect(lecture.indexOf('$premier.Length -ne $second.Length')).toBeLessThan(lecture.indexOf('SecureStringToGlobalAllocUnicode'));
  });

  it('script_pfxImporteRetireParSesPropresEmpreintes', () => {
    expect(SCRIPT).toContain('$importes = @(Import-PfxCertificate');
    expect(SCRIPT).toContain('$restants = @(Remove-CertificatsDuMagasin @($importes | ForEach-Object { $_.Thumbprint }))');
    expect(SCRIPT).toContain('Stop-Erreur ("certificat(s) du .pfx encore dans');
  });

  it('script_retraitDesCertificats_continueApresUnEchecEtRelitLeMagasin', () => {
    const retrait = SCRIPT.slice(SCRIPT.indexOf('function Remove-CertificatsDuMagasin'), SCRIPT.indexOf('function Invoke-Creer'));
    expect(retrait).toMatch(/foreach \(\$e in \$empreintes\) \{\s+\$chemin = [^\n]+\s+try \{[\s\S]*Remove-Item -Path \$chemin -DeleteKey -ErrorAction Stop \}\s+\} catch \{/);
    expect(retrait).toContain('if (Test-Path $chemin) { $restants += $e }');
    // Aucun retrait de clé dont l'échec serait masqué.
    expect(SCRIPT).not.toMatch(/-DeleteKey -ErrorAction SilentlyContinue/);
  });

  it('script_webView2VerifieDeNouveauApresLeBuild_installeurSupprimeSiNonValide', () => {
    const signer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-Signer'));
    const build = signer.indexOf('npx tauri build');
    const apres = signer.indexOf('$cacheApres = Test-WebView2EnCache');
    expect(apres).toBeGreaterThan(build);
    expect(apres).toBeLessThan(signer.indexOf('Test-InstalleurLivre $installeurs[0].FullName'));
    const controle = signer.slice(apres, signer.indexOf('# Contrôle de ce qui est livré'));
    expect(controle).toMatch(/if \(\$cacheApres\.Problemes\.Count -gt 0\) \{\s+Get-ChildItem[^\n]+-setup\.exe"[^\n]+\| Remove-Item -Force\s+Stop-Erreur/);
    expect(controle).toContain('$cacheApres.Empreintes -ne $cacheAvant.Empreintes');
    // Chaque copie : signature Authenticode valide ET éditeur Microsoft, sinon problème.
    const test = SCRIPT.slice(SCRIPT.indexOf('function Test-WebView2EnCache'), SCRIPT.indexOf('function Invoke-VerifierWebView2'));
    expect(test).toContain("if ($signature.Status -ne 'Valid') { $problemes +=");
    expect(test).toContain('elseif ($signature.SignerCertificate.Subject -ne $EditeurWebView2) { $problemes +=');
    expect(test).toContain("if ($fichiers.Count -eq 0) {");
  });

  it('testTbsDiffere_outilsAbsentsOuSortieVide_echecFerme', () => {
    const test = SCRIPT.slice(SCRIPT.indexOf('function Test-TbsDiffere'), SCRIPT.indexOf('function Test-WebView2EnCache'));
    expect(test).toContain("if (-not (Test-Path $vswhere)) { return 'vswhere introuvable");
    expect(test).toContain("if (-not $vs) { return 'outils MSVC introuvables' }");
    expect(test).toContain("if (-not $dumpbin) { return 'dumpbin introuvable' }");
    expect(test).toContain('if ($LASTEXITCODE -ne 0 -or -not $imports) { return');
    expect(test).toContain("if ($differe -lt 0 -or $imports.IndexOf('tbs.dll', $differe) -lt 0) { return 'tbs.dll absente des imports différés' }");
    expect(test).toContain("-match '(?im)^\\s+tbs\\.dll\\s*$') { return 'tbs.dll importée normalement' }");
    // Une seule issue « conforme », en dernier.
    expect(test.match(/return \$null/g)).toHaveLength(1);
    expect(test).toMatch(/return 'tbs\.dll importée normalement' \}\s+return \$null\s+\}/);
  });

  // 18/12/2026 : tbs.dll vérifiée sur l'exécutable extrait de l'installeur (Tauri remet dans
  // target\release un exécutable non signé), installeur supprimé en cas d'échec.
  it('signer_tbsVerifieSurLExecutableLivre_installeurSupprimeSiEchec', () => {
    const signer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-Signer'), SCRIPT.indexOf('function Invoke-VerifierInstalleur'));
    const appel = signer.indexOf('Test-InstalleurLivre $installeurs[0].FullName');
    expect(appel).toBeGreaterThan(signer.indexOf('npx tauri build'));
    expect(signer.slice(appel)).toMatch(/if \(\$problemes\.Count -gt 0\) \{\s+Remove-Item -LiteralPath \$installeurs\[0\]\.FullName -Force[^\n]*\s+[^\n]+\s+Stop-Erreur/);
    const livre = SCRIPT.slice(SCRIPT.indexOf('function Test-InstalleurLivre'), SCRIPT.indexOf('# Installeur WebView2 hors ligne en cache'));
    expect(livre.indexOf('$tbs = Test-TbsDiffere $exe')).toBeGreaterThan(livre.indexOf('[IO.File]::WriteAllBytes($exe, $octets)'));
  });

  it('creer_messageTpm_sansOptionCleMaterielle', () => {
    const creer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-Creer'), SCRIPT.indexOf('function Invoke-ExporterPublic'));
    expect(creer).not.toContain('Options (décision de l\'utilisateur) : une clé matérielle');
    expect(creer).toContain("Option (décision de l'utilisateur) : -SansTpm");
    expect(creer).toContain("n'est pas gérée par ce script");
  });

  it('importerSurDell_rappelCerSansInformationSurLaCle', () => {
    const importer = SCRIPT.slice(SCRIPT.indexOf('function Invoke-ImporterSurDell'), SCRIPT.indexOf('function Test-TbsDiffere'));
    const rappel = importer.indexOf('ce .cer ne permet pas de savoir où est la clé privée');
    expect(rappel).toBeGreaterThan(-1);
    expect(rappel).toBeLessThan(importer.indexOf('foreach ($magasin in'));
  });

  it('script_pfxRelatifResoluAvantLeControleDuDepot', () => {
    expect(SCRIPT).toContain('$Pfx = Get-CheminComplet $Pfx');
  });

  it('script_controleLesBinairesDuDossierCargoEtDeLaVersionCourante', () => {
    expect(SCRIPT).toContain('if ($env:CARGO_TARGET_DIR)');
    expect(SCRIPT).toContain('-Filter "*_$($version)_*-setup.exe"');
  });

  it('script_encodeEnUtf8AvecBomPourWindowsPowerShell', () => {
    const octets = readFileSync(resolve(ROOT, 'scripts/signature-windows.ps1'));
    expect([...octets.subarray(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
  });
});

/** Fichiers .tsx de l'interface (hors tests). */
const TSX = readdirSync(resolve(ROOT, 'src'), { recursive: true, encoding: 'utf-8' })
  .filter((f) => f.endsWith('.tsx') && !/__tests__|\.test\./.test(f))
  .map((f) => ({ fichier: f, source: lire(`src/${f}`) }));

/** Balises `<input … />` et `<textarea … />` brutes (jusqu'au premier `/>`). */
function balises(source: string): string[] {
  return [...source.matchAll(/<(?:input|textarea)\b[\s\S]*?\/>/g)].map((m) => m[0]);
}

describe('saisie automatique (lot W5)', () => {
  it('champs_texteBrutsSansSaisieAutomatique', () => {
    const fautifs = TSX.flatMap(({ fichier, source }) =>
      balises(source)
        .filter((b) => !/type="(?:checkbox|radio|file|hidden)"/.test(b))
        .filter((b) => !/autoComplete=/.test(b))
        .map((b) => `${fichier}: ${b.slice(0, 80)}`),
    );
    expect(fautifs).toEqual([]);
  });

  it('champs_aucuneValeurDeSaisieAutomatiqueAutreQueOffOuCodeUnique', () => {
    const valeurs = TSX.flatMap(({ source }) => [...source.matchAll(/autoComplete="([^"]*)"/g)].map((m) => m[1]));
    expect(valeurs.length).toBeGreaterThan(0);
    expect(valeurs.filter((v) => v !== 'off' && v !== 'one-time-code')).toEqual([]);
  });

  it('composantsInputEtTextarea_saisieAutomatiqueDesactiveeParDefaut', () => {
    const formField = lire('src/components/ui/FormField.tsx');
    expect(formField).toMatch(/<input\s+ref=\{ref\}[\s\S]*?autoComplete="off"[\s\S]*?\{\.\.\.props\}/);
    expect(formField).toMatch(/<textarea\s+ref=\{ref\}[\s\S]*?autoComplete="off"[\s\S]*?\{\.\.\.props\}/);
  });
});

describe('CI : tbs.dll en chargement différé (lot W5)', () => {
  it('ci_etapeDumpbinApresLeBuild_echecFerme', () => {
    const ci = lire('.github/workflows/ci.yml');
    const etape = ci.indexOf('- name: tbs.dll en chargement différé');
    expect(etape).toBeGreaterThan(ci.indexOf('- name: Installeur NSIS non signé'));
    const corps = ci.slice(etape, ci.indexOf('- uses:', etape));
    expect(corps).toContain("if (-not $dumpbin) { Write-Error 'dumpbin introuvable'; exit 1 }");
    expect(corps).toContain("Write-Error 'tbs.dll absente des imports différés'; exit 1");
    expect(corps).toContain("Write-Error 'tbs.dll importée normalement'; exit 1");
    expect(corps).toContain('/IMPORTS src-tauri\\target\\release\\pcr-manager.exe');
  });
});
