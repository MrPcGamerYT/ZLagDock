# Deletes the oldest releases of one kind, with their tags, past the `-Keep` newest versions. The
# other kind is never touched: publishing a nightly prunes nightlies, publishing a stable release
# prunes stable ones (.github/workflows/build.yml).
# See what it would delete: .\scripts\prune-releases.ps1 -Kind nightly -Keep 7 -WhatIf
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)] [ValidateSet("nightly", "stable")] [string] $Kind,
    [Parameter(Mandatory)] [ValidateRange(1, 100)] [int] $Keep,
    [string] $Repo = "MrPcGamerYT/ZLagDock"
)
$ErrorActionPreference = "Stop"

$pre = $Kind -eq "nightly"
$json = gh release list -R $Repo -L 1000 --json tagName,isPrerelease,isDraft
if ($LASTEXITCODE) { throw "couldn't list the releases" }
# By version, not by date; anything not tagged vX.Y.Z or vX.Y.Z-nightly.N isn't ours to delete.
$old = @($json | ConvertFrom-Json |
    Where-Object { -not $_.isDraft -and $_.isPrerelease -eq $pre -and $_.tagName -match '^v\d+\.\d+\.\d+(-nightly\.\d+)?$' } |
    Sort-Object { [version] ($_.tagName.Substring(1) -replace '-nightly\.', '.') } -Descending | Select-Object -Skip $Keep)

foreach ($r in $old) {
    if (-not $PSCmdlet.ShouldProcess("$Kind release $($r.tagName)", "Delete")) { continue }
    # Asked again: a nightly may have been made a stable release since the list.
    $now = gh release view $r.tagName -R $Repo --json isPrerelease | ConvertFrom-Json
    if ($LASTEXITCODE -or $now.isPrerelease -ne $pre) { "Kept $($r.tagName): it's no longer a $Kind release"; continue }
    gh release delete $r.tagName -R $Repo --yes --cleanup-tag
    if ($LASTEXITCODE) { throw "couldn't delete $($r.tagName)" }
    "Deleted $($r.tagName)"
}
