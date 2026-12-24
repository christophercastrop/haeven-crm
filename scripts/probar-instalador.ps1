# Instala de verdad en Windows y comprueba lo que promete la app. Solo con datos inventados y en una máquina de usar y tirar:
# borra la carpeta de datos.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "Solo para la máquina de GitHub: borraría los datos de este PC." }

$setup = (Get-ChildItem target/release/bundle/nsis/*-setup.exe | Select-Object -First 1).FullName
$dir = "$env:ProgramFiles\Haeven CRM"
$exe = "$dir\haeven-crm.exe"
$data = "$env:LOCALAPPDATA\Haeven CRM"
$api = "http://127.0.0.1:4600/api"
New-Item -ItemType Directory -Force prueba | Out-Null
$script:bad = 0

function Check($name, $ok, $extra = "") {
  if ($ok) { Write-Host "OK   $name" } else { $script:bad++; Write-Host "MAL  $name $extra" }
}
function Install($file = $setup) { $p = Start-Process $file "/S" -Wait -PassThru; Check "instalar termina bien" ($p.ExitCode -eq 0) $p.ExitCode }
function Launch($arg) {
  if ($arg) { Start-Process $exe $arg } else { Start-Process $exe }
  foreach ($i in 1..60) { try { return Invoke-RestMethod "$api/auth/start" -TimeoutSec 2 } catch { Start-Sleep -Milliseconds 500 } }
  Get-Content "$data\registro.log" -ErrorAction SilentlyContinue | Write-Host
  throw "La app no responde"
}
function Stop-App { Get-Process haeven-crm -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }
function Call($method, $path, $body, $base = $api) {
  $a = @{ Method = $method; Uri = "$base$path"; Headers = @{ "x-haeven" = "1" }; ContentType = "application/json"; TimeoutSec = 60 }
  if ($body) { $a.Body = ($body | ConvertTo-Json -Depth 5) }
  if ($script:web) { $a.WebSession = $script:web }
  Invoke-RestMethod @a
}
function Status($url) { (Invoke-WebRequest $url -SkipHttpErrorCheck -TimeoutSec 5).StatusCode }
function Enter-App {
  $script:web = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
  Call POST "/auth/login" @{ userId = 1; pin = "482915" } | Out-Null
}
function Run-Entry {
  $v = foreach ($h in "HKCU:", "HKLM:") { (Get-ItemProperty "$h\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue)."Haeven CRM" }
  "$($v | Where-Object { $_ })"
}
# Por título exacto: el proceso tiene además una ventana interna del control de instancia única.
Add-Type -Namespace Win -Name Api -MemberDefinition '
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);'
function Window { $h = [Win.Api]::FindWindow([NullString]::Value, "Haeven CRM"); if ($h -eq [IntPtr]::Zero) { "no existe" } elseif ([Win.Api]::IsWindowVisible($h)) { "visible" } else { "oculta" } }
function Rule($n) { Get-NetFirewallRule -DisplayName $n -ErrorAction SilentlyContinue }

Add-Type -Namespace Win -Name Cred -MemberDefinition '
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool CredDeleteW(string target, int type, int flags);'
function Forget {
  $l = cmdkey /list | Select-String "Haeven CRM" | Where-Object { $_.Line -match "target=(.+)$" }
  $l | ForEach-Object { $t = ($_.Line -split "target=", 2)[1].Trim(); Write-Host "     credencial: [$t] borrada: $([Win.Cred]::CredDeleteW($t, 1, 0))" }
  Check "credenciales borradas para la prueba" (-not ((cmdkey /list | Out-String) -match "Haeven CRM")) (cmdkey /list | Out-String)
}
function Remove-App {
  Stop-App
  Start-Process "$dir\uninstall.exe" "/S" -Wait
  foreach ($i in 1..30) { if (Test-Path $exe) { Start-Sleep 1 } }
}

# --- Actualizar desde la versión entregada, con datos dentro
$old = Get-ChildItem anterior -Recurse -Filter *-setup.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if ($old) {
  Install $old.FullName
  Launch | Out-Null
  $script:web = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
  Call POST "/auth/setup" @{ name = "Prueba"; pin = "482915" } | Out-Null
  $phrase = (Call POST "/backup/passphrase").passphrase
  $id = (Call POST "/clients" @{ client = @{ firstName = "Antiguo" } }).id
  Install
  Launch | Out-Null
  Enter-App
  Check "de $($old.Name): conserva los datos" ((Call GET "/clients/$id").client.firstName -eq "Antiguo")
  Check "de la anterior: conserva la frase" ((Call POST "/backup/passphrase").passphrase -eq $phrase)
  Check "de la anterior: deja copia previa" (Test-Path "$data\antes-de-actualizar-v2.db")
  Check "de la anterior: es la nueva" ($null -eq (Call GET "/mail").mailbox)
  Remove-App
  Remove-Item $data -Recurse -Force
  Forget
  $script:web = $null
} else { Write-Host "SIN PROBAR: actualizar desde la versión anterior (no está su instalador)" }

# --- Instalar
Install
Check "programa en su sitio" (Test-Path $exe)
$r = Rule "Haeven CRM"
Check "firewall: una regla, solo red privada" (@($r).Count -eq 1 -and "$($r.Profile)" -eq "Private" -and "$($r.Action)" -eq "Allow") "$($r.Profile) $($r.Action)"
Check "firewall: solo esta red" ("$(($r | Get-NetFirewallAddressFilter).RemoteAddress)" -eq "LocalSubnet")
Check "firewall: solo su puerto" ("$(($r | Get-NetFirewallPortFilter).LocalPort)" -eq "4600")
Check "firewall: solo este programa" (($r | Get-NetFirewallApplicationFilter).Program -eq $exe)
Check "firewall: red pública bloqueada" ("$((Rule 'Haeven CRM (red publica)').Action)" -eq "Block")

# --- Primer arranque
Check "arranca sin configurar" (Launch).needsSetup
Check "sirve las pantallas" ((Invoke-WebRequest "http://127.0.0.1:4600/").Content -match "<div id=.root.")
Start-Sleep 6
Check "ventana abierta" ((Window) -eq "visible") (Window)
# Que exista la ventana no basta: puede estar en blanco. Se espera a ver letras claras sobre el fondo oscuro.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$light = 0; $clock = [Diagnostics.Stopwatch]::StartNew()
while ($light -lt 50 -and $clock.Elapsed.TotalSeconds -lt 90) {
  Start-Sleep 2
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $img = [System.Drawing.Bitmap]::new($b.Width, $b.Height)
  [System.Drawing.Graphics]::FromImage($img).CopyFromScreen(0, 0, 0, 0, $img.Size)
  $light = 0
  for ($y = 60; $y -lt $b.Height - 80; $y += 3) { for ($x = 20; $x -lt $b.Width - 20; $x += 3) { if ($img.GetPixel($x, $y).GetBrightness() -gt 0.6) { $light++ } } }
}
$img.Save("$PWD\prueba\ventana.png")
Check "la ventana enseña contenido" ($light -ge 50) "$light puntos claros"
Write-Host "     visto a los $([int]$clock.Elapsed.TotalSeconds + 6) s de abrir"
Check "la página ha cargado" ((Get-Content "$data\registro.log" -Raw) -match "pantalla cargada")
Copy-Item "$data\registro.log" prueba\
$run = Run-Entry
Check "arranca con Windows, en la bandeja" ($run -eq "`"$exe`" --oculta") $run

$script:web = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
Call POST "/auth/setup" @{ name = "Prueba"; pin = "482915" } | Out-Null
$phrase = (Call POST "/backup/passphrase").passphrase
Check "frase en el Administrador de credenciales" ((cmdkey /list | Out-String) -match "Haeven CRM")
Check "frase en ningún archivo" (-not (Get-ChildItem $data -Recurse -File -Filter *.txt) -and -not (Select-String -Path "$data\registro.log" -SimpleMatch $phrase))
$client = (Call POST "/clients" @{ client = @{ firstName = "Inventado" } }).id
$n = (Call POST "/backup").count
Check "copia, y ninguna antes" ($n -eq 1) "$n copias"
Check "la copia se puede restaurar" ((Call POST "/backup/check").clients -eq 1)

# --- Correo: la máquina de GitHub no tiene cuenta. Una contraseña inventada llega a Gmail y Gmail la rechaza;
# así se ve que el cifrado y los certificados de Windows funcionan en la app instalada.
$r = Invoke-WebRequest "$api/mail" -Method POST -Headers @{ "x-haeven" = "1" } -ContentType "application/json" -WebSession $script:web -SkipHttpErrorCheck -TimeoutSec 90 -Body '{"address":"prueba@example.com","password":"abcdefghijklmnop"}'
Check "Gmail contesta y rechaza una contraseña falsa" ($r.StatusCode -eq 422 -and $r.Content -match "no acepta") "$($r.StatusCode) $($r.Content)"
Check "una contraseña rechazada no se guarda" (-not ((cmdkey /list | Out-String) -match "correo"))

# --- Móvil: se llama por la dirección de red del PC, así que no llega como el propio PC
$links = (Call GET "/device").links
Check "enseña una dirección" ($links.Count -ge 1)
$lan = $links[0].url
Check "móvil apagado de serie" ((Status "$lan/api/auth/start") -eq 403)
Call PUT "/device" @{ lan = $true } | Out-Null
Check "móvil encendido" ((Status "$lan/api/auth/start") -eq 200)
$off = (Call PUT "/device" @{ autostart = $false }).desktop.autostart
Check "arranque se puede quitar" ($off -eq $false -and -not (Run-Entry)) "$off / $(Run-Entry)"
Call PUT "/device" @{ autostart = $true } | Out-Null
Check "arranque se puede volver a poner" (Run-Entry)

# --- Abrirla dos veces
Start-Process $exe; Start-Sleep 5
Check "segunda apertura no duplica" (@(Get-Process haeven-crm).Count -eq 1) @(Get-Process haeven-crm).Count

# --- Actualizar con la app abierta
Install
Launch | Out-Null
Enter-App
Check "actualizar conserva los datos" ((Call GET "/clients/$client").client.firstName -eq "Inventado")
Check "actualizar no duplica reglas" (@(Rule "Haeven CRM").Count -eq 1)
Check "la frase sigue" ((Call POST "/backup/passphrase").passphrase -eq $phrase)

# --- Puerto ocupado: no debe abrir la ventana contra otro programa
Stop-App
$other = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 4600); $other.Start()
Start-Process $exe; Start-Sleep 6
Check "puerto ocupado: lo explica" ((Get-Content "$data\registro.log" -Raw) -match "puerto 4600")
Stop-App; $other.Stop()

# --- PC nuevo: sin datos ni frase guardada, solo el archivo y el papel
$copy = (Get-ChildItem "$data\copias\*.hvbk" | Select-Object -First 1).FullName
Copy-Item $copy "$env:RUNNER_TEMP\copia.hvbk"
Remove-Item $data -Recurse -Force
Forget
$start = Launch "--oculta"
Check "PC nuevo empieza vacío" $start.needsSetup
Start-Sleep 4
Check "con --oculta no enseña la ventana" ((Window) -eq "oculta") (Window)
$out = curl.exe -s -H "x-haeven: 1" --form-string "phrase=$phrase" -F "file=@$env:RUNNER_TEMP\copia.hvbk" "$api/backup/recover"
Start-Process $exe; Start-Sleep 5
Check "abrirla otra vez enseña la que estaba oculta" ((Window) -eq "visible") (Window)
Check "recuperar la copia" (($out | ConvertFrom-Json).clients -eq 1) $out
Enter-App
Check "cliente recuperado" ((Call GET "/clients/$client").client.firstName -eq "Inventado")
Check "tras recuperar, móvil apagado" ((Status "$lan/api/auth/start") -eq 403)

# --- Desinstalar
Remove-App
Check "programa quitado" (-not (Test-Path $exe))
Check "firewall limpio" (-not (Rule "Haeven CRM") -and -not (Rule "Haeven CRM (red publica)"))
Check "no queda arranque con Windows" (-not (Run-Entry)) (Run-Entry)
Check "los datos de clientes siguen" (Test-Path "$data\haeven.db")

if ($script:bad) { throw "$($script:bad) comprobaciones han fallado" }
Write-Host "TODO OK"
