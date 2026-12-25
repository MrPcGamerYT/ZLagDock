# Builds ZLagDockSetup.exe: the whole dock in one file.
# -Version is passed to build.ps1 and stamped into both executables, so the
# installer and the dock it installs report the same real software version.
param([string]$Version = '6.0.0')
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
# The hosted DLL and loader are built prebuilt (and stamped with the
# same version), so install never has to rebuild them unstamped: an
# unstamped rebuild reported 6.0.0 forever and the updater offered
# the already-installed version as "new" on every check.
./build.ps1 -Version $Version -HostedDll (Join-Path $PSScriptRoot 'ZLagDockHost.dll') -LoaderExe (Join-Path $PSScriptRoot 'ZLagDockLoader.exe')
$payload = Join-Path $PSScriptRoot 'payload.zip'
Remove-Item $payload -ErrorAction SilentlyContinue
Compress-Archive -Path ZLagDock.exe, ZLagDockHost.dll, ZLagDockLoader.exe, assets, install.ps1, build.ps1, dock_policy.ps1, src -DestinationPath $payload

# Stamp the setup executable with the version build.ps1 actually produced.
$stamped = [string](Get-Item .\ZLagDock.exe).VersionInfo.FileVersion
if (-not $stamped) {
    $fallback = ((($Version.Trim() -replace '^v', '') -split '[-+]')[0])
    $pieces = @($fallback -split '\.' | ForEach-Object { [long]$_ })
    while ($pieces.Count -lt 4) { $pieces += 0 }
    $stamped = ($pieces -join '.')
}
$stampedParts = $stamped -split '\.'
$informational = if ($stampedParts.Count -ge 4 -and $stampedParts[3] -eq '0') { ($stampedParts[0..2] -join '.') } else { $stamped }
$setupVersionFile = Join-Path $env:TEMP ('zlag-setup-version-' + [guid]::NewGuid().ToString('N') + '.cs')
try {
    Set-Content -LiteralPath $setupVersionFile -Encoding Ascii -Value @(
        'using System.Reflection;',
        '[assembly: AssemblyTitle("Z LAG Dock Setup")]',
        '[assembly: AssemblyProduct("Z LAG Dock")]',
        '[assembly: AssemblyCompany("Z LAG")]',
        ('[assembly: AssemblyVersion("{0}")]' -f $stamped),
        ('[assembly: AssemblyFileVersion("{0}")]' -f $stamped),
        ('[assembly: AssemblyInformationalVersion("{0}")]' -f $informational)
    )
    $options = New-Object System.CodeDom.Compiler.CompilerParameters
    foreach ($reference in 'System.dll', 'System.Windows.Forms.dll', 'System.IO.Compression.dll', 'System.IO.Compression.FileSystem.dll') {
        [void]$options.ReferencedAssemblies.Add($reference)
    }
    $options.GenerateExecutable = $true
    $options.OutputAssembly = Join-Path $PSScriptRoot 'ZLagDockSetup.exe'
    $options.CompilerOptions = '/target:winexe /optimize /win32manifest:"{0}" /resource:"{1}",payload.zip' -f (Join-Path $PSScriptRoot 'setup\setup.manifest'), $payload
    $options.CompilerOptions += ' /win32icon:"{0}"' -f (Join-Path $PSScriptRoot 'assets\zlogo.ico')
    $setupSources = [string[]]@((Join-Path $PSScriptRoot 'setup\setup.cs'), $setupVersionFile)
    $result = (New-Object Microsoft.CSharp.CSharpCodeProvider).CompileAssemblyFromFile($options, $setupSources)
    if ($result.Errors.HasErrors) { throw (($result.Errors | ForEach-Object { $_.ErrorText }) -join "`n") }
} finally {
    Remove-Item $setupVersionFile -ErrorAction SilentlyContinue
}
Remove-Item $payload
