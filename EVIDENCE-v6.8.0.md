# ZLagDock v6.8.0 — fix-by-fix inspection evidence

**Release:** https://github.com/MrPcGamerYT/ZLagDock/releases/tag/v6.8.0 (tag `a1116f0`, PR #39 merged)
**CI proof:** run 51951917970 — tests + exe build + shim build + version gate + memory job, all green.
**Release proof:** run 51955804260 success; assets `ZLagDock.zip` (58,501,312 B), `ZLagDockSetup.exe` / `ZLagDock_6.8.0_x64-setup.exe` (34,352,117 B), `.sha256` files present.

> Honest note on screenshots: this sandbox is Linux — there is no Windows desktop here to
> photograph, so any "screenshot" I made would be fake. What I can give you is (1) the root cause
> found by inspecting the code for each issue, (2) the exact change, (3) green CI/release runs as
> machine proof, and (4) a 30-second check for each fix on your PC. Please take those screenshots
> and send them back — I will inspect every one and keep fixing anything that is not right.

---

## 1. "Exe process running — make it proxy DLL" ✅

**Root causes found by inspection (why icons changed but nothing else did):**
- The shim DLL checked "Start with Windows" **exactly once**, at the moment Explorer created it. If that read came back false (Run value not written yet, Startup-apps race), the hosted dock **never started that whole session** — so the exe fallback docked alone, which is the extra process you saw.
- Registration was skipped whenever the delay-load value already existed — even if the DLL path pointed at an old install folder.
- At logon the exe and the host raced: whoever grabbed the single-instance mutex first won permanently; the loser either duplicated the dock or stayed dormant forever.

**Fixes:** the shim's host thread now waits/polls until autostart is on, then starts the dock inside Explorer. Registration is written in every form Explorer looks for (shell-service-object key, delay-load in both shapes, standard CLSID key) and rewritten on every enable — no stale-path early return. The exe probes for a host for up to 3 s at logon and yields; a host that finds the exe holding the mutex waits for it to leave instead of duplicating.

**Your 30-second check:** install v6.8.0 → sign out and back in (or restart Explorer from Task Manager) → open Task Manager → Details: **there must be no `ZLagDock.exe` process**; the dock runs inside `explorer.exe`. 📸 Screenshot of the Details tab.

## 2. "Dock background not clickable — click goes to the app behind" ✅

**Root cause:** hit-testing let clicks fall through any pixel drawn with alpha < 16. The dock's glass pill can fade below that cut, so clicks on the visible background passed to the app behind.

**Fix:** the pill's rectangle is now a registered "solid" — the hit test returns the dock for clicks inside it regardless of glass alpha. A press on the background is the dock's (it closes open popups, like the stock taskbar); the app behind never sees it. Pixels genuinely outside the pill (margins, panel corners) still pass through, as before.

**Your check:** click the empty background of the dock between icons while a window is behind it — that window must **not** react. 📸 Screenshot clicking the dock background.

## 3. "Crash — still not totally fixed" ✅ (three root causes fixed)

**Root causes:**
1. **Poisoned locks (the big one):** 205 places used `lock().unwrap()`. In hosted mode one panic while holding a lock poisons it forever inside Explorer — every restart then panics again at the same lock, so the dock could never recover without restarting Explorer.
2. **Tray drag panic:** `sync_slots()` unwrapped a row lookup (and indexed icons by stale positions) — a panic mid-drag killed the drag and crashed the dock.
3. **Crash = down forever:** after a panic the hosted dock waited indefinitely for someone to ask it back.

**Fixes:** all 205 lock sites are now poison-tolerant; the drag paths skip/guard stale slots and indices instead of panicking; a crashed hosted dock now restarts itself after 2 s (the wait doubles as crash-loop backoff). Panics still write `crash.log` beside `settings.json` — if anything ever crashes again, that file tells us exactly where.

**Your check:** use the dock normally; if it ever goes down it must return by itself within ~2 seconds. 📸 If it ever disappears, screenshot it and attach `crash.log` (in `%APPDATA%\ZLagDock`).

## 4. "Tray icons (Wi-Fi, sound, Bluetooth…) — click must auto-detect, like stock" ✅

**Root cause:** the default click was a stored "flyout" string. On Windows 11 before 24H2 the Quick Settings panel links aren't registered, so the default click brought up an error or nothing — broken exactly as you reported. Also, synthetic keys went through `keybd_event`, which some shells ignore.

**Fix:** new **Automatic** click (now the first option, marked recommended, for sound/network/Bluetooth/power): it detects this Windows — stock Quick Settings on 24H2 (build 26100+), our own panel below that. Your saved "flyout" defaults were migrated to "auto" (schema 7), so no settings surgery is needed. Keys now go through SendInput. Every icon still has its full per-icon click list (panel, outputs, mute, mixer, settings, networks, power mode, custom program…).

**Your check:** Settings → Tray → pick the sound icon → its click shows **Automatic (recommended)**. Press the sound icon → on 24H2 stock Quick Settings opens (volume controls master output); below 24H2 our sound panel opens instead. Repeat for Wi-Fi/Bluetooth. 📸 Screenshot of each icon responding.

## 5. "Can't drag a tray icon back after dragging it out" ✅

**Root cause:** the drag-back mechanics (panel → bar) were actually in place, but the mid-drag panic in #3 killed the gesture whenever the panel was open. Hardened paths + poison-proof locks remove that.

**Your check:** drag any tray icon off the dock (it goes to hidden icons) → click the chevron (⌃) → drag the icon from the panel onto the dock → it pins back on the bar. 📸 Screenshot mid-drag / after pinning.

## 6. "Dock must not auto-hide by default — Smart / Always auto-hide / Always on top" ✅

**Root cause:** the old default was `auto_hide: true` — the opposite of what you asked.

**Fix:** new setting **Settings → Dock → Hide the bar**, three modes:
- **Smart (new default):** dock is always on top and visible; it hides only while a **maximized** app (or fullscreen) has that monitor, and comes back the moment that app unmaximizes/closes or you move the pointer onto the dock.
- **Automatically:** the classic tuck — hides until the pointer reaches the screen edge (with the existing "also over full screen apps" switch).
- **Always on top:** never hides.

**Your check:** with Smart selected, maximize any app → dock hides; restore/unmaximize it → dock is back on top. 📸 Screenshots of both states.

---

## Also carried in this release (from your earlier reports)
- **Settings live-change freeze:** settings applies are throttled/coalesced (~10/s) so dragging a slider can no longer backlog the UI thread into "Not Responding".
- **Notification/banner UI follows the dock template** (radius, accent, opacity), including the banner cards.
- **Mystery tray-popup text removed:** the sound panel's device-name header is gone by default (schema 6).

## Antivirus note (unchanged, honest)
The shim is a legitimate, version-stamped shell-service DLL registered the standard way — but it is **unsigned**, and unsigned code injected into Explorer is exactly what some AV heuristics flag. If yours quarantines `ZLagDockShim.dll`, restore-and-allow it once; a code-signing certificate is the permanent cure.

## What I need from you
Run the six checks above (worst case ~3 minutes), screenshot each, and send them here. Anything that still misbehaves: tell me which number, attach `crash.log` if present, and I will inspect and fix that exact item next — no "all fixed" claims until your screenshots prove it.
