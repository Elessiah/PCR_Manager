# ============================================================
# signature-windows.ps1 -- Certificat auto-signé et signature locale de l'installeur
# PCR Manager (lot W5, décision utilisateur du 15/12/2026). Procédure : docs/build-deploy.md,
# section « Signature de l'application ».
# ============================================================
# Toujours essayer d'abord avec -WhatIf : rien n'est créé, importé ni signé, chaque étape est
# seulement décrite.
#
#   powershell -ExecutionPolicy Bypass -File scripts\signature-windows.ps1 -Action Creer -WhatIf
#
# Actions :
#   Creer           certificat RSA 2048 / SHA-256, usage « signature de code » seul, 3 ans,
#                   clé NON exportable dans le TPM de ce PC (Microsoft Platform Crypto
#                   Provider ; RSA 2048 car la plupart des TPM 2.0 ne gèrent pas RSA 3072,
#                   décision utilisateur du 16/12/2026). -SansTpm : seulement si ce PC n'a pas
#                   de TPM ; clé logicielle RSA 3072 exportée dans un .pfx chiffré (AES-256)
#                   gardé hors ligne (-Pfx), puis retirée du magasin.
#   ExporterPublic  partie publique (.cer) dans -Sortie (aucune clé privée).
#   ImporterSurDell sur le Dell, en administrateur : .cer (-Cer) importé dans « Autorités de
#                   certification racines de confiance » et « Éditeurs approuvés » de
#                   l'ordinateur.
#   VerifierWebView2 vérifie la signature Authenticode (Microsoft) de l'installeur WebView2
#                   gardé en cache par Tauri ; échoue si absent ou non valide.
#   Signer          VerifierWebView2, puis build NSIS signé (empreinte lue dans la variable
#                   d'environnement locale PCR_SIGNATURE_EMPREINTE), puis contrôle des
#                   signatures. Aucun horodatage en ligne (aucun appel réseau à la signature).
#
# Le certificat, sa clé et le mot de passe d'un .pfx ne sont JAMAIS dans le dépôt.
# ============================================================

