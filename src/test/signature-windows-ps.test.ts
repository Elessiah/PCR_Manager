// @vitest-environment node
// Lot W-fix (17/12/2026) : `scripts/signature-windows.ps1 -Action Creer` s'arrêtait sur le Dell
// après la création du certificat (« La propriété « Count » est introuvable », StrictMode) :
// `Test-CertificatConforme` rend `@()`, que PowerShell déroule en `$null`. Les fonctions du
// script sont exécutées par Windows PowerShell 5.1 (celui du Dell) sur un certificat créé en
// mémoire (aucun magasin touché) ; ces cas ne tournent que sous Windows (job `rust-windows` de
// la CI). Garde aussi le test de démarrage de l'application (`scripts/test-demarrage-windows.ps1`).
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';

const ROOT = resolve(__dirname, '../..');
const SCRIPT_SIGNATURE = resolve(ROOT, 'scripts/signature-windows.ps1');
const SCRIPT_DEMARRAGE = resolve(ROOT, 'scripts/test-demarrage-windows.ps1');
const lire = (chemin: string) => readFileSync(resolve(ROOT, chemin), 'utf-8');
const SOUS_WINDOWS = process.platform === 'win32';

/**
 * Charge, depuis l'arbre syntaxique du script (sans l'exécuter), les constantes et les deux
 * fonctions du contrôle de certificat, sous StrictMode 3 comme le script ; crée un certificat
 * en mémoire (partie publique seule) puis évalue `$Expression`. Rend `{ ok, valeur }` ou
 * `{ ok: false, erreur }` en JSON.
 */
const HARNAIS = String.raw`
param([string]$Script, [string]$Usage, [string]$Expression)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
$ast = [System.Management.Automation.Language.Parser]::ParseFile($Script, [ref]$null, [ref]$null)
$constantes = 'TailleCleMinimale', 'TailleCleLogicielle', 'FournisseurTpm', 'OidSignatureCode', 'DureeAnnees'
foreach ($a in $ast.EndBlock.Statements) {
    if ($a -is [System.Management.Automation.Language.AssignmentStatementAst] -and $constantes -contains $a.Left.VariablePath.UserPath) {
        . ([scriptblock]::Create($a.Extent.Text))
    }
    if ($a -is [System.Management.Automation.Language.FunctionDefinitionAst] -and @('Test-CertificatConforme', 'Get-FournisseurCle') -contains $a.Name) {
        . ([scriptblock]::Create($a.Extent.Text))
    }
}
$rsa = New-Object System.Security.Cryptography.RSACng 3072
$demande = New-Object System.Security.Cryptography.X509Certificates.CertificateRequest('CN=Test', $rsa,
    [System.Security.Cryptography.HashAlgorithmName]::SHA256, [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
$usages = New-Object System.Security.Cryptography.OidCollection
$usages.Add((New-Object System.Security.Cryptography.Oid($Usage))) | Out-Null
$demande.CertificateExtensions.Add((New-Object System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension($usages, $false)))
$demande.CertificateExtensions.Add((New-Object System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension($false, $false, 0, $true)))
$debut = (Get-Date).AddMinutes(-5)
$avecCle = $demande.CreateSelfSigned($debut, $debut.AddYears(3))
$certificat = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2(,$avecCle.RawData)
try {
    $valeur = Invoke-Expression $Expression
    [pscustomobject]@{ ok = $true; valeur = $valeur } | ConvertTo-Json -Compress
} catch {
    [pscustomobject]@{ ok = $false; erreur = $_.FullyQualifiedErrorId } | ConvertTo-Json -Compress
}
`;

const OID_SIGNATURE_CODE = '1.3.6.1.5.5.7.3.3';
const OID_AUTHENTIFICATION_SERVEUR = '1.3.6.1.5.5.7.3.1';

interface Resultat {
  ok: boolean;
  valeur?: unknown;
  erreur?: string;
}

