# ZLagDock: install, update or uninstall from PowerShell.
#
#   irm https://raw.githubusercontent.com/MrPcGamerYT/ZLagDock/main/install.ps1 | iex
#
# Options (as environment variables, since `iex` takes no arguments):
#   $env:ZLAGDOCK_STABLE = 1    the newest stable release instead of the newest build (every
#                             change to main is a nightly)
#   $env:ZLAGDOCK_YES = 1       no questions: install or update, whatever is newer
# or run it as a script block: & ([scriptblock]::Create((irm <url>))) -Stable -Yes [-Uninstall]
#
# It downloads the installer from this repo's GitHub Releases only, checks it against the SHA-256
# GitHub lists for it, and runs it silently (per user, no admin). Nothing is left in %TEMP%; if the
# install fails, the installer is kept in Downloads and what went wrong is shown.
# It never calls `exit`: piped into `iex`, that would close the user's terminal.

param([switch]$Stable, [switch]$Yes, [switch]$Uninstall)

& {
    param([bool]$Stable, [bool]$Yes, [bool]$Uninstall)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    $Repo = 'MrPcGamerYT/ZLagDock'
    $Key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Z LAG Dock'
    $Nightly = -not ($Stable -or [bool]$env:ZLAGDOCK_STABLE)
    $Yes = $Yes -or [bool]$env:ZLAGDOCK_YES
    $es = (Get-UICulture).TwoLetterISOLanguageName -eq 'es'
    function T([string]$en, [string]$sp) { if ($es) { $sp } else { $en } }

    # ---- output ----
    function Step([string]$text) { Write-Host '  > ' -ForegroundColor Cyan -NoNewline; Write-Host $text }
    function Ok([string]$text) { Write-Host '  + ' -ForegroundColor Green -NoNewline; Write-Host $text }
    function Note([string]$text) { Write-Host "    $text" -ForegroundColor DarkGray }
    function Fail([string]$text) { Write-Host '  x ' -ForegroundColor Red -NoNewline; Write-Host $text -ForegroundColor Red }
    function Ask([string]$text, [bool]$default) {
        if ($Yes) { return $default }
        $hint = if ($default) { T '[Y/n]' '[S/n]' } else { T '[y/N]' '[s/N]' }
        Write-Host '  ? ' -ForegroundColor Yellow -NoNewline
        $a = (Read-Host "$text $hint").Trim().ToLower()
        if ($a -eq '') { return $default }
        return $a -in @('y', 'yes', 's', 'si', 'sí')
    }
    function Choose([string]$text, [object[]]$options) {
        # $options: @(key, label) pairs; the first is the default.
        if ($Yes) { return $options[0][0] }
        Write-Host '  ? ' -ForegroundColor Yellow -NoNewline; Write-Host $text
        foreach ($o in $options) { Write-Host "      [$($o[0].ToUpper())] " -ForegroundColor Yellow -NoNewline; Write-Host $o[1] }
        while ($true) {
            $a = (Read-Host "    $(T 'Choice' 'Opción') [$($options[0][0].ToUpper())]").Trim().ToLower()
            if ($a -eq '') { return $options[0][0] }
            foreach ($o in $options) { if ($a -eq $o[0]) { return $a } }
        }
    }

    Write-Host ''
    Write-Host '  ZLagDock' -ForegroundColor Cyan -NoNewline
    Write-Host (T '  a better taskbar for Windows' '  una barra de tareas mejor para Windows') -ForegroundColor DarkGray
    Write-Host ''

    if ([Environment]::OSVersion.Version.Major -lt 10 -or -not [Environment]::Is64BitOperatingSystem) {
        return Fail (T 'ZLagDock needs 64-bit Windows 10 or 11.' 'ZLagDock necesita Windows 10 u 11 de 64 bits.')
    }

    # ---- what's installed ----
    $installed = Get-ItemProperty $Key -ErrorAction SilentlyContinue
    $current = if ($installed) { [string]$installed.DisplayVersion } else { $null }
    $uninstaller = if ($installed) { ([string]$installed.UninstallString).Trim('"') } else { $null }

    function Remove-ZLagDock {
        if (-not $uninstaller -or -not (Test-Path $uninstaller)) { return Fail (T "ZLagDock's uninstaller wasn't found." 'No se encuentra el desinstalador de ZLagDock.') }
        Step (T 'Uninstalling ZLagDock...' 'Desinstalando ZLagDock...')
        $p = Start-Process $uninstaller -ArgumentList '/S' -Wait -PassThru
        # The NSIS uninstaller copies itself to %TEMP% and returns at once: wait for the folder to go.
        $dir = Split-Path $uninstaller
        for ($i = 0; $i -lt 60 -and (Test-Path (Join-Path $dir 'ZLagDock.exe')); $i++) { Start-Sleep -Milliseconds 500 }
        if ($p.ExitCode -ne 0 -or (Test-Path (Join-Path $dir 'ZLagDock.exe'))) { return Fail (T 'The uninstall did not finish.' 'La desinstalación no ha terminado.') }
        Ok (T 'ZLagDock was uninstalled. Your taskbar is back; your settings stay in %APPDATA%\ZLagDock.' 'ZLagDock se ha desinstalado. Tu barra de tareas ha vuelto; tus ajustes siguen en %APPDATA%\ZLagDock.')
    }

    if ($Uninstall) {
        if (-not $current) { return Ok (T "ZLagDock isn't installed." 'ZLagDock no está instalado.') }
        if (Ask (T "Uninstall ZLagDock $current?" "¿Desinstalar ZLagDock $current?") $true) { Remove-ZLagDock }
        return
    }

    # ---- the release to install ----
    Step (T 'Looking for the newest version...' 'Buscando la última versión...')
    try {
        $releases = Invoke-RestMethod "https://api.github.com/repos/$Repo/releases?per_page=30" -Headers @{ 'User-Agent' = 'ZLagDock-install'; Accept = 'application/vnd.github+json' }
    } catch {
        return Fail ((T "Couldn't reach GitHub: " 'No se ha podido conectar con GitHub: ') + $_.Exception.Message)
    }
    # To compare by: 6.6.0-nightly.356 is 6.6.0.356, and 6.6.0 comes after all of its nightlies.
    function Order([string]$v) { if ($v -match '-nightly\.') { [version]($v -replace '-nightly\.', '.') } else { [version]"$v.$([int]::MaxValue)" } }
    $release = $releases |
        Where-Object { -not $_.draft -and ($Nightly -or -not $_.prerelease) -and ($_.assets | Where-Object name -like '*-setup.exe') } |
        Sort-Object { Order $_.tag_name.TrimStart('v') } -Descending | Select-Object -First 1
    if (-not $release) { return Fail (T 'No release to install was found.' 'No se ha encontrado ninguna versión para instalar.') }
    $latest = $release.tag_name.TrimStart('v')
    $asset = $release.assets | Where-Object name -like '*-setup.exe' | Select-Object -First 1
    $channel = if ($release.prerelease) { T 'nightly' 'de prueba' } else { T 'stable' 'estable' }

    # ---- what to do ----
    $update = $false
    $failed = $null
    if (-not $current) {
        Note (T "ZLagDock $latest ($channel) will be installed for your user. No admin rights needed." "Se instalará ZLagDock $latest ($channel) para tu usuario. No hace falta ser administrador.")
        if (-not (Ask (T 'Install it?' '¿Instalarlo?') $true)) { return Note (T 'Nothing was changed.' 'No se ha cambiado nada.') }
    } elseif ((Order $current) -lt (Order $latest)) {
        Ok (T "ZLagDock $current is installed." "ZLagDock $current está instalado.")
        $c = Choose (T "Version $latest ($channel) is out." "Ha salido la versión $latest ($channel).") @(
            @('a', (T "Update to $latest" "Actualizar a $latest")),
            @('d', (T 'Uninstall' 'Desinstalar')),
            @('s', (T 'Leave it as it is' 'Dejarlo como está')))
        if ($c -eq 'd') { return Remove-ZLagDock }
        if ($c -eq 's') { return Note (T 'Nothing was changed.' 'No se ha cambiado nada.') }
        $update = $true
    } else {
        $newer = (Order $current) -gt (Order $latest)
        Ok ((T "ZLagDock $current is installed" "ZLagDock $current está instalado") + $(if ($newer) { T ", newer than the $channel $latest." ", más nueva que la $channel $latest." } else { T ': the newest.' ': es la última.' }))

        if ($Yes) { return }
        $c = Choose (T 'What do you want to do?' '¿Qué quieres hacer?') @(
            @('s', (T 'Nothing' 'Nada')),
            @('r', (T "Reinstall $latest (repairs it; your settings stay)" "Reinstalar $latest (lo repara; tus ajustes se quedan)")),
            @('d', (T 'Uninstall' 'Desinstalar')))
        if ($c -eq 'd') { return Remove-ZLagDock }
        if ($c -eq 's') { return Note (T 'Nothing was changed.' 'No se ha cambiado nada.') }
        $update = $true
    }

    # What went wrong after the installer ran: what it left, and the likely reasons. The installer is
    # kept in Downloads to run by hand (it shows its own errors there).
    function Why([int]$code, [string]$setup) {
        Write-Host ''
        Write-Host (T '  Details' '  Detalles') -ForegroundColor Yellow
        $meaning = switch ($code) {
            0 { T 'it reported success' 'dice que ha ido bien' }
            1 { T 'cancelled' 'cancelado' }
            2 { T 'stopped by an error: a newer version installed, a file in use...' 'parado por un error: una versión más nueva instalada, un archivo en uso...' }
            default { T 'unknown' 'desconocido' }
        }
        Note ((T 'Installer exit code: ' 'Código de salida del instalador: ') + "$code, $meaning")
        $reg = Get-ItemProperty $Key -ErrorAction SilentlyContinue
        Note ((T 'Registered in Windows: ' 'Registrado en Windows: ') + $(if ($reg) { $reg.DisplayVersion } else { T 'no' 'no' }))
        $target = Join-Path $env:LOCALAPPDATA 'Z LAG Dock'
        $files = @('ZLagDock.exe', 'ZLagDock-settings.exe') | Where-Object { Test-Path (Join-Path $target $_) }
        Note ((T 'Files in ' 'Archivos en ') + $target + ': ' + $(if ($files) { $files -join ', ' } else { T 'none' 'ninguno' }))
        $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if ($admin) {
            Note (T 'PowerShell is running as administrator: ZLagDock installs for your user, so run the command again in a normal PowerShell window.' 'PowerShell se está ejecutando como administrador: ZLagDock se instala para tu usuario, así que vuelve a ejecutar el comando en una ventana normal de PowerShell.')
        }
        try {
            $since = (Get-Date).AddMinutes(-10)
            $hits = Get-MpThreatDetection -ErrorAction Stop | Where-Object { $_.InitialDetectionTime -gt $since -and ($_.Resources -match 'ZLagDock') }
            if ($hits) {
                Note (T 'Microsoft Defender removed a ZLagDock file just now (a known false positive of unsigned programs). Restore it in Windows Security > Virus & threat protection > Protection history, then run the command again.' 'Microsoft Defender acaba de quitar un archivo de ZLagDock (un falso positivo conocido de los programas sin firmar). Restáuralo en Seguridad de Windows > Protección antivirus y contra amenazas > Historial de protección y vuelve a ejecutar el comando.')
            }
        } catch {}
        if (Test-Path $setup) {
            $keep = Join-Path (Join-Path $env:USERPROFILE 'Downloads') (Split-Path $setup -Leaf)
            Copy-Item $setup $keep -Force -ErrorAction SilentlyContinue
            if (Test-Path $keep) { Note ((T 'The installer is in ' 'El instalador está en ') + $keep + (T ': open it to see its own message.' ': ábrelo para ver su propio mensaje.')) }
        }
    }

    # ---- download ----
    $dir = Join-Path ([IO.Path]::GetTempPath()) ("ZLagDock-install-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory $dir | Out-Null
    $setup = Join-Path $dir $asset.name
    try {
        $mb = '{0:N1} MB' -f ($asset.size / 1MB)
        Step ((T "Downloading ZLagDock $latest" "Descargando ZLagDock $latest") + " ($mb)")
        Add-Type -AssemblyName System.Net.Http
        $http = New-Object System.Net.Http.HttpClient
        $http.DefaultRequestHeaders.Add('User-Agent', 'ZLagDock-install')
        $res = $http.GetAsync($asset.browser_download_url, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).Result
        if (-not $res.IsSuccessStatusCode) { throw "HTTP $([int]$res.StatusCode)" }
        $in = $res.Content.ReadAsStreamAsync().Result
        $out = [IO.File]::Create($setup)
        $buf = New-Object byte[] 262144
        $done = 0; $total = [double]$asset.size; $shown = -1
        while (($n = $in.Read($buf, 0, $buf.Length)) -gt 0) {
            $out.Write($buf, 0, $n); $done += $n
            $pct = [int](100 * $done / [Math]::Max($total, 1))
            if ($pct -ne $shown) {
                $shown = $pct; $w = 30; $fill = [int]($w * $pct / 100)
                Write-Host ("`r    [" + ('#' * $fill) + ('.' * ($w - $fill)) + "] $pct% ") -NoNewline -ForegroundColor DarkCyan
            }
        }
        $out.Close(); $in.Close(); $http.Dispose()
        Write-Host ''
        if ($done -ne $asset.size) { throw (T 'the download was cut short' 'la descarga se ha cortado') }

        # ---- verify ----
        if ($asset.digest -match '^sha256:([0-9a-f]{64})$') {
            $hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
            if ($hash -ne $Matches[1]) { throw (T "the file doesn't match GitHub's SHA-256: not installed" 'el archivo no coincide con el SHA-256 de GitHub: no se instala') }
            Ok (T 'Checked: SHA-256 matches the release.' 'Comprobado: el SHA-256 coincide con el de la versión.')
        }

        # ---- install ----
        Step $(if ($update) { T 'Installing (ZLagDock closes and opens again)...' 'Instalando (ZLagDock se cierra y se vuelve a abrir)...' } else { T 'Installing...' 'Instalando...' })
        $flags = if ($update) { '/S /UPDATE /R' } else { '/S /R' }
        $p = Start-Process $setup -ArgumentList $flags -Wait -PassThru
        # The uninstall key is the installer's last step: give it a moment if it isn't there yet.
        for ($i = 0; $i -lt 20; $i++) {
            $now = Get-ItemProperty $Key -ErrorAction SilentlyContinue
            if ($now -and $now.DisplayVersion -eq $latest) { break }
            Start-Sleep -Milliseconds 500
        }
        if ($p.ExitCode -ne 0 -or -not $now -or $now.DisplayVersion -ne $latest) {
            $failed = $p.ExitCode
            throw (T 'the installer did not finish the install' 'el instalador no ha terminado la instalación')
        }
        if (-not $current) {
            # What the installer's "Run ZLagDock when Windows starts" box does (checked by default).
            $exe = Join-Path ([string]$now.InstallLocation).Trim('"') 'ZLagDock.exe'
            Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' 'Z LAG Dock' "`"$exe`" --autostart"
            # The proxy shim: Explorer loads it at shell start and it starts the dock at once.
            $shimDll = Join-Path (Split-Path $exe) 'ZLagDockShim.dll'
            if (Test-Path $shimDll) {
                $clsid = '{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}'
                # Explorer's shell service object: its own key (name + AutoStart), the
                # delay-load list, and the COM class it creates the object through.
                $sso = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid"
                if (Test-Path "$sso\InprocServer32") { Remove-Item "$sso\InprocServer32" -Recurse -Force }
                New-Item $sso -Force | Out-Null
                Set-ItemProperty $sso '(Default)' 'Z LAG Dock'
                New-ItemProperty $sso -Name AutoStart -Value '' -PropertyType String -Force | Out-Null
                $com = "HKCU:\Software\Classes\CLSID\$clsid\InprocServer32"
                New-Item $com -Force | Out-Null
                Set-ItemProperty $com '(Default)' $shimDll
                Set-ItemProperty $com ThreadingModel Apartment
                $delay = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad'
                New-Item $delay -Force | Out-Null
                Set-ItemProperty $delay ZLagDock $clsid
                Set-ItemProperty $delay $clsid '' 
            }
        }
        Write-Host ''
        if ($update) {
            Ok (T "ZLagDock $latest is installed. Settings and pins are as you left them." "ZLagDock $latest está instalado. Tus ajustes y anclados siguen igual.")
        } else {
            Ok (T "ZLagDock $latest is installed and running: it's your new taskbar." "ZLagDock $latest está instalado y abierto: es tu nueva barra de tareas.")
            Note (T 'Right-click the bar > Settings to pick a design. It starts with Windows.' 'Clic derecho en la barra > Configuración para elegir un diseño. Se abre al iniciar Windows.')
        }
        Note (T 'Uninstall: Settings > Apps, or run this command again.' 'Desinstalar: Configuración > Aplicaciones, o vuelve a ejecutar este comando.')
    } catch {
        Write-Host ''
        Fail ((T 'Install failed: ' 'No se ha podido instalar: ') + $_.Exception.Message)
        if ($null -ne $failed) { Why $failed $setup }
    } finally {
        Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host ''
} $Stable.IsPresent $Yes.IsPresent $Uninstall.IsPresent
