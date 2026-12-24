; Firewall: el móvil entra solo a este programa, en su puerto, desde la misma red y si Windows la tiene como privada.
; En redes públicas se bloquea a propósito; así Windows tampoco pregunta y nadie lo abre sin querer.

!macro HAEVEN_QUITAR_REGLAS
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="Haeven CRM"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="Haeven CRM (red publica)"'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro HAEVEN_QUITAR_REGLAS
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall add rule name="Haeven CRM" dir=in action=allow program="$INSTDIR\haeven-crm.exe" protocol=TCP localport=4600 profile=private remoteip=localsubnet'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall add rule name="Haeven CRM (red publica)" dir=in action=block program="$INSTDIR\haeven-crm.exe" profile=public'
  Pop $0
!macroend

; Los datos de clientes no se tocan nunca al desinstalar.
!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro HAEVEN_QUITAR_REGLAS
  DeleteRegValue HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "Haeven CRM"
!macroend