[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Creer', 'ExporterPublic', 'ImporterSurDell', 'VerifierWebView2', 'Signer')]
    [string]$Action,
    # Creer -SansTpm : chemin du .pfx chiffré à écrire (clé USB gardée hors ligne).
    # Signer : .pfx à importer le temps de la signature (cas sans TPM).
    [string]$Pfx,
    [switch]$SansTpm,
    # ExporterPublic : dossier où écrire PCR-Manager-signature.cer.
    [string]$Sortie,
    # ImporterSurDell : fichier .cer à importer.
    [string]$Cer
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

# -- Paramètres du certificat (décision utilisateur, ne pas changer sans décision) ----------
$Sujet = 'CN=PCR Manager - signature de code'
# Clé dans le TPM : RSA 2048 (décision utilisateur du 16/12/2026 : la plupart des TPM 2.0,
# firmware Intel PTT / AMD fTPM compris, refusent RSA 3072). Clé logicielle (-SansTpm, aucune
# limite matérielle) : RSA 3072. Minimum accepté au contrôle d'un certificat : 2048.
$TailleCleTpm = 2048
$TailleCleLogicielle = 3072
$TailleCleMinimale = 2048
$DureeAnnees = 3
$OidSignatureCode = '1.3.6.1.5.5.7.3.3'
$FournisseurTpm = 'Microsoft Platform Crypto Provider'
$FournisseurLogiciel = 'Microsoft Software Key Storage Provider'
$VariableEmpreinte = 'PCR_SIGNATURE_EMPREINTE'
$Racine = Split-Path -Parent $PSScriptRoot
# Éditeur attendu de l'installeur WebView2 (signature Authenticode de Microsoft).
$EditeurWebView2 = 'CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US'

function Stop-Erreur([string]$message) {
    Write-Host "ERREUR : $message" -ForegroundColor Red
    exit 1
}

# Chemin complet (relatif au dossier courant de PowerShell), sans exiger qu'il existe.
function Get-CheminComplet([string]$chemin) {
    return $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($chemin)
}

# Dossier des builds de cargo : CARGO_TARGET_DIR s'il est posé, sinon src-tauri\target.
function Get-DossierCible {
    if ($env:CARGO_TARGET_DIR) { return (Get-CheminComplet $env:CARGO_TARGET_DIR) }
    return (Join-Path $Racine 'src-tauri\target')
}

function Get-EmpreinteLocale {
    $empreinte = [Environment]::GetEnvironmentVariable($VariableEmpreinte)
    if (-not $empreinte) {
        Stop-Erreur "variable d'environnement $VariableEmpreinte absente (empreinte SHA-1 du certificat, voir docs/build-deploy.md)."
    }
    $empreinte = ($empreinte -replace '\s', '').ToUpperInvariant()
    if ($empreinte -notmatch '^[0-9A-F]{40}$') {
        Stop-Erreur "$VariableEmpreinte n'est pas une empreinte SHA-1 (40 caractères hexadécimaux)."
    }
    return $empreinte
}

# Contrôle d'un certificat : RSA >= 2048 si la clé privée est dans le TPM ou absente (.cer),
# RSA >= 3072 si la clé privée est logicielle (ou de fournisseur illisible : échec fermé), SHA-256, usage étendu « signature de code » seul,
# en cours de validité, au plus 3 ans (+ 1 jour de marge).
function Test-CertificatConforme([System.Security.Cryptography.X509Certificates.X509Certificate2]$certificat) {
    $problemes = @()
    $rsa = [System.Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($certificat)
    $minimum = $TailleCleMinimale
    if ($certificat.HasPrivateKey -and (Get-FournisseurCle $certificat) -ne $FournisseurTpm) { $minimum = $TailleCleLogicielle }
    if (-not $rsa -or $rsa.KeySize -lt $minimum) { $problemes += "clé RSA de $minimum bits au moins attendue" }
    if ($certificat.SignatureAlgorithm.Value -ne '1.2.840.113549.1.1.11') { $problemes += 'signature SHA-256 avec RSA attendue' }
    $eku = $certificat.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.37' }
    $usages = @()
    if ($eku) { $usages = @($eku.EnhancedKeyUsages | ForEach-Object { $_.Value }) }
    if ($usages.Count -ne 1 -or $usages[0] -ne $OidSignatureCode) { $problemes += 'usage étendu « signature de code » seul attendu' }
    # Contraintes de base présentes et « pas une autorité de certification » : le certificat va
    # dans les racines de confiance du Dell, il ne doit jamais pouvoir en émettre d'autres.
    $contraintes = @($certificat.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.19' })
    if ($contraintes.Count -ne 1 -or $contraintes[0].CertificateAuthority) { $problemes += 'contrainte de base « pas une autorité de certification » attendue' }
    $maintenant = Get-Date
    if ($certificat.NotBefore -gt $maintenant -or $certificat.NotAfter -lt $maintenant) { $problemes += 'certificat hors de sa période de validité' }
    if ($certificat.NotAfter -gt $certificat.NotBefore.AddYears($DureeAnnees).AddDays(1)) { $problemes += "durée de plus de $DureeAnnees ans" }
    return $problemes
}

# Fournisseur (KSP) de la clé privée d'un certificat du magasin ; $null s'il est illisible.
function Get-FournisseurCle([System.Security.Cryptography.X509Certificates.X509Certificate2]$certificat) {
    try {
        $cle = [System.Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($certificat)
        if ($cle -is [System.Security.Cryptography.RSACng]) { return $cle.Key.Provider.Provider }
    } catch { }
    return $null
}

# Vrai si l'erreur (ou une erreur interne) est NTE_NOT_SUPPORTED (0x80090029).
function Test-ErreurNonPriseEnCharge([Exception]$erreur) {
    for ($e = $erreur; $e; $e = $e.InnerException) {
        if ($e.HResult -eq 0x80090029) { return $true }
    }
    return $false
}

# Mot de passe du .pfx : tapé deux fois, identique, au moins 16 caractères. Comparaison sur
# des copies en mémoire non gérée effacées aussitôt (aucune chaîne .NET en clair).
function Read-MotDePassePfx {
    Write-Host 'Mot de passe du .pfx (16 caractères au moins, noté hors ligne, jamais dans le dépôt) :'
    $premier = Read-Host -AsSecureString
    Write-Host 'Confirmer le mot de passe :'
    $second = Read-Host -AsSecureString
    if ($premier.Length -lt 16) { Stop-Erreur 'mot de passe trop court (16 caractères au moins) : rien n''est exporté.' }
    if ($premier.Length -ne $second.Length) { Stop-Erreur 'les deux mots de passe diffèrent : rien n''est exporté.' }
    $a = [Runtime.InteropServices.Marshal]::SecureStringToGlobalAllocUnicode($premier)
    $b = [Runtime.InteropServices.Marshal]::SecureStringToGlobalAllocUnicode($second)
    $identiques = $true
    try {
        for ($i = 0; $i -lt $premier.Length; $i++) {
            if ([Runtime.InteropServices.Marshal]::ReadInt16($a, 2 * $i) -ne [Runtime.InteropServices.Marshal]::ReadInt16($b, 2 * $i)) { $identiques = $false }
        }
    } finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeGlobalAllocUnicode($a)
        [Runtime.InteropServices.Marshal]::ZeroFreeGlobalAllocUnicode($b)
    }
    if (-not $identiques) { Stop-Erreur 'les deux mots de passe diffèrent : rien n''est exporté.' }
    return $premier
}

# Retire chaque certificat (et sa clé) de Cert:\CurrentUser\My, en continuant après un échec ;
# rend les empreintes encore présentes après coup (relues, jamais supposées retirées).
function Remove-CertificatsDuMagasin([string[]]$empreintes) {
    $restants = @()
    foreach ($e in $empreintes) {
        $chemin = "Cert:\CurrentUser\My\$e"
        try {
            if (Test-Path $chemin) { Remove-Item -Path $chemin -DeleteKey -ErrorAction Stop }
        } catch {
            Write-Host "Retrait de $e en échec : $($_.Exception.Message)" -ForegroundColor Red
        }
        if (Test-Path $chemin) { $restants += $e }
    }
    return $restants
}

function Invoke-Creer {
    $existants = @(Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -eq $Sujet -and $_.NotAfter -gt (Get-Date) })
    if ($existants.Count -gt 0) {
        Write-Host "Un certificat « $Sujet » valide existe déjà (empreinte $($existants[0].Thumbprint)) : rien n'est créé." -ForegroundColor Yellow
        Write-Host "Pour le renouveler (avant expiration), voir docs/build-deploy.md." -ForegroundColor Yellow
        return
    }
    if ($SansTpm -and -not $Pfx) { Stop-Erreur '-SansTpm exige -Pfx (chemin du .pfx chiffré, sur une clé USB gardée hors ligne).' }
    if ($SansTpm) {
        $Pfx = Get-CheminComplet $Pfx
        $racineComplete = [IO.Path]::GetFullPath($Racine).TrimEnd('\') + '\'
        if ($Pfx.StartsWith($racineComplete, [StringComparison]::OrdinalIgnoreCase)) { Stop-Erreur 'le .pfx ne doit jamais être écrit dans le dépôt.' }
    }
    $fournisseur = if ($SansTpm) { $FournisseurLogiciel } else { $FournisseurTpm }
    $exportable = if ($SansTpm) { 'Exportable' } else { 'NonExportable' }
    $tailleCle = if ($SansTpm) { $TailleCleLogicielle } else { $TailleCleTpm }
    $parametres = @{
        Subject           = $Sujet
        KeyAlgorithm      = 'RSA'
        KeyLength         = $tailleCle
        HashAlgorithm     = 'SHA256'
        KeyUsage          = 'DigitalSignature'
        KeyExportPolicy   = $exportable
        Provider          = $fournisseur
        CertStoreLocation = 'Cert:\CurrentUser\My'
        NotAfter          = (Get-Date).AddYears($DureeAnnees)
        # Usage étendu « signature de code » SEUL (pas de -Type CodeSigningCert, qui en ajouterait
        # un second) ; pas une autorité de certification.
        TextExtension     = @("2.5.29.37={text}$OidSignatureCode", '2.5.29.19={critical}{text}ca=false')
    }
    if (-not $PSCmdlet.ShouldProcess("Cert:\CurrentUser\My ($fournisseur, clé $exportable)", "Créer le certificat $Sujet RSA $tailleCle SHA-256, $DureeAnnees ans")) { return }
    try {
        $certificat = New-SelfSignedCertificate @parametres
    } catch {
        # Un TPM qui refuse même RSA 2048 (NTE_NOT_SUPPORTED, 0x80090029 : TPM 1.2, puce
        # désactivée) : message clair, rien de créé, jamais de repli silencieux vers une clé
        # logicielle. Toute autre erreur (paramètre, extension, fournisseur) est rendue telle
        # quelle, sans conseil sur le TPM.
        if ($SansTpm -or -not (Test-ErreurNonPriseEnCharge $_.Exception)) { throw }
        Stop-Erreur ("le TPM de ce PC refuse de créer une clé RSA $tailleCle non exportable ($($_.Exception.Message)). " +
            "Option (décision de l'utilisateur) : -SansTpm (clé logicielle RSA $TailleCleLogicielle exportée dans un .pfx " +
            "chiffré gardé hors ligne). Une clé matérielle (carte à puce, jeton PIV) n'est pas gérée par ce script. Voir docs/build-deploy.md.")
    }
    $problemes = @(Test-CertificatConforme $certificat)
    if ($problemes.Count -gt 0) {
        Remove-Item -Path "Cert:\CurrentUser\My\$($certificat.Thumbprint)" -DeleteKey
        Stop-Erreur ("certificat créé non conforme, supprimé : " + ($problemes -join ' ; '))
    }
    if ($SansTpm) {
        # La clé logicielle exportable est retirée de ce PC dans tous les cas (mot de passe
        # refusé, export en échec, clé USB retirée…).
        $exporte = $false
        try {
            $motDePasse = Read-MotDePassePfx
            Export-PfxCertificate -Cert "Cert:\CurrentUser\My\$($certificat.Thumbprint)" -FilePath $Pfx -Password $motDePasse -CryptoAlgorithmOption AES256_SHA256 | Out-Null
            $exporte = $true
        } finally {
            # Retrait vérifié : jamais « retirée » annoncé si la clé exportable est encore là.
            $restants = @(Remove-CertificatsDuMagasin @($certificat.Thumbprint))
            if ($restants.Count -gt 0) {
                Stop-Erreur ("la clé EXPORTABLE du certificat $($certificat.Thumbprint) est encore dans Cert:\CurrentUser\My : " +
                    "la supprimer à la main (certmgr.msc, Personnel > Certificats, ou Remove-Item -DeleteKey) avant toute autre chose.")
            }
            if (-not $exporte) { Write-Host 'Export non fait : la clé a été retirée de ce PC (vérifié), relancer Creer.' -ForegroundColor Yellow }
        }
        Write-Host "Clé exportée dans le .pfx chiffré puis retirée de ce PC (vérifié)." -ForegroundColor Green
    }
    Write-Host "Certificat créé. Empreinte : $($certificat.Thumbprint)" -ForegroundColor Green
    Write-Host "Définir la variable d'environnement locale (utilisateur) :"
    Write-Host "  [Environment]::SetEnvironmentVariable('$VariableEmpreinte', '$($certificat.Thumbprint)', 'User')"
    Write-Host "Expire le $($certificat.NotAfter.ToString('dd/MM/yyyy')) : renouveler et re-signer avant (docs/build-deploy.md)."
}

function Invoke-ExporterPublic {
    if (-not $Sortie) { Stop-Erreur '-Sortie (dossier de destination du .cer) requis.' }
    $empreinte = Get-EmpreinteLocale
    $chemin = "Cert:\CurrentUser\My\$empreinte"
    if (-not (Test-Path $chemin)) { Stop-Erreur "certificat $empreinte absent du magasin de l'utilisateur." }
    $certificat = Get-Item $chemin
    $problemes = @(Test-CertificatConforme $certificat)
    if ($problemes.Count -gt 0) { Stop-Erreur ("certificat non conforme : " + ($problemes -join ' ; ')) }
    $fichier = Join-Path $Sortie 'PCR-Manager-signature.cer'
    if ($PSCmdlet.ShouldProcess($fichier, 'Exporter la partie publique (sans clé privée)')) {
        Export-Certificate -Cert $chemin -FilePath $fichier -Type CERT | Out-Null
        Write-Host "Partie publique écrite : $fichier" -ForegroundColor Green
    }
}

function Invoke-ImporterSurDell {
    if (-not $Cer) { Stop-Erreur '-Cer (fichier .cer de la partie publique) requis.' }
    $identite = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    if (-not $WhatIfPreference -and -not $identite.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        Stop-Erreur "à lancer dans un PowerShell « Exécuter en tant qu'administrateur »."
    }
    $certificat = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 -ArgumentList (Resolve-Path $Cer).Path
    if ($certificat.HasPrivateKey) { Stop-Erreur 'ce fichier contient une clé privée : seule la partie publique (.cer) doit aller sur le Dell.' }
    if ($certificat.Subject -ne $Sujet) { Stop-Erreur "sujet inattendu : $($certificat.Subject)." }
    $problemes = @(Test-CertificatConforme $certificat)
    if ($problemes.Count -gt 0) { Stop-Erreur ("certificat non conforme : " + ($problemes -join ' ; ')) }
    Write-Host "Empreinte du certificat à importer : $($certificat.Thumbprint) (la comparer à celle notée sur le PC de signature)."
    # Un .cer ne dit pas où vit la clé privée : la règle « RSA 3072 pour une clé logicielle »
    # n'est vérifiable que sur le PC de signature (Creer, ExporterPublic, Signer). Ici, seuls
    # RSA 2048 au moins et l'empreinte comptent : n'importer que le .cer produit par ce script.
    Write-Host "Rappel : ce .cer ne permet pas de savoir où est la clé privée ; n'importer que celui exporté par ce script (ExporterPublic)." -ForegroundColor Yellow
    foreach ($magasin in 'Cert:\LocalMachine\Root', 'Cert:\LocalMachine\TrustedPublisher') {
        if ($PSCmdlet.ShouldProcess($magasin, "Importer $($certificat.Thumbprint)")) {
            Import-Certificate -FilePath (Resolve-Path $Cer).Path -CertStoreLocation $magasin | Out-Null
            Write-Host "Importé dans $magasin" -ForegroundColor Green
        }
    }
}

# tbs.dll doit être chargée en différé dans l'exécutable publié (lot W5, build.rs) : sinon
# elle serait résolue avant main, avant SetDefaultDllDirectories. Même contrôle que la CI
# (dumpbin /IMPORTS), sur l'exécutable qui sera signé. Rend le problème, ou $null si conforme ;
# échec fermé (vswhere, dumpbin ou sortie absents).
function Test-TbsDiffere([string]$exe) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) { return 'vswhere introuvable (Visual Studio Build Tools requis)' }
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) { return 'outils MSVC introuvables' }
    $dumpbin = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $dumpbin) { return 'dumpbin introuvable' }
    $imports = & $dumpbin.FullName /IMPORTS $exe | Out-String
    if ($LASTEXITCODE -ne 0 -or -not $imports) { return "dumpbin en échec (code $LASTEXITCODE)" }
    $differe = $imports.IndexOf('delay load imports')
    if ($differe -lt 0 -or $imports.IndexOf('tbs.dll', $differe) -lt 0) { return 'tbs.dll absente des imports différés' }
    if ($imports.Substring(0, $differe) -match '(?im)^\s+tbs\.dll\s*$') { return 'tbs.dll importée normalement' }
    return $null
}

