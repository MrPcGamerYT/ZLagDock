//! Badges set on Explorer's taskband by apps bound to it (taskband.rs header: an app's
//! ITaskbarList keeps the taskband it found at `HrInit`, and Explorer's never goes). Explorer's
//! hidden taskbar still keeps them: each button's UI Automation help text is its overlay's
//! description ("4 notifications"), its automation id "Appid: <AppUserModelID>". Every 2 s this
//! reads them and matches them to windows by the same AppUserModelID, which Explorer's own
//! resolver gives (an app's explicit one, else derived from its exe). Badge Bar and Chippi read
//! them this way too. ponytail: polls, a UIA event handler on the buttons if 2 s ever feels slow.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement, IUIAutomationElementArray, TreeScope_Children, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId, UIA_HelpTextPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, EnumWindows, GetClassNameW, IsWindow};
use windows::core::{BOOL, GUID, Interface};

#[allow(non_snake_case)]
mod resolver {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::core::{BOOL, HRESULT, IUnknown, IUnknown_Vtbl, PWSTR, interface};
    /// Explorer's AppUserModelID resolver (undocumented, Windows 8 on).
    #[interface("DE25675A-72DE-44b4-9373-05170450C140")]
    pub unsafe trait IApplicationResolver: IUnknown {
        fn GetAppIDForShortcut(&self, item: *mut c_void, id: *mut PWSTR) -> HRESULT;
        fn GetAppIDForShortcutObject(&self, link: *mut c_void, item: *mut c_void, id: *mut PWSTR) -> HRESULT;
        fn GetAppIDForWindow(&self, hwnd: HWND, id: *mut PWSTR, pinning_prevented: *mut BOOL, explicit: *mut BOOL, embedded: *mut BOOL) -> HRESULT;
    }

    /// Window `h`'s AppUserModelID as Explorer sees it, lowercase ("" if unknown).
    pub unsafe fn app_id(resolver: &IApplicationResolver, h: HWND) -> String {
        unsafe {
            let (mut id, mut a, mut b, mut c) = (PWSTR::null(), BOOL(0), BOOL(0), BOOL(0));
            if resolver.GetAppIDForWindow(h, &mut id, &mut a, &mut b, &mut c).is_err() || id.is_null() {
                return String::new();
            }
            let s = id.to_string().unwrap_or_default().to_lowercase();
            windows::Win32::System::Com::CoTaskMemFree(Some(id.0 as _));
            s
        }
    }
}
use resolver::{IApplicationResolver, app_id};
const APPLICATION_RESOLVER: GUID = GUID::from_u128(0x660b90c8_73a9_4b58_8cae_355b7f55341b);

/// Window → the help text of its Explorer button.
static BADGES: Mutex<Vec<(isize, String)>> = Mutex::new(Vec::new());
static STARTED: AtomicBool = AtomicBool::new(false);

/// Windows whose Explorer button has a badge, with its description.
pub(crate) fn badges() -> Vec<(isize, String)> {
    BADGES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The number in a badge's description ("4 notifications" → "4", "99+ ..." → "99+"); "" for none.
pub(crate) fn number(help: &str) -> String {
    let Some(at) = help.find(|c: char| c.is_ascii_digit()) else {
        return String::new();
    };
    let digits = help[at..].find(|c: char| !c.is_ascii_digit()).map_or(&help[at..], |end| &help[at..at + end]);
    if help[at + digits.len()..].starts_with('+') { format!("{digits}+") } else { digits.to_string() }
}

/// Explorer's word for a button's progress ("Operation 80.997650 percent complete"), not for a badge: six
/// decimals, in any language.
fn is_progress(help: &str) -> bool {
    help.split([' ', '\u{a0}', '%']).any(|w| w.rsplit_once(['.', ',']).is_some_and(|(n, d)| n.ends_with(|c: char| c.is_ascii_digit()) && d.len() == 6 && d.bytes().all(|b| b.is_ascii_digit())))
}

/// Start reading (taskband `start`; once).
pub(crate) fn start() {
    if !STARTED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| unsafe { run() });
    }
}

struct Uia {
    uia: IUIAutomation,
    cond: IUIAutomationCondition,
    cache: IUIAutomationCacheRequest,
    resolver: IApplicationResolver,
}

/// A taskbar's list of buttons, once found: asking only it takes Explorer (and this) a fourth of the
/// time that going through the whole taskbar does.
struct List {
    island: HWND,
    list: IUIAutomationElement,
    asked: u32,
}

/// Times a list is asked before the whole taskbar is gone through again (a minute).
const TRUST: u32 = 30;