let dossier = '';
let harnais = '';

function evaluer(usage: string, expression: string): Resultat {
  const sortie = execFileSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', harnais,
      '-Script', SCRIPT_SIGNATURE, '-Usage', usage, '-Expression', expression],
    { encoding: 'utf-8', timeout: 60_000 },
  );
  return JSON.parse(sortie.trim()) as Resultat;
}

describe.skipIf(!SOUS_WINDOWS)('Test-CertificatConforme sous Windows PowerShell (StrictMode)', () => {
  beforeAll(() => {
    dossier = mkdtempSync(join(tmpdir(), 'pcr-signature-'));
    harnais = join(dossier, 'harnais.ps1');
    writeFileSync(harnais, HARNAIS, 'utf-8');
  });
  afterAll(() => {
    rmSync(dossier, { recursive: true, force: true });
  });

  it('testCertificatConforme_certificatConformeSousStrictMode_rendTableauVide', () => {
    const resultat = evaluer(OID_SIGNATURE_CODE, '@(Test-CertificatConforme $certificat).Count');

    expect(resultat).toEqual({ ok: true, valeur: 0 });
  });

  it('testCertificatConforme_formeSansTableau_echoueSousStrictMode', () => {
    const resultat = evaluer(OID_SIGNATURE_CODE, '(Test-CertificatConforme $certificat).Count');

    expect(resultat.ok).toBe(false);
    expect(resultat.erreur).toMatch(/^PropertyNotFoundStrict,/);
  });

  it('testCertificatConforme_unSeulProbleme_compteUn', () => {
    const resultat = evaluer(
      OID_AUTHENTIFICATION_SERVEUR,
      '$p = @(Test-CertificatConforme $certificat); "$($p.Count)|$($p[0])"',
    );

    expect(resultat.ok).toBe(true);
    expect(resultat.valeur).toMatch(/^1\|.*signature de code/);
  });
});

describe('scripts/signature-windows.ps1 : appels de Test-CertificatConforme', () => {
  it('scriptSignature_chaqueAppelEnveloppeDansUnTableau', () => {
    const appels = lire('scripts/signature-windows.ps1')
      .split('\n')
      .filter((l) => l.includes('Test-CertificatConforme') && !l.startsWith('function '));

    expect(appels).toHaveLength(4);
    for (const appel of appels) expect(appel).toContain('= @(Test-CertificatConforme $certificat)');
  });
});

// Correctif du 18/12/2026 : Tauri remet dans target\release un pcr-manager.exe NON signé après
// l'empaquetage ; le script contrôle donc l'exécutable extrait de l'installeur NSIS (décodeur
// LZMA en C# embarqué dans le script). Installeurs factices : src/test/fixtures (générés par
// generer-nsis-signature.py, aucune vraie signature).
const FIXTURES = resolve(__dirname, 'fixtures');
const SHA256_EXECUTABLE_LIVRE = 'A1655F64E89B2BFC1BDD62197CC86619790FC3EED91CD318A361D4EDC18E91E0';

/** Compile `$SourceExtraction` (lu dans l'arbre syntaxique du script) et extrait l'exécutable. */
function extraire(installeur: string, cible: string): Resultat {
  const commande = [
    "$ErrorActionPreference = 'Stop'; Set-StrictMode -Version 3",
    '[Console]::OutputEncoding = [Text.Encoding]::UTF8',
    '$ast = [System.Management.Automation.Language.Parser]::ParseFile($env:SCRIPT_PCR, [ref]$null, [ref]$null)',
    "$a = $ast.EndBlock.Statements | Where-Object { $_ -is [System.Management.Automation.Language.AssignmentStatementAst] -and $_.Left.VariablePath.UserPath -eq 'SourceExtraction' }",
    '. ([scriptblock]::Create($a.Extent.Text))',
    'Add-Type -TypeDefinition $SourceExtraction -Language CSharp',
    'try { $o = [PcrNsis]::ExtraireExecutable($env:INSTALLEUR_PCR, $env:CIBLE_PCR); $h = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($o)) -replace "-", ""; [pscustomobject]@{ ok = $true; valeur = $h } | ConvertTo-Json -Compress }' +
      ' catch { $e = $_.Exception; if ($e.InnerException) { $e = $e.InnerException }; [pscustomobject]@{ ok = $false; erreur = $e.Message } | ConvertTo-Json -Compress }',
  ].join('; ');
  const sortie = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', commande], {
    encoding: 'utf-8', timeout: 60_000,
    env: { ...process.env, SCRIPT_PCR: SCRIPT_SIGNATURE, INSTALLEUR_PCR: installeur, CIBLE_PCR: cible },
  });
  return JSON.parse(sortie.trim()) as Resultat;
}

