//! Open windows, app icons, and the clicks that act on them.

use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::atomic::{AtomicBool, Ordering, AtomicUsize};
use std::time::Instant;
use crate::bus::{Event, emit};
use std::{collections::HashMap, sync::{Condvar, Mutex, Once}, thread, time::Duration};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use std::{ffi::c_void, ptr::null_mut};
use windows::Win32::Foundation::{CloseHandle, E_POINTER, HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetMonitorInfoW, GetObjectW, HBITMAP, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    HMONITOR, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IServiceProvider};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CloseHandle, CreateProcessW, PROCESS_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_LWIN, keybd_event};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, OBJID_WINDOW,
    EVENT_SYSTEM_FOREGROUND, EnumWindows, GW_OWNER, WINEVENT_OUTOFCONTEXT, GWL_EXSTYLE, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow,
    GetClientRect, GetPropW, GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, GWL_STYLE, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, SW_MINIMIZE, WindowFromPoint, SW_SHOWNORMAL,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos, ShowWindowAsync, SwitchToThisWindow, WM_CLOSE, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_THICKFRAME,
    STARTUPINFOW, GetCurrentProcessId,
};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, w};

use crate::shell::flyouts::{self, Flyout};

pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// What groups windows and launches the app: `shell:AppsFolder\<AUMID>` or the exe path.
    pub app: String,
    pub minimized: bool,
    /// Top-left of the monitor the window is on (physical px), to match a dock's monitor.
    pub monitor: (i32, i32),
}

pub struct Snapshot {
    pub windows: Vec<Win>,
    pub active: isize,
}

/// Same rules the real taskbar uses to decide a window gets a button.
pub fn is_app_window(h: HWND) -> bool {
    shown(h, false)
}

/// A window the user sees as an app's: `is_app_window`, or with `owned` also one another window
/// owns (no button of its own, but it can be what fills the screen: a slideshow, a player's
/// fullscreen view).
fn shown(h: HWND, owned: bool) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        // An owned window (dialogs, tool palettes) has no button of its own... unless it asks for one
        // with WS_EX_APPWINDOW: Delphi apps (MobaXterm) own their main form by a hidden TApplication
        // window and mark the form like that, and the real taskbar lists it.
        if !owned && ex & WS_EX_APPWINDOW.0 == 0 && GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        // Never list the dock itself (the only no-activate window we own); Settings does get an icon.
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() && (ex & WS_EX_NOACTIVATE.0 != 0 || text(h) == "Z LAG Dock menu") {
            return false;
        }
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return false;
        }
        !cloaked(h) // suspended Store apps and windows on other virtual desktops
    }
}

/// Windows keeps it off the screen, though it counts as visible.
pub(super) fn cloaked(h: HWND) -> bool {
    let mut by = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut by as *mut _ as _, 4) }.is_ok() && by != 0
}

fn text(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn class(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn exe_path(h: HWND) -> Option<String> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    process_exe(pid)
}

/// What a window says about its app, as Windows' taskbar reads it: its AppUserModelID (Store apps
/// and Win32 apps that set one) and, when set, how to start it again. Chromium sets those on a
/// browser window when there are several profiles: `MSEdge.UserData.Profile1`, `msedge.exe
/// --profile-directory="Profile 1"`, "Perfil 2 - Edge" and the profile's icon.
struct WinApp {
    id: String,
    relaunch: Option<String>,
    name: Option<String>,
    icon: Option<String>,
}

fn window_app(h: HWND) -> Option<WinApp> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let get = |k| store.GetValue(k).ok().map(|v| v.to_string()).filter(|s| !s.is_empty());
        Some(WinApp {
            id: get(&PKEY_AppUserModel_ID)?,
            relaunch: get(&PKEY_AppUserModel_RelaunchCommand),
            name: get(&PKEY_AppUserModel_RelaunchDisplayNameResource),
            icon: get(&PKEY_AppUserModel_RelaunchIconResource),
        })
    }
}

/// The app a window belongs to (`Win::app`). A frontend may cache it per HWND: the property-store
/// lookup is the expensive part of `list_windows_with`.
///
/// Windows with their own AUMID are their own app, as on Windows' taskbar: each Edge or Chrome
/// profile has one. One the Apps folder doesn't list goes by Z LAG Dock's shortcut for it (`links_dir`:
/// a pinned profile's, or one made from the window's relaunch command), which starts that profile.
/// Without either (Steam's windows, drawn by steamwebhelper.exe) it names nothing Z LAG Dock can draw
/// or start: such a window goes by its process instead, or by the program that started it when
/// it's that program's helper (its exe somewhere in that program's folder).
pub fn app_key(h: HWND) -> Option<String> {
    let Some(w) = window_app(h) else { return exe_path(h).map(|p| canonical_app(&p)) };
    let known = format!("shell:AppsFolder\\{}", w.id);
    if in_apps_folder(&known) {
        // Kept for `launch_tile`: Edge's own tile opens its profile, not the one last used.
        if w.relaunch.is_some() && saved_link(&w.id).is_none() {
            save_relaunch(&w);
        }
        return Some(known);
    }
    saved_link(&w.id).or_else(|| save_relaunch(&w)).or_else(|| helper_of(h)).or_else(|| exe_path(h).map(|p| canonical_app(&p))).or(Some(known))
}

/// The program app `key` starts, to tell a window and a pin that name one app two ways (a folder's
/// app picked from Start's list by its Apps-folder entry, its window by its program file): its
/// exe, lowercase; a shortcut's target when it passes no arguments (a profile's does: it stays
/// apart); a Store app's package (`pkg:<name>_<publisher>`), from its AUMID or its exe's folder.
/// None: no program to tell (a profile, a document, an entry without a file). May block (COM).
pub fn program_of(key: &str) -> Option<String> {
    let low = key.to_ascii_lowercase();
    if let Some(id) = low.strip_prefix(r"shell:appsfolder\") {
        if let Some((family, _)) = id.split_once('!').filter(|(f, _)| f.contains('_')) {
            return Some(format!("pkg:{family}"));
        }
        return super::startdata::app_path(key).and_then(|p| program_of_file(&p));
    }
    program_of_file(key)
}

fn program_of_file(path: &str) -> Option<String> {
    let low = path.to_ascii_lowercase();
    let exe = match low.ends_with(".lnk") {
        true => match super::startdata::link_details(path)? {
            (t, false) => t.to_ascii_lowercase(),
            _ => return None,
        },
        false => low,
    };
    if !exe.ends_with(".exe") {
        return None;
    }
    Some(package_of(&exe).unwrap_or(exe))
}

/// A Store app's package from a file in it: `...\WindowsApps\<name>_<version>_<arch>__<publisher>\...`.
fn package_of(exe: &str) -> Option<String> {
    let folder = exe.split_once(r"\windowsapps\")?.1.split('\\').next()?;
    let (name, publisher) = (folder.split_once('_')?.0, folder.rsplit_once("__")?.1);
    Some(format!("pkg:{name}_{publisher}"))
}

/// `program_of` results that are one program: the same, or a launcher stub and the program it
/// starts from a folder under it (Squirrel's `App\app.exe` and `App\app-1.2.3\app.exe`).
pub fn same_program(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.starts_with("pkg:") || b.starts_with("pkg:") {
        return false;
    }
    let (Some((da, fa)), Some((db, fb))) = (a.rsplit_once('\\'), b.rsplit_once('\\')) else { return false };
    fa == fb && (da.starts_with(&format!("{db}\\")) || db.starts_with(&format!("{da}\\")))
}

/// Z LAG Dock's shortcuts for apps known by an AUMID: one per AUMID, carrying it.
fn links_dir() -> std::path::PathBuf {
    crate::settings::dir().join("links")
}

/// A shortcut's AUMID (System.AppUserModel.ID), None without one.
fn link_id(lnk: &std::path::Path) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).ok()?;
        let s = l.cast::<IPropertyStore>().ok()?.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// Z LAG Dock's shortcut for AUMID `id`, if it keeps one.
// ponytail: opens every shortcut there (one per profile-like app seen, a handful) per look-up; a map if that grows.
fn saved_link(id: &str) -> Option<String> {
    std::fs::read_dir(links_dir())
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .find(|p| link_id(p).is_some_and(|i| i.eq_ignore_ascii_case(id)))
        .map(|p| p.to_string_lossy().into_owned())
}

/// A free path in `links_dir` for a shortcut named `name` (`name (id)` when that one is taken).
fn new_link(name: &str, id: &str) -> Option<std::path::PathBuf> {
    let dir = links_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let clean = |s: &str| s.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect::<String>().trim().to_string();
    let p = dir.join(format!("{}.lnk", clean(name)));
    Some(if p.exists() { dir.join(format!("{} ({}).lnk", clean(name), clean(id))) } else { p })
}

/// `"C:\x\app.exe" --a "b c"` -> (`C:\x\app.exe`, `--a "b c"`).
fn split_command(c: &str) -> (&str, &str) {
    let c = c.trim_start();
    let (exe, rest) = match c.strip_prefix('"') {
        Some(r) => r.split_once('"').unwrap_or((r, "")),
        None => c.split_once(' ').unwrap_or((c, "")),
    };
    (exe, rest.trim_start())
}

