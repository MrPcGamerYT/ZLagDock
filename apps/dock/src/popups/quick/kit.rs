//! The Rust half of the UI kit (ui/kit): what a window built on it needs from the host. Its look
//! from the settings (`apply`), hex colours parsed for its colour picker, the picker's eyedropper
//! (the next click anywhere on the screen gives the colour under it) and KitOrder's lists.
//!
//! The eyedropper is a low-level mouse hook on the UI thread (as bar/arrange.rs's): it swallows that
//! click (down and up), so nothing under it is clicked and the window keeps the focus; a right
//! click cancels it, as does Esc (the picker closes: `KitPop.close`). Nothing runs while it's off.
use crate::settings_app::search::fold;
use crate::ui::{Kit, KitItem, KitOrderRow, KitPop};
use zlagdock_core::settings::Settings;
use slint::{Color, ComponentHandle, Global, Model, ModelRc, SharedString, VecModel};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

/// KitOrder's rows: the items of `list` in its order, then the others of
/// `all`; `why` an item can't be on here ("" it can).
pub fn order_rows(list: &[&str], all: &[&str], label: &dyn Fn(&str) -> String, why: &dyn Fn(&str) -> String) -> Vec<KitOrderRow> {
    let last = list.len().checked_sub(1);
    list.iter()
        .copied()
        .chain(all.iter().copied().filter(|k| !list.contains(k)))
        .map(|k| {
            let at = list.iter().position(|x| *x == k);
            KitOrderRow { key: k.into(), label: label(k).into(), on: at.is_some(), first: at == Some(0), last: at.is_some() && at == last, why: why(k).into() }
        })
        .collect()
}

/// A KitOrder's change to `list`: item `k` 0 off, 1 on (to the end), 2 up, 3 down. None: no change.
pub fn order_act(list: &[String], k: &str, op: i32) -> Option<Vec<String>> {
    let mut list = list.to_vec();
    match op {
        0 => list.retain(|x| x != k),
        1 => {
            list.retain(|x| x != k);
            list.push(k.to_owned());
        }
        2 | 3 => {
            let at = list.iter().position(|x| x == k)?;
            let to = if op == 2 { at.checked_sub(1)? } else { at + 1 };
            if to >= list.len() {
                return None;
            }
            list.swap(at, to);
        }
        _ => return None,
    }
    Some(list)
}

/// Give window `ui` the kit's look and wire its host callbacks: the accent and the text on it, the
/// language, Windows' "Animation effects", hex parsing, the eyedropper.
pub fn apply<'a, T: ComponentHandle>(ui: &'a T, s: &Settings)
where
    Kit<'a>: Global<'a, T>,
    KitPop<'a>: Global<'a, T>,
{
    let accent = crate::widgets::util::accent(s);
    let k = ui.global::<Kit>();
    k.set_accent(accent);
    k.set_on_accent(on_accent(accent));
    k.set_es(crate::lang::is_es(&s.lang));
    k.set_lang(crate::lang::other().into());
    k.on_tr(|_, s| crate::lang::lookup(&s).map_or(s, Into::into));
    k.on_tr_list(|_, l| {
        let v: Vec<SharedString> = l.iter().map(|s| crate::lang::lookup(&s).map_or(s, Into::into)).collect();
        ModelRc::new(VecModel::from(v))
    });
    if !std::path::Path::new(&std::env::var_os("WINDIR").unwrap_or_default()).join(r"Fonts\SegoeIcons.ttf").exists() {
        k.set_icon_font("Segoe MDL2 Assets".into());
    }
    k.set_still(!crate::bar::arrange::animations());
    let p = ui.global::<KitPop>();
    p.on_parse_hex(|t| parse_hex(&t).unwrap_or(Color::from_argb_u8(0, 0, 0, 0)));
    p.on_eyedropper(eyedropper);
    p.on_filter(|all, t| ModelRc::new(VecModel::from(found(all.iter(), &t))));
}

/// The items of a list with every word of `text` in what they say, each with its place in it.
fn found(all: impl Iterator<Item = KitItem>, text: &str) -> Vec<KitItem> {
    let text = fold(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let has = |i: &KitItem| {
        let said = fold(&format!("{} {} {}", i.label, i.hint, i.group));
        words.iter().all(|w| said.contains(w))
    };
    all.zip(0..).map(|(i, at)| KitItem { at, ..i }).filter(has).collect()
}

/// The text on the accent, as Settings picks it: near-black on
/// a light accent, white on a dark one.
fn on_accent(c: Color) -> Color {
    let luma = (0.299 * c.red() as f32 + 0.587 * c.green() as f32 + 0.114 * c.blue() as f32) / 255.0;
    if luma > 0.62 { Color::from_rgb_u8(0x15, 0x16, 0x1a) } else { Color::from_rgb_u8(0xff, 0xff, 0xff) }
}

/// "#rrggbb" or "rrggbb" (any case, spaces around ignored): the colour. Anything else: None
/// (six hex digits only).
pub fn parse_hex(t: &str) -> Option<Color> {
    let t = t.trim();
    let h = t.strip_prefix('#').unwrap_or(t);
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// A colour as Settings saves it: "#rrggbb", lowercase.
pub fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

/* ---------------- the eyedropper ---------------- */

static HOOK: AtomicIsize = AtomicIsize::new(0);
/// The click was taken: its up is swallowed too.
static SWALLOW_UP: AtomicBool = AtomicBool::new(false);
/// Done, but the click's up is still to come: the hook goes once it has swallowed it (else that up
/// would reach whatever is under the pointer).
static LATE: AtomicBool = AtomicBool::new(false);
/// A pick (screen px) waiting for the UI thread, or a cancel.
static PICKED: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static AT_X: AtomicI32 = AtomicI32::new(0);
static AT_Y: AtomicI32 = AtomicI32::new(0);

/// Start (`on`) or stop listening for the click that picks.
pub fn eyedropper(on: bool) {
    LATE.store(false, Ordering::Relaxed);
    PICKED.store(false, Ordering::Relaxed);
    CANCELLED.store(false, Ordering::Relaxed);
    if on {
        if HOOK.load(Ordering::Relaxed) == 0 {
            let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            if let Ok(h) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(inst.into()), 0) } {
                HOOK.store(h.0 as isize, Ordering::Relaxed);
            }
        }
    } else {
        unhook();
    }
}

