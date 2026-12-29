//! The Windows key alone opens Z LAG Dock's Start menu (any `startMenu` but "windows"). A low-level
//! keyboard hook on a thread of its own (`sync`: its loop pumps messages, which LL hooks need)
//! watches the two Win keys: a press and release with no other key in between is ours. Windows' Start is kept shut
//! the usual way: the real Win-up is swallowed and re-sent after a dummy key (VK 0xE8, unassigned),
//! so the shell sees "Win + something" and does nothing. Win+<key> combos pass untouched.
//! Ctrl+Esc, Windows' other key for Start, is ours the same way (swallowed whole).
//!
//! Z LAG Dock's own synthetic keys pass untouched: they carry `apps::SENT` (our dummy/Win-up, and
//! `apps::start_menu()`'s Win press, the "Open Windows Start" path, which must still reach
//! Windows). Any other injected key is somebody typing: a remote desktop program, an on-screen
//! keyboard and a key remapper all type that way, and their Win is as much a Win as a keyboard's
//! (taken for Windows' own, it opened Windows' Start).
//!
//! Where the hook doesn't get the key or can't replace it (an elevated window in front) Windows'
//! Start does come up: it is shut (`apps::replace_start`) and Z LAG Dock's opens.
//!
//! The charms bar (`charms`, popups/charms.rs) adds Win+C, and Z LAG Dock's notifications panel
//! (`notifyPanel`) Win+N: while that option is on, the C of a
//! Win+C is swallowed (Windows' own Win+C never sees it) and asks for the bar; the Win-up that ends
//! the combo is replaced the same way as a tap's, so Windows' Start doesn't open for a Win whose
//! partner key it never saw. With only the charms on (no Z LAG Dock Start style) a lone Win tap passes
//! untouched: Windows' Start works as always.
//!
//! Win+1 to Win+9 and Win+0 (`winNumbers`) are the bar's first ten buttons, taken the same way: with Windows'
//! taskbar hidden, Windows would open what's pinned to that one.
//!
//! The volume keys (`osdVolume`, popups/osd.rs): while that option is on, Mute / Volume down / Volume
//! up are swallowed (down, its repeats and up) and counted; the loop changes the volume itself and
//! shows Z LAG Dock's indicator (`take_volume`). Windows never sees them, so its own indicator doesn't
//! show on top of ours.
//!
//! Space on a player (a preview's media row, the media widget's card or panel): while the pointer is
//! on one, Space is swallowed (down, repeats, up) and plays or pauses it (`take_space`); anywhere
//! else it types as always.
//!
//! Alt+Tab (`altTab`, popups/switcher.rs): while that option is on, the Tab of an Alt+Tab is swallowed
//! (Windows' own never sees it) and, until Alt is let go, so is everything typed ([`Switch`]); the
//! loop reads what was asked ([`take_tabs`]). Alt itself passes, with a dummy key after it so the app
//! in front doesn't open its menu for an Alt pressed alone.
// Safety / AV note: installed only while Z LAG Dock's bar stands in for Windows' taskbar and Win+1 is its, a Z LAG Dock Start style is selected, the charms bar or Z LAG Dock's notifications panel is on,
// Z LAG Dock takes the volume keys the pointer is on a player or Z LAG Dock's Alt+Tab is on, removed otherwise. It reads vkCode and flags,
// keeps a few booleans and counters, stores and logs no keys. What's typed is read only while Z LAG Dock's
// Alt+Tab is on screen, for its search.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use zlagdock_core::shell::apps::{SENT, is_own, replace_start};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK, MapVirtualKeyExW, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KBDLLHOOKSTRUCT, KillTimer, LLKHF_INJECTED, LLKHF_UP, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_QUIT, WM_TIMER,
};

