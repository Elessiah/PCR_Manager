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
#                   d'environnement locale PCR_SIGNATURE_EMPREINTE), puis VerifierInstalleur
#                   sur l'installeur produit (supprimé en cas d'échec). Aucun horodatage en
#                   ligne (aucun appel réseau à la signature).
#   VerifierInstalleur  contrôle de ce qui est livré (-Installeur) : installeur signé par le
#                   certificat, et pcr-manager.exe EXTRAIT de l'installeur (pas celui de
#                   target\release, que Tauri remet non signé après l'empaquetage) signé par
#                   le certificat, avec tbs.dll en chargement différé. À lancer sur le PC de
#                   signature juste après le build (compare au pcr-manager.exe de ce build).
#
# Le certificat, sa clé et le mot de passe d'un .pfx ne sont JAMAIS dans le dépôt.
# ============================================================

[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Creer', 'ExporterPublic', 'ImporterSurDell', 'VerifierWebView2', 'Signer', 'VerifierInstalleur')]
    [string]$Action,
    # Creer -SansTpm : chemin du .pfx chiffré à écrire (clé USB gardée hors ligne).
    # Signer : .pfx à importer le temps de la signature (cas sans TPM).
    [string]$Pfx,
    [switch]$SansTpm,
    # ExporterPublic : dossier où écrire PCR-Manager-signature.cer.
    [string]$Sortie,
    # ImporterSurDell : fichier .cer à importer.
    [string]$Cer,
    # VerifierInstalleur : installeur NSIS signé à contrôler.
    [string]$Installeur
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
# (dumpbin /IMPORTS), sur l'exécutable extrait de l'installeur (Test-InstalleurLivre). Rend le
# problème, ou $null si conforme ; échec fermé (vswhere, dumpbin ou sortie absents).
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

# Extraction, en lecture seule, de pcr-manager.exe tel qu'il est livré dans l'installeur NSIS
# de Tauri (données « solides » en LZMA, `SetCompressor /SOLID lzma`) : .NET n'a pas de
# décodeur LZMA, d'où ce décodeur compilé à la demande (Add-Type). Rend l'unique bloc égal au
# pcr-manager.exe du build (au marqueur de type de paquet de Tauri, à la somme de contrôle et
# à l'entrée « sécurité » de l'en-tête PE près) suivi de sa table de certificats ; sinon
# exception (format inattendu, archive tronquée, exécutable absent ou en double).
$SourceExtraction = @'
using System;
using System.IO;

// Extraction en lecture seule de pcr-manager.exe depuis l'installeur NSIS de Tauri (données
// « solides » compressées en LZMA). Aucun fichier écrit : rend les octets de l'exécutable.
public static class PcrNsis
{
    sealed class Entree
    {
        readonly Stream flux; long restant;
        public Entree(Stream f, long longueur) { flux = f; restant = longueur; }
        public byte Octet()
        {
            if (restant <= 0) throw new InvalidDataException("flux LZMA tronqué");
            int b = flux.ReadByte();
            if (b < 0) throw new InvalidDataException("flux LZMA tronqué");
            restant--;
            return (byte)b;
        }
    }

    // Découpe la sortie décompressée en blocs [u32 taille][données] ; garde le premier bloc
    // (en-tête NSIS, pour sa taille) et les blocs de taille candidate (exécutable signé).
    sealed class Blocs
    {
        readonly long tailleMin, tailleMax;
        byte[] tete = new byte[4]; int nTete;
        long resteBloc; byte[] courant; int posCourant;
        public int Nombre; public long PremierBloc = -1;
        public System.Collections.Generic.List<byte[]> Candidats = new System.Collections.Generic.List<byte[]>();
        public Blocs(long min, long max) { tailleMin = min; tailleMax = max; }
        public bool EntreBlocs { get { return resteBloc == 0 && nTete == 0; } }
        public void Ajouter(byte b)
        {
            if (resteBloc == 0)
            {
                tete[nTete++] = b;
                if (nTete < 4) return;
                nTete = 0;
                uint n = BitConverter.ToUInt32(tete, 0);
                // Bit de poids fort : bloc compressé à part (archive non solide) : refusé.
                if ((n & 0x80000000u) != 0) throw new InvalidDataException("bloc NSIS non solide");
                Nombre++;
                if (PremierBloc < 0) PremierBloc = n;
                resteBloc = n;
                courant = (n >= tailleMin && n <= tailleMax) ? new byte[n] : null;
                posCourant = 0;
                return;
            }
            if (courant != null) courant[posCourant++] = b;
            resteBloc--;
            if (resteBloc == 0 && courant != null) { Candidats.Add(courant); courant = null; }
        }
    }

    sealed class Lzma
    {
        const int kNumStates = 12;
        readonly Entree e; readonly Blocs sortie;
        uint range = 0xFFFFFFFFu, code;
        readonly byte[] fenetre; int posFenetre; long total;
        readonly int lc, lp, pb;
        readonly ushort[] litteraux, isMatch, isRep, isRepG0, isRepG1, isRepG2, isRep0Long, posSpec, align;
        readonly ushort[][] posSlot;
        readonly Longueur longueur, longueurRep;

        sealed class Longueur
        {
            ushort choix = 1024, choix2 = 1024;
            readonly ushort[][] bas, milieu; readonly ushort[] haut = Init(256);
            public Longueur(int nPos)
            {
                bas = new ushort[nPos][]; milieu = new ushort[nPos][];
                for (int i = 0; i < nPos; i++) { bas[i] = Init(8); milieu[i] = Init(8); }
            }
            public uint Lire(Lzma d, int posState)
            {
                if (d.Bit(ref choix) == 0) return d.Arbre(bas[posState], 3);
                if (d.Bit(ref choix2) == 0) return 8 + d.Arbre(milieu[posState], 3);
                return 16 + d.Arbre(haut, 8);
            }
        }

        static ushort[] Init(int n) { ushort[] t = new ushort[n]; for (int i = 0; i < n; i++) t[i] = 1024; return t; }

        public Lzma(Entree entree, Blocs blocs, byte proprietes, uint dictionnaire)
        {
            e = entree; sortie = blocs;
            if (proprietes >= 9 * 5 * 5) throw new InvalidDataException("propriétés LZMA invalides");
            lc = proprietes % 9; int r = proprietes / 9; lp = r % 5; pb = r / 5;
            if (dictionnaire < 4096) dictionnaire = 4096;
            if (dictionnaire > (1u << 27)) throw new InvalidDataException("dictionnaire LZMA trop grand");
            fenetre = new byte[dictionnaire];
            litteraux = Init(0x300 << (lc + lp));
            isMatch = Init(kNumStates << 4); isRep = Init(kNumStates); isRepG0 = Init(kNumStates);
            isRepG1 = Init(kNumStates); isRepG2 = Init(kNumStates); isRep0Long = Init(kNumStates << 4);
            posSpec = Init(1 + 128 - 14); align = Init(16);
            posSlot = new ushort[4][]; for (int i = 0; i < 4; i++) posSlot[i] = Init(64);
            longueur = new Longueur(1 << pb); longueurRep = new Longueur(1 << pb);
            if (e.Octet() != 0) throw new InvalidDataException("flux LZMA invalide");
            for (int i = 0; i < 4; i++) code = (code << 8) | e.Octet();
            if (code == range) throw new InvalidDataException("flux LZMA invalide");
        }

        void Normaliser() { if (range < (1u << 24)) { range <<= 8; code = (code << 8) | e.Octet(); } }

        public uint Bit(ref ushort p)
        {
            uint borne = (range >> 11) * p;
            uint bit;
            if (code < borne) { range = borne; p = (ushort)(p + ((2048 - p) >> 5)); bit = 0; }
            else { range -= borne; code -= borne; p = (ushort)(p - (p >> 5)); bit = 1; }
            Normaliser();
            return bit;
        }

        public uint Arbre(ushort[] probas, int nBits)
        {
            uint m = 1;
            for (int i = 0; i < nBits; i++) m = (m << 1) + Bit(ref probas[m]);
            return m - (1u << nBits);
        }

        uint ArbreInverse(ushort[] probas, int decalage, int nBits)
        {
            uint m = 1, symbole = 0;
            for (int i = 0; i < nBits; i++)
            {
                uint bit = Bit(ref probas[decalage + m]);
                m = (m << 1) + bit; symbole |= bit << i;
            }
            return symbole;
        }

        uint BitsDirects(int n)
        {
            uint res = 0;
            do
            {
                range >>= 1; code -= range;
                uint t = 0u - (code >> 31);
                code += range & t;
                if (code == range) throw new InvalidDataException("flux LZMA corrompu");
                Normaliser();
                res = (res << 1) + (t + 1);
            } while (--n > 0);
            return res;
        }

        void Ecrire(byte b)
        {
            fenetre[posFenetre++] = b;
            if (posFenetre == fenetre.Length) posFenetre = 0;
            total++;
            sortie.Ajouter(b);
        }

        byte Octet(uint distance)
        {
            int i = posFenetre - (int)distance;
            if (i < 0) i += fenetre.Length;
            return fenetre[i];
        }

        uint Distance(uint len)
        {
            uint etat = len > 3 ? 3 : len;
            uint slot = Arbre(posSlot[etat], 6);
            if (slot < 4) return slot;
            int nBits = (int)(slot >> 1) - 1;
            uint dist = (2 | (slot & 1)) << nBits;
            if (slot < 14) return dist + ArbreInverse(posSpec, (int)(dist - slot), nBits);
            dist += BitsDirects(nBits - 4) << 4;
            return dist + ArbreInverse(align, 0, 4);
        }

        // Décode jusqu'au marqueur de fin (exigé : NSIS l'écrit).
        public void Decoder()
        {
            uint rep0 = 0, rep1 = 0, rep2 = 0, rep3 = 0; int etat = 0;
            int masquePos = (1 << pb) - 1, masqueLit = (1 << lp) - 1;
            while (true)
            {
                int posState = (int)(total & masquePos);
                if (Bit(ref isMatch[(etat << 4) + posState]) == 0)
                {
                    byte precedent = total > 0 ? Octet(1) : (byte)0;
                    int baseLit = 0x300 * ((((int)total & masqueLit) << lc) + (precedent >> (8 - lc)));
                    uint s = 1;
                    if (etat >= 7)
                    {
                        if (rep0 + 1 > total) throw new InvalidDataException("flux LZMA corrompu");
                        uint octetMatch = Octet(rep0 + 1);
                        do
                        {
                            uint bitMatch = (octetMatch >> 7) & 1; octetMatch <<= 1;
                            uint bit = Bit(ref litteraux[baseLit + (int)(((1 + bitMatch) << 8) + s)]);
                            s = (s << 1) | bit;
                            if (bitMatch != bit) break;
                        } while (s < 0x100);
                    }
                    while (s < 0x100) s = (s << 1) | Bit(ref litteraux[baseLit + (int)s]);
                    Ecrire((byte)s);
                    etat = etat < 4 ? 0 : (etat < 10 ? etat - 3 : etat - 6);
                    continue;
                }
                uint len;
                if (Bit(ref isRep[etat]) == 0)
                {
                    rep3 = rep2; rep2 = rep1; rep1 = rep0;
                    len = longueur.Lire(this, posState);
                    etat = etat < 7 ? 7 : 10;
                    rep0 = Distance(len);
                    if (rep0 == 0xFFFFFFFFu) return; // marqueur de fin
                }
                else
                {
                    if (total == 0) throw new InvalidDataException("flux LZMA corrompu");
                    if (Bit(ref isRepG0[etat]) == 0)
                    {
                        if (Bit(ref isRep0Long[(etat << 4) + posState]) == 0)
                        {
                            etat = etat < 7 ? 9 : 11;
                            Ecrire(Octet(rep0 + 1));
                            continue;
                        }
                    }
                    else
                    {
                        uint dist;
                        if (Bit(ref isRepG1[etat]) == 0) dist = rep1;
                        else
                        {
                            if (Bit(ref isRepG2[etat]) == 0) dist = rep2;
                            else { dist = rep3; rep3 = rep2; }
                            rep2 = rep1;
                        }
                        rep1 = rep0; rep0 = dist;
                    }
                    len = longueurRep.Lire(this, posState);
                    etat = etat < 7 ? 8 : 11;
                }
                if (rep0 + 1 > total || rep0 + 1 > fenetre.Length) throw new InvalidDataException("flux LZMA corrompu");
                for (uint i = 0; i < len + 2; i++) Ecrire(Octet(rep0 + 1));
            }
        }
    }

    // Rend l'unique exécutable de l'installeur qui est pcr-manager.exe du build (octets de
    // exeCible, au marqueur de type de paquet de Tauri près) suivi de sa table de certificats.
    public static byte[] ExtraireExecutable(string installeur, string exeCible)
    {
        byte[] cible = File.ReadAllBytes(exeCible);
        using (FileStream f = new FileStream(installeur, FileMode.Open, FileAccess.Read, FileShare.Read, 1 << 20))
        {
            long debut = -1; byte[] h = new byte[28];
            for (long o = 0; o + 28 <= f.Length; o += 512)
            {
                f.Position = o;
                if (f.Read(h, 0, 28) != 28) break;
                if (BitConverter.ToUInt32(h, 4) == 0xDEADBEEFu && h[8] == (byte)'N' && System.Text.Encoding.ASCII.GetString(h, 8, 12) == "NullsoftInst") { debut = o; break; }
            }
            if (debut < 0) throw new InvalidDataException("en-tête NSIS introuvable");
            uint tailleEntete = BitConverter.ToUInt32(h, 20);
            uint tailleArchive = BitConverter.ToUInt32(h, 24);
            if (debut + tailleArchive > f.Length || tailleArchive < 28 + 5) throw new InvalidDataException("taille d'archive NSIS invalide");
            f.Position = debut + 28;
            Entree entree = new Entree(f, tailleArchive - 28);
            byte prop = entree.Octet();
            uint dico = 0; for (int i = 0; i < 4; i++) dico |= (uint)entree.Octet() << (8 * i);
            Blocs blocs = new Blocs(cible.Length + 8, cible.Length + 65536);
            new Lzma(entree, blocs, prop, dico).Decoder();
            if (!blocs.EntreBlocs) throw new InvalidDataException("archive NSIS tronquée");
            if (blocs.PremierBloc != tailleEntete) throw new InvalidDataException("en-tête NSIS incohérent");
            byte[] trouve = null; int n = 0;
            foreach (byte[] b in blocs.Candidats)
            {
                if (Correspond(b, cible)) { trouve = b; n++; }
            }
            if (n != 1) throw new InvalidDataException("pcr-manager.exe du build trouvé " + n + " fois dans l'installeur (1 attendu)");
            return trouve;
        }
    }

    static readonly byte[] MarqueurInconnu = System.Text.Encoding.ASCII.GetBytes("__TAURI_BUNDLE_TYPE_VAR_UNK");
    static readonly byte[] MarqueurNsis = System.Text.Encoding.ASCII.GetBytes("__TAURI_BUNDLE_TYPE_VAR_NSS");

    // Vrai si b = cible (marqueur UNK éventuellement remplacé par NSS, somme de contrôle et
    // entrée « sécurité » de l'en-tête PE mises à jour) + table de certificats qui commence
    // juste après les octets de la cible et va jusqu'à la fin du fichier.
    static bool Correspond(byte[] b, byte[] cible)
    {
        if (b.Length <= cible.Length || cible.Length < 0x40) return false;
        int pe = BitConverter.ToInt32(cible, 0x3C);
        if (pe < 0 || pe + 24 + 2 > cible.Length) return false;
        ushort magic = BitConverter.ToUInt16(cible, pe + 24);
        int repertoires = pe + 24 + (magic == 0x20B ? 112 : 96);
        int somme = pe + 24 + 64, securite = repertoires + 4 * 8;
        if (securite + 8 > cible.Length) return false;
        if (BitConverter.ToUInt32(b, securite) != (uint)cible.Length) return false;
        if (BitConverter.ToUInt32(b, securite + 4) != (uint)(b.Length - cible.Length)) return false;
        int marqueur = Chercher(cible, MarqueurInconnu);
        for (int i = 0; i < cible.Length; i++)
        {
            if (b[i] == cible[i]) continue;
            if (i >= somme && i < somme + 4) continue;
            if (i >= securite && i < securite + 8) continue;
            if (marqueur >= 0 && i >= marqueur && i < marqueur + MarqueurNsis.Length && b[i] == MarqueurNsis[i - marqueur]) continue;
            return false;
        }
        return true;
    }

    static int Chercher(byte[] d, byte[] motif)
    {
        for (int i = 0; i + motif.Length <= d.Length; i++)
        {
            if (d[i] != motif[0]) continue;
            int j = 1;
            while (j < motif.Length && d[i + j] == motif[j]) j++;
            if (j == motif.Length) return i;
        }
        return -1;
    }
}
'@

# Signature d'un fichier par CE certificat ; rend le problème, rien si conforme. Sur ce PC la
# racine n'est pas forcément approuvée (UnknownError) ; « Valid » est exigé sur le Dell.
function Test-SignatureAttendue($signature, [string]$nom, [string]$empreinte) {
    if (-not $signature.SignerCertificate -or $signature.SignerCertificate.Thumbprint -ne $empreinte) {
        return "$nom n'est pas signé par le certificat $empreinte."
    }
    if ($signature.Status -notin 'Valid', 'UnknownError') { return "signature de $nom : $($signature.Status)." }
    Write-Host "$nom : signé ($($signature.Status) sur ce PC ; Valid attendu sur le Dell)." -ForegroundColor Green
}

# Contrôle de ce qui est livré. Tauri signe pcr-manager.exe le temps de l'empaqueter, puis remet
# dans target\release l'original non signé (tauri-bundler, bundle.rs : « Restore unsigned and
# unpatched binary », même avec --no-binary-patching) : le contrôle porte donc sur l'exécutable
# extrait de l'installeur, jamais sur target\release\pcr-manager.exe. Rend la liste des
# problèmes (vide : conforme) ; échec fermé (extraction impossible = problème).
function Test-InstalleurLivre([string]$installeur, [string]$exeCible, [string]$empreinte) {
    $problemes = @()
    $nomInstalleur = Split-Path -Leaf $installeur
    $problemes += @(Test-SignatureAttendue (Get-AuthenticodeSignature -FilePath $installeur) $nomInstalleur $empreinte)
    if (-not (Test-Path -LiteralPath $exeCible -PathType Leaf)) {
        return @($problemes + "pcr-manager.exe du build introuvable ($exeCible) : impossible de reconnaître l'exécutable livré.")
    }
    if (-not ('PcrNsis' -as [type])) { Add-Type -TypeDefinition $SourceExtraction -Language CSharp }
    try {
        $octets = [PcrNsis]::ExtraireExecutable($installeur, $exeCible)
    } catch {
        $erreur = $_.Exception
        if ($erreur.InnerException) { $erreur = $erreur.InnerException }
        return @($problemes + "pcr-manager.exe non extrait de $nomInstalleur : $($erreur.Message)")
    }
    $dossier = Join-Path ([IO.Path]::GetTempPath()) ('pcr-signature-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $dossier | Out-Null
    try {
        $exe = Join-Path $dossier 'pcr-manager.exe'
        [IO.File]::WriteAllBytes($exe, $octets)
        $nomExe = "pcr-manager.exe (extrait de $nomInstalleur)"
        $problemes += @(Test-SignatureAttendue (Get-AuthenticodeSignature -FilePath $exe) $nomExe $empreinte)
        $tbs = Test-TbsDiffere $exe
        if ($tbs) { $problemes += "$nomExe : $tbs" }
        else { Write-Host "$nomExe : tbs.dll en chargement différé (vérifié)." -ForegroundColor Green }
    } finally {
        Remove-Item -LiteralPath $dossier -Recurse -Force -ErrorAction SilentlyContinue
    }
    return $problemes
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

        # Contrôle de ce qui est livré : installeur de CETTE version signé par CE certificat, et
        # pcr-manager.exe extrait de l'installeur signé par CE certificat, avec tbs.dll en
        # chargement différé. Sinon installeur produit supprimé, échec.
        $installeurs = @(Get-ChildItem (Join-Path $cible 'release\bundle\nsis') -Filter "*_$($version)_*-setup.exe" -ErrorAction SilentlyContinue)
        if ($installeurs.Count -ne 1) { Stop-Erreur "installeur de la version $version introuvable (ou en plusieurs exemplaires) sous $cible." }
        # Toute exception du contrôle (compilation du décodeur, fichier temporaire, signature
        # illisible…) compte comme un échec : jamais d'installeur signé laissé sans contrôle.
        try {
            $problemes = @(Test-InstalleurLivre $installeurs[0].FullName (Join-Path $cible 'release\pcr-manager.exe') $empreinte)
        } catch {
            $problemes = @("contrôle interrompu : $($_.Exception.Message)")
        }
        if ($problemes.Count -gt 0) {
            Remove-Item -LiteralPath $installeurs[0].FullName -Force -ErrorAction SilentlyContinue
            $etat = if (Test-Path -LiteralPath $installeurs[0].FullName) { "NON supprimé, à supprimer à la main : $($installeurs[0].FullName)" } else { 'supprimé' }
            Stop-Erreur ("installeur signé $etat ; " + ($problemes -join ' ; '))
        }
        Write-Host "Installeur à livrer : $($installeurs[0].FullName)" -ForegroundColor Green
        Write-Host "SHA-256 (à transmettre au Dell par un autre canal) : $((Get-FileHash -Algorithm SHA256 -LiteralPath $installeurs[0].FullName).Hash)"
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

function Invoke-VerifierInstalleur {
    if (-not $Installeur) { Stop-Erreur '-Installeur (installeur NSIS signé à contrôler) requis.' }
    $empreinte = Get-EmpreinteLocale
    $chemin = Get-CheminComplet $Installeur
    if (-not (Test-Path -LiteralPath $chemin -PathType Leaf)) { Stop-Erreur "installeur introuvable : $chemin." }
    $problemes = @(Test-InstalleurLivre $chemin (Join-Path (Get-DossierCible) 'release\pcr-manager.exe') $empreinte)
    if ($problemes.Count -gt 0) { Stop-Erreur ($problemes -join ' ; ') }
    Write-Host "Installeur conforme. SHA-256 : $((Get-FileHash -Algorithm SHA256 -LiteralPath $chemin).Hash)" -ForegroundColor Green
}

switch ($Action) {
    'Creer' { Invoke-Creer }
    'ExporterPublic' { Invoke-ExporterPublic }
    'ImporterSurDell' { Invoke-ImporterSurDell }
    'VerifierWebView2' { Invoke-VerifierWebView2 | Out-Null }
    'Signer' { Invoke-Signer }
    'VerifierInstalleur' { Invoke-VerifierInstalleur }
}
