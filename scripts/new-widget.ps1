# Scaffolds a widget type: `.\scripts\new-widget.ps1 <kind> ["English name"] ["Nombre en español"] [-DryRun]`.
# Copies scripts/widget-template/ into the dock (Rust, Slint, options) and registers it by patching
# the registries at their `new-widget:` anchors. All-or-nothing: every anchor is checked before
# anything is written. See docs/architecture.md, "Cómo añadir un widget". Windows PowerShell 5.1 or
# PowerShell 7.
param(
    [Parameter(Position = 0)][string]$Kind,
    [Parameter(Position = 1)][string]$En,
    [Parameter(Position = 2)][string]$Es,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tpl = Join-Path $PSScriptRoot 'widget-template'
$utf8 = New-Object System.Text.UTF8Encoding $false

function Stop-Scaffold([string]$msg) {
    [Console]::Error.WriteLine("new-widget: $msg")
    exit 1
}
function Get-Path([string]$rel) { Join-Path $root $rel }
function Read-Text([string]$file) { [IO.File]::ReadAllText($file, $utf8) }

if (-not $Kind) { Stop-Scaffold 'usage: .\scripts\new-widget.ps1 <kind> ["English name"] ["Nombre en español"] [-DryRun]' }
if ($Kind -cnotmatch '^[a-z][a-z0-9]*$') { Stop-Scaffold "`"$Kind`" is not a valid kind: lowercase letters and digits, starting with a letter" }
# The kind is also a Rust module name.
$reserved = 'as async await break const continue crate default do dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true try type unsafe use where while yield opts util shared options schema' -split ' '
if ($reserved -contains $Kind) { Stop-Scaffold "`"$Kind`" is a reserved word or an existing module name: pick another kind" }

$Cap = $Kind.Substring(0, 1).ToUpper() + $Kind.Substring(1)
if (-not $En) { $En = $Cap }
if (-not $Es) { $Es = $Cap }

foreach ($f in @("apps/dock/src/widgets/$Kind.rs", "apps/dock/src/widgets/$Kind", "apps/dock/src/widgets/options/$Kind.json")) {
    if (Test-Path (Get-Path $f)) { Stop-Scaffold "`"$Kind`" already exists ($f)" }
}

function Format-Template([string]$s) { $s.Replace('__kind__', $Kind).Replace('__Kind__', $Cap).Replace('__en__', $En).Replace('__es__', $Es) }

# ---- New files: template -> destination ----
$creates = @(
    @{ from = '__kind__.rs'; to = "apps/dock/src/widgets/$Kind.rs" },
    @{ from = '__kind__.slint'; to = "apps/dock/ui/widgets/$Kind.slint" },
    @{ from = 'options.json'; to = "apps/dock/src/widgets/options/$Kind.json" }
) | ForEach-Object { @{ to = $_.to; text = (Format-Template (Read-Text (Join-Path $tpl $_.from))) } }

# ---- Patches: each returns the new text of a file, or throws when its anchor is missing ----
function Get-Eol([string]$text) { if ($text.Contains("`r`n")) { "`r`n" } else { "`n" } }
# One list (the comma stops PowerShell unrolling it into strings).
function Split-Lines([string]$text) { , [System.Collections.Generic.List[string]]($text -split '\r?\n') }

# Insert `line` right before the line whose trimmed content is `anchor`, keeping the file's EOL.
function Add-Before([string]$text, [string]$anchor, [string]$line) {
    $lines = Split-Lines $text
    $i = $lines.FindIndex({ param($l) $l.Trim() -eq $anchor })
    if ($i -lt 0) { throw "anchor `"$anchor`" not found" }
    $lines.Insert($i, $line)
    $lines -join (Get-Eol $text)
}

$rs = { param($s) $s.Replace('\', '\\').Replace('"', '\"') }
$icon = 'M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z'
$viewArgs = 'width: root.width; height: root.height; d: root.d; fg: root.fg; accent: root.accent; icon: root.icon; top: root.top; hot: root.hot; button: root.button;'
$popArgs = 'x: Fl.pad-x; y: Fl.pad-y; width: root.width - 2 * Fl.pad-x; height: root.height - 2 * Fl.pad-y; d: root.d; accent: root.accent; action(id, v) => { root.action(id, v); }'

$patches = @(
    @{
        file = 'apps/dock/src/widgets/mod.rs'
        fn = {
            param($t)
            $t = Add-Before $t '// new-widget: mods end' "mod $Kind;"
            Add-Before $t '// new-widget: TYPES end' "    WidgetType { kind: `"$Kind`", en: `"$(& $rs $En)`", es: `"$(& $rs $Es)`", icon: `"$icon`", new: ${Kind}::new, demo: ${Kind}::demo },"
        }
    },
    @{
        file = 'apps/dock/ui/widgets/mod.slint'
        fn = {
            param($t)
            $t = Add-Before $t '// new-widget: imports end' "import { ${Cap}View, ${Cap}Pop } from `"$Kind.slint`";"
            $t = Add-Before $t '// new-widget: views end' "    if d.kind == `"$Kind`": ${Cap}View { $viewArgs }"
            Add-Before $t '// new-widget: pops end' "    if d.kind == `"$Kind`": ${Cap}Pop { $popArgs }"
        }
    },
    @{
        file = 'crates/core/src/settings.rs'
        fn = {
            param($t)
            $lines = Split-Lines $t
            $start = $lines.FindIndex({ param($l) $l -match 'pub const WIDGET_TYPES\b' })
            if ($start -lt 0) { throw 'the `pub const WIDGET_TYPES … = [ … ];` line not found' }
            $close = -1
            for ($j = $start; $j -lt $lines.Count; $j++) {
                if ($lines[$j] -match '\];') { $close = $j; break }
            }
            if ($close -lt 0) { throw 'the `pub const WIDGET_TYPES … = [ … ];` line not found' }
            $indent = '    '
            for ($j = $start + 1; $j -lt $close; $j++) {
                if ($lines[$j].Trim() -ne '' -and $lines[$j].Trim() -notmatch '^\]') {
                    $indent = ($lines[$j] -replace '\S.*$', '')
                    break
                }
            }
            $prev = $close - 1
            while ($prev -gt $start -and $lines[$prev].Trim() -eq '') { $prev-- }
            if ($prev -gt $start -and $lines[$prev].Trim() -ne '' -and -not $lines[$prev].Trim().EndsWith(',')) {
                $lines[$prev] = $lines[$prev].TrimEnd() + ','
            }
            $lines.Insert($close, "$indent`"$Kind`",")
            $lines -join (Get-Eol $t)
        }
    }
)

# Dev fixture (optional): a ready-made instance for the dev dock with one of every widget
# (`cargo run -p zlagdock-dock --profile quick -- --dev-overlay --config-dir apps/dock/dev/widgets`).
$fixture = 'apps/dock/dev/widgets/settings.json'
if (Test-Path (Get-Path $fixture)) {
    $patches += @{
        file = $fixture
        fn = {
            param($t)
            $lines = Split-Lines $t
            $i = $lines.FindIndex({ param($l) $l.Trim() -eq '"widgets": [' })
            if ($i -lt 0) { throw 'no `"widgets": [` line' }
            $pad = ($lines[$i] -replace '\S.*$', '') + '  '
            $empty = $lines[$i + 1].Trim().StartsWith(']')
            $new = @("$pad{", "$pad  `"id`": `"$Kind-dev`",", "$pad  `"type`": `"$Kind`",", "$pad  `"place`": `"bubble`",", "$pad  `"opts`": {}", ("$pad}" + $(if ($empty) { '' } else { ',' })))
            $lines.InsertRange($i + 1, [string[]]$new)
            $lines -join (Get-Eol $t)
        }
    }
}

# ---- Check every anchor first, then write ----
$patched = @()
$problems = @()
foreach ($p in $patches) {
    try {
        $patched += @{ to = $p.file; text = (& $p.fn (Read-Text (Get-Path $p.file))) }
    } catch {
        $problems += "$($p.file): $($_.Exception.Message)"
    }
}
if ($problems.Count) { Stop-Scaffold ("cannot register the widget, nothing was written:`n  - " + ($problems -join "`n  - ")) }

$head = if ($DryRun) { 'new-widget (dry run)' } else { 'new-widget' }
Write-Output "${head}: `"$Kind`" -> $Cap, `"$En`" / `"$Es`"`n"
if (-not $DryRun) {
    foreach ($f in $creates) {
        $to = Get-Path $f.to
        [void](New-Item -ItemType Directory -Force (Split-Path -Parent $to))
        [IO.File]::WriteAllText($to, $f.text, $utf8)
    }
    foreach ($f in $patched) { [IO.File]::WriteAllText((Get-Path $f.to), $f.text, $utf8) }
}
Write-Output $(if ($DryRun) { 'Would create:' } else { 'Created:' })
foreach ($f in $creates) { Write-Output "  + $($f.to)" }
Write-Output $(if ($DryRun) { 'Would patch:' } else { 'Patched:' })
foreach ($f in $patched) { Write-Output "  ~ $($f.to)" }
Write-Output @"

Next:
  1. apps/dock/src/widgets/$Kind.rs            what the card shows (options -> data)
  2. apps/dock/ui/widgets/$Kind.slint          how it is drawn
  3. apps/dock/src/widgets/options/$Kind.json  its options (the dock and Settings' editors read it)
  Then its editor in Settings (apps/dock/src/popups/quick/). Try it on the dev dock (--config-dir
  apps/dock/dev/widgets) and run ``cargo test -p zlagdock-core -p zlagdock-dock`` before committing.
"@