/// The hook's thread (`sync`), 0 while there's none.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// How often that thread installs a fresh hook.
const REHOOK_MS: u32 = 30_000;
/// A Win key is down (pressed while hooked).
static WIN: AtomicBool = AtomicBool::new(false);
/// Another key went down while it was.
static COMBO: AtomicBool = AtomicBool::new(false);
/// Win was tapped alone: the loop toggles the menu (`take`).
static TAPPED: AtomicBool = AtomicBool::new(false);
/// A Z LAG Dock Start style is selected: a lone Win tap is ours.
static START_ON: AtomicBool = AtomicBool::new(false);
/// The dock has shown the Start-style picker (Settings) since it last started: a lone Win tap is blocked until then on a fresh install.
static FIRST_RUN_START_BLOCKED: AtomicBool = AtomicBool::new(false);
/// A Win+letter that's ours while its option is on.
struct Combo {
    vk: u32,
    on: AtomicBool,
    /// The letter (swallowed) is down: its auto-repeats and its release are swallowed too.
    held: AtomicBool,
    /// It was pressed: the loop opens or closes what it opens.
    asked: AtomicBool,
}

impl Combo {
    const fn new(vk: u32) -> Self {
        Combo { vk, on: AtomicBool::new(false), held: AtomicBool::new(false), asked: AtomicBool::new(false) }
    }
}

/// Win+C, the charms bar's, and Win+N, the notifications panel's.
static CHARMS: Combo = Combo::new(0x43);
static NOTES: Combo = Combo::new(0x4E);
/// Win+1 to Win+9 and Win+0, the bar's buttons.
static NUMBERS: [Combo; 10] = [Combo::new(0x31), Combo::new(0x32), Combo::new(0x33), Combo::new(0x34), Combo::new(0x35), Combo::new(0x36), Combo::new(0x37), Combo::new(0x38), Combo::new(0x39), Combo::new(0x30)];
/// One of them was pressed during this Win hold: its Win-up is swallowed and re-sent like a tap's.
static CHARMED: AtomicBool = AtomicBool::new(false);
/// Z LAG Dock takes the volume keys (`osdVolume`).
static VOL_ON: AtomicBool = AtomicBool::new(false);
/// Volume up presses minus volume down ones (repeats included) since the loop last looked.
static VOL_STEPS: AtomicI32 = AtomicI32::new(0);
/// Mute presses (not repeats) since then.
static VOL_MUTES: AtomicU32 = AtomicU32::new(0);
/// The mute key is down (its auto-repeats aren't presses).
static MUTE_HELD: AtomicBool = AtomicBool::new(false);

/// The Esc of a Ctrl+Esc of ours is down: its repeats and its release are swallowed too.
static ESC_HELD: AtomicBool = AtomicBool::new(false);

/// The pointer is on a player: Space is ours.
static SPACE_ON: AtomicBool = AtomicBool::new(false);
/// A Space of ours is down: its repeats and its release are swallowed too.
static SPACE_HELD: AtomicBool = AtomicBool::new(false);
/// Space was pressed on a player: the loop plays or pauses it (`take_space`).
static SPACE_ASKED: AtomicBool = AtomicBool::new(false);

/// Z LAG Dock's Alt+Tab is on, its Alt+key-over-Tab, its search.
static TABS_ON: AtomicBool = AtomicBool::new(false);
static TABS_SAME: AtomicBool = AtomicBool::new(false);
static TABS_FIND: AtomicBool = AtomicBool::new(false);
static SWITCH: Mutex<Switch> = Mutex::new(Switch { open: false, stay: false, held: [0; 4] });
/// What the keys asked of it since the loop last looked.
static TABS: Mutex<Vec<Tab>> = Mutex::new(Vec::new());

/// What a key asks of Z LAG Dock's Alt+Tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    /// Open it, or go on to the next window (1) or the one before (-1).
    Step(i32),
    /// The same through the windows of one app.
    Same(i32),
    Arrow(i32, i32),
    /// A letter for its search, and the last one off.
    Type(char),
    Erase,
    /// Close the window picked.
    Shut,
    /// Go to the window picked.
    Pick,
    Cancel,
}

