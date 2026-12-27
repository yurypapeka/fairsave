; Tell Explorer about the Start menu shortcut right away (SHCNE_CREATE, SHCNF_PATHW | SHCNF_FLUSH). Otherwise the app
; started from the last page of the installer keeps a generic taskbar icon until it is restarted.
!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x2, i 0x1005, w "$SMPROGRAMS\${PRODUCTNAME}.lnk", p 0)'
!macroend
