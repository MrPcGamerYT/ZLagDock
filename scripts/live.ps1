# Runs Z LAG Dock with the interface (ui/*.slint) read from disk instead of compiled in: a change there
# needs no build at all, and one in Rust builds without optimizing the dock. Only to look at a
# change; it draws slower than a normal build.
#   .\scripts\live.ps1 --settings widgets
#   .\scripts\live.ps1 --dev-overlay --config-dir apps/dock/dev/widgets
#   .\scripts\live.ps1 -Test shots --ignored     a test instead
[CmdletBinding(PositionalBinding = $false)]
param([string] $Test, [Parameter(ValueFromRemainingArguments)] [string[]] $Rest)
$fast = "-p", "zlagdock-dock", "--profile", "quick", "--features", "live", "--config", "profile.quick.package.zlagdock-dock.opt-level=0", "--config", "profile.quick.package.zlagdock-ui.opt-level=0"
$env:SLINT_LIVE_PREVIEW = "1"
try { if ($Test) { cargo test @fast $Test -- @Rest } else { cargo run @fast -- @Rest } }
finally { Remove-Item Env:SLINT_LIVE_PREVIEW }
