# A release's notes: the lines added to CHANGELOG.md since `-From`, by section, then the download
# with its SHA-256. CI writes them (build.yml): a nightly's since the release before it, a stable
# one's since the last stable.
# Try it: .\scripts\release-notes.ps1 -From v0.4.348 -Version 0.5.0 -Channel stable
param(
    [Parameter(Mandatory)] [string] $From,
    [Parameter(Mandatory)] [string] $Version,
    [ValidateSet("nightly", "stable")] [string] $Channel = "nightly",
    [string] $Repo = "MrPcGamerYT/ZLagDock",
    # The installer's file name and hash (no download section without them).
    [string] $Setup,
    [string] $Sha256,
    [string] $Out
)
$ErrorActionPreference = "Stop"

$base = git rev-parse --short "$From^{commit}"
if ($LASTEXITCODE) { throw "no $From here: fetch the tags" }

# "section`tline" for each entry of a changelog.
function Get-Entries([string[]] $lines) {
    $section = ""
    foreach ($l in $lines) {
        if ($l -match "^### (.+?)\s*$") { $section = $Matches[1] }
        elseif ($l -match "^- ") { "$section`t$($l.TrimEnd())" }
    }
}

# A release from before the changelog has none: everything in it is new.
# (ls-tree prints nothing for a path a ref lacks; git show would write to stderr.)
$old = @(if (git ls-tree --name-only $From -- CHANGELOG.md) { Get-Entries (git show "${From}:CHANGELOG.md") })
$new = @(Get-Entries (Get-Content CHANGELOG.md -Encoding UTF8) | Where-Object { $old -cnotcontains $_ })

$url = "https://github.com/$Repo"
$md = New-Object System.Collections.Generic.List[string]
if ($Channel -eq "nightly") {
    $md.Add("> [!NOTE]")
    $md.Add("> This is a preview build, published automatically from ``main``. To get these in Z LAG Dock, choose **Preview** in Settings > General > Updates. For everyday use, get the [latest stable release]($url/releases/latest).")
    $md.Add("")
}
foreach ($s in "New", "Improved", "Fixed") {
    $of = @($new | Where-Object { $_.StartsWith("$s`t") } | ForEach-Object { $_.Substring($s.Length + 1) })
    if ($of.Count) {
        $md.Add("## $s")
        $md.Add("")
        $of | ForEach-Object { $md.Add($_) }
        $md.Add("")
    }
}
if (-not $new.Count) {
    $md.Add("Maintenance build: nothing changes in how you use Z LAG Dock.")
    $md.Add("")
}
if ($Setup) {
    $md.Add("## Download")
    $md.Add("")
    $md.Add("| Windows 10 and 11 (x64) | SHA-256 |")
    $md.Add("| --- | --- |")
    $md.Add("| [$Setup]($url/releases/download/v$Version/$Setup) | ``$($Sha256.ToLower())`` |")
    $md.Add("")
    $md.Add("Already on Z LAG Dock? It updates from Settings > General > Updates.")
    $md.Add("")
}
# By commit: an old nightly's tag goes away with it.
$md.Add("**Full changelog**: [$From...v$Version]($url/compare/$base...$(git rev-parse --short HEAD))")

$text = $md -join "`n"
if ($Out) { [IO.File]::WriteAllText([IO.Path]::GetFullPath([IO.Path]::Combine($PWD.ProviderPath, $Out)), $text, (New-Object Text.UTF8Encoding $false)) } else { $text }