# Installeur WebView2 hors ligne en cache (Tauri, %LOCALAPPDATA%\tauri) : chaque copie doit
# porter une signature Authenticode valide de Microsoft. Rend la liste des problèmes (vide :
# tout est valide) et l'empreinte SHA-256 de chaque copie.
function Test-WebView2EnCache {
    $cache = Join-Path $env:LOCALAPPDATA 'tauri'
    $fichiers = @()
    if (Test-Path $cache) {
        $fichiers = @(Get-ChildItem -Path $cache -Recurse -File -Filter 'MicrosoftEdgeWebView2RuntimeInstaller*.exe' -ErrorAction SilentlyContinue)
    }
    $problemes = @()
    $empreintes = @()
    if ($fichiers.Count -eq 0) {
        $problemes += "aucun installeur WebView2 en cache sous $cache. Lancer d'abord un build NON signé (npx tauri build --bundles nsis), qui le télécharge, puis relancer."
    }
    foreach ($f in $fichiers) {
        $signature = Get-AuthenticodeSignature -FilePath $f.FullName
        if ($signature.Status -ne 'Valid') { $problemes += "signature de $($f.Name) non valide ($($signature.Status)) : supprimer le dossier $cache puis relancer un build non signé." }
        elseif ($signature.SignerCertificate.Subject -ne $EditeurWebView2) { $problemes += "$($f.Name) n'est pas signé par Microsoft ($($signature.SignerCertificate.Subject))." }
        else { Write-Host "WebView2 en cache : $($f.Name) signé par Microsoft, signature valide." -ForegroundColor Green }
        $empreintes += "$($f.FullName)|$((Get-FileHash -Algorithm SHA256 -LiteralPath $f.FullName).Hash)"
    }
    return [pscustomobject]@{ Problemes = $problemes; Empreintes = (($empreintes | Sort-Object) -join ';') }
}

# Échec (fermé) si une copie en cache n'est pas valide ; rend l'état du cache.
function Invoke-VerifierWebView2 {
    $etat = Test-WebView2EnCache
    if ($etat.Problemes.Count -gt 0) { Stop-Erreur ($etat.Problemes -join ' ; ') }
    return $etat
}

function Invoke-Signer {
    $empreinte = Get-EmpreinteLocale
    $cacheAvant = Invoke-VerifierWebView2
    $importes = @()
    $chemin = "Cert:\CurrentUser\My\$empreinte"
    if ($Pfx) {
        if (-not $PSCmdlet.ShouldProcess($chemin, "Importer le .pfx le temps de la signature (clé non exportable)")) { return }
        Write-Host 'Mot de passe du .pfx :'
        $motDePasse = Read-Host -AsSecureString
        # Tout ce que le .pfx importe est retiré à la fin, quelle que soit son empreinte.
        $importes = @(Import-PfxCertificate -FilePath (Get-CheminComplet $Pfx) -CertStoreLocation Cert:\CurrentUser\My -Password $motDePasse)
    }
    try {
        if ($importes.Count -gt 0 -and -not ($importes | Where-Object { $_.Thumbprint -eq $empreinte })) {
            Stop-Erreur "le .pfx ne contient pas le certificat $empreinte ($VariableEmpreinte)."
        }
        if (-not (Test-Path $chemin)) { Stop-Erreur "certificat $empreinte absent du magasin de l'utilisateur." }
        $certificat = Get-Item $chemin
        if (-not $certificat.HasPrivateKey) { Stop-Erreur "clé privée du certificat $empreinte absente." }
        $problemes = @(Test-CertificatConforme $certificat)
        if ($problemes.Count -gt 0) { Stop-Erreur ("certificat non conforme : " + ($problemes -join ' ; ')) }

        # Empreinte passée par un fichier de configuration local hors du dépôt suivi
        # (src-tauri/target, ignoré par git), supprimé après le build. Sans horodatage.
        $cible = Get-DossierCible
        $config = Join-Path $Racine 'src-tauri\target\signature.conf.json'
        $json = '{"bundle":{"windows":{"certificateThumbprint":"' + $empreinte + '","digestAlgorithm":"sha256"}}}'
        if (-not $PSCmdlet.ShouldProcess('installeur NSIS', "Build signé avec le certificat $empreinte")) { return }
        New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
        [IO.File]::WriteAllText($config, $json)
        try {
            if (-not $env:PERL) { $env:PERL = 'C:\Strawberry\perl\bin\perl.exe' }
            Push-Location $Racine
            try {
                & npx tauri build --bundles nsis --config $config
                if ($LASTEXITCODE -ne 0) { Stop-Erreur "build signé en échec (code $LASTEXITCODE)." }
            } finally { Pop-Location }
        } finally {
            Remove-Item $config -ErrorAction SilentlyContinue
        }

        # WebView2 de nouveau vérifié APRÈS le build : si Tauri a téléchargé une autre copie
        # pendant le build (chemin attendu absent du cache), c'est elle qui est embarquée.
        # Copie non valide : installeur produit supprimé, échec. Cache modifié : signalé.
        $version = (Get-Content -Raw -Encoding UTF8 (Join-Path $Racine 'src-tauri\tauri.conf.json') | ConvertFrom-Json).version
        $cacheApres = Test-WebView2EnCache
        if ($cacheApres.Problemes.Count -gt 0) {
            Get-ChildItem (Join-Path $cible 'release\bundle\nsis') -Filter "*_$($version)_*-setup.exe" -ErrorAction SilentlyContinue | Remove-Item -Force
            Stop-Erreur ("installeur WebView2 non valide après le build, installeur signé supprimé : " + ($cacheApres.Problemes -join ' ; '))
        }
        if ($cacheApres.Empreintes -ne $cacheAvant.Empreintes) {
            Write-Host 'Cache WebView2 modifié pendant le build (copie téléchargée) : nouvelle copie vérifiée, signée par Microsoft.' -ForegroundColor Yellow
        }

        # tbs.dll en chargement différé dans l'exécutable signé (comme dans la CI) ; sinon
        # installeur produit supprimé, échec.
        $probleme = Test-TbsDiffere (Join-Path $cible 'release\pcr-manager.exe')
        if ($probleme) {
            Get-ChildItem (Join-Path $cible 'release\bundle\nsis') -Filter "*_$($version)_*-setup.exe" -ErrorAction SilentlyContinue | Remove-Item -Force
            Stop-Erreur "chargement différé de tbs.dll non vérifié, installeur signé supprimé : $probleme."
        }
        Write-Host 'tbs.dll : chargement différé (vérifié).' -ForegroundColor Green

        # Contrôle : installeur de CETTE version et exécutable signés par CE certificat. Sur ce
        # PC la racine n'est pas forcément approuvée (UnknownError) ; « Valid » est exigé sur
        # le Dell.
        $installeurs = @(Get-ChildItem (Join-Path $cible 'release\bundle\nsis') -Filter "*_$($version)_*-setup.exe" -ErrorAction SilentlyContinue)
        if ($installeurs.Count -ne 1) { Stop-Erreur "installeur de la version $version introuvable (ou en plusieurs exemplaires) sous $cible." }
        $exe = Join-Path $cible 'release\pcr-manager.exe'
        if (-not (Test-Path $exe)) { Stop-Erreur "pcr-manager.exe introuvable sous $cible." }
        foreach ($f in @($installeurs[0].FullName, $exe)) {
            $signature = Get-AuthenticodeSignature -FilePath $f
            if (-not $signature.SignerCertificate -or $signature.SignerCertificate.Thumbprint -ne $empreinte) {
                Stop-Erreur "$(Split-Path -Leaf $f) n'est pas signé par le certificat $empreinte."
            }
            if ($signature.Status -notin 'Valid', 'UnknownError') { Stop-Erreur "signature de $(Split-Path -Leaf $f) : $($signature.Status)." }
            Write-Host "$(Split-Path -Leaf $f) : signé ($($signature.Status) sur ce PC ; Valid attendu sur le Dell)." -ForegroundColor Green
        }
    } finally {
        # Chaque certificat importé est retiré, même si le retrait d'un autre échoue ; ceux qui
        # restent sont nommés.
        if ($importes.Count -gt 0) {
            $restants = @(Remove-CertificatsDuMagasin @($importes | ForEach-Object { $_.Thumbprint }))
            if ($restants.Count -gt 0) {
                Stop-Erreur ("certificat(s) du .pfx encore dans Cert:\CurrentUser\My, à supprimer à la main : " + ($restants -join ', '))
            }
            Write-Host 'Certificat(s) du .pfx retiré(s) de ce PC (vérifié).' -ForegroundColor Green
        }
    }
}

switch ($Action) {
    'Creer' { Invoke-Creer }
    'ExporterPublic' { Invoke-ExporterPublic }
    'ImporterSurDell' { Invoke-ImporterSurDell }
    'VerifierWebView2' { Invoke-VerifierWebView2 | Out-Null }
    'Signer' { Invoke-Signer }
}
