; Crochets de l'installeur NSIS de PCR Manager (lot W5, décision utilisateur du 15/12/2026).
; Installation par machine (`installMode: perMachine`) : l'installeur s'exécute en
; administrateur, la clé HKLM ci-dessous peut donc être posée. Vue 64 bits du registre
; (`SetRegView 64` posé par le modèle de Tauri pour x64).
;
; Rapports d'erreurs Windows : aucun vidage mémoire local de pcr-manager.exe
; (`LocalDumps\pcr-manager.exe\DumpCount = 0`). Les vidages contiendraient la mémoire du
; processus (données de santé déchiffrées) en clair sur le disque. La clé par application
; active les vidages locaux de cet exécutable si Windows ne lit pas 0 comme « aucun » : par
; sécurité, ils sont aussi réduits au plus petit format (`DumpType = 1`) et dirigés vers un
; dossier jamais créé sous Program Files (`DumpFolder`), où le compte de l'utilisateur ne peut
; pas écrire. Effet à vérifier sur le Dell (docs/plan-migration-windows.md §5).
;
; Désinstallation : la case « Supprimer les données de l'application » du modèle de Tauri est
; gardée, décochée par défaut (décision utilisateur). Voir docs/build-deploy.md.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegDWORD HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpCount" 0
  WriteRegDWORD HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpType" 1
  WriteRegExpandStr HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe" "DumpFolder" "$INSTDIR\vidages-desactives"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Mise à jour (`/UPDATE`) : la clé est gardée, elle sera reposée par la nouvelle version.
  ${If} $UpdateMode <> 1
    DeleteRegKey HKLM "SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\pcr-manager.exe"
  ${EndIf}
!macroend