/// Off once the click's up is through.
fn finish() {
    if SWALLOW_UP.load(Ordering::Relaxed) {
        LATE.store(true, Ordering::Relaxed);
    } else {
        unhook();
    }
}

fn unhook() {
    LATE.store(false, Ordering::Relaxed);
    let h = HOOK.swap(0, Ordering::Relaxed);
    if h != 0 {
        unsafe { _ = UnhookWindowsHookEx(HHOOK(h as _)) };
    }
}

/// What the eyedropper got since the last call: Some(Some(colour)) a pick, Some(None) cancelled
/// (a right click), None nothing yet. Either way it's off again.
pub fn take_pick() -> Option<Option<Color>> {
    if CANCELLED.swap(false, Ordering::Acquire) {
        finish();
        return Some(None);
    }
    if !PICKED.swap(false, Ordering::Acquire) {
        return None;
    }
    finish();
    let (x, y) = (AT_X.load(Ordering::Relaxed), AT_Y.load(Ordering::Relaxed));
    let c = unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        c
    };
    // COLORREF: 0x00bbggrr; all ones (CLR_INVALID): off the screen.
    Some((c.0 != u32::MAX).then(|| Color::from_rgb_u8(c.0 as u8, (c.0 >> 8) as u8, (c.0 >> 16) as u8)))
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        match wp.0 as u32 {
            WM_LBUTTONDOWN => {
                let pt = unsafe { (*(lp.0 as *const MSLLHOOKSTRUCT)).pt };
                AT_X.store(pt.x, Ordering::Relaxed);
                AT_Y.store(pt.y, Ordering::Relaxed);
                SWALLOW_UP.store(true, Ordering::Relaxed);
                PICKED.store(true, Ordering::Release);
                _ = slint::invoke_from_event_loop(|| {}); // wake the loop
                return LRESULT(1);
            }
            WM_RBUTTONDOWN => {
                SWALLOW_UP.store(true, Ordering::Relaxed);
                CANCELLED.store(true, Ordering::Release);
                _ = slint::invoke_from_event_loop(|| {});
                return LRESULT(1);
            }
            WM_LBUTTONUP | WM_RBUTTONUP if SWALLOW_UP.swap(false, Ordering::Relaxed) => {
                if LATE.load(Ordering::Relaxed) {
                    unhook();
                }
                return LRESULT(1);
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The window using it is gone: no hook outlives it (a click's up still to come goes through).
pub fn stop() {
    SWALLOW_UP.store(false, Ordering::Relaxed);
    eyedropper(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_lists() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let list = l(&["a", "b"]);
        assert_eq!(order_act(&list, "c", 1), Some(l(&["a", "b", "c"])));
        assert_eq!(order_act(&list, "a", 0), Some(l(&["b"])));
        assert_eq!(order_act(&list, "b", 2), Some(l(&["b", "a"])));
        assert_eq!(order_act(&list, "a", 2), None);
        assert_eq!(order_act(&list, "b", 3), None);
        let rows = order_rows(&["b", "a"], &["a", "b", "c"], &|k| k.to_uppercase(), &|_| String::new());
        let keys: Vec<_> = rows.iter().map(|r| (r.key.to_string(), r.on, r.first, r.last)).collect();
        assert_eq!(keys, [(String::from("b"), true, true, false), (String::from("a"), true, false, true), (String::from("c"), false, false, false)]);
    }

    #[test]
    fn a_list_is_searched() {
        let all = [("Claude", "Inicia sesión"), ("Cursor", "Con la sesión de Cursor"), ("Codex", "")].map(|(l, h)| KitItem { label: l.into(), hint: h.into(), ..Default::default() });
        let at = |t: &str| found(all.iter().cloned(), t).iter().map(|i| i.at).collect::<Vec<_>>();
        assert_eq!((at(""), at("SESION cur"), at("c"), at("zz")), (vec![0, 1, 2], vec![1], vec![0, 1, 2], vec![]));
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#FF8a50"), Some(Color::from_rgb_u8(0xff, 0x8a, 0x50)));
        assert_eq!(parse_hex(" ff8a50 "), Some(Color::from_rgb_u8(0xff, 0x8a, 0x50)));
        for bad in ["", "#", "#fff", "#ff8a5", "#ff8a500", "#gg8a50", "+f8a50", "#+f8a50"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(hex(Color::from_rgb_u8(0x4f, 0x9d, 0xff)), "#4f9dff");
    }

    #[test]
    fn text_on_the_accent_as_settings() {
        // Windows' light accent: dark text; Z LAG Dock's default and Windows' blue: white.
        assert_eq!(on_accent(Color::from_rgb_u8(0x4c, 0xc2, 0xff)), Color::from_rgb_u8(0x15, 0x16, 0x1a));
        assert_eq!(on_accent(Color::from_rgb_u8(0x4f, 0x9d, 0xff)), Color::from_rgb_u8(0xff, 0xff, 0xff));
        assert_eq!(on_accent(Color::from_rgb_u8(0x00, 0x78, 0xd4)), Color::from_rgb_u8(0xff, 0xff, 0xff));
    }
}