/// A key's press or release, and what's held with it.
#[derive(Clone, Copy, Default)]
struct Press {
    vk: u32,
    scan: u32,
    up: bool,
    alt: bool,
    ctrl: bool,
    shift: bool,
    win: bool,
}

/// Z LAG Dock's Alt+Tab as the keyboard knows it.
struct Switch {
    open: bool,
    /// Opened with Ctrl+Alt+Tab: it stays when Alt is let go.
    stay: bool,
    /// The keys swallowed going down: their releases are too.
    held: [u64; 4],
}

impl Switch {
    /// What key `p` asks, and whether it's swallowed. `same`: the key over Tab is ours too; `typed`:
    /// the character of a key pressed while it's open (None: no search).
    fn press(&mut self, p: Press, same: bool, typed: impl Fn(u32) -> Option<char>) -> (Option<Tab>, bool) {
        let (word, bit) = ((p.vk as usize & 255) / 64, 1u64 << (p.vk & 63));
        let alt = matches!(p.vk, 0x12 | 0xA4 | 0xA5);
        if p.up {
            if alt && self.open && !self.stay {
                self.open = false;
                return (Some(Tab::Pick), false);
            }
            let ours = self.held[word] & bit != 0;
            self.held[word] &= !bit;
            return (None, ours);
        }
        // Shift, Ctrl, Alt, the Win keys and Print Screen stay everybody's.
        if alt || matches!(p.vk, 0x10 | 0x11 | 0xA0..=0xA3 | 0x5B | 0x5C | 0x2C) {
            return (None, false);
        }
        let dir = if p.shift { -1 } else { 1 };
        let step = match p.vk {
            VK_TAB => Some(Tab::Step(dir)),
            _ if p.scan == SCAN_OVER_TAB && same => Some(Tab::Same(dir)),
            _ => None,
        };
        let ask = if !self.open {
            if !p.alt || p.win || step.is_none() || (p.ctrl && p.vk != VK_TAB) {
                return (None, false);
            }
            (self.open, self.stay) = (true, p.ctrl);
            step
        } else if !self.stay && !p.alt {
            // Alt's release never came (the lock screen took it).
            self.open = false;
            return (Some(Tab::Cancel), false);
        } else {
            step.or_else(|| match p.vk {
                VK_ESCAPE => Some(Tab::Cancel),
                0x0D => Some(Tab::Pick),
                0x25 => Some(Tab::Arrow(-1, 0)),
                0x26 => Some(Tab::Arrow(0, -1)),
                0x27 => Some(Tab::Arrow(1, 0)),
                0x28 => Some(Tab::Arrow(0, 1)),
                0x08 => Some(Tab::Erase),
                0x2E => Some(Tab::Shut),
                vk => typed(vk).map(Tab::Type),
            })
        };
        if matches!(ask, Some(Tab::Cancel | Tab::Pick)) {
            self.open = false;
        }
        self.held[word] |= bit;
        (ask, true)
    }
}

/// The character key `vk` types alone, with the keyboard of the app in front.
fn typed(vk: u32) -> Option<char> {
    let c = unsafe {
        let kb = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
        MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, Some(kb))
    };
    char::from_u32(c).filter(|c| !c.is_control()) // (a dead key's is past the last character)
}

/// The key over Tab, whatever it types (º, `, ^...).
const SCAN_OVER_TAB: u32 = 0x29;

/// What's written on the key over Tab ("": it types nothing by itself).
pub fn over_tab() -> String {
    let c = unsafe {
        let kb = Some(GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)));
        MapVirtualKeyExW(MapVirtualKeyExW(SCAN_OVER_TAB, MAPVK_VSC_TO_VK, kb), MAPVK_VK_TO_CHAR, kb)
    };
    char::from_u32(c & 0x7fff_ffff).filter(|c| !c.is_control()).map(String::from).unwrap_or_default() // (the top bit: a dead key)
}
const VK_TAB: u32 = 0x09;
const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_VOLUME_MUTE: u32 = 0xAD;
const VK_VOLUME_DOWN: u32 = 0xAE;
const VK_VOLUME_UP: u32 = 0xAF;

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if vk == VK_LWIN || vk == VK_RWIN {
        f = f | KEYEVENTF_EXTENDEDKEY;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: f, dwExtraInfo: SENT, ..Default::default() } } }
}

/// `vk` is down, as Windows has it: inside the hook, every key but the one it is called for.
fn down(vk: VIRTUAL_KEY) -> bool {
    let state = unsafe { GetAsyncKeyState(vk.0 as i32) };
    state < 0
}

/// A Win key is held. Its release may never have come (Win+L: it goes to the lock screen), which
/// left `WIN` set: the next Win tap passed for a combo and opened Windows' Start. So Windows is
/// asked too, and a `WIN` it denies is dropped.
fn win_held() -> bool {
    if !WIN.load(Ordering::Relaxed) {
        return false;
    }
    let held = down(VK_LWIN) || down(VK_RWIN);
    if !held {
        WIN.store(false, Ordering::Relaxed);
    }
    held
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    // The volume keys: ours, whole (down, repeats, up), while Z LAG Dock takes them. Injected ones too:
    // a keyboard's own software (a volume knob) often sends them that way, and Z LAG Dock sends none.
    if code >= 0 && (VK_VOLUME_MUTE..=VK_VOLUME_UP).contains(&k.vkCode) && VOL_ON.load(Ordering::Relaxed) {
        if k.flags.0 & LLKHF_UP.0 != 0 {
            if k.vkCode == VK_VOLUME_MUTE {
                MUTE_HELD.store(false, Ordering::Relaxed);
            }
        } else {
            match k.vkCode {
                VK_VOLUME_UP => _ = VOL_STEPS.fetch_add(1, Ordering::Release),
                VK_VOLUME_DOWN => _ = VOL_STEPS.fetch_sub(1, Ordering::Release),
                _ if !MUTE_HELD.swap(true, Ordering::Relaxed) => _ = VOL_MUTES.fetch_add(1, Ordering::Release),
                _ => {}
            }
            _ = slint::invoke_from_event_loop(|| {}); // wake the loop
        }
        return LRESULT(1);
    }
    let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
    let mut win_down = false;
    // Z LAG Dock's own keys pass untouched; any other is somebody typing, injected or not (the header).
    if code >= 0 && !(injected && k.dwExtraInfo == SENT) {
        let up = k.flags.0 & LLKHF_UP.0 != 0;
        let win = k.vkCode == VK_LWIN.0 as u32 || k.vkCode == VK_RWIN.0 as u32;
        if TABS_ON.load(Ordering::Relaxed) {
            let p = Press { vk: k.vkCode, scan: k.scanCode, up, alt: down(VK_MENU), ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), win: win_held() };
            let mut sw = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
            let was = sw.open;
            let (ask, ours) = sw.press(p, TABS_SAME.load(Ordering::Relaxed), |vk| TABS_FIND.load(Ordering::Relaxed).then(|| typed(vk)).flatten());
            if !was && sw.open {
                // A remote desktop or a virtual machine that has the keyboard takes it for itself.
                let next = unsafe { CallNextHookEx(None, code, wp, lp) };
                if next.0 != 0 {
                    *sw = Switch { open: false, stay: false, held: [0; 4] };
                    return next;
                }
                let seq = [key(VIRTUAL_KEY(0xE8), false), key(VIRTUAL_KEY(0xE8), true)];
                unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
            }
            drop(sw);
            if let Some(ask) = ask {
                TABS.lock().unwrap_or_else(|e| e.into_inner()).push(ask);
                _ = slint::invoke_from_event_loop(|| {}); // wake the loop
            }
            if ours {
                return LRESULT(1);
            }
        }
        // Space on a player (not Win+Space, Windows' keyboard switch). A keyboard's only: a
        // program typing text for the user (dictation, an expander) keeps its spaces.
        if k.vkCode == VK_SPACE && !injected {
            // The pointer is looked at again here, at the press: the loop may not have run since
            // it left (SPACE_ON is a turn late), and Space only ever goes to a player under it.
            if !up && (SPACE_HELD.load(Ordering::Relaxed) || (SPACE_ON.load(Ordering::Relaxed) && pointer_on_dock())) && !win_held() {
                if !SPACE_HELD.swap(true, Ordering::Relaxed) {
                    SPACE_ASKED.store(true, Ordering::Release);
                    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
                }
                return LRESULT(1);
            }
            if up && SPACE_HELD.swap(false, Ordering::Relaxed) {
                return LRESULT(1);
            }
        }
        // The C of Win+C, the N of Win+N, the number of a Win+1: swallowed down (and while it repeats) and up. Win released
        // first, C still held: its repeats are still ours, else they'd type "c" into the app.
        // (Win+Ctrl+C and the like are Windows'.)
        if let Some(c) = [&CHARMS, &NOTES].into_iter().chain(&NUMBERS).find(|c| c.vk == k.vkCode) {
            let plain = || !down(VK_CONTROL) && !down(VK_SHIFT) && !down(VK_MENU);
            if !up && c.on.load(Ordering::Relaxed) && (c.held.load(Ordering::Relaxed) || (win_held() && plain())) {
                COMBO.store(true, Ordering::Relaxed);
                CHARMED.store(true, Ordering::Relaxed);
                if !c.held.swap(true, Ordering::Relaxed) {
                    c.asked.store(true, Ordering::Release);
                    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
                }
                return LRESULT(1);
            }
            if up && c.held.swap(false, Ordering::Relaxed) {
                return LRESULT(1);
            }
        }
        // Ctrl+Esc, Windows' other key for Start: ours with a Z LAG Dock Start style, swallowed whole
        // (down, repeats, up) so Windows' never sees it. Not Ctrl+Shift+Esc (Task Manager), nor
        // with Alt or Win.
        if k.vkCode == VK_ESCAPE {
            let ours = ESC_HELD.load(Ordering::Relaxed) || (ours_for_start() && down(VK_CONTROL) && !down(VK_SHIFT) && !down(VK_MENU) && !win_held());
            if !up && ours {
                if !ESC_HELD.swap(true, Ordering::Relaxed) {
                    TAPPED.store(true, Ordering::Release);
                    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
                }
                return LRESULT(1);
            }
            if up && ESC_HELD.swap(false, Ordering::Relaxed) {
                return LRESULT(1);
            }
        }
        match (win, up) {
            (true, false) => {
                win_down = true;
                // A fresh press, not an auto-repeat: `WIN` wasn't set, or was left set by a
                // release that never came (`win_held`; Windows has the key up until this press).
                if !WIN.swap(true, Ordering::Relaxed) || !(down(VK_LWIN) || down(VK_RWIN)) {
                    COMBO.store(false, Ordering::Relaxed);
                    // A C still repeating after its Win went up set this with no Win to match it:
                    // it must not make this Win's release look like a Win+C.
                    CHARMED.store(false, Ordering::Relaxed);
                }
            }
            (true, true) => {
                let held = WIN.swap(false, Ordering::Relaxed);
                let charm = CHARMED.swap(false, Ordering::Relaxed);
                // A tap is ours only with a Z LAG Dock Start style; a Win+C always (see the header).
                let tap = held && !COMBO.load(Ordering::Relaxed) && ours_for_start();
                if held && (tap || charm) {
                    // Swallow this Win-up; send dummy down/up + Win-up instead (all injected, so
                    // they skip us). Sent after this event, hence swallowing rather than passing it.
                    let vk = VIRTUAL_KEY(k.vkCode as u16);
                    let seq = [key(VIRTUAL_KEY(0xE8), false), key(VIRTUAL_KEY(0xE8), true), key(vk, true)];
                    if tap {
                        TAPPED.store(true, Ordering::Release);
                    }
                    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
                    // Refused (UIPI: an elevated window is in front): let the real Win-up through so
                    // Win isn't left stuck down; Windows' Start opens too in that case.
                    if unsafe { SendInput(&seq, size_of::<INPUT>() as i32) } == seq.len() as u32 {
                        return LRESULT(1);
                    }
                }
            }
            (false, false) if win_held() => COMBO.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
    let next = unsafe { CallNextHookEx(None, code, wp, lp) };
    // A hook after ours took this Win press: a remote desktop or a virtual machine that has the
    // keyboard (in full screen), a program that turns the key off. Windows never has it held, and
    // its release is no tap of ours: Z LAG Dock's Start opened over the remote one.
    if win_down && next.0 != 0 {
        WIN.store(false, Ordering::Relaxed);
    }
    next
}

/// The first-run Start block: a lone Win tap is blocked on a fresh install until the user has picked a
/// Start style in Settings (the Start splash has been shown). Windows' Start is kept shut either way once
/// a Z LAG Dock Start style is selected.
pub fn set_first_run_start_blocked(on: bool) {
    FIRST_RUN_START_BLOCKED.store(on, Ordering::Relaxed);
    sync();
}

/// The charms bar is (`on`) or isn't on: Win+C is ours, or Windows'. Idempotent; UI thread only.
pub fn set_charms(on: bool) {
    CHARMS.on.store(on, Ordering::Relaxed);
    sync();
}

/// Z LAG Dock's notifications panel is (`on`) or isn't the one in use: Win+N opens it, or Windows'.
/// Idempotent; UI thread only.
pub fn set_notes(on: bool) {
    NOTES.on.store(on, Ordering::Relaxed);
    sync();
}

/// A lone Win tap reaches Windows' Start until the user has picked a Z LAG Dock Start style in
/// Settings (`start_menu` other than "windows"). Z LAG Dock's Start is still kept shut either way
/// (its stray Windows' Start is shut and Z LAG Dock's opened). Windows' own Start only wins here:
/// a lone Win tap is kept away from the shell until a style is chosen.
///
/// Keep `keyhook::set(app.settings.start_menu != "windows")` semantics: a Z LAG Dock Start style
/// is selected the same way it was before this gate, so the Win-key replacement stays tied to that
/// choice, not to the fresh-install block.
pub fn set_start_menu(on: bool) {
    START_ON.store(on, Ordering::Relaxed);
    sync();
}

/// Z LAG Dock takes (`on`) the volume keys, or Windows does. Idempotent; UI thread only.
pub fn set_volume_keys(on: bool) {
    VOL_ON.store(on, Ordering::Relaxed);
    sync();
}

/// Win+1 to Win+0 are (`on`: Windows' taskbar is hidden and `winNumbers` is on) or aren't the bar's. Idempotent; UI thread only.
pub fn set_numbers(on: bool) {
    NUMBERS.iter().for_each(|c| c.on.store(on, Ordering::Relaxed));
    sync();
}

/// The button of the bar (0: the first) asked for with Win and its number since the last call.
pub fn take_number() -> Option<usize> {
    NUMBERS.iter().position(|c| c.asked.swap(false, Ordering::Acquire))
}

/// Z LAG Dock's Alt+Tab is on (`altTab` and its keys), or Windows' is. Idempotent; UI thread only.
pub fn set_tabs(s: &zlagdock_core::settings::Settings) {
    TABS_ON.store(s.alt_tab, Ordering::Relaxed);
    TABS_SAME.store(s.alt_tab_same, Ordering::Relaxed);
    TABS_FIND.store(s.alt_tab_search, Ordering::Relaxed);
    sync();
}

/// What the keys asked of Z LAG Dock's Alt+Tab since the last call.
pub fn take_tabs() -> Vec<Tab> {
    std::mem::take(&mut TABS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Z LAG Dock's Alt+Tab closed by itself (a click): the keys are everybody's again.
pub fn tabs_closed() {
    SWITCH.lock().unwrap_or_else(|e| e.into_inner()).open = false;
}

/// Alt was let go without the hook hearing it (the lock screen, a UAC prompt took it).
pub fn tabs_lost() -> bool {
    let sw = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    sw.open && !sw.stay && !down(VK_MENU)
}

/// The pointer is (`on`) or isn't on a player: Space is ours, or the app's. Cheap when unchanged:
/// the loop calls it every turn. UI thread only.
pub fn set_space(on: bool) {
    if SPACE_ON.swap(on, Ordering::Relaxed) != on {
        sync();
    }
}

/// The window under the pointer is one of Z LAG Dock's (a dock, a preview, a panel). Cheap: no
/// message to any window, fine inside the hook.
pub fn pointer_on_dock() -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, WindowFromPoint};
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).is_ok() && is_own(WindowFromPoint(p)) }
}

