# Compiles Z LAG Dock with the C# compiler that ships with Windows.
# -Version stamps the real software version into the EXE (the release
# workflow passes the version typed into its textbox here). Without
# -Version it defaults to 6.0.0, the value compiled directly from src\zlag_version.cs in hand builds.
param([string]$Output = (Join-Path $PSScriptRoot 'ZLagDock.exe'), [string]$Version = '', [string]$HostedDll = '', [string]$LoaderExe = '')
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
    # UI Automation lives beside the runtime on most machines, but not
    # everywhere (some images keep it only in the GAC): search the
    # runtime directory, both framework folders, the GAC and the
    # reference assemblies, and fail loudly listing the searched paths.
    $searchDirs = @(
        [System.Runtime.InteropServices.RuntimeEnvironment]::GetRuntimeDirectory(),
        (Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319'),
        (Join-Path $env:SystemRoot 'Microsoft.NET\Framework\v4.0.30319'),
        (Join-Path $env:SystemRoot 'Microsoft.NET\assembly\GAC_MSIL'),
        (Join-Path ${env:ProgramFiles(x86)} 'Reference Assemblies\Microsoft\Framework\.NETFramework\v4.8'),
        (Join-Path ${env:ProgramFiles(x86)} 'Reference Assemblies\Microsoft\Framework\.NETFramework\v4.7.2')
    )
    $resolvedRefs = @()
    foreach ($reference in 'UIAutomationClient.dll', 'UIAutomationTypes.dll', 'WindowsBase.dll', 'Accessibility.dll') {
        $hit = $null
        foreach ($dir in $searchDirs) {
            $direct = Join-Path $dir $reference
            if (Test-Path -LiteralPath $direct) { $hit = $direct; break }
            $nested = Get-ChildItem -LiteralPath $dir -Recurse -Filter $reference -File -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($nested) { $hit = $nested.FullName; break }
        }
        if (-not $hit) { throw "$reference not found in any of: $($searchDirs -join '; ')" }
        [void]$options.ReferencedAssemblies.Add($hit)
        $resolvedRefs += $hit
    }
    $options.GenerateExecutable = $true
    $options.OutputAssembly = $Output
    $options.CompilerOptions = '/target:winexe /optimize /win32icon:"' + (Join-Path $PSScriptRoot 'assets\zlogo.ico') + '"'
    $sources = [string[]]@((Join-Path $PSScriptRoot 'src\zlag_dock.cs'), (Join-Path $PSScriptRoot 'src\zlag_tray.cs'), (Join-Path $PSScriptRoot 'src\zlag_notify.cs'), (Join-Path $PSScriptRoot 'src\zlag_panels.cs'), (Join-Path $PSScriptRoot 'src\zlag_start.cs'), (Join-Path $PSScriptRoot 'src\zlag_settings.cs'), (Join-Path $PSScriptRoot 'src\zlag_update.cs'), $versionFile)
    Write-Host "::notice title=stage::before-main-compile"
    $result = (New-Object Microsoft.CSharp.CSharpCodeProvider).CompileAssemblyFromFile($options, $sources)
    if ($result.Errors.HasErrors) {
        throw (($result.Errors | ForEach-Object { '{0}({1}): {2}' -f ($(if ($_.FileName) { Split-Path -Leaf $_.FileName } else { '<assembly>' })), $_.Line, $_.ErrorText }) -join "`n")
    }
    # Hosted loader: a tiny one-shot exe that injects the CLR into
    # Explorer and starts the dock there (see src/zlag_inject.cs).
    if ($LoaderExe) {
        $loaderOptions = New-Object System.CodeDom.Compiler.CompilerParameters
        foreach ($reference in 'System.dll', 'System.Core.dll') {
            [void]$loaderOptions.ReferencedAssemblies.Add($reference)
        }
        $loaderOptions.GenerateExecutable = $true
        $loaderOptions.OutputAssembly = $LoaderExe
        # winexe, not exe: the loader runs from a scheduled task at
        # sign-in and must NEVER show a console window (user report:
        # "after install a console opens"). The generated version
        # file rides along so the loader reports the real version too.
        $loaderOptions.CompilerOptions = '/target:winexe /optimize'
        Write-Host "::notice title=stage::before-loader-compile loaderExe=$LoaderExe versionFile=$versionFile"
        $loaderSources = [string[]]@((Join-Path $PSScriptRoot 'src\zlag_inject.cs'), $versionFile)
        $loaderResult = (New-Object Microsoft.CSharp.CSharpCodeProvider).CompileAssemblyFromFile($loaderOptions, $loaderSources)
        if ($loaderResult.Errors.HasErrors) {
            throw (($loaderResult.Errors | ForEach-Object { '{0}({1}): {2}' -f ($(if ($_.FileName) { Split-Path -Leaf $_.FileName } else { '<assembly>' })), $_.Line, $_.ErrorText }) -join "`n")
        }
    }
    # Hosted (in-explorer) build: the same sources plus the deskband
    # class, compiled as a COM-visible library for regasm.
    if ($HostedDll) {
        $hostOptions = New-Object System.CodeDom.Compiler.CompilerParameters
        foreach ($reference in 'System.dll', 'System.Core.dll', 'System.Drawing.dll', 'System.Windows.Forms.dll', 'System.Xml.dll') {
            [void]$hostOptions.ReferencedAssemblies.Add($reference)
        }
        foreach ($reference in $resolvedRefs) { [void]$hostOptions.ReferencedAssemblies.Add($reference) }
        $hostOptions.GenerateExecutable = $false
        $hostOptions.OutputAssembly = $HostedDll
        $hostOptions.CompilerOptions = '/target:library /optimize'
        $hostSources = [string[]]@($sources + (Join-Path $PSScriptRoot 'src\zlag_band.cs'))
        Write-Host "::notice title=stage::before-hosted-compile out=$HostedDll sources=$($hostSources.Count)"
        $hostResult = (New-Object Microsoft.CSharp.CSharpCodeProvider).CompileAssemblyFromFile($hostOptions, $hostSources)
        if ($hostResult.Errors.HasErrors) {
            throw (($hostResult.Errors | ForEach-Object { '{0}({1}): {2}' -f ($(if ($_.FileName) { Split-Path -Leaf $_.FileName } else { '<assembly>' })), $_.Line, $_.ErrorText }) -join "`n")
        }
    }
} finally {
    Remove-Item $versionFile -ErrorAction SilentlyContinue
}
