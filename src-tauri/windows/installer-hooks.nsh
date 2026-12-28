; Installer hooks for the Windows (NSIS) installer, named by
; `bundle.windows.nsis.installerHooks` in `tauri.windows.conf.json`. Tauri's template
; (pinned `@tauri-apps/cli`) includes this file near its top and inserts
; `NSIS_HOOK_POSTINSTALL` at the end of `Section Install`, after its own shortcuts.
;
; Why: GitPerseus was called memegit up to 0.2.2. memegit 0.2.2 updates itself by running
; GitPerseus's installer with `/UPDATE`. A new product name installs beside memegit
; (`%LOCALAPPDATA%\GitPerseus`, its own uninstall entry), and in update mode the template
; creates no shortcut. Without this hook the person's Start menu still opens memegit 0.2.2,
; which finds the same release again and installs it again at every quit.
;
; What it does, for the current user's own profile only (the installer is per user, so
; `$SMPROGRAMS` and `$DESKTOP` are this user's folders):
;   1. When the Start menu holds `memegit.lnk` pointing at memegit's own executable (the
;      shortcut memegit's 0.2.x installer made; its folder and executable name are read
;      from memegit's uninstall entry), it is removed, and `GitPerseus.lnk` is created when
;      missing, as the template creates it on a fresh install (same path, same target,
;      same AppUserModelID).
;   2. The same for the desktop: memegit's desktop shortcut is removed and a GitPerseus one
;      takes its place, only when memegit's existed.
;   3. Nothing else: memegit's uninstaller is not run, and its install folder, uninstall
;      entry, registry keys and data stay. The person removes memegit under Apps & features
;      (docs/user/installing.md). A taskbar pin of memegit is a copy the hook does not touch.
;
; A machine that never had memegit has no memegit uninstall entry: the hook does nothing,
; and a fresh install is exactly the template's. A shortcut that cannot be read, written or
; removed is skipped; nothing here can fail the install (no Abort, no error flag checked).
;
; Delete this file, and its line in `tauri.windows.conf.json`, once no 0.2.x installation
; is left to update.
;
; Only the template's own macros are used (`IsShortcutTarget`, `SetLnkAppUserModelId`),
; exactly as its `shortcuts.nsh` uses them. They overwrite $0-$5 (`SetLnkAppUserModelId`
; writes $4 and $5); this hook also uses $R0-$R2. All are saved and restored.

; memegit's uninstall entry, as its 0.2.x installer wrote it (product name `memegit`).
!define PERSEUS_OLD_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\memegit"

; Replaces memegit's shortcut `old` with this app's `new` when `old` points at memegit's
; executable `$R1`: `new` is created first, when missing, then `old` is deleted.
!macro PERSEUS_REPLACE_OLD_SHORTCUT old new
  !insertmacro IsShortcutTarget "${old}" "$R1"
  Pop $R2
  ${If} $R2 = 1
    ${IfNot} ${FileExists} "${new}"
      CreateShortcut "${new}" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "${new}"
    ${EndIf}
    Delete "${old}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $R0
  Push $R1
  Push $R2
  ; memegit's install folder, written quoted ("C:\...\memegit"), and its executable's name.
  ReadRegStr $R0 HKCU "${PERSEUS_OLD_UNINSTKEY}" "InstallLocation"
  ReadRegStr $R1 HKCU "${PERSEUS_OLD_UNINSTKEY}" "MainBinaryName"
  ${If} $R1 == ""
    StrCpy $R1 "memegit.exe"
  ${EndIf}
  StrCpy $R2 $R0 1
  ${If} $R2 == '"'
    StrCpy $R0 $R0 -1 1
  ${EndIf}
  ${If} $R0 != ""
    StrCpy $R1 "$R0\$R1"
    ; No `startMenuFolder` is configured, so the template's shortcut is
    ; `$SMPROGRAMS\${PRODUCTNAME}.lnk` (its `!else` branch); a test pins that.
    !insertmacro PERSEUS_REPLACE_OLD_SHORTCUT "$SMPROGRAMS\memegit.lnk" "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    !insertmacro PERSEUS_REPLACE_OLD_SHORTCUT "$DESKTOP\memegit.lnk" "$DESKTOP\${PRODUCTNAME}.lnk"
  ${EndIf}
  Pop $R2
  Pop $R1
  Pop $R0
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend
