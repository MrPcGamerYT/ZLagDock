# Compiles Z LAG Dock with the C# compiler that ships with Windows.
# -Version stamps the real software version into the EXE (the release
# workflow passes the version typed into its textbox here). Without
# -Version it defaults to 6.0.0, the value compiled directly from src\zlag_version.cs in hand builds.
param([string]$Output = (Join-Path $PSScriptRoot 'ZLagDock.exe'), [string]$Version = '')
$ErrorActionPreference = 'Stop'

function Normalize-Version {
    param([string]$Value)
    $text = ($Value.Trim() -replace '^v', '')
    $text = (($text -split '[-+]')[0]).Trim()
    if ($text -notmatch '^\d+(\.\d+){0,3}$') { throw "Version '$Value' must look like 1.2, 1.2.3 or v1.2.3.4." }
    $parts = @($text -split '\.' | ForEach-Object { [long]$_ })
    foreach ($part in $parts) {
        if ($part -lt 0 -or $part -gt 65535) { throw "Version part $part in '$Value' is too large (max 65535)." }
    }
    while ($parts.Count -lt 4) { $parts += 0 }
    return ($parts -join '.')
}

if (-not $Version) { $Version = '6.0.0' }
$assemblyVersion = Normalize-Version $Version
$versionParts = $assemblyVersion -split '\.'
$informational = if ($versionParts[3] -eq '0') { ($versionParts[0..2] -join '.') } else { $assemblyVersion }

# Generated instead of compiling src\zlag_version.cs (same attributes, this
# version): compiling both would duplicate every assembly attribute.
$versionFile = Join-Path $env:TEMP ('zlag-version-' + [guid]::NewGuid().ToString('N') + '.cs')
try {
    Set-Content -LiteralPath $versionFile -Encoding Ascii -Value @(
        'using System.Reflection;',
        '[assembly: AssemblyTitle("Z LAG Dock")]',
        '[assembly: AssemblyProduct("Z LAG Dock")]',
        '[assembly: AssemblyCompany("Z LAG")]',
        ('[assembly: AssemblyVersion("{0}")]' -f $assemblyVersion),
        ('[assembly: AssemblyFileVersion("{0}")]' -f $assemblyVersion),
        ('[assembly: AssemblyInformationalVersion("{0}")]' -f $informational)
    )
    $options = New-Object System.CodeDom.Compiler.CompilerParameters
    foreach ($reference in 'System.dll', 'System.Core.dll', 'System.Drawing.dll', 'System.Windows.Forms.dll', 'System.Xml.dll') {
        [void]$options.ReferencedAssemblies.Add($reference)
    }
    # UI Automation lives beside the runtime; reference it by full path
    # (a bare name does not always resolve through CodeDom).
    foreach ($reference in 'UIAutomationClient.dll', 'UIAutomationTypes.dll') {
        [void]$options.ReferencedAssemblies.Add((Join-Path ([System.Runtime.InteropServices.RuntimeEnvironment]::GetRuntimeDirectory()) $reference))
    }
    $options.GenerateExecutable = $true
    $options.OutputAssembly = $Output
    $options.CompilerOptions = '/target:winexe /optimize /win32icon:"' + (Join-Path $PSScriptRoot 'assets\zlogo.ico') + '"'
    $sources = [string[]]@((Join-Path $PSScriptRoot 'src\zlag_dock.cs'), (Join-Path $PSScriptRoot 'src\zlag_tray.cs'), (Join-Path $PSScriptRoot 'src\zlag_notify.cs'), (Join-Path $PSScriptRoot 'src\zlag_start.cs'), (Join-Path $PSScriptRoot 'src\zlag_settings.cs'), (Join-Path $PSScriptRoot 'src\zlag_update.cs'), $versionFile)
    $result = (New-Object Microsoft.CSharp.CSharpCodeProvider).CompileAssemblyFromFile($options, $sources)
    if ($result.Errors.HasErrors) {
        throw (($result.Errors | ForEach-Object { '{0}({1}): {2}' -f ($(if ($_.FileName) { Split-Path -Leaf $_.FileName } else { '<assembly>' })), $_.Line, $_.ErrorText }) -join "`n")
    }
} finally {
    Remove-Item $versionFile -ErrorAction SilentlyContinue
}
