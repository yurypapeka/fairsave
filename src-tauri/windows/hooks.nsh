; Explorer notices a new shortcut in 2-3 s, and the app started sooner keeps a generic taskbar icon until it is restarted.
; So tell Explorer at once (SHCNE_CREATE, SHCNF_PATHW | SHCNF_FLUSH) and give it time before the last page.
!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode <> 1
    System::Call 'shell32::SHChangeNotify(i 0x2, i 0x1005, w "$SMPROGRAMS\${PRODUCTNAME}.lnk", p 0)'
    Sleep 2000
  ${EndIf}
!macroend
