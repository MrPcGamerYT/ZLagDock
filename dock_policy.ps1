# While Z LAG Dock is installed, Windows' own taskbar, Start and notification
# settings are hidden: the dock's Control Panel page is the only place to
# configure the shell. -Remove undoes it.
param([switch]$Remove)
$ErrorActionPreference = 'Continue'
$policy = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer'
$blocked = "$policy\DisallowCpl"
$pages = 'taskbar', 'personalization-start', 'personalization-start-places', 'notifications'
if (-not (Test-Path $policy)) { New-Item -Path $policy -Force | Out-Null }

# Settings app pages. Anything else already hidden stays hidden.
$value = [string](Get-ItemProperty $policy -ErrorAction SilentlyContinue).SettingsPageVisibility
if (-not $value -or $value -like 'hide:*') {
    $hidden = @(($value -replace '^hide:', '') -split ';' | Where-Object { $_ -and $pages -notcontains $_ })
    if (-not $Remove) { $hidden += $pages }
    if ($hidden) { Set-ItemProperty $policy SettingsPageVisibility ('hide:' + ($hidden -join ';')) -Type String -Force }
    else { Remove-ItemProperty $policy SettingsPageVisibility -ErrorAction SilentlyContinue }
}

# Taskbar properties and the classic Control Panel item.
if ($Remove) {
    Remove-ItemProperty $policy NoSetTaskbar -ErrorAction SilentlyContinue
    Remove-ItemProperty $blocked ZLagTaskbar -ErrorAction SilentlyContinue
    if (-not (Get-Item $blocked -ErrorAction SilentlyContinue).Property) {
        Remove-Item $blocked -ErrorAction SilentlyContinue
        Remove-ItemProperty $policy DisallowCpl -ErrorAction SilentlyContinue
    }
} else {
    if (-not (Test-Path $blocked)) { New-Item -Path $blocked -Force | Out-Null }
    Set-ItemProperty $policy NoSetTaskbar 1 -Type DWord -Force
    Set-ItemProperty $policy DisallowCpl 1 -Type DWord -Force
    Set-ItemProperty $blocked ZLagTaskbar 'Microsoft.Taskbar' -Type String -Force
}
