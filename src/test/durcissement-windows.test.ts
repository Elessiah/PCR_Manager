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
  app: { windows: Array<{ contentProtected?: boolean; generalAutofillEnabled?: boolean; additionalBrowserArgs?: string }> };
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

  it('hooks_vidagesReduitsEtDirigesVersUnDossierNonInscriptible', () => {
    const postInstall = HOOKS.slice(HOOKS.indexOf('!macro NSIS_HOOK_POSTINSTALL'), HOOKS.indexOf('!macro NSIS_HOOK_POSTUNINSTALL'));
    expect(postInstall).toContain('LocalDumps\\pcr-manager.exe" "DumpType" 1');
    expect(postInstall).toContain('LocalDumps\\pcr-manager.exe" "DumpFolder" "$INSTDIR\\vidages-desactives"');
    // Le dossier n'est jamais créé par l'installeur.
    expect(HOOKS).not.toMatch(/CreateDirectory/i);
  });

  it('hooks_retireLaCleALaDesinstallationSaufMiseAJour', () => {
    expect(HOOKS).toMatch(
      /!macro NSIS_HOOK_POSTUNINSTALL[\s\S]*\$UpdateMode <> 1[\s\S]*DeleteRegKey HKLM "SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\LocalDumps\\pcr-manager\.exe"[\s\S]*!macroend/,
    );
  });

  it('hooks_aucunTelechargementNiSuppressionDeDonnees', () => {
    expect(HOOKS).not.toMatch(/NSISdl|inetc|https?:\/\//i);
    expect(HOOKS).not.toMatch(/RmDir|Delete\s+"\$LOCALAPPDATA/i);
  });
});

describe('scripts/signature-windows.ps1 (lot W5)', () => {
  it('script_certificatRsa3072Sha256TroisAns', () => {
    expect(SCRIPT).toContain('$TailleCle = 3072');
    expect(SCRIPT).toContain("HashAlgorithm     = 'SHA256'");
    expect(SCRIPT).toContain('$DureeAnnees = 3');
  });

  it('script_usageSignatureDeCodeSeulEtPasUneAutorite', () => {
    expect(SCRIPT).toContain("$OidSignatureCode = '1.3.6.1.5.5.7.3.3'");
    expect(SCRIPT).toContain('"2.5.29.37={text}$OidSignatureCode"');
    expect(SCRIPT).toContain("'2.5.29.19={text}false'");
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

  it('script_echecDuTpmSansRepliSilencieuxVersUneCleExportableOu2048', () => {
    expect(SCRIPT).toContain('le TPM de ce PC refuse de créer une clé RSA $TailleCle non exportable');
    expect(SCRIPT).not.toMatch(/KeyLength\s*=\s*2048/);
  });

  it('script_pfxImporteRetireParSesPropresEmpreintes', () => {
    expect(SCRIPT).toContain('$importes = @(Import-PfxCertificate');
    expect(SCRIPT).toContain('foreach ($c in $importes)');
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
