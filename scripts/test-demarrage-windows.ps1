# ============================================================
# test-demarrage-windows.ps1 -- Test de démarrage de l'exécutable publié (lot W-fix,
# 17/12/2026). La 2.0.0 s'arrêtait au démarrage sur le Dell (panique de `setup` :
# environnement WebView2 créé sans COM, HRESULT 0x800401F0) sans qu'aucun test ne le voie : la
# CI ne lançait que des tests unitaires et des E2E du frontend simulé.
#
# Lance pcr-manager.exe, attend que la fenêtre principale ET la vue WebView2 existent (fenêtre
# visible qui n'est pas une boîte de message, processus msedgewebview2 enfant), vérifie que
# l'application vit encore quelques secondes après (réglages de WebView2 appliqués sans boîte
# d'erreur), puis arrête l'application et ses processus enfants. Échec : processus arrêté
# (code de sortie et erreurs affichés), boîte de message d'erreur ouverte, ou délai dépassé.
#
# RUNNER JETABLE SEULEMENT. Tauri lit le dossier de données par l'API des dossiers connus de
# Windows (SHGetKnownFolderPath), pas par les variables LOCALAPPDATA / APPDATA : un profil
# temporaire par variables d'environnement ne l'isolerait pas. Le script refuse donc de tourner
# hors d'un runner GitHub hébergé, et refuse si un dossier de données PCR Manager existe déjà
# (jamais de lancement à côté de vraies données).
#
#   pwsh -File scripts\test-demarrage-windows.ps1 -Exe src-tauri\target\release\pcr-manager.exe
# ============================================================

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Exe,
    # Délai maximal pour voir la fenêtre et la vue.
    [int]$Secondes = 120,
    # Durée pendant laquelle l'application doit encore vivre après l'apparition de la vue.
    [int]$Stabilite = 10
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

function Stop-Erreur([string]$Message) {
    Write-Host "::error::$Message"
    exit 1
}

# -- Garde : runner jetable, aucune donnée existante ------------------------------------------
# Variables posées par GitHub sur ses runners hébergés (ImageOS : image Windows du runner,
# RUNNER_TEMP : dossier temporaire du job, qui doit exister). Elles peuvent être posées à la
# main : les contrôles suivants (données, éléments du Gestionnaire d'identifiants) restent.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    "$env:ImageOS" -notlike 'win*' -or -not $env:RUNNER_TEMP -or
    -not (Test-Path -LiteralPath $env:RUNNER_TEMP -PathType Container)) {
    Stop-Erreur 'Refusé : ce test lance la vraie application ; runner GitHub hébergé (jetable) seulement.'
}
$dossierLocal = [Environment]::GetFolderPath('LocalApplicationData')
$dossierRoaming = [Environment]::GetFolderPath('ApplicationData')
foreach ($d in @((Join-Path $dossierLocal 'PCRManager'), (Join-Path $dossierRoaming 'PCRManager'))) {
    if (Test-Path -LiteralPath $d) { Stop-Erreur 'Refusé : un dossier de données PCR Manager existe déjà.' }
}
# Éléments de l'application dans le Gestionnaire d'identifiants : cible « <compte>.PCRManager »
# (service `PCRManager` de keychain.rs : secrets_v2, anciens éléments), qui peuvent exister
# sans le dossier. Ceux des tests Rust (service `PCRManagerTestsW1`, runner seulement) ne
# comptent pas. Seuls les noms sont lus (cmdkey n'affiche aucun secret) ; un échec de lecture
# compte comme présent. La clé Windows Hello « PCRManager » n'existe jamais sans
# `cle_hello.bin` dans le dossier de données.
function Test-IdentifiantsPcr([string]$Liste) {
    return [bool]($Liste -match '(?m)\.PCRManager\s*$')
}
$identifiants = & cmdkey.exe /list 2>$null | Out-String
if ($LASTEXITCODE -ne 0) { Stop-Erreur "Refusé : liste du Gestionnaire d'identifiants illisible." }
if (Test-IdentifiantsPcr $identifiants) {
    Stop-Erreur "Refusé : un élément PCR Manager existe dans le Gestionnaire d'identifiants."
}
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { Stop-Erreur "Exécutable introuvable : $Exe" }

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class FenetresPcr {
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
    // Classes des fenêtres de premier niveau visibles du processus.
    public static string[] Classes(uint processus) {
        var classes = new List<string>();
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == processus && IsWindowVisible(h)) {
                var s = new StringBuilder(256);
                GetClassNameW(h, s, s.Capacity);
                classes.Add(s.ToString());
            }
            return true;
        }, IntPtr.Zero);
        return classes.ToArray();
    }
}
'@

