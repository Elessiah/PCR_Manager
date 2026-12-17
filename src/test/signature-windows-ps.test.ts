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

describe('Signature sur le Dell : documentation (lot W-fix)', () => {
  const section = (() => {
    const doc = lire('docs/build-deploy.md');
    const debut = doc.indexOf('**Signature sur le Dell**');
    return doc.slice(debut, doc.indexOf('**Renouvellement**', debut));
  })();

  it('buildDeploy_signatureDell_artefactDuTagSeulement', () => {
    expect(section).toContain("**Seul installeur admis : l'artefact `pcr-manager-windows-nsis` d'un run vert de la CI lancé sur\nle tag de la version**");
    expect(section).toContain('gh workflow run ci.yml --ref vX.Y.Z');
    expect(section).toContain('Jamais un build du PC de développement');
  });

  it('buildDeploy_signatureDell_empreinteCompareeAvantLaSignature', () => {
    const comparaison = section.indexOf('(Get-FileHash .\\PCR.Manager_X.Y.Z_x64-setup.exe).Hash');
    const signature = section.indexOf('Set-AuthenticodeSignature -FilePath .\\PCR.Manager_X.Y.Z_x64-setup.exe');

    expect(comparaison).toBeGreaterThan(-1);
    expect(signature).toBeGreaterThan(comparaison);
  });

  it('buildDeploy_signatureDell_variableEmpreinteEtNouveauPowerShell', () => {
    const variable = section.indexOf("[Environment]::SetEnvironmentVariable('PCR_SIGNATURE_EMPREINTE', '<empreinte>', 'User')");
    const exporter = section.indexOf('-Action ExporterPublic');

    expect(variable).toBeGreaterThan(-1);
    expect(section).toContain('**Ouvrir un nouveau PowerShell normal**');
    expect(exporter).toBeGreaterThan(variable);
  });

  it('buildDeploy_signatureDell_copieDeLExecutableHorsDocuments', () => {
    expect(section).toContain("$copie = Join-Path $env:LOCALAPPDATA 'Temp\\pcr-manager.exe'");
    expect(section).not.toContain('Documents\\pcr-manager.exe');
  });

  it('security_limiteControlesFaitsParLaCI', () => {
    const securite = lire('docs/security.md');

    expect(securite).toContain('(4) Les contrôles que `-Action Signer` fait avant de\n  signer');
    expect(securite).toContain("un build du PC\n  de développement n'est pas admis.");
  });
});