/// Space was pressed on a player since the last call.
pub fn take_space() -> bool {
    SPACE_ASKED.swap(false, Ordering::Acquire)
}

/// Install the hook while some feature needs it, remove it otherwise.
///
/// It lives on a thread of its own that does nothing else. Windows waits for a low-level hook only
/// LowLevelHooksTimeout (1 s at most) before passing the key on, and since Windows 7 it removes a
/// hook that missed it without a word: on the UI thread one slow frame was enough for that Win to
/// open Windows' Start, and every Win after it too, until Z LAG Dock restarted.
fn sync() {
    if ours_for_start() || CHARMS.on.load(Ordering::Relaxed) || NOTES.on.load(Ordering::Relaxed) || NUMBERS[0].on.load(Ordering::Relaxed) || VOL_ON.load(Ordering::Relaxed) || SPACE_ON.load(Ordering::Relaxed) || TABS_ON.load(Ordering::Relaxed) {
        if THREAD.load(Ordering::Relaxed) == 0 {
            let (tx, rx) = std::sync::mpsc::channel::<u32>();
            let spawned = std::thread::Builder::new().name("keys".into()).spawn(move || unsafe {
                let mut m = MSG::default();
                _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE); // its queue, for PostThreadMessage
                let inst = crate::platform::module();
                let hook = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(inst.into()), 0).ok();
                let mut h = hook();
                _ = tx.send(GetCurrentThreadId());
                // Should Windows drop it all the same (a stall longer than its timeout, a machine at
                // its limit), a fresh one now and then. The new one goes in before the old one
                // goes, and neither runs in between (hooks are called from this loop): no gap.
                let timer = SetTimer(None, 0, REHOOK_MS, None);
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    if m.message == WM_TIMER {
                        if let Some(new) = hook() {
                            if let Some(old) = h.replace(new) {
                                _ = UnhookWindowsHookEx(old);
                            }
                        }
                    }
                }
                _ = KillTimer(None, timer);
                if let Some(old) = h {
                    _ = UnhookWindowsHookEx(old);
                }
            });
            if spawned.is_ok() {
                THREAD.store(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(0), Ordering::Relaxed);
            }
        }
    } else {
        let t = THREAD.swap(0, Ordering::Relaxed);
        if t != 0 {
            unsafe { _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        WIN.store(false, Ordering::Relaxed);
        CHARMS.held.store(false, Ordering::Relaxed);
        NOTES.held.store(false, Ordering::Relaxed);
        CHARMED.store(false, Ordering::Relaxed);
        MUTE_HELD.store(false, Ordering::Relaxed);
        SPACE_HELD.store(false, Ordering::Relaxed);
        ESC_HELD.store(false, Ordering::Relaxed);
        *SWITCH.lock().unwrap_or_else(|e| e.into_inner()) = Switch { open: false, stay: false, held: [0; 4] };
    }
}

/// A lone Win tap is ours when a Z LAG Dock Start style is selected and we have shown the Start-style
/// picker since last boot. Ctrl+Esc is ours under the same rule. First-run installs (no Start splash yet)
/// pass the Win tap to Windows until the user picks a Start style in Settings.
fn ours_for_start() -> bool {
    START_ON.load(Ordering::Relaxed) && FIRST_RUN_START_BLOCKED.load(Ordering::Relaxed)
}

/// A lone Win tap is blocked on a fresh install (no Start splash shown yet) even when a Z LAG Dock Start
/// style is selected. The block clears when the Start splash is shown (`set_first_run_start_blocked(true)`),
/// which is what lets a lone Win tap open Z LAG Dock's Start.
pub fn first_run_start_blocked() -> bool {
    FIRST_RUN_START_BLOCKED.load(Ordering::Relaxed)
}

/// The Win key was tapped alone since the last call.
pub fn take() -> bool {
    TAPPED.swap(false, Ordering::Acquire)
}

/// Win+C was pressed since the last call (only while the charms bar is on).
pub fn take_charms() -> bool {
    CHARMS.asked.swap(false, Ordering::Acquire)
}

/// Win+N was pressed since the last call (only while Z LAG Dock's notifications panel is on).
pub fn take_notes() -> bool {
    NOTES.asked.swap(false, Ordering::Acquire)
}

/// The volume keys pressed since the last call: (up minus down presses, mute presses); None when
/// none was.
pub fn take_volume() -> Option<(i32, u32)> {
    let k = (VOL_STEPS.swap(0, Ordering::Acquire), VOL_MUTES.swap(0, Ordering::Acquire));
    (k != (0, 0)).then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: u32 = 0xA4;

    /// Alt+Tab as pressed: what it asks, what the app in front still gets.
    #[test]
    fn alt_tab_takes_only_its_own_keys() {
        let mut sw = Switch { open: false, stay: false, held: [0; 4] };
        let mut key = |vk: u32, up: bool, p: Press| sw.press(Press { vk, up, ..p }, true, |vk| char::from_u32(vk));
        let none = Press::default();
        let alt = Press { alt: true, ..none };
        // Tab alone, and a letter with Alt before it's open, are the app's.
        assert_eq!(key(VK_TAB, false, none), (None, false));
        assert_eq!(key(VK_TAB, true, none), (None, false));
        assert_eq!(key(0x46, false, alt), (None, false));
        // Alt+Tab, Shift for the one before, a letter for the search, Alt let go.
        assert_eq!(key(VK_TAB, false, alt), (Some(Tab::Step(1)), true));
        assert_eq!(key(VK_TAB, true, alt), (None, true));
        assert_eq!(key(0xA0, false, alt), (None, false));
        assert_eq!(key(VK_TAB, false, Press { shift: true, ..alt }), (Some(Tab::Step(-1)), true));
        assert_eq!(key(0x46, false, alt), (Some(Tab::Type('F')), true));
        assert_eq!(key(ALT, true, alt), (Some(Tab::Pick), false));
        // F was swallowed going down: so is its release, once.
        assert_eq!(key(0x46, true, none), (None, true));
        assert_eq!(key(0x46, true, none), (None, false));
        // With Ctrl it stays when Alt goes; Escape closes it.
        assert_eq!(key(VK_TAB, false, Press { ctrl: true, ..alt }), (Some(Tab::Step(1)), true));
        assert_eq!(key(ALT, true, none), (None, false));
        assert_eq!(key(0x27, false, none), (Some(Tab::Arrow(1, 0)), true));
        assert_eq!(key(VK_ESCAPE, false, none), (Some(Tab::Cancel), true));
        assert_eq!(key(0x46, false, none), (None, false));
        // The key over Tab; Alt lost on the way (the lock screen).
        assert_eq!(key(0xDC, false, Press { scan: SCAN_OVER_TAB, ..alt }), (Some(Tab::Same(1)), true));
        assert_eq!(key(0x46, false, none), (Some(Tab::Cancel), false));
        // Win+Alt+Tab isn't ours.
        assert_eq!(key(VK_TAB, false, Press { win: true, ..alt }), (None, false));
    }
}