describe.skipIf(!SOUS_WINDOWS)('PcrNsis.ExtraireExecutable (installeurs NSIS factices)', () => {
  let temp = '';
  beforeAll(() => {
    temp = mkdtempSync(join(tmpdir(), 'pcr-nsis-'));
  });
  afterAll(() => {
    rmSync(temp, { recursive: true, force: true });
  });

  it('extraireExecutable_installeurValide_rendLExecutableSigneSeul', () => {
    const resultat = extraire(join(FIXTURES, 'nsis-valide.bin'), join(FIXTURES, 'nsis-cible.bin'));

    expect(resultat).toEqual({ ok: true, valeur: SHA256_EXECUTABLE_LIVRE });
  });

  it('extraireExecutable_executableEnDouble_echoue', () => {
    const resultat = extraire(join(FIXTURES, 'nsis-double.bin'), join(FIXTURES, 'nsis-cible.bin'));

    expect(resultat.ok).toBe(false);
    expect(resultat.erreur).toMatch(/2 fois/);
  });

  it('extraireExecutable_cibleDUnAutreBuild_echoue', () => {
    const autreBuild = Buffer.from(readFileSync(join(FIXTURES, 'nsis-cible.bin')));
    autreBuild[10_000] ^= 0xff;
    const cible = join(temp, 'autre-build.bin');
    writeFileSync(cible, autreBuild);

    const resultat = extraire(join(FIXTURES, 'nsis-valide.bin'), cible);

    expect(resultat.ok).toBe(false);
    expect(resultat.erreur).toMatch(/0 fois/);
  });

  it('extraireExecutable_installeurTronque_echoue', () => {
    const installeur = join(temp, 'tronque.bin');
    writeFileSync(installeur, readFileSync(join(FIXTURES, 'nsis-valide.bin')).subarray(0, 12_000));

    const resultat = extraire(installeur, join(FIXTURES, 'nsis-cible.bin'));

    expect(resultat.ok).toBe(false);
    expect(resultat.erreur).toMatch(/taille d'archive NSIS invalide|tronqu/);
  });

  it('extraireExecutable_sansEnTeteNsis_echoue', () => {
    const resultat = extraire(join(FIXTURES, 'nsis-cible.bin'), join(FIXTURES, 'nsis-cible.bin'));

    expect(resultat).toEqual({ ok: false, erreur: 'en-tête NSIS introuvable' });
  });
});

describe('scripts/signature-windows.ps1 : contrôle de ce qui est livré', () => {
  const script = lire('scripts/signature-windows.ps1');
  const signer = script.slice(script.indexOf('function Invoke-Signer'), script.indexOf('function Invoke-VerifierInstalleur'));

  it('scriptSignature_signerControleLExecutableExtraitApresLeBuild', () => {
    const build = signer.indexOf('& npx tauri build --bundles nsis --config $config');
    const controle = signer.indexOf("$problemes = @(Test-InstalleurLivre $installeurs[0].FullName (Join-Path $cible 'release\\pcr-manager.exe') $empreinte)");

    expect(build).toBeGreaterThan(-1);
    expect(controle).toBeGreaterThan(build);
    expect(signer).not.toContain('Get-AuthenticodeSignature');
    expect(signer).toContain('$problemes = @("contrôle interrompu : $($_.Exception.Message)")');
    expect(signer).toContain('Remove-Item -LiteralPath $installeurs[0].FullName -Force');
    expect(signer).toContain('Stop-Erreur ("installeur signé $etat ; " + ($problemes -join \' ; \'))');
  });

  it('scriptSignature_tbsVerifieSurLExecutableExtraitSeulement', () => {
    const appels = script.split('\n').filter((l) => l.includes('Test-TbsDiffere') && !l.startsWith('function ') && !l.startsWith('#'));

    expect(appels).toEqual(['        $tbs = Test-TbsDiffere $exe']);
    expect(script).toContain('[IO.File]::WriteAllBytes($exe, $octets)');
  });

  it('scriptSignature_verifierInstalleurDansLeValidateSet', () => {
    expect(script).toContain("[ValidateSet('Creer', 'ExporterPublic', 'ImporterSurDell', 'VerifierWebView2', 'Signer', 'VerifierInstalleur')]");
    expect(script).toContain("'VerifierInstalleur' { Invoke-VerifierInstalleur }");
  });
});

describe('scripts/test-demarrage-windows.ps1 (lot W-fix)', () => {
  it.skipIf(!SOUS_WINDOWS)('scriptDemarrage_refuseHorsRunnerJetable', () => {
    const env = { ...process.env };
    delete env.GITHUB_ACTIONS;
    delete env.RUNNER_ENVIRONMENT;

    const r = spawnSync(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT_DEMARRAGE,
        '-Exe', join(tmpdir(), 'absent-pcr-manager.exe')],
      { encoding: 'utf-8', timeout: 60_000, env },
    );

    expect(r.status).toBe(1);
    // Sortie dans la page de code de la console : seule la partie ASCII est comparée.
    expect(r.stdout).toMatch(/^::error::Refus.*\(jetable\) seulement\./);
  });

  /** Lance le script avec ces variables (les autres variables du runner retirées). */
  function lancerDemarrage(variables: Record<string, string>) {
    const env: NodeJS.ProcessEnv = { ...process.env };
    for (const nom of ['GITHUB_ACTIONS', 'RUNNER_ENVIRONMENT', 'ImageOS', 'IMAGEOS', 'RUNNER_TEMP']) delete env[nom];
    return spawnSync(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT_DEMARRAGE,
        '-Exe', join(tmpdir(), 'absent-pcr-manager.exe')],
      { encoding: 'utf-8', timeout: 60_000, env: { ...env, ...variables } },
    );
  }

  it.skipIf(!SOUS_WINDOWS)('scriptDemarrage_variablesGitHubSansImageOS_refuse', () => {
    const r = lancerDemarrage({
      GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'github-hosted', RUNNER_TEMP: tmpdir(),
    });

    expect(r.status).toBe(1);
    expect(r.stdout).toMatch(/^::error::Refus.*\(jetable\) seulement\./);
  });

  it.skipIf(!SOUS_WINDOWS)('scriptDemarrage_runnerTempInexistant_refuse', () => {
    const r = lancerDemarrage({
      GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'github-hosted', ImageOS: 'win25',
      RUNNER_TEMP: join(tmpdir(), 'pcr-runner-temp-absent'),
    });

    expect(r.status).toBe(1);
    expect(r.stdout).toMatch(/^::error::Refus.*\(jetable\) seulement\./);
  });

  // Gardes du runner passées : le script lit la liste du Gestionnaire d'identifiants (noms
  // seulement) ; seulement sur le runner jetable de la CI, jamais sur un poste de l'utilisateur.
  it.skipIf(!SOUS_WINDOWS || process.env.GITHUB_ACTIONS !== 'true')(
    'scriptDemarrage_gardesEnvPassees_continueJusquauControleSuivant',
    () => {
      const r = lancerDemarrage({
        GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'github-hosted', ImageOS: 'win25',
        RUNNER_TEMP: tmpdir(),
      });

      expect(r.status).toBe(1);
      expect(r.stdout).not.toMatch(/\(jetable\) seulement/);
      expect(r.stdout).toMatch(/^::error::(Ex.cutable introuvable|Refus.*(donn.es|identifiants))/);
    },
  );

  it('scriptDemarrage_gardesIdentifiantsPresentes', () => {
    const texte = lire('scripts/test-demarrage-windows.ps1');

    expect(texte).toContain('$identifiants = & cmdkey.exe /list 2>$null | Out-String');
    expect(texte).toContain('if ($LASTEXITCODE -ne 0) { Stop-Erreur');
    expect(texte).toContain('if (Test-IdentifiantsPcr $identifiants) {');
    expect(texte).toContain("Stop-Erreur 'Refusé : un dossier de données PCR Manager existe déjà.'");
    expect(texte).toContain('"$env:ImageOS" -notlike \'win*\'');
  });

  /** Évalue `Test-IdentifiantsPcr` (extraite de l'arbre syntaxique) sur une sortie de cmdkey. */
  function identifiantsPcr(liste: string): string {
    const commande = [
      "$ErrorActionPreference = 'Stop'; Set-StrictMode -Version 3",
      '$ast = [System.Management.Automation.Language.Parser]::ParseFile($env:SCRIPT_PCR, [ref]$null, [ref]$null)',
      "$f = $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq 'Test-IdentifiantsPcr' }, $false) | Select-Object -First 1",
      '. ([scriptblock]::Create($f.Extent.Text))',
      'Test-IdentifiantsPcr $env:LISTE_PCR',
    ].join('; ');
    return execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', commande], {
      encoding: 'utf-8', timeout: 60_000, env: { ...process.env, SCRIPT_PCR: SCRIPT_DEMARRAGE, LISTE_PCR: liste },
    }).trim();
  }

  it.skipIf(!SOUS_WINDOWS)('testIdentifiantsPcr_elementDeLApplication_present', () => {
    const liste = 'Currently stored credentials:\r\n\r\n    Target: LegacyGeneric:target=secrets_v2.PCRManager\r\n    Type: Generic\r\n';

    expect(identifiantsPcr(liste)).toBe('True');
  });

  it.skipIf(!SOUS_WINDOWS)('testIdentifiantsPcr_elementsDesTestsRustSeulement_absent', () => {
    const liste = '    Cible : LegacyGeneric:target=test-0f3c.PCRManagerTestsW1\r\n    Type : Générique\r\n';

    expect(identifiantsPcr(liste)).toBe('False');
  });

  it.skipIf(!SOUS_WINDOWS)('testIdentifiantsPcr_listeVide_absent', () => {
    expect(identifiantsPcr('Currently stored credentials:\r\n\r\n* NONE *\r\n')).toBe('False');
  });

  it('scriptDemarrage_bomEtGardesPresentes', () => {
    const octets = readFileSync(SCRIPT_DEMARRAGE);
    const texte = lire('scripts/test-demarrage-windows.ps1');

    expect([...octets.subarray(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
    expect(texte).toContain("$env:RUNNER_ENVIRONMENT -ne 'github-hosted'");
    expect(texte).toContain("Join-Path $dossierLocal 'PCRManager'");
    expect(texte).toContain('taskkill.exe /T /F /PID');
  });

  it('ci_lanceLeTestDeDemarrageApresLeBuild', () => {
    const ci = lire('.github/workflows/ci.yml');
    const build = ci.indexOf('npx tauri build --bundles nsis');
    const demarrage = ci.indexOf('./scripts/test-demarrage-windows.ps1 -Exe src-tauri\\target\\release\\pcr-manager.exe');

    expect(build).toBeGreaterThan(-1);
    expect(demarrage).toBeGreaterThan(build);
    expect(ci).toContain('npx vitest run src/test/signature-windows-ps.test.ts');
  });

  it('ci_verifieWebView2ApresLeBuild', () => {
    const ci = lire('.github/workflows/ci.yml');
    const build = ci.indexOf('npx tauri build --bundles nsis');
    const webview2 = ci.indexOf('./scripts/signature-windows.ps1 -Action VerifierWebView2');

    expect(build).toBeGreaterThan(-1);
    expect(webview2).toBeGreaterThan(build);
  });

  it('ci_empreinteSha256AvantLArtefact', () => {
    const ci = lire('.github/workflows/ci.yml');
    const empreinte = ci.indexOf('Get-FileHash -Algorithm SHA256 -LiteralPath $installeurs[0].FullName');
    const resume = ci.indexOf('$env:GITHUB_STEP_SUMMARY', empreinte);
    const artefact = ci.indexOf('name: pcr-manager-windows-nsis');

    expect(empreinte).toBeGreaterThan(ci.indexOf('npx tauri build --bundles nsis'));
    expect(resume).toBeGreaterThan(empreinte);
    expect(artefact).toBeGreaterThan(resume);
  });
});

describe('Signature au build sur le PC de signature : documentation (18/12/2026)', () => {
  const section = (() => {
    const doc = lire('docs/build-deploy.md');
    const debut = doc.indexOf('### Signature de l\'application');
    return doc.slice(debut, doc.indexOf('**Contrôle intelligent des applications', debut));
  })();

  it('buildDeploy_signature_plusAucuneSignatureSurLeDell', () => {
    expect(section).toContain('**Depuis le 17/12/2026 (décision utilisateur), la signature se fait au build, sur le PC\nde signature**');
    expect(section).not.toMatch(/Set-AuthenticodeSignature -FilePath/);
    expect(section).not.toContain("Join-Path $env:LOCALAPPDATA 'Temp\\pcr-manager.exe'");
  });

  it('buildDeploy_signature_controleDeLExecutableExtraitDeLInstalleur', () => {
    expect(section).toContain('le `pcr-manager.exe` **extrait de cet installeur**');
    expect(section).toContain('`... -Action VerifierInstalleur -Installeur <setup.exe>`');
  });

  it('buildDeploy_dell_empreinteEtValidAvantPuisApresInstallation', () => {
    const empreinte = section.indexOf('(Get-FileHash .\\PCR.Manager_X.Y.Z_x64-setup.exe -Algorithm SHA256).Hash');
    const installeur = section.indexOf('Get-AuthenticodeSignature .\\PCR.Manager_X.Y.Z_x64-setup.exe');
    const installe = section.indexOf('Get-AuthenticodeSignature "C:\\Program Files\\PCR Manager\\pcr-manager.exe"');

    expect(empreinte).toBeGreaterThan(-1);
    expect(installeur).toBeGreaterThan(empreinte);
    expect(installe).toBeGreaterThan(installeur);
    expect(section).toContain('par **un autre canal**');
  });

  it('buildDeploy_ancienCertificatDuDell_retireDesTroisMagasins', () => {
    expect(section).toContain('Remove-Item Cert:\\LocalMachine\\Root\\<ancienne empreinte>\n');
    expect(section).toContain('Remove-Item Cert:\\LocalMachine\\TrustedPublisher\\<ancienne empreinte>\n');
    expect(section).toContain('Remove-Item Cert:\\CurrentUser\\My\\<ancienne empreinte> -DeleteKey');
  });

  it('security_limitesDeLaSignatureAuBuild', () => {
    const securite = lire('docs/security.md');

    expect(securite).toContain('**Signature au build sur le PC de signature**');
    expect(securite).toContain('de signature est **non exportable** dans le TPM du PC de signature');
    expect(securite).not.toContain('**Signature sur le Dell**');
  });
});