unsafe fn run() {
    unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED).ok();
        let Some(u) = setup() else { return };
        let mut ids: HashMap<isize, String> = HashMap::new();
        let mut lists = Vec::new();
        loop {
            let found = if super::taskband::running() { read(&u, &mut ids, &mut lists) } else { Vec::new() };
            let changed = {
                let mut b = BADGES.lock().unwrap_or_else(|e| e.into_inner());
                let changed = *b != found;
                *b = found;
                changed
            };
            if changed {
                crate::bus::emit(crate::bus::Event::Taskband);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

unsafe fn setup() -> Option<Uia> {
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        // A hung Explorer must not hang this thread for good.
        if let Ok(u2) = uia.cast::<IUIAutomation2>() {
            _ = u2.SetConnectionTimeout(2000);
            _ = u2.SetTransactionTimeout(2000);
        }
        let cond = uia.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("Taskbar.TaskListButtonAutomationPeer")).ok()?;
        let cache = uia.CreateCacheRequest().ok()?;
        cache.AddProperty(UIA_AutomationIdPropertyId).ok()?;
        cache.AddProperty(UIA_HelpTextPropertyId).ok()?;
        let resolver: IApplicationResolver = CoCreateInstance(&APPLICATION_RESOLVER, None, CLSCTX_INPROC_SERVER).ok()?;
        Some(Uia { uia, cond, cache, resolver })
    }
}

/// The XAML island in taskbar `tray` (FindWindowEx doesn't see it; EnumChildWindows does).
unsafe fn island(tray: HWND) -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut name) } as usize;
        if String::from_utf16_lossy(&name[..n]) == "Windows.UI.Composition.DesktopWindowContentBridge" {
            unsafe { *(out.0 as *mut Option<HWND>) = Some(h) };
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut found = None;
    unsafe { _ = EnumChildWindows(Some(tray), Some(each), LPARAM(&mut found as *mut _ as isize)) };
    found
}

/// The app buttons of the taskbar in `island`.
unsafe fn buttons(u: &Uia, island: HWND, lists: &mut Vec<List>) -> Option<IUIAutomationElementArray> {
    unsafe {
        let known = lists.iter().position(|l| l.island == island);
        if let Some(l) = known.map(|i| &mut lists[i]).filter(|l| l.asked < TRUST) {
            l.asked += 1;
            if let Ok(all) = l.list.FindAllBuildCache(TreeScope_Children, &u.cond, &u.cache)
                && all.Length().unwrap_or(0) > 0
            {
                return Some(all);
            }
        }
        known.map(|i| lists.swap_remove(i));
        let all = u.uia.ElementFromHandle(island).ok()?.FindAllBuildCache(TreeScope_Descendants, &u.cond, &u.cache).ok()?;
        // (Only if they are all in one.)
        if let Ok(list) = all.GetElement(0).and_then(|b| u.uia.RawViewWalker()?.GetParentElement(&b))
            && list.FindAll(TreeScope_Children, &u.cond).and_then(|c| c.Length()).ok() == all.Length().ok()
        {
            lists.retain(|l| IsWindow(Some(l.island)).as_bool());
            lists.push(List { island, list, asked: 0 });
        }
        Some(all)
    }
}

/// Explorer's buttons with a badge, by app id, matched to app windows. `ids` keeps each window's.
unsafe fn read(u: &Uia, ids: &mut HashMap<isize, String>, lists: &mut Vec<List>) -> Vec<(isize, String)> {
    unsafe {
        let mut by_app: HashMap<String, String> = HashMap::new();
        for tray in super::taskbar::taskbars() {
            // The XAML island holding the buttons answers even while the taskbar is hidden; the
            // tray window itself shows no children then.
            let Some(island) = island(tray) else { continue };
            let Some(all) = buttons(u, island, lists) else { continue };
            for i in 0..all.Length().unwrap_or(0) {
                let Ok(e) = all.GetElement(i) else { continue };
                let help = e.CachedHelpText().map(|s| s.to_string()).unwrap_or_default();
                let id = e.CachedAutomationId().map(|s| s.to_string()).unwrap_or_default();
                if let (false, Some(app)) = (help.is_empty() || is_progress(&help), id.strip_prefix("Appid: ")) {
                    by_app.insert(app.to_lowercase(), help);
                }
            }
        }
        // No badge (most of the time): no window to look for.
        if by_app.is_empty() {
            ids.clear();
            return Vec::new();
        }
        let mut wins: Vec<HWND> = Vec::new();
        unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
            if crate::shell::apps::is_app_window(h) {
                unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) };
            }
            BOOL(1)
        }
        _ = EnumWindows(Some(each), LPARAM(&mut wins as *mut _ as isize));
        ids.retain(|h, _| wins.iter().any(|w| w.0 as isize == *h));
        wins.iter()
            .filter_map(|&h| {
                let id = ids.entry(h.0 as isize).or_insert_with(|| app_id(&u.resolver, h));
                by_app.get(id.as_str()).map(|help| (h.0 as isize, help.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn number() {
        assert_eq!(super::number("4 notifications"), "4");
        assert_eq!(super::number("Tienes 12 mensajes"), "12");
        assert_eq!(super::number("99+ unread"), "99+");
        assert_eq!(super::number("Attention requested"), "");
        assert!(super::is_progress("Operación 80.997650 por ciento completada") && super::is_progress("0,000000 %"));
        assert!(!super::is_progress("4 notifications") && !super::is_progress("1,234 unread") && !super::is_progress("99+"));
    }
}