# Classe des boîtes de message (MessageBoxW) : message d'erreur de l'application.
$ClasseBoite = '#32770'

function Get-Etat([int]$ProcessId) {
    $classes = @([FenetresPcr]::Classes([uint32]$ProcessId))
    $vues = @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe' AND ParentProcessId = $ProcessId")
    [pscustomobject]@{
        Boite   = ($classes -contains $ClasseBoite)
        Fenetre = (@($classes | Where-Object { $_ -ne $ClasseBoite }).Count -gt 0)
        Vue     = ($vues.Count -gt 0)
    }
}

function Stop-Arbre([int]$ProcessId) {
    # Application et ses enfants (WebView2) : arbre entier.
    & taskkill.exe /T /F /PID $ProcessId 2>&1 | Out-Null
}

$sortie = Join-Path ([IO.Path]::GetTempPath()) ("pcr-demarrage-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $sortie | Out-Null
$erreurs = Join-Path $sortie 'stderr.txt'
$standard = Join-Path $sortie 'stdout.txt'

$processus = Start-Process -FilePath (Resolve-Path -LiteralPath $Exe).Path -PassThru `
    -RedirectStandardError $erreurs -RedirectStandardOutput $standard
# Handle lu tout de suite : sans lui, ExitCode reste vide une fois le processus arrêté.
$null = $processus.Handle
$echec = $null
try {
    $limite = (Get-Date).AddSeconds($Secondes)
    $pret = $false
    while ((Get-Date) -lt $limite) {
        Start-Sleep -Milliseconds 500
        if ($processus.HasExited) { $echec = "l'application s'est arrêtée (code $($processus.ExitCode))"; break }
        $etat = Get-Etat $processus.Id
        if ($etat.Boite) { $echec = "boîte de message d'erreur ouverte par l'application"; break }
        if ($etat.Fenetre -and $etat.Vue) { $pret = $true; break }
    }
    if (-not $echec -and -not $pret) { $echec = "fenêtre principale ou vue WebView2 absente après $Secondes s" }
    if (-not $echec) {
        Write-Host "Fenêtre principale et vue WebView2 créées ; stabilité sur $Stabilite s."
        $fin = (Get-Date).AddSeconds($Stabilite)
        while ((Get-Date) -lt $fin) {
            Start-Sleep -Milliseconds 500
            if ($processus.HasExited) { $echec = "l'application s'est arrêtée (code $($processus.ExitCode))"; break }
            if ((Get-Etat $processus.Id).Boite) { $echec = "boîte de message d'erreur ouverte par l'application"; break }
        }
    }
} finally {
    if (-not $processus.HasExited) { Stop-Arbre $processus.Id }
    $processus.WaitForExit(15000) | Out-Null
}

if ($echec) {
    Write-Host '--- erreurs de l''application ---'
    if (Test-Path -LiteralPath $erreurs) { Get-Content -LiteralPath $erreurs | Select-Object -Last 40 }
    Stop-Erreur "Démarrage en échec : $echec."
}
Write-Host 'Démarrage réussi : fenêtre principale et WebView2 créées, application stable.'