/// Keeps a shortcut that starts window app `w` as it asks to be (its relaunch command, name and
/// icon), what Windows' taskbar makes when such a window is pinned. None when it sets no command.
fn save_relaunch(w: &WinApp) -> Option<String> {
    use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PVCHF_DEFAULT, PropVariantChangeType};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, IPersistFile};
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let (exe, args) = split_command(w.relaunch.as_deref()?);
    if !std::path::Path::new(exe).is_file() {
        return None;
    }
    let path = new_link(w.name.as_deref().filter(|n| !n.starts_with('@')).unwrap_or(&w.id), &w.id)?;
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.SetPath(&HSTRING::from(exe)).ok()?;
        l.SetArguments(&HSTRING::from(args)).ok()?;
        if let Some(r) = &w.icon {
            let (file, i) = r.rsplit_once(',').and_then(|(f, i)| Some((f, i.trim().parse().ok()?))).unwrap_or((r, 0));
            _ = l.SetIconLocation(&HSTRING::from(file), i);
        }
        // A shortcut's store wants VT_LPWSTR; PROPVARIANT::from(&str) is a BSTR.
        let mut id = PROPVARIANT::default();
        PropVariantChangeType(&mut id, &PROPVARIANT::from(w.id.as_str()), PVCHF_DEFAULT, VT_LPWSTR).ok()?;
        let store: IPropertyStore = l.cast().ok()?;
        store.SetValue(&PKEY_AppUserModel_ID, &id).ok()?;
        store.Commit().ok()?;
        l.cast::<IPersistFile>().ok()?.Save(&HSTRING::from(path.as_os_str()), true).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}

/// A shortcut that carries its app's AUMID (Edge's own, an Edge or Chrome profile's) is that app,
/// keyed as its windows are (`app_key`): `shell:AppsFolder\<id>` when the Apps folder lists it,
/// else Z LAG Dock's copy of it. The copy, made too for a listed app when the shortcut passes arguments
/// (a profile's `--profile-directory`), is what its tile starts. None without an AUMID.
fn link_key(lnk: &str) -> Option<String> {
    let p = std::path::Path::new(lnk);
    let id = link_id(p)?;
    let known = format!("shell:AppsFolder\\{id}");
    let listed = in_apps_folder(&known);
    let mine = p.parent().is_some_and(|d| d.as_os_str().eq_ignore_ascii_case(links_dir().as_os_str()));
    let copy = if mine {
        Some(lnk.to_string())
    } else if !listed || super::startdata::link_details(lnk).is_some_and(|(_, args)| args) {
        // The one kept for this id already, in place: its path may be a pin.
        let to = match saved_link(&id) {
            Some(s) => s.into(),
            None => new_link(&p.file_stem()?.to_string_lossy(), &id)?,
        };
        std::fs::copy(p, &to).ok().map(|_| to.to_string_lossy().into_owned())
    } else {
        None
    };
    if listed { Some(known) } else { copy }
}

/// The Apps folder has an entry for `key` (`shell:AppsFolder\<AUMID>`).
fn in_apps_folder(key: &str) -> bool {
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(key), None).is_ok()
    }
}

/// Window `h`'s process is a helper of the program that started it (that program's key): its exe
/// lies in the folder of its parent's exe, or below it.
fn helper_of(h: HWND) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let exe = exe_path(h)?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let parent = unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if e.th32ProcessID == pid {
                found = Some(e.th32ParentProcessID);
                break;
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        _ = CloseHandle(snap);
        found?
    };
    let parent_exe = process_exe(parent)?;
    let dir = parent_exe.rsplit_once('\\')?.0.to_ascii_lowercase();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_ascii_lowercase();
    // Not Windows' own (explorer.exe, svchost.exe start half the programs there are).
    (!dir.starts_with(&windows) && exe.to_ascii_lowercase().starts_with(&format!("{dir}\\"))).then(|| canonical_app(&parent_exe))
}

/// The exe of process `pid`.
fn process_exe(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// File Explorer in the Apps folder: what Start and Windows' taskbar pin.
const EXPLORER: &str = r"shell:AppsFolder\Microsoft.Windows.Explorer";

/// An app key as it's made now. Packaged apps (MSIX: the new Teams, WhatsApp...) run from
/// `...\WindowsApps\<package>\`: keyed by that path they changed with every update (the version is
/// in it), and their windows carry their AUMID only sometimes (Teams sets it on some windows and
/// not others), so one app split into two tiles, a pinned one and a running one. Their key is
/// their AUMID, from the package's manifest, as Explorer groups them: `shell:AppsFolder\<family>!<app>`.
/// File Explorer's windows carry no AUMID: keyed by explorer.exe they never met its pin (Start's and
/// Windows' are the Apps folder's File Explorer), so it's that one's key too.
/// A shortcut that carries an AUMID is that app (`link_key`).
/// Anything else comes back as it is. The manifest is read once per path.
pub fn canonical_app(app: &str) -> String {
    const DIR: &str = r"\windowsapps\";
    let lower = app.to_ascii_lowercase();
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_ascii_lowercase();
    if lower == format!(r"{root}\explorer.exe") || lower == format!(r"{root}\syswow64\explorer.exe") {
        return EXPLORER.to_string();
    }
    if lower.ends_with(".lnk") {
        return link_key(app).unwrap_or_else(|| app.to_string());
    }
    // A shell item without a file (the Recycle Bin) as Windows' Start keeps it: its own name.
    if let Some(item) = app.strip_prefix(r"shell:AppsFolder\").filter(|r| r.starts_with("::{")) {
        return item.to_string();
    }
    if app.starts_with("shell:") || !lower.contains(DIR) {
        return app.to_string();
    }
    static CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);
    let id = {
        let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        c.get_or_insert_with(HashMap::new).entry(lower).or_insert_with(|| packaged_aumid(app)).clone()
    };
    id.map_or_else(|| app.to_string(), |id| format!("shell:AppsFolder\\{id}"))
}

/// `<family>!<app>` of an exe inside a package folder (Name_Version_Arch_ResourceId_PublisherId).
fn packaged_aumid(exe: &str) -> Option<String> {
    const DIR: &str = r"\windowsapps\";
    let i = exe.to_ascii_lowercase().find(DIR)? + DIR.len();
    let (pkg, rel) = exe[i..].split_once('\\')?;
    let parts: Vec<&str> = pkg.split('_').collect();
    if parts.len() < 5 {
        return None;
    }
    let (name, publisher) = (parts[0], parts[parts.len() - 1]);
    let xml = std::fs::read_to_string(std::path::Path::new(&exe[..i]).join(pkg).join("AppxManifest.xml")).ok()?;
    Some(format!("{name}_{publisher}!{}", manifest_app(&xml, name, rel)?))
}

/// The `<Application Id>` whose `Executable` is `rel` (the exe's path in the package). Several may
/// share one (Teams: the app and a "remote module" container): the one named like the package,
/// else the full-trust one, else the first.
fn manifest_app(xml: &str, name: &str, rel: &str) -> Option<String> {
    let mut found: Vec<(String, bool)> = Vec::new();
    for tag in xml.split("<Application").skip(1) {
        if !tag.starts_with(char::is_whitespace) {
            continue; // <Applications>
        }
        let tag = format!(" {}", tag.split('>').next().unwrap_or("").replace(['\r', '\n', '\t'], " "));
        let attr = |k: &str| {
            let pat = format!(" {k}=\"");
            let at = tag.find(&pat)? + pat.len();
            tag[at..].split('"').next().map(str::to_string)
        };
        let exe = attr("Executable").unwrap_or_default().replace('/', "\\");
        if exe.eq_ignore_ascii_case(rel)
            && let Some(id) = attr("Id")
        {
            found.push((id, attr("EntryPoint").as_deref() == Some("Windows.FullTrustApplication")));
        }
    }
    found.iter().find(|(id, _)| id == name).or_else(|| found.iter().find(|(_, ft)| *ft)).or(found.first()).map(|(id, _)| id.clone())
}

/// Fallback grouping key for a window whose `app_key` returned `None` (e.g. an anti-cheat game,
/// protected process, or transient access-denied error on `OpenProcess`), so the window is never
/// dropped from the taskbar.
pub fn fallback_key(h: HWND) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    process_name(pid).map_or_else(|| format!("hwnd:{}", h.0 as isize), |n| format!("proc:{n}"))
}

/// The executable filename (`szExeFile`) of `pid` from Toolhelp32, which works even when
/// `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` is denied (PPL / anti-cheat processes).
fn process_name(pid: u32) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    if pid == 0 {
        return None;
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if e.th32ProcessID == pid {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                if !name.is_empty() {
                    found = Some(name);
                }
                break;
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        _ = CloseHandle(snap);
        found
    }
}

/// Whether a window with an empty title still represents an open app window for the taskbar.
/// Skips desktop/taskbar chrome, see-through overlays, and zero-sized helper windows.
fn show_without_title(h: HWND) -> bool {
    if matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        return false;
    }
    unsafe {
        if IsIconic(h).as_bool() {
            return true;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_APPWINDOW.0 != 0 {
            return true;
        }
        if ex & WS_EX_LAYERED.0 != 0 && ex & (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).is_ok() && r.right > r.left && r.bottom > r.top
    }
}

/// The windows the taskbar would show, with the app key lookup supplied (a per-HWND cache of
/// `app_key`).
pub fn list_windows_with(mut key: impl FnMut(HWND) -> Option<String>) -> Snapshot {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let out = unsafe { &mut *(out.0 as *mut Vec<HWND>) };
        if is_app_window(h) {
            out.push(h);
        }
        true.into()
    }
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe { _ = EnumWindows(Some(each), LPARAM(&mut hwnds as *mut _ as isize)) };

    let windows = hwnds
        .into_iter()
        .filter_map(|h| {
            let title = text(h);
            if title.is_empty() && !show_without_title(h) {
                return None;
            }
            Some(Win {
                hwnd: h.0 as isize,
                app: key(h)?,
                title,
                minimized: unsafe { IsIconic(h).as_bool() },
                monitor: monitor_origin(h),
            })
        })
        .collect();
    Snapshot { windows, active: unsafe { GetForegroundWindow().0 as isize } }
}

fn monitor_origin(h: HWND) -> (i32, i32) {
    unsafe {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        (mi.rcMonitor.left, mi.rcMonitor.top)
    }
}

