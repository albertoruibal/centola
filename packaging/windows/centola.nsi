; Centola NSIS installer.
; Invoke as: makensis /DVERSION=0.12.0 /DSOURCE=<exe> /DOUTPUT=<setup.exe> /DICON=<ico> centola.nsi
!ifndef VERSION
  !define VERSION "0.12.0"
!endif
!ifndef SOURCE
  !define SOURCE "..\..\target\release\centola.exe"
!endif
!ifndef OUTPUT
  !define OUTPUT "..\..\dist\windows\centola-${VERSION}-setup.exe"
!endif
!ifndef ICON
  !define ICON "..\..\packaging\windows\centola.ico"
!endif
!ifndef LICENSE
  !define LICENSE "..\..\LICENSE"
!endif

Unicode true
Name "Centola"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\Centola"
InstallDirRegKey HKLM "Software\Centola" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
Icon "${ICON}"
UninstallIcon "${ICON}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "Centola"
VIAddVersionKey /LANG=1033 "FileDescription" "Centola installer"
VIAddVersionKey /LANG=1033 "CompanyName" "Centola contributors"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright (c) Centola contributors"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Centola (required)"
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${SOURCE}"
  File /oname=LICENSE "${LICENSE}"

  WriteRegStr HKLM "Software\Centola" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "DisplayName" "Centola"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "Publisher" "Centola contributors"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "DisplayIcon" "$INSTDIR\centola.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\Centola"
  CreateShortcut "$SMPROGRAMS\Centola\Centola.lnk" "$INSTDIR\centola.exe" "" "${ICON}" 0
  CreateShortcut "$DESKTOP\Centola.lnk" "$INSTDIR\centola.exe" "" "${ICON}" 0

  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\centola.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Centola\Centola.lnk"
  RMDir "$SMPROGRAMS\Centola"
  Delete "$DESKTOP\Centola.lnk"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Centola"
  DeleteRegKey HKLM "Software\Centola"
SectionEnd
