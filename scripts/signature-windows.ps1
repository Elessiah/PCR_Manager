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
#   Creer           certificat RSA 3072 / SHA-256, usage « signature de code » seul, 3 ans,
#                   clé NON exportable dans le TPM de ce PC (Microsoft Platform Crypto
#                   Provider). -SansTpm : seulement si ce PC n'a pas de TPM ; la clé est alors
#                   exportée dans un .pfx chiffré (AES-256) gardé hors ligne (-Pfx), puis
#                   retirée du magasin.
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
$TailleCle = 3072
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

# Contrôle d'un certificat : RSA >= 3072, SHA-256, usage étendu « signature de code » seul,
# en cours de validité, au plus 3 ans (+ 1 jour de marge).
function Test-CertificatConforme([System.Security.Cryptography.X509Certificates.X509Certificate2]$certificat) {
    $problemes = @()
    $rsa = [System.Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($certificat)
    if (-not $rsa -or $rsa.KeySize -lt $TailleCle) { $problemes += "clé RSA de $TailleCle bits attendue" }
    if ($certificat.SignatureAlgorithm.Value -ne '1.2.840.113549.1.1.11') { $problemes += 'signature SHA-256 avec RSA attendue' }
    $eku = $certificat.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.37' }
    $usages = @()
    if ($eku) { $usages = @($eku.EnhancedKeyUsages | ForEach-Object { $_.Value }) }
    if ($usages.Count -ne 1 -or $usages[0] -ne $OidSignatureCode) { $problemes += 'usage étendu « signature de code » seul attendu' }
    $maintenant = Get-Date
    if ($certificat.NotBefore -gt $maintenant -or $certificat.NotAfter -lt $maintenant) { $problemes += 'certificat hors de sa période de validité' }
    if ($certificat.NotAfter -gt $certificat.NotBefore.AddYears($DureeAnnees).AddDays(1)) { $problemes += "durée de plus de $DureeAnnees ans" }
    return $problemes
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
    $parametres = @{
        Subject           = $Sujet
        KeyAlgorithm      = 'RSA'
        KeyLength         = $TailleCle
        HashAlgorithm     = 'SHA256'
        KeyUsage          = 'DigitalSignature'
        KeyExportPolicy   = $exportable
        Provider          = $fournisseur
        CertStoreLocation = 'Cert:\CurrentUser\My'
        NotAfter          = (Get-Date).AddYears($DureeAnnees)
        # Usage étendu « signature de code » SEUL (pas de -Type CodeSigningCert, qui en ajouterait
        # un second) ; pas une autorité de certification.
        TextExtension     = @("2.5.29.37={text}$OidSignatureCode", '2.5.29.19={text}false')
    }
    if (-not $PSCmdlet.ShouldProcess("Cert:\CurrentUser\My ($fournisseur, clé $exportable)", "Créer le certificat $Sujet RSA $TailleCle SHA-256, $DureeAnnees ans")) { return }
    try {
        $certificat = New-SelfSignedCertificate @parametres
    } catch {
        if ($SansTpm) { throw }
        # Beaucoup de TPM 2.0 (firmware Intel PTT / AMD fTPM, puces anciennes) ne gèrent que
        # RSA 2048 : RSA 3072 y échoue (NTE_NOT_SUPPORTED). Ne rien affaiblir ici.
        Stop-Erreur ("le TPM de ce PC refuse de créer une clé RSA $TailleCle non exportable ($($_.Exception.Message)). " +
            "Options (décision de l'utilisateur) : une clé matérielle (carte à puce, jeton PIV) qui gère RSA $TailleCle, " +
            "ou -SansTpm (clé logicielle exportée dans un .pfx chiffré gardé hors ligne). Voir docs/build-deploy.md.")
    }
    $problemes = Test-CertificatConforme $certificat
    if ($problemes.Count -gt 0) {
        Remove-Item -Path "Cert:\CurrentUser\My\$($certificat.Thumbprint)" -DeleteKey
        Stop-Erreur ("certificat créé non conforme, supprimé : " + ($problemes -join ' ; '))
    }
    if ($SansTpm) {
        Write-Host 'Mot de passe du .pfx (long, noté hors ligne, jamais dans le dépôt) :'
        $motDePasse = Read-Host -AsSecureString
        Export-PfxCertificate -Cert "Cert:\CurrentUser\My\$($certificat.Thumbprint)" -FilePath $Pfx -Password $motDePasse -CryptoAlgorithmOption AES256_SHA256 | Out-Null
        Remove-Item -Path "Cert:\CurrentUser\My\$($certificat.Thumbprint)" -DeleteKey
        Write-Host "Clé exportée dans le .pfx chiffré puis retirée de ce PC." -ForegroundColor Green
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
    $problemes = Test-CertificatConforme $certificat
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
    $problemes = Test-CertificatConforme $certificat
    if ($problemes.Count -gt 0) { Stop-Erreur ("certificat non conforme : " + ($problemes -join ' ; ')) }
    Write-Host "Empreinte du certificat à importer : $($certificat.Thumbprint) (la comparer à celle notée sur le PC de signature)."
    foreach ($magasin in 'Cert:\LocalMachine\Root', 'Cert:\LocalMachine\TrustedPublisher') {
        if ($PSCmdlet.ShouldProcess($magasin, "Importer $($certificat.Thumbprint)")) {
            Import-Certificate -FilePath (Resolve-Path $Cer).Path -CertStoreLocation $magasin | Out-Null
            Write-Host "Importé dans $magasin" -ForegroundColor Green
        }
    }
}

# Installeur WebView2 hors ligne en cache (Tauri, %LOCALAPPDATA%\tauri) : chaque copie doit
# porter une signature Authenticode valide de Microsoft. Échec (fermé) sinon.
function Invoke-VerifierWebView2 {
    $cache = Join-Path $env:LOCALAPPDATA 'tauri'
    $fichiers = @()
    if (Test-Path $cache) {
        $fichiers = @(Get-ChildItem -Path $cache -Recurse -File -Filter 'MicrosoftEdgeWebView2RuntimeInstaller*.exe' -ErrorAction SilentlyContinue)
    }
    if ($fichiers.Count -eq 0) {
        Stop-Erreur "aucun installeur WebView2 en cache sous $cache. Lancer d'abord un build NON signé (npx tauri build --bundles nsis), qui le télécharge, puis relancer."
    }
    foreach ($f in $fichiers) {
        $signature = Get-AuthenticodeSignature -FilePath $f.FullName
        if ($signature.Status -ne 'Valid') { Stop-Erreur "signature de $($f.Name) non valide ($($signature.Status)) : supprimer le dossier $cache puis relancer un build non signé." }
        if ($signature.SignerCertificate.Subject -ne $EditeurWebView2) { Stop-Erreur "$($f.Name) n'est pas signé par Microsoft ($($signature.SignerCertificate.Subject))." }
        Write-Host "WebView2 en cache : $($f.Name) signé par Microsoft, signature valide." -ForegroundColor Green
    }
}

function Invoke-Signer {
    $empreinte = Get-EmpreinteLocale
    Invoke-VerifierWebView2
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
        $problemes = Test-CertificatConforme $certificat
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

        # Contrôle : installeur de CETTE version et exécutable signés par CE certificat. Sur ce
        # PC la racine n'est pas forcément approuvée (UnknownError) ; « Valid » est exigé sur
        # le Dell.
        $version = (Get-Content -Raw -Encoding UTF8 (Join-Path $Racine 'src-tauri\tauri.conf.json') | ConvertFrom-Json).version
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
        foreach ($c in $importes) {
            if (Test-Path "Cert:\CurrentUser\My\$($c.Thumbprint)") {
                Remove-Item -Path "Cert:\CurrentUser\My\$($c.Thumbprint)" -DeleteKey
            }
        }
        if ($importes.Count -gt 0) { Write-Host 'Certificat(s) du .pfx retiré(s) de ce PC.' -ForegroundColor Green }
    }
}

switch ($Action) {
    'Creer' { Invoke-Creer }
    'ExporterPublic' { Invoke-ExporterPublic }
    'ImporterSurDell' { Invoke-ImporterSurDell }
    'VerifierWebView2' { Invoke-VerifierWebView2 }
    'Signer' { Invoke-Signer }
}
