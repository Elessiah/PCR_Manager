; Crochets de l'installeur NSIS de PCR Manager (lot W5, décision utilisateur du 15/12/2026).
; Installation par machine (`installMode: perMachine`) : l'installeur s'exécute en
; administrateur, les clés HKLM ci-dessous peuvent donc être posées. Vue 64 bits du registre
; (`SetRegView 64` posé par le modèle de Tauri pour x64). Toutes les écritures portent sur le
; seul nom `pcr-manager.exe` : aucun autre programme n'est concerné.
;
; Rapports d'erreurs Windows :
; - `ExcludedApplications\pcr-manager.exe = 1` (HKLM, tous les comptes) : exclusion des
;   rapports d'erreurs, en plus de celle que l'application pose pour l'utilisateur courant au
;   démarrage (`WerAddExcludedApplication`).
; - `LocalDumps\pcr-manager.exe\DumpCount = 0` (décision utilisateur) : aucun vidage mémoire
;   local. Les vidages contiendraient la mémoire du processus (données de santé déchiffrées) en
;   clair sur le disque. La clé par application active les vidages locaux de cet exécutable si
;   Windows ne lit pas 0 comme « aucun » : par sécurité, ils sont aussi réduits au plus petit
;   format (`DumpType = 1`) et dirigés vers `DumpFolder` = `$INSTDIR\vidages-desactives`, qui
;   est un FICHIER vide (pas un dossier) : aucun compte, pas même le service WER (SYSTEM), ne
;   peut y créer de dossier ni y écrire de vidage. Effet à vérifier sur le Dell
;   (docs/plan-migration-windows.md §5). Décision requise : si, sur le Dell, un vidage apparaît
;   quand même (dans `%LOCALAPPDATA%\CrashDumps` notamment), ne plus poser cette clé du tout
;   (sans clé LocalDumps, aucun vidage local). En attendant, l'application supprime au
;   démarrage les vidages de `pcr-manager.exe` laissés dans `%LOCALAPPDATA%\CrashDumps`.
;
; Désinstallation (hors mise à jour) : les clés HKLM, l'exclusion HKCU du compte qui désinstalle
; et le fichier sont retirés. Limite : l'élévation se fait parfois avec un autre compte
; (administrateur tapé par-dessus un compte standard) ; HKCU est alors celui de cet
; administrateur, et l'exclusion du compte qui utilisait l'application reste (une valeur sans
; donnée, qui ne fait qu'exclure `pcr-manager.exe` des rapports d'erreurs). La case « Supprimer les données de l'application » du modèle de
; Tauri est gardée, décochée par défaut (décision utilisateur). Voir docs/build-deploy.md.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegDWORD HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\ExcludedApplications" "pcr-manager.exe" 1
  ; Fichier vide à la place du dossier des vidages (aucun dossier ne peut y être créé).
  ; Échec fermé : si ce n'est pas un fichier (un dossier existe déjà à ce nom) ou s'il ne peut
  ; pas être créé, la clé LocalDumps de l'exécutable n'est PAS posée (et une ancienne est
  ; retirée) : sans clé LocalDumps, Windows n'écrit aucun vidage local.
  ; (`IfErrors` remet le drapeau d'erreur à zéro : le résultat est gardé dans $1.)
  Push $1
  StrCpy $1 "echec"
  ${IfNot} ${FileExists} "$INSTDIR\vidages-desactives\*.*"
    ClearErrors
    FileOpen $0 "$INSTDIR\vidages-desactives" w
    ${IfNot} ${Errors}
      FileClose $0
      StrCpy $1 "fichier"
    ${EndIf}
  ${EndIf}
  ${If} $1 != "fichier"
    DeleteRegKey HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe"
  ${Else}
    WriteRegDWORD HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpCount" 0
    WriteRegDWORD HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpType" 1
    WriteRegExpandStr HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpFolder" "$INSTDIR\vidages-desactives"
  ${EndIf}
  Pop $1
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Mise à jour (`/UPDATE`) : tout est gardé, la nouvelle version le repose.
  ${If} $UpdateMode <> 1
    DeleteRegKey HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe"
    DeleteRegValue HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\ExcludedApplications" "pcr-manager.exe"
    ; Exclusion posée par l'application pour le compte courant (WerAddExcludedApplication).
    DeleteRegValue HKCU "SOFTWARE\Microsoft\Windows\Windows Error Reporting\ExcludedApplications" "pcr-manager.exe"
    Delete "$INSTDIR\vidages-desactives"
    ; Dossier d'installation retiré s'il ne reste rien (jamais récursif).
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