/// Bring a window to the front (restoring it if minimized).
pub fn activate(hwnd: isize) {
    let h = HWND(hwnd as _);
    // Unlike SetForegroundWindow this isn't blocked for a non-foreground caller.
    unsafe { SwitchToThisWindow(h, true) };
    // ...but it does nothing while a Windows flyout holds the focus: the press on Z LAG Dock closed it
    // (flyouts::press), and Start opened otherwise is closed here with Escape. Then retry until the
    // window has the focus (the flyout gives it back to the previous window a moment later).
    let closing = flyouts::pressed().is_some();
    if closing || START_OPEN.load(Ordering::SeqCst) {
        if !closing {
            unsafe {
                use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
                keybd_event(VK_ESCAPE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), SENT);
                keybd_event(VK_ESCAPE.0 as u8, 0, KEYEVENTF_KEYUP, SENT);
            }
        }
        thread::spawn(move || {
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(50));
                unsafe {
                    SwitchToThisWindow(HWND(hwnd as _), true);
                    if GetForegroundWindow() == HWND(hwnd as _) {
                        return;
                    }
                }
            }
        });
    }
}

/// Click on the dock button of the app in front: minimize it (without waiting for it: it may hang).
pub fn minimize(hwnd: isize) {
    unsafe { _ = ShowWindowAsync(HWND(hwnd as _), SW_MINIMIZE) };
}

pub fn close_window(hwnd: isize) {
    unsafe { _ = PostMessageW(Some(HWND(hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// "End task": kill the process that owns the window (never ourselves). A Store app's frame
/// belongs to ApplicationFrameHost, which holds every Store app's: the app itself is the process of
/// the CoreWindow inside it. Suspended, that one is out of the frame: the frame is asked to close.
pub fn end_task(hwnd: isize) {
    use windows::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetClassNameW};
    unsafe {
        let mut h = HWND(hwnd as _);
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n]) == "ApplicationFrameWindow" {
            match FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                Ok(app) => h = app,
                Err(_) => return close_window(hwnd),
            }
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return;
        }
        if let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            _ = TerminateProcess(p, 1);
            _ = CloseHandle(p);
        }
    }
}

/// The shell's Properties dialog for a file (an app's exe path).
pub fn properties(path: String) {
    use windows::Win32::UI::Shell::{SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW};
    let file = HSTRING::from(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: w!("properties"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { _ = ShellExecuteExW(&mut info) };
}

pub fn launch(app: String) {
    super::startdata::count_launch(&app); // programs only: Start's "Most used"
    open(&app, &app);
}

/// `app`, but a folder's shell name (`shell:Personal`, ...) as that folder's own path: Start's
/// Documents opens the real folder, not a shell item it can't follow. Other keys are unchanged.
fn folder_path(app: &str) -> String {
    match super::startdata::shell_folder_open(app) {
        Some(p) => p,
        None => app.to_string(),
    }
}

/// A dock tile's app, started as its windows ask to be (the shortcut `app_key` kept of their
/// relaunch command): Edge's tile opens its own profile, not the one last used. Start's entries
/// start as Windows' Start does (`launch`).
pub fn launch_tile(app: String) {
    let own = app.strip_prefix(r"shell:AppsFolder\").and_then(saved_link);
    super::startdata::count_launch(&app);
    open(&app, own.as_deref().unwrap_or(&app));
}

/// Start `what` for `app`: a folder's shell name (`shell:Personal`, ...) as that folder's own
/// path, so Start's Documents opens the real folder. Other keys are unchanged.
fn open(app: &str, what: &str) {
    let app = folder_path(app);
    // A shell item without a file (the Recycle Bin, `::{GUID}`) opens through its shell: name.
    let what = if what.starts_with("::{") { format!("shell:{what}") } else { what.to_string() };
    start(&app, move || shell(w!("open"), &what, ""));
}

/// The shell's `verb` on `what`; false: it couldn't. It may take long (the app updates itself first,
/// a slow disk, the UAC prompt): never on a UI thread.
pub(super) fn shell(verb: PCWSTR, what: &str, args: &str) -> bool {
    shell_with(verb, what, args, 0).is_ok()
}

/// The shell's `open` on `what`, quietly: a link scheme only some Windows builds registered
/// (Quick Settings' `ms-controlcenter:` on Windows 11 23H2) fails instead of asking for an app
/// to open it with (SEE_MASK_FLAG_NO_UI). False: nobody took it; the caller tries the next form.
pub(super) fn open_quiet(what: &str) -> bool {
    use windows::Win32::UI::Shell::SEE_MASK_FLAG_NO_UI;
    shell_with(w!("open"), what, "", SEE_MASK_FLAG_NO_UI).is_ok()
}

/// `shell` with more SEE_MASK_* flags, and why it couldn't.
fn shell_with(verb: PCWSTR, what: &str, args: &str, flags: u32) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{COINIT_DISABLE_OLE1DDE, CoUninitialize};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    let (file, args) = (HSTRING::from(what), HSTRING::from(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | flags, // this thread ends right after
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let done = ShellExecuteExW(&mut info);
        if com {
            CoUninitialize();
        }
        done
    }
}

/// An app asked to start whose window isn't there yet.
struct Starting {
    app: String,
    /// When the shell was done with it (None: it still is at it).
    done: Option<Instant>,
    /// A window opened since.
    seen: bool,
}

static STARTING: Mutex<Vec<Starting>> = Mutex::new(Vec::new());

/// How long an app counts as starting once the shell is done, if no window comes (it went to the tray).
const STARTING_FOR: Duration = Duration::from_secs(10);

/// Run `call` (the shell starting `app`) on a thread of its own, unless one for it is still at it.
fn start(app: &str, call: impl FnOnce() -> bool + Send + 'static) {
    let app = app.to_string();
    {
        let mut all = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|s| s.done.is_none() && s.app.eq_ignore_ascii_case(&app)) {
            return;
        }
        all.retain(|s| !s.app.eq_ignore_ascii_case(&app));
        all.push(Starting { app: app.clone(), done: None, seen: false });
    }
    emit(Event::Windows);
    thread::spawn(move || {
        let ok = call();
        STARTING.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|s| {
            let it = s.app == app;
            if it {
                s.done = Some(Instant::now());
            }
            !it || ok
        });
        emit(Event::Windows);
    });
}

/// `app` was asked to start and nothing has opened yet: its tile says so.
pub fn starting(app: &str) -> bool {
    STARTING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|s| s.app.eq_ignore_ascii_case(app))
}

/// Forget the apps that have started (`opened`: a window did just now. Any: a folder's is Explorer's)
/// or never will; how long until the next one is given up on.
pub fn started(opened: bool) -> Option<Duration> {
    let mut all = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    all.retain_mut(|s| {
        s.seen |= opened;
        s.done.is_none_or(|t| !s.seen && t.elapsed() < STARTING_FOR)
    });
    all.iter().filter_map(|s| Some(STARTING_FOR.saturating_sub(s.done?.elapsed()) + Duration::from_millis(5))).min()
}

/// What pinning a file dragged onto the dock keeps: (app key, name), None if it isn't there. A program
/// is its own key; a shortcut that carries an AUMID is that app (`link_key`: a profile's shortcut
/// meets that profile's windows); another becomes the program it points to (so the pin and the
/// program's windows are one tile) unless it passes arguments or points elsewhere, then the shortcut itself stays; a
/// folder, a document or anything else is its own path, which the shell opens as it would from Explorer.
pub fn pin_target(path: &str) -> Option<(String, String)> {
    // The Recycle Bin, This PC...: their parsing name, and the name Explorer shows.
    if path.starts_with("::{") {
        return Some((path.to_string(), shell_name(path)?));
    }
    let p = std::path::Path::new(path);
    if !p.exists() {
        return None;
    }
    let name = if p.is_dir() { p.file_name() } else { p.file_stem() }.map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let key = if path.to_ascii_lowercase().ends_with(".lnk") {
        match link_key(path) {
            Some(k) => k,
            None => match super::startdata::link_details(path) {
                Some((t, false)) if t.to_ascii_lowercase().ends_with(".exe") && std::path::Path::new(&t).is_file() => canonical_app(&t),
                _ => path.to_string(),
            },
        }
    } else {
        canonical_app(path)
    };
    Some((key, name))
}

/// The Recycle Bin's parsing name (what pinning it keeps).
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// "Empty Recycle Bin", with Windows' own confirmation.
pub fn empty_recycle_bin() {
    std::thread::spawn(|| unsafe { _ = windows::Win32::UI::Shell::SHEmptyRecycleBinW(None, None, 0) });
}

/// The name Explorer shows for a shell item ("Papelera de reciclaje"). None: no such item.
pub fn shell_name(parsing: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{IShellItem, SIGDN_NORMALDISPLAY};
    unsafe {
        let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(parsing), None).ok()?;
        let n = it.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = n.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(n.0 as _));
        s
    }
}

/// Windows' "Open with" dialog for a file (the shell's "openas" verb).
pub fn open_with(path: String) {
    thread::spawn(move || shell(w!("openas"), &path, ""));
}

/// "Run as administrator" (the UAC prompt comes from the shell).
pub fn launch_admin(path: String) {
    thread::spawn(move || shell(w!("runas"), &path, ""));
}

/// Start's entry `app` as administrator, its shortcut's arguments kept. What can't be (a document, a
/// Store app) opens as always; a "No" to the UAC prompt opens nothing.
pub fn launch_as_admin(app: String) {
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::UI::Shell::SEE_MASK_FLAG_NO_UI;
    super::startdata::count_launch(&app);
    thread::spawn(move || {
        if shell_with(w!("runas"), &app, "", SEE_MASK_FLAG_NO_UI).is_err_and(|e| e.code() != ERROR_CANCELLED.to_hresult()) {
            open(&app, &app);
        }
    });
}

/// "Uninstall": Settings' Installed apps with its list filtered to `name`, as Windows' own
/// Start leaves it. The list's search box gets the name through UI Automation, whichever window
/// has the focus by then: nothing is typed (typed as keys, a slow Settings got them late, or
/// another window got them).
pub fn uninstall(name: String) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoUninitialize};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationValuePattern, TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ValuePatternId};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    use windows::core::BSTR;
    /// The search box of the apps' list (Settings' own id for it).
    const BOX: &str = "SystemSettings_StorageSense_AppSizesListFilter_DisplayStringValue";
    launch("ms-settings:appsfeatures".into());
    thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let filter = || -> windows::core::Result<()> {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let is_box = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BOX))?;
            // Settings starts and its list loads: looked for during 10 s, in Settings' window
            // (every app of its kind has a frame of this class; another's, suspended, would keep
            // the question waiting). Not there by then (a Windows whose page is another): the
            // page stays as it opened.
            for _ in 0..40 {
                thread::sleep(Duration::from_millis(250));
                let mut frame = None;
                while let Ok(h) = FindWindowExW(None, frame, w!("ApplicationFrameWindow"), None) {
                    frame = Some(h);
                    if !window_app(h).is_some_and(|w| w.id.to_ascii_lowercase().starts_with("windows.immersivecontrolpanel")) {
                        continue;
                    }
                    if let Ok(found) = uia.ElementFromHandle(h).and_then(|e| e.FindFirst(TreeScope_Descendants, &is_box)) {
                        return found.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?.SetValue(&BSTR::from(name.as_str()));
                    }
                }
            }
            Ok(())
        };
        _ = filter();
        if com {
            CoUninitialize();
        }
    });
}

/// "Open file location": Explorer with the file selected. The path passed in is a real file
/// path (from `app_path` or the item's key). Open the parent folder and select the file, the
/// way Windows' own Start menu does: explorer.exe with the folder and the file.
pub fn show_in_folder(path: String) {
    let path = path.trim().to_string();
    if path.is_empty() {
        return;
    }
    // Shell paths (shell:AppsFolder\...) can't be passed to explorer.exe /select.
    // Resolve them to a real file path first.
    let path = if path.starts_with("shell:") || path.starts_with("::{") {
        crate::shell::startdata::app_path(&path).unwrap_or(path)
    } else {
        path
    };
    let target = std::path::Path::new(&path);
    // The folder to show: the file's parent, or the file's own folder if it is a folder.
    let folder = if target.is_dir() {
        target.to_path_buf()
    } else {
        target.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| target.to_path_buf())
    };
    let folder_str = folder.display().to_string();
    if folder_str.is_empty() {
        return;
    }
    log_locate(&folder_str, &path);
    // explorer.exe /select,<full_path> : open the parent folder and select the file. Explorer's
    // command line parser handles quoted args, so spaces in the path should be fine.
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let exe = format!("{}\\explorer.exe", root.trim_end_matches('\\'));
    let cmd = format!("{exe} /select,{path}");
    log_locate_cmd(&cmd);
    // Use CreateProcessW directly so the command line is exactly what we built (no Rust
    // quoting of the argument). CreateProcessW takes the command line as a single string.
    let wide: Vec<u16> = cmd.encode_utf16().chain(Some(0)).collect();
    let mut si = STARTUPINFOW::default();
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessW(
            None,
            PCWSTR::from_raw(wide.as_ptr()),
            None,
            None,
            false,
            CREATE_NO_WINDOW.0,
            None,
            None,
            &mut si,
            &mut pi,
        )
    }
    .is_ok();
    if ok {
        unsafe { CloseHandle(Some(pi.hProcess)) };
        unsafe { CloseHandle(Some(pi.hThread)) };
    } else {
        // Fallback: just open the parent folder (shows the right folder, no selection).
        log_locate_fallback(&folder_str);
        _ = std::process::Command::new(exe).arg(&folder_str).spawn();
    }
}

/// Like `show_in_folder` but for a shell item path (e.g. "shell:AppsFolder\Microsoft.Zlagdock_...").
/// Shell item paths can't be passed directly to explorer.exe /select; we resolve them first.
pub fn show_in_folder_shell(path: String) {
    // For now, same as show_in_folder. Shell item resolution happens in app_path().
    show_in_folder(path)
}

fn log_locate(folder: &str, path: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("ZLAGDOCK-locate.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        let exists = std::path::Path::new(path).exists();
        let has_spaces = path.contains(' ');
        let folder_exists = std::path::Path::new(folder).exists();
        let _ = writeln!(f, "{t} FOLDER={folder} | exists={exists} spaces={has_spaces} folder_exists={folder_exists} path={path}",);
    }
}

fn log_locate_cmd(cmd: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("ZLAGDOCK-locate.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        let _ = writeln!(f, "{t} CMD: {cmd}",);
    }
}

fn log_locate_fallback(path: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("ZLAGDOCK-locate.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        let _ = writeln!(f, "{t} FALLBACK: opening folder directly (explorer.exe <path>) path={path}",);
    }
}

/// Every app Start lists (FOLDERID_AppsFolder), A–Z: (name, `shell:AppsFolder\<parsing name>`),
/// the same key `app_key` / `launch` / `icon_png` use. Slow-ish (~100 ms): call off the UI thread.
/// Without what Start doesn't show a user: web / readme links, uninstallers, some system components.
// ponytail: Start's own list is a shell policy we can't query; `hidden` is a heuristic by parsing
// name and title. Add to it as odd entries show up.
pub fn all_apps() -> Vec<(String, String)> {
    enum_apps(false).into_iter().map(|(n, k, _)| (n, k)).collect()
}

/// A Start entry's key (`shell:AppsFolder\<parsing name>`) as the bar keys that app (`app_key`):
/// one listed by its own id (Edge's `MSEdge`, Discord's, packaged apps) is that id, which its
/// windows carry; a program listed by its file (`{known folder}\x.exe`) is that file, its windows' exe.
pub fn dock_key(start_key: &str) -> String {
    let by_file = start_key.strip_prefix(r"shell:AppsFolder\").is_some_and(|k| k.starts_with('{'));
    by_file.then(|| super::startdata::app_path(start_key)).flatten().map_or_else(|| start_key.to_string(), |p| canonical_app(&p))
}

/// `all_apps` with each entry's shortcut target too ("" when it has none: Store apps), which
/// Start's search finds an app by (its program file's name: "code" for Visual Studio Code).
pub fn all_apps_targets() -> Vec<(String, String, String)> {
    enum_apps(true)
}

fn enum_apps(targets: bool) -> Vec<(String, String, String)> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING};
    let name = |it: &IShellItem, how: SIGDN| unsafe {
        let p = it.GetDisplayName(how).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    // The entry's System.Link.TargetParsingPath, what Explorer's Properties shows as the target.
    let target = |it: &IShellItem| unsafe {
        let Ok(p) = it.cast::<IShellItem2>().and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath)) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    let mut out = Vec::new();
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else { return out };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut one = [None];
            if items.Next(&mut one, None).is_err() {
                break;
            }
            let Some(it) = one[0].take() else { break };
            if let (Some(n), Some(p)) = (name(&it, SIGDN_NORMALDISPLAY), name(&it, SIGDN_PARENTRELATIVEPARSING)) {
                if !hidden(&n, &p) {
                    let t = if targets { target(&it) } else { String::new() };
                    out.push((n, format!("shell:AppsFolder\\{p}"), t));
                }
            }
        }
    }
    out.sort_by_cached_key(|a| a.0.to_lowercase());
    out
}

/// Apps-folder entries that aren't apps to the user: links to the web or to documents (shortcuts
/// to readmes, manuals, "Visit website"), uninstallers, and system components with no window of
/// their own that Start itself hides.
fn hidden(name: &str, id: &str) -> bool {
    let (n, i) = (name.to_lowercase(), id.to_lowercase());
    let doc = [".url", ".html", ".htm", ".chm", ".txt", ".pdf", ".md", ".rtf"].iter().any(|e| i.ends_with(e));
    let web = i.starts_with("http://") || i.starts_with("https://");
    let uninstall = ["uninstall ", "desinstalar "].iter().any(|p| n.starts_with(p));
    let system = ["clicktodoapp", "webexperiencehost"].iter().any(|c| i.contains(c));
    doc || web || uninstall || system
}

/// "lock" | "sleep" | "restart" | "shutdown" | "signout". shutdown.exe is started directly with no
/// console, never through cmd.exe (this exe has a Defender false-positive history, see 057923c).
pub fn power(action: &str) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    let args: &[&str] = match action {
        "lock" => return unsafe { _ = windows::Win32::System::Shutdown::LockWorkStation() },
        "sleep" => {
            shutdown_privilege(); // SetSuspendState needs it enabled
            // ponytail: with hibernation on and no hybrid sleep this may hibernate (SetSuspendState's
            // documented quirk); go through powercfg's settings if that bites.
            return unsafe { _ = windows::Win32::System::Power::SetSuspendState(false, false, false) };
        }
        "restart" => &["/r", "/t", "0"],
        "shutdown" => &["/s", "/t", "0"], // /t 0: apps can still object, like Start's
        "signout" => &["/l"],
        _ => return,
    };
    let exe = format!("{}\\System32\\shutdown.exe", std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()));
    _ = std::process::Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW.0).spawn();
}

fn shutdown_privilege() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut tok).is_err() {
            return;
        }
        let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(windows::core::PCWSTR::null(), SE_SHUTDOWN_NAME, &mut tp.Privileges[0].Luid).is_ok() {
            _ = AdjustTokenPrivileges(tok, false, Some(&tp as *const _), 0, None, None);
        }
        _ = CloseHandle(tok);
    }
}

/// The signed-in user's name, for Start's header.
// ponytail: the account name (%USERNAME%), not the display name; GetUserNameExW(NameDisplay) if wanted.
pub fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

/// What the keys Z LAG Dock types itself carry (`dwExtraInfo`), "LMBK". The Win key hook (the dock's
/// keyhook.rs) lets these through untouched and takes every other key as typed, injected or not:
/// a remote desktop program's Win is the user's, Z LAG Dock's own (a Win+D, the Win that opens
/// Windows' Start, an Escape that closes a flyout while Ctrl is held) is not.
pub const SENT: usize = 0x4C4D_424B;

/// The taskbar's "show desktop": Win+D, as typed (minimizes everything, again brings it all
/// back). Explorer's own toggles (the tray's WM_COMMAND 407, IShellDispatch4::ToggleDesktop)
/// did nothing with its taskbar hidden. The Win key hook skips Z LAG Dock's own keys: no Start.
pub fn toggle_desktop() {
    win_chord(Some(b'D'));
}

/// The desktop in view, never back: Win+M (minimizes every window; a second time does nothing).
/// A drag held on "show desktop", to drop onto the desktop.
pub fn show_desktop() {
    win_chord(Some(b'M'));
}

/// Type Win (+ `key`) as injected input: one `SendInput`, so nothing the user types lands between
/// its keys, with the keys' real scan codes (Win's is an extended key), as a keyboard sends them.
/// Only for chords every Windows takes (a chord the shell doesn't take types its letter into the
/// app in front: Win+N on Windows 10 did, so the clock opens its flyout by URI, `calendar`).
fn win_chord(key: Option<u8>) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY};
    let ev = |vk: VIRTUAL_KEY, up: bool| {
        let mut f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        if vk == VK_LWIN {
            f |= KEYEVENTF_EXTENDEDKEY;
        }
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: f, dwExtraInfo: SENT, ..Default::default() } } }
    };
    let mut seq = vec![ev(VK_LWIN, false)];
    if let Some(k) = key {
        seq.extend([ev(VIRTUAL_KEY(k as u16), false), ev(VIRTUAL_KEY(k as u16), true)]);
    }
    seq.push(ev(VK_LWIN, true));
    unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
}

pub fn start_menu() {
    // This click's press closed it (flyouts::press): a second click on the button only closes.
    if flyouts::pressed() == Some(Flyout::Start) {
        return;
    }
    // Pressing on the dock already closed an open Start (mouse down); the click (mouse up)
    // must not reopen it. Same toggle feel as the real Start button.
    let just_closed = START_CLOSED_AT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_millis(500));
    if just_closed && !START_OPEN.load(Ordering::SeqCst) {
        return;
    }
    // Asked for: this one may come up while Z LAG Dock's replaces it (`watch_start`).
    *START_ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    // On the clicked dock's monitor (the Win key opens it on the primary while taskbars are hidden).
    if let Ok((launcher, monitor)) = immersive_here() {
        let shown = unsafe {
            let (l, mut visible) = (launcher.as_raw(), BOOL(0));
            if slot::<IsVisible>(&launcher, IS_VISIBLE)(l, &mut visible).is_ok() && visible.as_bool() {
                slot::<Call>(&launcher, DISMISS)(l)
            } else {
                _ = slot::<Connect>(&launcher, CONNECT_TO_MONITOR)(l, monitor.as_raw());
                slot::<ShowStartView>(&launcher, SHOW_START_VIEW)(l, 11, 0) // undocumented
            }
        };
        if shown.is_ok() {
            return;
        }
    }
    win_chord(None);
}

/// Clock click: Windows' own notification center with the calendar (Windows 10: the Action
/// Center), by its URI like the bell's. Never Win+N typed as keys: where the shell doesn't take
/// that chord (Windows 10 has none, or Explorer is busy) the "n" went to the app in front.
/// ponytail: Explorer opens it on the primary monitor while its taskbars are hidden.
pub fn calendar() {
    launch("ms-actioncenter:".into());
}

/// The charms bar's Search: Windows' own search (Win+S, as typed), over whatever has the focus.
/// The Win key hook skips Z LAG Dock's own keys, so this never reaches Z LAG Dock's own Start.
pub fn search() {
    win_chord(Some(b'S'));
}

// IImmersiveLauncher10RS vtable slots (IUnknown is 0-2) and their signatures.
const SHOW_START_VIEW: usize = 3;
const DISMISS: usize = 4;
const IS_VISIBLE: usize = 7;
const CONNECT_TO_MONITOR: usize = 10;
type Call = unsafe extern "system" fn(*mut c_void) -> HRESULT;
type ShowStartView = unsafe extern "system" fn(*mut c_void, i32, i32) -> HRESULT;
type IsVisible = unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT;
type Connect = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;

/// Method `i` of a COM object's vtable, as `F`.
unsafe fn slot<F>(obj: &impl Interface, i: usize) -> F {
    unsafe { std::mem::transmute_copy(&*(*(obj.as_raw() as *const *const usize)).add(i)) }
}

/// Explorer's Start launcher and the immersive monitor under the cursor, i.e. the clicked dock's.
/// ponytail: undocumented ImmersiveShell COM; if Microsoft changes these GUIDs or vtable slots
/// this errs (or, worst case, misbehaves) and callers fall back to the Win key.
fn immersive_here() -> windows::core::Result<(IUnknown, IUnknown)> {
    const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
    const SID_MONITOR_SERVICE: GUID = GUID::from_u128(0x47094e3a_0cf2_430f_806f_cf9e4f0f12dd);
    const IID_MONITOR_SERVICE: GUID = GUID::from_u128(0x4d4c1e64_e410_4faa_bafa_59ca069bfec2);
    const SID_LAUNCHER: GUID = GUID::from_u128(0x6f86e01c_c649_4d61_be23_f1322ddeca9d);
    const IID_LAUNCHER: GUID = GUID::from_u128(0xd8d60399_a0f1_f987_5551_321fd1b49864);
    const QUERY_SERVICE: usize = 3; // IServiceProvider
    const GET_FROM_HANDLE: usize = 6; // IImmersiveMonitorService: GetCount, GetConnectedCount, GetAt, GetFromHandle
    type QueryService = unsafe extern "system" fn(*mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    type GetFromHandle = unsafe extern "system" fn(*mut c_void, HMONITOR, *mut *mut c_void) -> HRESULT;
    unsafe {
        // Callers are the dock's and Settings' UI threads (already STA); this is a no-op there.
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IServiceProvider = CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)?;
        // A null "success" must not become an IUnknown (its drop would Release null).
        let own = |p: *mut c_void| -> windows::core::Result<IUnknown> { if p.is_null() { Err(E_POINTER.into()) } else { Ok(IUnknown::from_raw(p)) } };
        let service = |sid: GUID, iid: GUID| -> windows::core::Result<IUnknown> {
            let mut p = null_mut();
            slot::<QueryService>(&shell, QUERY_SERVICE)(shell.as_raw(), &sid, &iid, &mut p).ok()?;
            own(p)
        };
        let monitors = service(SID_MONITOR_SERVICE, IID_MONITOR_SERVICE)?;
        let launcher = service(SID_LAUNCHER, IID_LAUNCHER)?;
        let mut pt = POINT::default();
        GetCursorPos(&mut pt)?;
        let mut monitor = null_mut();
        slot::<GetFromHandle>(&monitors, GET_FROM_HANDLE)(monitors.as_raw(), MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut monitor).ok()?;
        Ok((launcher, own(monitor)?))
    }
}

static START_OPEN: AtomicBool = AtomicBool::new(false);
static START_CLOSED_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Z LAG Dock's Start replaces Windows' (`replace_start`).
static REPLACES: AtomicBool = AtomicBool::new(false);
/// When Windows' Start was last asked for (`start_menu`).
static START_ASKED: Mutex<Option<Instant>> = Mutex::new(None);
/// A Windows' Start that came up unasked was shut and is out of the way (`take_start_shut`).
static START_GONE: AtomicBool = AtomicBool::new(false);

/// Z LAG Dock's Start replaces (`on`) Windows' or doesn't. While it does, a Windows' Start nobody
/// asked for (`start_menu`) is shut, and `take_start_shut` tells.
pub fn replace_start(on: bool) {
    REPLACES.store(on, Ordering::Relaxed);
    // Start already in front when Z LAG Dock's replaces it (at boot, or a settings change): shut it
    // without opening Z LAG Dock's, like the Windows taskbar is kept away at boot.
    if on {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() && is_start_host(fg) {
            shut_stray_start(false);
        }
    }
}

/// Windows' Start or its search came to the front unasked, though Z LAG Dock's Start replaces it: a Win
/// tap the key hook didn't get or couldn't replace (an elevated window in front, the hook not in
/// yet), a touch gesture, a program asking Explorer for Start. If it's Start, it is shut.
///
/// On a thread of its own, asking until it knows: the window is in front some 40 ms before the
/// launcher says it is Start, and only the launcher tells (Windows 11 26H2 draws Start in the
/// search's process). Then until the front is somebody else's: an elevated window may get it back
/// without an event for us.
fn shut_stray_start(open_ours: bool) {
    use windows::Win32::System::Com::CoUninitialize;
    let until = |tries: u32, f: &dyn Fn() -> bool| (0..tries).any(|_| f() || { thread::sleep(Duration::from_millis(10)); false });
    thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let elsewhere = || { let h = GetForegroundWindow(); !h.is_invalid() && !is_start_host(h) };
        if until(50, &dismiss_start) && until(200, &elsewhere) {
            START_OPEN.store(false, Ordering::SeqCst);
            if open_ours {
                START_GONE.store(true, Ordering::Release);
            }
            emit(Event::Foreground(GetForegroundWindow().0 as isize));
        }
        if com {
            CoUninitialize();
        }
    });
}

/// Shut Windows' Start, by its launcher. False: it isn't Start that is up (its host has other
/// windows) or it can't be told, and nothing is done.
fn dismiss_start() -> bool {
    let Ok((launcher, _)) = immersive_here() else { return false };
    unsafe {
        let (l, mut visible) = (launcher.as_raw(), BOOL(0));
        slot::<IsVisible>(&launcher, IS_VISIBLE)(l, &mut visible).is_ok() && visible.as_bool() && slot::<Call>(&launcher, DISMISS)(l).is_ok()
    }
}

/// A Windows' Start nobody asked for was shut, and has given the focus back, since the last call:
/// Z LAG Dock's can open now. Opened before that, it lost the focus to the window Windows gives it
/// back to, and closed.
pub fn take_start_shut() -> bool {
    START_GONE.swap(false, Ordering::Acquire)
}

/// `h` is Windows' Start or its search: Windows 11's hosts, Windows 10's two (SearchUI before 2004).
fn is_start_host(h: HWND) -> bool {
    let exe = exe_path(h).unwrap_or_default().to_ascii_lowercase();
    ["\\startmenuexperiencehost.exe", "\\searchhost.exe", "\\searchapp.exe", "\\searchui.exe"].iter().any(|s| exe.ends_with(*s))
}

/// Windows' Start or search has the focus. It draws above everything of ours (its own band), so
/// what the dock shows over the bar (the name label) would end up under it.
pub fn start_open() -> bool {
    START_OPEN.load(Ordering::SeqCst)
}

/// Track when Start (or its search) gains/loses the foreground, and tell the docks at once
/// which window is in front (their poll is too slow for the active-app line and for clicks).
/// Call on the main thread (out-of-context hooks are delivered through its message loop).
pub fn watch_start() {
    unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
        emit(Event::Foreground(h.0 as isize));
        let open = is_start_host(h);
        let was = START_OPEN.swap(open, Ordering::SeqCst);
        if was && !open {
            *START_CLOSED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        // Not one that was asked for, nor Start back from its own search.
        let asked = START_ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if open && !was && !asked && REPLACES.load(Ordering::Relaxed) {
            shut_stray_start(true);
        }
        URGENT.store(true, Ordering::Release);
        wake();
    }
    /// Windows' Start shown though Z LAG Dock's replaces it: shut it as it shows, like the taskbar
    /// is tucked back whenever it shows at boot (`taskbar::tuck`).
    unsafe extern "system" fn on_start_show(_: HWINEVENTHOOK, _: u32, h: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || START_OPEN.load(Ordering::SeqCst) || !REPLACES.load(Ordering::Relaxed) || !is_start_host(h) {
            return;
        }
        let asked = START_ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if !asked {
            shut_stray_start(true);
        }
    }
    /// Windows appearing, closing, retitling, (un)minimizing, moving between monitors or desktops.
    unsafe extern "system" fn on_change(_: HWINEVENTHOOK, _: u32, _: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
        if id_object == OBJID_WINDOW.0 && id_child == CHILDID_SELF as i32 {
            wake();
        }
    }
    unsafe {
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_start_show), 0, 0, WINEVENT_OUTOFCONTEXT);
        for (lo, hi) in [
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            // Not WINEVENT_SKIPOWNPROCESS: Settings has a dock icon too.
            SetWinEventHook(lo, hi, None, Some(on_change), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
    }
}

static ICONS: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// 64 px icon of an exe/lnk/AppsFolder item as a PNG data URL. Cached for the session.
pub fn app_icon(app: String) -> Option<String> {
    let mut cache = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    cache.entry(app.clone()).or_insert_with(|| icon_png(&app)).clone()
}

type SrcIcon = Option<std::sync::Arc<(u32, u32, Vec<u8>)>>;
static SRC_ICONS: Mutex<Option<HashMap<String, SrcIcon>>> = Mutex::new(None);

/// 64 px RGBA icon of a media session's source (its AUMID: `shell:AppsFolder\<id>`, else an exe
/// path / a file name on PATH). Cached per id. Blocks (shell): not on a UI thread.
pub fn source_icon(aumid: &str) -> SrcIcon {
    if let Some(c) = SRC_ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(aumid) {
        return c.clone();
    }
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let on_path = || std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(aumid)).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned());
    let icon = icon_rgba(&format!("shell:AppsFolder\\{aumid}"), 64)
        .or_else(|| icon_rgba(aumid, 64))
        .or_else(|| icon_rgba(&on_path()?, 64))
        .map(std::sync::Arc::new);
    SRC_ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(aumid.to_string(), icon.clone());
    icon
}

fn icon_png(app: &str) -> Option<String> {
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let (w, h, px) = icon_rgba(app, 64)?;
    png_url(w, h, &px)
}

/// `px` px icon of an exe/lnk/AppsFolder item as straight RGBA (w, h, pixels). Needs COM on the
/// calling thread.
pub fn icon_rgba(app: &str, px: i32) -> Option<(u32, u32, Vec<u8>)> {
    shell_icon(app, px, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
}

/// The same, `px` square exactly: scaled by the shell from its best frame, as Explorer draws it
/// (applook draws on it at that size, with no resampling of its own).
pub fn icon_rgba_exact(app: &str, px: i32) -> Option<(u32, u32, Vec<u8>)> {
    shell_icon(app, px, SIIGBF_ICONONLY)
}

fn shell_icon(app: &str, px: i32, flags: SIIGBF) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(app), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: px, cy: px }, flags).ok()?;
        let pixels = bitmap_bgra(bmp);
        _ = DeleteObject(HGDIOBJ(bmp.0));
        let (w, h, mut px) = pixels?;
        // BGRA premultiplied -> RGBA straight. No alpha at all means an opaque bitmap.
        let opaque = px.chunks(4).all(|p| p[3] == 0);
        for p in px.chunks_mut(4) {
            p.swap(0, 2);
            let a = p[3] as u32;
            if opaque {
                p[3] = 255;
            } else if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255) / a).min(255) as u8;
                }
            }
        }
        Some((w, h, px))
    }
}

/// Raw 32-bit top-down BGRA pixels of a bitmap. Doesn't free it.
pub fn bitmap_bgra(bmp: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut info = BITMAP::default();
        GetObjectW(HGDIOBJ(bmp.0), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bmi, DIB_RGB_COLORS);
        _ = DeleteDC(dc);
        (rows != 0).then_some((w as u32, h as u32, px))
    }
}

pub(crate) fn png_url(w: u32, h: u32, rgba: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(out)))
}

/// Z LAG Dock's own windows, by HWND: how "a window of ours" is told from the shell's own when
/// the dock runs inside Explorer's process (its pid is then Explorer's, and tells nothing).
static OWN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Running hosted inside the shell (the proxy DLL), not as ZLagDock.exe.
static HOSTED: AtomicBool = AtomicBool::new(false);

/// The dock runs inside the shell's process (see `apps/shim`): window ownership is by the
/// [`is_own`] registry, never by pid.
pub fn set_hosted(on: bool) {
    HOSTED.store(on, Ordering::Relaxed);
}

/// Whether the dock runs inside the shell's process.
pub fn hosted() -> bool {
    HOSTED.load(Ordering::Relaxed)
}

/// The module Z LAG Dock's own windows and hooks belong to: this process's exe, or the proxy
/// DLL's when hosted inside Explorer (set once by the shim's entry).
static MODULE: AtomicUsize = AtomicUsize::new(0);

/// Hosted inside the shell: the dock's code (window classes, hooks) lives in the DLL at `m`.
pub fn set_host_module(m: usize) {
    MODULE.store(m, Ordering::Relaxed);
}

/// The HINSTANCE for Z LAG Dock's own windows and hooks (the DLL's when hosted).
pub fn module() -> windows::Win32::Foundation::HINSTANCE {
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let m = MODULE.load(Ordering::Relaxed);
    if m != 0 {
        HINSTANCE(m as *mut std::ffi::c_void)
    } else {
        unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() }
    }
}

/// One of our windows was created (the dock's window procedures call this on WM_CREATE).
pub fn mark_own(h: isize) {
    let mut v = OWN.lock().unwrap_or_else(|e| e.into_inner());
    if !v.contains(&h) {
        v.push(h);
    }
}

/// One of our windows is gone (WM_DESTROY): its handle may come back as somebody else's.
pub fn unmark_own(h: isize) {
    OWN.lock().unwrap_or_else(|e| e.into_inner()).retain(|&x| x != h);
}

/// Window `h` is one of Z LAG Dock's: registered at creation, or (own process) by pid.
pub fn is_own(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    if OWN.lock().unwrap_or_else(|e| e.into_inner()).contains(&(h.0 as isize)) {
        return true;
    }
    if HOSTED.load(Ordering::Relaxed) {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid != 0 && pid == std::process::id()
}

/// Docks and whether each is hidden for a fullscreen app.
static DOCKS: Mutex<Vec<(isize, bool)>> = Mutex::new(Vec::new());
/// Set by the window-event hooks (watch_start); wakes the watcher thread.
static DIRTY: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();
/// The foreground changed (on_foreground): the watcher doesn't wait out its coalescing pause, so
/// the Win key in a game brings the bar up at once even while the game retitles constantly.
static URGENT: AtomicBool = AtomicBool::new(false);

/// Re-check the docks now (window hooks call it; so can the frontend, e.g. on the appbar's
/// ABN_FULLSCREENAPP notification).
pub fn wake() {
    *DIRTY.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.notify_one();
}

/// Emit `Event::Fullscreen` when a fullscreen app (game, video) comes to the front on a dock's
/// monitor or leaves, and `Event::Windows` when the window list changed so nobody has to poll it.
/// One thread for all docks, asleep until a window event. Browser F11 only moves a window
/// (LOCATIONCHANGE fires on every mouse move, too costly to hook): appbar docks get
/// ABN_FULLSCREENAPP for it and call `wake()`.
pub fn watch_fullscreen(dock: isize) {
    DOCKS.lock().unwrap_or_else(|e| e.into_inner()).push((dock, false));
    static START: Once = Once::new();
    START.call_once(|| { thread::spawn(|| {
        loop {
            let mut dirty = WAKE.wait_while(DIRTY.lock().unwrap_or_else(|e| e.into_inner()), |d| !*d).unwrap();
            let changed = std::mem::take(&mut *dirty);
            drop(dirty);
            // The shell took the focus on a hidden dock's monitor (Win pressed in a game, a click on
            // the bar's edge): it shows now. That's the user asking for it, nothing to wait out.
            URGENT.store(false, Ordering::Release);
            for (dock, hidden) in DOCKS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().filter(|(d, hidden)| *hidden && unsafe { shell_focus(HWND(*d as _)) }) {
                *hidden = false;
                emit(Event::Fullscreen { dock: *dock, full: false });
            }
            crate::shell::taskbar::keep_work_areas();
            // A dock hides or shows only if it still should a moment later: a game opening or
            // closing passes through windows that cover the monitor for an instant (its own on the
            // way out, a launcher, a resolution change), each of which flashed the bar.
            let flips: Vec<isize> = DOCKS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(d, hidden)| unsafe { fullscreen_in_front(HWND(*d as _)) } != *hidden).map(|d| d.0).collect();
            if !flips.is_empty() {
                thread::sleep(Duration::from_millis(250));
                for (dock, hidden) in DOCKS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().filter(|(d, _)| flips.contains(d)) {
                    let full = unsafe { fullscreen_in_front(HWND(*dock as _)) };
                    if full != *hidden {
                        *hidden = full;
                        emit(Event::Fullscreen { dock: *dock, full });
                    }
                }
            }
            if changed {
                emit(Event::Windows);
            }
            // Coalesce bursts: opening a window fires a dozen events, some apps retitle constantly
            // (a game's title with its fps). A change of foreground cuts it short.
            if changed {
                drop(WAKE.wait_timeout_while(DIRTY.lock().unwrap_or_else(|e| e.into_inner()), Duration::from_millis(200), |_| !URGENT.load(Ordering::Acquire)));
            }
        }
    }); });
}

/// A dock window is going away (monitor unplugged, docks rebuilt).
pub fn unwatch_fullscreen(dock: isize) {
    DOCKS.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| d.0 != dock);
}

/// Windows' Alt+Tab switcher, Task View (Win+Tab), or Snap Assist overlay.
fn is_task_switcher(cls: &str) -> bool {
    matches!(
        cls,
        "XamlExplorerHostIslandWindow"
            | "MultitaskingViewFrame"
            | "TaskSwitcherWnd"
            | "TaskSwitcherOverlayWnd"
    )
}

/// The shell has the focus: Alt+Tab / Task View anywhere, or on dock `dock`'s monitor: Z LAG Dock
/// (its Start, a bar menu or panel), Windows' Start / search / Quick Settings / notifications, or
/// Explorer's taskbar.
unsafe fn shell_focus(dock: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let cls = class(fg);
        if is_task_switcher(&cls) {
            return true;
        }
        if MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) != MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST) {
            return false;
        }
        is_own(fg)
            || START_OPEN.load(Ordering::SeqCst)
            || matches!(cls.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
            || flyouts::in_front().is_some()
    }
}

unsafe fn fullscreen_in_front(dock: HWND) -> bool {
    unsafe {
        // With no app in focus (see below): the topmost window on the dock's monitor. Owned and
        // always-on-top ones count only while they cover the monitor (a
        // slideshow, a player's fullscreen view); else they float over whatever is under it, a
        // fullscreen game included, and used to keep the bar up over it: a browser's bubble over
        // its F11 view, a game's dialog, picture in picture, a pinned note, an FPS counter. Not:
        // - a see-through overlay (layered and click-through or never activated: a screen tint,
        //   a recorder's frame), which covers the monitor while showing nothing;
        // - one its app marked "NonRudeHWND", Windows' own "never fullscreen" mark (the desktop).
        struct Q { mon: HMONITOR, area: RECT, top: HWND }
        unsafe extern "system" fn each(h: HWND, q: LPARAM) -> BOOL {
            let q = unsafe { &mut *(q.0 as *mut Q) };
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
            let overlay = ex & WS_EX_LAYERED.0 != 0 && ex & (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0;
            if shown(h, true)
                && !overlay
                && unsafe { !IsIconic(h).as_bool() && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == q.mon }
                && !matches!(class(h).as_str(), "Progman" | "WorkerW")
                && unsafe { GetPropW(h, w!("NonRudeHWND")) }.0.is_null()
                && ((ex & WS_EX_TOPMOST.0 == 0 && is_app_window(h)) || covers(h, q.area))
            {
                q.top = h;
                return false.into();
            }
            true.into()
        }
        let mon = MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        // The shell has the focus on this monitor (our Start or a bar menu, Windows' Start or
        // search, the taskbar): the bar shows over the fullscreen app, as Windows' taskbar does when
        // Win is pressed in a game. The app taking the focus back hides it again, once the pointer
        // is off Z LAG Dock: a press on the bar closes Windows' Start (flyouts::press), which hands the
        // focus back to the app while the pointer is still on the bar or on one of its panels.
        if shell_focus(dock) {
            return false;
        }
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() && MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) == mon && is_own(WindowFromPoint(p)) {
            return false; // re-checked when the pointer leaves (app.rs, Msg::Leave)
        }
        // An app with the focus on this monitor is the one in front, as for Windows' taskbar:
        // switching from a fullscreen game on this monitor to another app on this monitor shows the
        // bar, though the game (often always on top and covering the monitor) stays first in the
        // z-order. When the focus is on another monitor, this monitor's z-order decides so a
        // fullscreen video or game here keeps hiding its bar while you work on the other screen.
        // A dialog of the game's isn't an app window: the z-order decides for it too.
        let mut q = Q { mon, area: m, top: HWND::default() };
        let fg = GetForegroundWindow();
        if !fg.is_invalid()
            && is_app_window(fg)
            && !IsIconic(fg).as_bool()
            && MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) == mon
            && !matches!(class(fg).as_str(), "Progman" | "WorkerW")
        {
            // "NonRudeHWND" (Discord sets it) says the app is never fullscreen, not that it has no focus.
            if !GetPropW(fg, w!("NonRudeHWND")).0.is_null() {
                return false;
            }
            q.top = fg;
        } else {
            _ = EnumWindows(Some(each), LPARAM(&mut q as *mut _ as isize));
        }
        let fg = q.top;
        let mut r = RECT::default();
        if fg.is_invalid() || GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        // A maximized window with a frame is never fullscreen, even when it covers the whole
        // monitor: games and F11 aren't maximized (borderless popups sized to the monitor), and one
        // that is has no caption nor frame. It's one that went over the bar: pulled back off it.
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        let framed = style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0;
        if IsZoomed(fg).as_bool() && framed {
            fit_maximized(dock, fg, m, mi.rcWork, r);
            return false;
        }
        covers(fg, m)
    }
}

/// Window `h` covers all of `m` (a monitor's rectangle). One with a title bar only by what's inside
/// its frame, or when the window is exactly the monitor: a window merely
/// dragged to fill the screen spills its invisible resize borders past the monitor and isn't
/// fullscreen; a game that pushes its title bar off the top is, and so is one whose own display
/// mode keeps its frame but sizes it to the monitor. Any other by the whole window.
fn covers(h: HWND, m: RECT) -> bool {
    let fills = |r: RECT| r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
    let mut r = RECT::default();
    unsafe {
        if GetWindowRect(h, &mut r).is_err() || !fills(r) {
            return false;
        }
        if r == m || GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0 {
            return true;
        }
        let mut o = POINT::default();
        if GetClientRect(h, &mut r).is_err() || !ClientToScreen(h, &mut o).as_bool() {
            return false;
        }
        fills(RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y })
    }
}

/// Some app window on the dock's monitor is maximized, focused or not: smart hiding's cue
/// (the dock's `hideMode` "smart"). Minimized, closed and other-desktop windows don't count.
pub fn any_maximized(dock: isize) -> bool {
    struct Find {
        monitor: HMONITOR,
        found: bool,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let find = unsafe { &mut *(l.0 as *mut Find) };
        unsafe {
            if !IsZoomed(h).as_bool() || IsIconic(h).as_bool() || is_own(h) || !is_app_window(h) {
                return true.into();
            }
            if matches!(class(h).as_str(), "Progman" | "WorkerW") {
                return true.into();
            }
            let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
            if style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0 {
                return true.into();
            }
            find.found = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == find.monitor;
        }
        (!find.found).into()
    }
    unsafe {
        let mut find = Find { monitor: MonitorFromWindow(HWND(dock as *mut std::ffi::c_void), MONITOR_DEFAULTTONEAREST), found: false };
        _ = EnumWindows(Some(each), LPARAM(&mut find as *mut Find as isize));
        find.found
    }
}

/// Last window `fit_maximized` moved, when and how many times in a row: an app that keeps
/// growing back over the bar is left alone instead of fought forever.
static FITTED: Mutex<Option<(isize, Instant, u32)>> = Mutex::new(None);

/// A maximized window on a dock's monitor that reaches into the dock's strip: its edge on the
/// dock's side is moved back to the strip. On a secondary monitor Windows maximizes to the whole
/// monitor, over the bar, when that monitor's work area wasn't shrunk for the strip or when it
/// adjusts the size the app asked for (given for the primary monitor) to the full monitor. Its
/// other edges and the resize borders that spill past them stay as Windows put them.
unsafe fn fit_maximized(dock: HWND, h: HWND, m: RECT, work: RECT, r: RECT) {
    let Some((at, th)) = crate::shell::taskbar::strip(dock) else { return };
    if th == 0 {
        return; // no strip reserved (auto-hide or floating overlay): the window may reach the edge
    }
    use crate::settings::Position;
    // Invisible resize border, as on the other edges (measured on one away from the bar).
    let b = if at == Position::Left { (r.bottom - work.bottom).clamp(0, 32) } else { (work.left - r.left).clamp(0, 32) };
    let mut want = r;
    match at {
        Position::Top => {
            want.top = work.top.max(m.top + th) - b;
            if r.top >= want.top {
                return;
            }
        }
        Position::Bottom => {
            want.bottom = work.bottom.min(m.bottom - th) + b;
            if r.bottom <= want.bottom {
                return;
            }
        }
        Position::Left => {
            want.left = work.left.max(m.left + th) - b;
            if r.left >= want.left {
                return;
            }
        }
        Position::Right => {
            want.right = work.right.min(m.right - th) + b;
            if r.right <= want.right {
                return;
            }
        }
    }
    let mut last = FITTED.lock().unwrap_or_else(|e| e.into_inner());
    let n = match *last {
        Some((w, at, n)) if w == h.0 as isize && at.elapsed() < Duration::from_secs(2) => n + 1,
        _ => 1,
    };
    *last = Some((h.0 as isize, Instant::now(), n));
    if n > 3 {
        return;
    }
    unsafe {
        _ = SetWindowPos(h, None, want.left, want.top, want.right - want.left, want.bottom - want.top,
            SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

#[cfg(test)]
mod tests {
    /// A start the shell is stuck on (an app updating itself) keeps nobody waiting.
    #[test]
    fn starting_an_app_waits_for_nothing() {
        use super::{STARTING_FOR, start, started, starting};
        use std::{sync::mpsc, thread, time::{Duration, Instant}};
        let until = |f: &dyn Fn() -> bool| (0..200).any(|_| f() || { thread::sleep(Duration::from_millis(10)); false });
        let (go, stuck) = mpsc::channel::<bool>();
        let t = Instant::now();
        start("proc:slow", move || stuck.recv().unwrap());
        assert!(t.elapsed() < Duration::from_secs(1) && starting("PROC:slow"));
        start("proc:slow", || panic!("asked twice"));
        assert_eq!(started(true), None); // some window opened, but the shell isn't done
        assert!(starting("proc:slow"));
        go.send(true).unwrap();
        assert!(until(&|| { started(false); !starting("proc:slow") }));
        // No window yet: it is given up on after a while; one opens: done.
        start("proc:quiet", || true);
        assert!(until(&|| started(false).is_some()));
        assert!(started(false).unwrap() <= STARTING_FOR + Duration::from_millis(5) && starting("proc:quiet"));
        started(true);
        assert!(!starting("proc:quiet"));
        // It couldn't.
        start("proc:gone", || false);
        assert!(until(&|| !starting("proc:gone")));
    }

    /// The shell starts a program from such a thread (one without a window, that ends at once).
    #[test]
    fn the_shell_starts_a_program() {
        assert!(std::thread::spawn(|| super::shell(windows::core::w!("open"), "rundll32.exe", "")).join().unwrap());
    }

    use super::{canonical_app, hidden, manifest_app, pin_target, program_of, same_program, split_command};

    #[test]
    fn one_program_named_two_ways() {
        // A Store app's AUMID and an exe in its package folder: one package.
        let pkg = program_of(r"shell:AppsFolder\Acme.Notes_abc123xyz!App").unwrap();
        assert_eq!(pkg, "pkg:acme.notes_abc123xyz");
        assert_eq!(program_of(r"C:\Program Files\WindowsApps\Acme.Notes_1.2.3.0_x64__abc123xyz\app\notes.exe").as_deref(), Some(pkg.as_str()));
        // A launcher stub and the version folder's program under it; not two programs that share a name.
        assert!(same_program(r"c:\u\acme\notes.exe", r"c:\u\acme\app-1.2.3\notes.exe"));
        assert!(!same_program(r"c:\u\acme\notes.exe", r"c:\u\other\notes.exe"));
        assert!(!same_program("pkg:acme.notes_abc123xyz", r"c:\u\acme\notes.exe"));
        // A document names no program.
        assert_eq!(program_of(r"C:\u\notes.txt"), None);
    }

    #[test]
    fn packaged_apps() {
        // Teams' manifest: two applications share its exe.
        let xml = r#"<Applications>
    <Application Id="MSTeamsRemoteModuleContainer" Executable="ms-teams.exe" EntryPoint="Windows.PartialTrustApplication">
    <Application Id="MSTeams" Executable="ms-teams.exe" EntryPoint="Windows.FullTrustApplication">
    <Application
        Id="Updater" Executable="app/update.exe">
  </Applications>"#;
        assert_eq!(manifest_app(xml, "MSTeams", "ms-teams.exe").as_deref(), Some("MSTeams"));
        assert_eq!(manifest_app(xml, "Other", "ms-teams.exe").as_deref(), Some("MSTeams")); // the full-trust one
        assert_eq!(manifest_app(xml, "MSTeams", r"app\update.exe").as_deref(), Some("Updater")); // attributes on new lines, / or \
        assert_eq!(manifest_app(xml, "MSTeams", "nope.exe"), None);
        // Not packaged, or already an AUMID: as they are.
        assert_eq!(canonical_app(r"C:\Program Files\App\app.exe"), r"C:\Program Files\App\app.exe");
        assert_eq!(canonical_app(r"shell:AppsFolder\MSEdge"), r"shell:AppsFolder\MSEdge");
        // File Explorer's windows (explorer.exe, any case) and its pin are one app.
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(canonical_app(&format!(r"{root}\explorer.exe")), r"shell:AppsFolder\Microsoft.Windows.Explorer");
        assert_eq!(canonical_app(&format!(r"{}\EXPLORER.EXE", root.to_uppercase())), r"shell:AppsFolder\Microsoft.Windows.Explorer");
        assert_eq!(canonical_app(r"C:\Games\explorer.exe"), r"C:\Games\explorer.exe"); // not Windows'
        // Packaged but unreadable: as it is too.
        let gone = r"C:\Program Files\WindowsApps\Gone_1.0.0.0_x64__abc\gone.exe";
        assert_eq!(canonical_app(gone), gone);
    }

    #[test]
    fn dropped_files() {
        let dir = std::env::temp_dir().join(format!("Z LAG Dock-pin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Plans v1.2")).unwrap();
        let (doc, exe) = (dir.join("Notes.final.txt"), dir.join("tool.exe"));
        std::fs::write(&doc, "x").unwrap();
        std::fs::write(&exe, "x").unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
        // A document, a program and a folder are their own key, named like the file (a folder keeps its dots).
        assert_eq!(pin_target(&s(&doc)), Some((s(&doc), "Notes.final".into())));
        assert_eq!(pin_target(&s(&exe)), Some((s(&exe), "tool".into())));
        assert_eq!(pin_target(&s(&dir.join("Plans v1.2"))), Some((s(&dir.join("Plans v1.2")), "Plans v1.2".into())));
        // What isn't there pins nothing.
        assert_eq!(pin_target(&s(&dir.join("gone.txt"))), None);
        _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relaunch_command() {
        // Chromium's, on a profile's window.
        assert_eq!(split_command(r#""C:\E\msedge.exe" --profile-directory="Profile 1""#), (r"C:\E\msedge.exe", r#"--profile-directory="Profile 1""#));
        assert_eq!(split_command(r"C:\x.exe  -a b"), (r"C:\x.exe", "-a b"));
        assert_eq!(split_command(r#""C:\x y\a.exe""#), (r"C:\x y\a.exe", ""));
    }

    #[test]
    fn apps_folder_noise() {
        assert!(hidden("Click to Do", "MicrosoftWindows.Client.CoreAI_cw5n1h2txyewy!ClickToDoApp"));
        assert!(hidden("Uninstall Node.js", "Microsoft.AutoGenerated.{E5A4}"));
        assert!(hidden("Git Release Notes", r"{6D80}\Git\ReleaseNotes.html"));
        assert!(hidden("Node.js website", "https://nodejs.org/"));
        assert!(!hidden("Call of Duty", "steam://rungameid/1938090"));
        assert!(!hidden("Microsoft Edge", "MSEdge"));
    }

    #[test]
    fn task_switcher_classes() {
        assert!(super::is_task_switcher("XamlExplorerHostIslandWindow"));
        assert!(super::is_task_switcher("MultitaskingViewFrame"));
        assert!(super::is_task_switcher("TaskSwitcherWnd"));
        assert!(super::is_task_switcher("TaskSwitcherOverlayWnd"));
        assert!(!super::is_task_switcher("Chrome_WidgetWin_1"));
        assert!(!super::is_task_switcher("Shell_TrayWnd"));
    }
}

#[cfg(test)]
mod maximized_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SW_MAXIMIZE, SW_MINIMIZE, ShowWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_POPUP};
    use windows::core::w;

    /// Smart hiding: a maximized window counts with another one in front, and stops counting once
    /// minimized or closed.
    #[test]
    fn maximized_window_counts_until_minimized_or_closed() {
        unsafe {
            let make = |style| CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("t"), style, 10, 10, 300, 200, None, None, None, None).unwrap();
            super::set_hosted(true); // so this process's own test windows count as apps
            let dock = make(WS_POPUP);
            assert!(!any_maximized(dock.0 as isize));
            let app = make(WS_OVERLAPPEDWINDOW);
            _ = ShowWindow(app, SW_MAXIMIZE);
            let other = make(WS_OVERLAPPEDWINDOW);
            _ = ShowWindow(other, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            assert!(any_maximized(dock.0 as isize));
            _ = ShowWindow(app, SW_MINIMIZE);
            assert!(!any_maximized(dock.0 as isize));
            _ = ShowWindow(app, SW_MAXIMIZE);
            _ = DestroyWindow(app);
            assert!(!any_maximized(dock.0 as isize));
            _ = DestroyWindow(other);
            _ = DestroyWindow(dock);
            super::set_hosted(false);
        }
    }
}
