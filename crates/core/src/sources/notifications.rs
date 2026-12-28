//! Windows' notifications, for the tray's bell (Windows 11's, next to the clock): how many wait in
//! the notification center, and whether Do not disturb is on.
//! - How many: `UserNotificationListener`, which works without package identity while the user
//!   lets desktop apps read notifications (Settings > Privacy & security > Notifications, on by
//!   default); otherwise None and the bell shows no number. Its `NotificationChanged` event needs
//!   package identity (it fails with "element not found"), so [`watch`] re-counts when the WNF
//!   state of the notification center's count changes ([`subscribe`] tells the dock the same way):
//!   asleep in the kernel meanwhile. A Windows without those states falls back to watching (and
//!   polling) the notification database (%LOCALAPPDATA%\Microsoft\Windows\Notifications).
//! - Do not disturb: the shell's own state, `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED` (the active
//!   quiet-hours profile: 0 off, else on), read with `NtQueryWnfStateData` and followed with
//!   `RtlSubscribeWnfStateChangeNotification`, both looked up in ntdll at run time (undocumented:
//!   if they're missing, Do not disturb reads as off). [`set_dnd`] switches it through the shell's
//!   quiet-hours settings object (`IQuietHoursSettings`, undocumented COM; tested on Windows 11: it
//!   really holds the banners back, unlike writing the WNF state, which only fakes the reading).
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::NotificationKinds;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::core::{HSTRING, PCWSTR, s, w};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct NotifyNow {
    /// Notifications in the notification center (None: Windows doesn't let Z LAG Dock read them).
    pub count: Option<u32>,
    pub dnd: bool,
}

/// How many notifications wait in the notification center. Blocks (WinRT): a worker thread with
/// COM. Never asks for access (that prompt is for packaged apps): None if it isn't allowed.
pub fn count() -> Option<u32> {
    listener()?.GetNotificationsAsync(NotificationKinds::Toast).ok()?.join().ok()?.Size().ok()
}

/// One notification of the notification center (Z LAG Dock's panel, popups/notify.rs).
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    /// When Windows made it (100 ns ticks): a toast that replaces another has a new one, even if
    /// Windows keeps its id.
    pub stamp: u64,
    /// The app's name as Windows shows it, and its AppUserModelID (`shell:AppsFolder\<it>` opens
    /// the app and is the key of its icon).
    pub app: String,
    pub aumid: String,
    /// The toast's text lines: the first is its title.
    pub lines: Vec<String>,
    /// When it arrived, local time.
    pub when: windows::Win32::Foundation::SYSTEMTIME,
    /// The app's own logo (RGBA, `LOGO` px square), for apps the Apps folder doesn't list (Windows
    /// Security's toasts...). Read once per app (cached).
    pub logo: Option<std::sync::Arc<(u32, u32, Vec<u8>)>>,
    /// Its picture and links (sources::toast).
    pub extra: std::sync::Arc<super::toast::Extra>,
}

/// The size [`Note::logo`] is decoded at (physical px).
pub const LOGO: u32 = 40;

/// An app's logo from its notification's `AppDisplayInfo`, decoded with WIC.
fn logo(info: &windows::ApplicationModel::AppInfo) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Storage::Streams::DataReader;
    let r = info.DisplayInfo().ok()?.GetLogo(windows::Foundation::Size { Width: LOGO as f32, Height: LOGO as f32 }).ok()?;
    let st = r.OpenReadAsync().ok()?.join().ok()?;
    let n = st.Size().ok()? as u32;
    let rd = DataReader::CreateDataReader(&st).ok()?;
    rd.LoadAsync(n).ok()?.join().ok()?;
    let mut bytes = vec![0u8; n as usize];
    rd.ReadBytes(&mut bytes).ok()?;
    decode_logo(&bytes)
}

/// The logo of an app its `AppDisplayInfo` has none for: the picture its AppUserModelID's
/// registration names (HKCR\AppUserModelId\<aumid>, `IconUri`: the user's own, HKCU, over the
/// machine's, HKLM). Windows writes one for each tray icon whose balloons it turns into
/// notifications (`NotifyIconGeneratedAumid_…`, the app's own icon), apps without a package
/// register their own there, and Windows Security's is the machine's.
fn registered_logo(aumid: &str) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
    if aumid.is_empty() {
        return None;
    }
    let key = HSTRING::from(format!(r"AppUserModelId\{aumid}"));
    let value = |name: windows::core::PCWSTR| {
        let mut buf = [0u16; 1024];
        let mut n = (buf.len() * 2) as u32;
        unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) }.ok().ok()?;
        Some(String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]))
    };
    let path = value(w!("IconUri")).map(std::path::PathBuf::from);
    // A file on this PC only (not a web address), and no bigger than a logo can be.
    if let Some(p) = path.filter(|p| p.is_absolute() && std::fs::metadata(p).is_ok_and(|m| m.len() <= 4 << 20)) {
        return decode_logo(&std::fs::read(&p).ok()?);
    }
    // No picture (Windows' own toasts: AutoPlay, Security and Maintenance): the icon of the DLL its
    // name comes from (`@C:\…\actioncentercpl.dll,-1`). AutoPlay's name is in twinui.dll, whose
    // icon is a blank page; its own is autoplay.dll's.
    let dll = if aumid == "Windows.SystemToast.AutoPlay" {
        format!(r"{}\System32\autoplay.dll", std::env::var("SystemRoot").ok()?)
    } else {
        value(w!("DisplayName"))?.strip_prefix('@')?.rsplit_once(',')?.0.to_string()
    };
    dll_icon(&dll)
}

/// The first icon of a DLL or exe, RGBA at `LOGO` px square.
fn dll_icon(path: &str) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
    let mut h = HICON::default();
    unsafe { SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut h), None, LOGO) }.ok().ok()?;
    let rgba = crate::shell::tray::icon_rgba(h);
    unsafe { _ = DestroyIcon(h) };
    let r = rgba.filter(|r| r.w == LOGO && r.h == LOGO)?;
    Some((LOGO, LOGO, r.px.to_vec()))
}

/// A logo picture's bytes (PNG, ICO...), RGBA at `LOGO` px square.
fn decode_logo(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let s = f.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let dec = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&dec.GetFrame(0).ok()?, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let scaled = f.CreateBitmapScaler().ok()?;
        scaled.Initialize(&conv, LOGO, LOGO, WICBitmapInterpolationModeFant).ok()?;
        let mut px = vec![0u8; (LOGO * LOGO * 4) as usize];
        scaled.CopyPixels(std::ptr::null(), LOGO * 4, &mut px).ok()?;
        // BGRA, as in toast::decode: the scaler swaps red and blue of RGBA.
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some((LOGO, LOGO, px))
    }
}

fn listener() -> Option<UserNotificationListener> {
    let l = UserNotificationListener::Current().ok()?;
    (l.GetAccessStatus().ok()? == UserNotificationListenerAccessStatus::Allowed).then_some(l)
}

/// The notification center's toasts, newest first (None: Windows doesn't let Z LAG Dock read them).
/// Blocks (WinRT): a worker thread with COM.
pub fn list() -> Option<Vec<Note>> {
    use windows::UI::Notifications::KnownNotificationBindings;
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let v = listener()?.GetNotificationsAsync(NotificationKinds::Toast).ok()?.join().ok()?;
    let generic = KnownNotificationBindings::ToastGeneric().ok()?;
    type Logo = Option<std::sync::Arc<(u32, u32, Vec<u8>)>>;
    static LOGOS: std::sync::Mutex<Vec<(String, Logo)>> = std::sync::Mutex::new(Vec::new());
    let mut out = Vec::new();
    for i in 0..v.Size().unwrap_or(0) {
        let Ok(n) = v.GetAt(i) else { continue };
        let info = n.AppInfo().ok();
        let app = info.as_ref().and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default();
        let aumid = info.as_ref().and_then(|a| a.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default();
        let cached = LOGOS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|l| l.0 == aumid).map(|l| l.1.clone());
        let logo = cached.unwrap_or_else(|| {
            let l = info.as_ref().and_then(logo).or_else(|| registered_logo(&aumid)).map(std::sync::Arc::new);
            LOGOS.lock().unwrap_or_else(|e| e.into_inner()).push((aumid.clone(), l.clone()));
            l
        });
        let lines = (|| {
            let els = n.Notification().ok()?.Visual().ok()?.GetBinding(&generic).ok()?.GetTextElements().ok()?;
            Some((0..els.Size().unwrap_or(0)).filter_map(|j| els.GetAt(j).ok()?.Text().ok()).map(|t| t.to_string()).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>())
        })()
        .unwrap_or_default();
        let t = n.CreationTime().map(|d| d.UniversalTime).unwrap_or(0) as u64;
        let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut when) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        unsafe {
            _ = FileTimeToSystemTime(&ft, &mut utc);
            _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut when);
        }
        out.push((t, Note { id: n.Id().unwrap_or(0), stamp: t, app, aumid, lines, when, logo, extra: Default::default() }));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    let extras = super::toast::extras(&out.iter().map(|(_, n)| (n.id, n.aumid.clone())).collect::<Vec<_>>());
    for (_, n) in &mut out {
        if let Some(e) = extras.get(&n.id) {
            n.extra = e.clone();
        }
    }
    Some(out.into_iter().map(|n| n.1).collect())
}

/// Removes one notification from the notification center (`None`: all of them). Blocks: a worker
/// thread with COM.
pub fn remove(id: Option<u32>) {
    let Some(l) = listener() else { return };
    match id {
        Some(id) => _ = l.RemoveNotification(id),
        // ClearNotifications answers Ok but removes nothing for an unpackaged app (tested on
        // Windows 11): one by one instead.
        None => {
            if let Ok(v) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|op| op.join()) {
                for i in 0..v.Size().unwrap_or(0) {
                    if let Ok(id) = v.GetAt(i).and_then(|n| n.Id()) {
                        _ = l.RemoveNotification(id);
                    }
                }
            }
        }
    }
}

/// Do not disturb on or off: the quiet-hours profile Windows 11's own button picks (priority
/// only) or none. Blocks a moment (COM): a worker thread. [`dnd`] reads the result.
pub fn set_dnd(on: bool) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance};
    use windows::core::{GUID, IUnknown, Interface};
    const CLSID: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
    const IID: GUID = GUID::from_u128(0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f);
    // IQuietHoursSettings: IUnknown (0-2), get_UserSelectedProfile (3), put_UserSelectedProfile (4).
    type Put = unsafe extern "system" fn(*mut c_void, PCWSTR) -> windows::core::HRESULT;
    let profile = if on { w!("Microsoft.QuietHoursProfile.PriorityOnly") } else { w!("Microsoft.QuietHoursProfile.Unrestricted") };
    unsafe {
        let Ok(u) = CoCreateInstance::<_, IUnknown>(&CLSID, None, CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER) else { return };
        let mut p = std::ptr::null_mut();
        if u.query(&IID, &mut p).is_err() || p.is_null() {
            return;
        }
        let q = IUnknown::from_raw(p); // released on drop
        let put: Put = std::mem::transmute(*(*(q.as_raw() as *const *const usize)).add(4));
        _ = put(q.as_raw(), profile);
    }
}

/// Stops (`on` false) or restores every notification of app `aumid`, as Windows' "Turn off all
/// notifications for …" does (its per-app switch in Settings > Notifications).
pub fn set_app_enabled(aumid: &str, on: bool) {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW};
    let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{aumid}"));
    let v: u32 = on as u32;
    unsafe { _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key, w!("Enabled"), REG_DWORD.0, Some((&raw const v).cast()), 4) };
}

/// Windows' own banners for every app that has notification settings (and `more`) off, as each
/// app's "Show notification banners" switch does: its notifications still reach the notification
/// center, Z LAG Dock shows them (popups/banners.rs). Returns the apps it changed (the ones that showed
/// banners), for [`show_banners`]. An app that never notified has no settings yet: its first
/// banner is Windows' (the caller hides it on arrival).
pub fn hide_banners(more: &[&str]) -> Vec<String> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RRF_RT_REG_DWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW};
    let mut apps: Vec<String> = more.iter().map(|s| s.to_string()).collect();
    // An AUMID with backslashes (a path's: PowerShell's...) is nested keys: an app is a key with
    // values, or one with no subkeys.
    fn walk(k: HKEY, path: &str, depth: u32, out: &mut Vec<String>) {
        let mut buf = [0u16; 512];
        let (mut subs, mut values) = (0u32, 0u32);
        unsafe {
            _ = RegQueryInfoKeyW(k, None, None, None, Some(&mut subs), None, None, Some(&mut values), None, None, None, None);
            if !path.is_empty() && (values > 0 || subs == 0) {
                out.push(path.to_string());
            }
            if depth == 0 {
                return;
            }
            for i in 0..subs {
                let mut n = buf.len() as u32;
                if RegEnumKeyExW(k, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                    break;
                }
                let name = String::from_utf16_lossy(&buf[..n as usize]);
                let mut sub = HKEY::default();
                if RegOpenKeyExW(k, &HSTRING::from(&name), None, KEY_READ, &mut sub).is_ok() {
                    walk(sub, &if path.is_empty() { name } else { format!(r"{path}\{name}") }, depth - 1, out);
                    _ = RegCloseKey(sub);
                }
            }
        }
    }
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"), None, KEY_READ, &mut k).is_ok() {
            walk(k, "", 6, &mut apps);
            _ = RegCloseKey(k);
        }
    }
    let mut changed = Vec::new();
    for a in apps {
        if a.is_empty() || changed.contains(&a) {
            continue;
        }
        let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{a}"));
        let (mut v, mut n) = (1u32, 4u32);
        unsafe {
            let got = RegGetValueW(HKEY_CURRENT_USER, &key, w!("ShowBanner"), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut n));
            if got.is_ok() && v == 0 {
                continue; // the user's own choice: left alone (and never given back)
            }
            let off = 0u32;
            if RegSetKeyValueW(HKEY_CURRENT_USER, &key, w!("ShowBanner"), REG_DWORD.0, Some((&raw const off).cast()), 4).is_ok() {
                changed.push(a);
            }
        }
    }
    changed
}

/// Gives back the banners [`hide_banners`] turned off (Windows' default: shown). A key left with
/// nothing in it was made by `hide_banners` (an app that never notified): it goes too.
pub fn show_banners(apps: &[String]) {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegDeleteKeyValueW, RegDeleteKeyW, RegOpenKeyExW, RegQueryInfoKeyW};
    for a in apps {
        let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{a}"));
        unsafe {
            _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, w!("ShowBanner"));
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &key, None, KEY_READ, &mut k).is_ok() {
                let (mut subs, mut values) = (0u32, 0u32);
                let got = RegQueryInfoKeyW(k, None, None, None, Some(&mut subs), None, None, Some(&mut values), None, None, None, None).is_ok();
                _ = RegCloseKey(k);
                if got && subs == 0 && values == 0 {
                    _ = RegDeleteKeyW(HKEY_CURRENT_USER, &key);
                }
            }
        }
    }
}

/// The sound Windows plays for a notification (Control Panel > Sound > Sounds, "Notification"):
/// its file, empty for none. None: unset (Windows' default scheme).
pub fn sound() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RRF_NOEXPAND, RegGetValueW};
    let mut buf = [0u16; 1024];
    let mut n = (buf.len() * 2) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, SOUND, None, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) }.ok().ok()?;
    let len = (n as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Sets it (`None`: back to unset). Windows reads it as each notification plays.
pub fn set_sound(file: Option<&str>) {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_EXPAND_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    unsafe {
        match file {
            Some(f) => {
                let v: Vec<u16> = f.encode_utf16().chain([0]).collect();
                _ = RegSetKeyValueW(HKEY_CURRENT_USER, SOUND, None, REG_EXPAND_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32);
            }
            None => _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, SOUND, None),
        }
    }
}

const SOUND: PCWSTR = w!(r"AppEvents\Schemes\Apps\.Default\Notification.Default\.Current");

/// Plays a sound file once (a preview), over whatever plays.
/// Post a notification from Z LAG Dock (its Start shortcut's AppUserModelID, set by the installer), so
/// whoever shows banners (Windows or Z LAG Dock) shows it: Settings' "Send a test notification".
pub fn test(title: &str, body: &str) -> windows::core::Result<()> {
    post(title, body, None)
}

/// The same, opening `link` (`Z LAG Dock:news`...) when it or its one button (`(label, link)`) is pressed.
pub fn post(title: &str, body: &str, button: Option<(&str, &str)>) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let (launch, actions) = match button {
        Some((label, link)) => (
            format!(r#" launch="{}" activationType="protocol""#, esc(link)),
            format!(r#"<actions><action content="{}" arguments="{}" activationType="protocol"/></actions>"#, esc(label), esc(link)),
        ),
        None => Default::default(),
    };
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!(
        r#"<toast{launch}><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{actions}</toast>"#,
        esc(title),
        esc(body)
    )))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("xyz.ZLagDock.app"))?.Show(&ToastNotification::CreateToastNotification(&xml)?)
}

pub fn play(file: &str) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    unsafe { _ = PlaySoundW(&HSTRING::from(file), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) };
}

/// The states Windows' notification platform publishes through (WNF; seen on Windows 11): one
/// changes once per toast posted, banner shown or not; the other holds the notification center's
/// count (a u32) and changes as one arrives or goes.
const TOAST_POSTED: u64 = 0x0D83_063E_A3BD_0035;
const COUNT: u64 = 0x0D83_063E_A3BC_1035;

/// Bumped on every change of the notifications (see [`subscribe`]).
static CHANGES: AtomicU64 = AtomicU64::new(0);
static CHANGED_CB: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// [`subscribe`]'s answer (None: not called yet).
static SUBSCRIBED: Mutex<Option<bool>> = Mutex::new(None);

/// Whether Windows tells Z LAG Dock of every notification change (no need to poll the list).
pub fn watched() -> bool {
    let on = SUBSCRIBED.lock().unwrap_or_else(|e| e.into_inner());
    (*on).unwrap_or(false)
}

/// How many times the notifications changed since Z LAG Dock started: a reader keeps the last value it
/// acted on and reads the list again when this moved.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// `cb` whenever a notification arrives or goes (from one of ntdll's threads: it must only flag
/// and wake). Subscribes once: no thread of Z LAG Dock's waits meanwhile. False if this Windows can't
/// tell (then [`changes`] never moves).
pub fn subscribe(cb: fn()) -> bool {
    let mut on = SUBSCRIBED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ok) = *on {
        return ok;
    }
    unsafe extern "system" fn hear(_name: u64, _stamp: u32, _type_id: *const c_void, _ctx: *mut c_void, _buf: *const c_void, _len: u32) -> i32 {
        CHANGES.fetch_add(1, Ordering::AcqRel);
        let cb = CHANGED_CB.load(Ordering::Acquire);
        if !cb.is_null() {
            let cb: fn() = unsafe { std::mem::transmute(cb) };
            cb();
        }
        0
    }
    CHANGED_CB.store(cb as *mut c_void, Ordering::Release);
    let ok = wnf_subscribe(TOAST_POSTED, hear, std::ptr::null_mut()) && wnf_subscribe(COUNT, hear, std::ptr::null_mut());
    *on = Some(ok);
    ok
}

/// Subscribes `cb(ctx)` to WNF state `name` from its current stamp (what was published before
/// doesn't call back). The subscription lives as long as Z LAG Dock.
fn wnf_subscribe(name: u64, cb: WnfCallback, ctx: *mut c_void) -> bool {
    let (Some(q), Some(sub)) = (ntdll(s!("NtQueryWnfStateData")), ntdll(s!("RtlSubscribeWnfStateChangeNotification"))) else { return false };
    unsafe {
        let q: QueryWnf = std::mem::transmute(q);
        let sub: SubscribeWnf = std::mem::transmute(sub);
        let (mut stamp, mut size) = (0u32, 0u32);
        _ = q(&name, std::ptr::null(), std::ptr::null(), &mut stamp, std::ptr::null_mut(), &mut size);
        let mut h = std::ptr::null_mut();
        sub(&mut h, name, stamp, cb, ctx, std::ptr::null(), 0, 0) >= 0
    }
}

/// The quiet-hours profile's state name (WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED).
const QUIET_HOURS: u64 = 0x0D83_063E_A3BF_1C75;

type QueryWnf = unsafe extern "system" fn(name: *const u64, type_id: *const c_void, scope: *const c_void, stamp: *mut u32, buf: *mut c_void, size: *mut u32) -> i32;
type WnfCallback = unsafe extern "system" fn(name: u64, stamp: u32, type_id: *const c_void, ctx: *mut c_void, buf: *const c_void, len: u32) -> i32;
type SubscribeWnf = unsafe extern "system" fn(sub: *mut *mut c_void, name: u64, stamp: u32, cb: WnfCallback, ctx: *mut c_void, type_id: *const c_void, group: u32, flags: u32) -> i32;

/// An ntdll export, None when this Windows hasn't it.
fn ntdll(name: windows::core::PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, name) }
}

/// Do not disturb is on, and the state's change stamp (for the subscription). A system call: cheap.
fn quiet_hours() -> Option<(bool, u32)> {
    let f: QueryWnf = unsafe { std::mem::transmute(ntdll(s!("NtQueryWnfStateData"))?) };
    let (mut stamp, mut buf, mut size) = (0u32, [0u32; 4], 16u32);
    let st = unsafe { f(&QUIET_HOURS, std::ptr::null(), std::ptr::null(), &mut stamp, buf.as_mut_ptr().cast(), &mut size) };
    // No data published yet (size 0): off.
    (st >= 0).then_some((size >= 4 && buf[0] != 0, stamp))
}

/// Do not disturb is on (None: this Windows can't tell). Cheap.
pub fn dnd() -> Option<bool> {
    quiet_hours().map(|q| q.0)
}

/// Both. Blocks (the count): a worker thread with COM.
pub fn now() -> NotifyNow {
    NotifyNow { count: count(), dnd: dnd().unwrap_or(false) }
}

static WANT: AtomicBool = AtomicBool::new(true);
/// [`watch`]'s wake-up event (null until it runs).
static WAKE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Whether anyone shows the bell now: while not, [`watch`] reads nothing (it keeps sleeping).
/// Shown again, it reads at once.
pub fn set_wanted(on: bool) {
    let was = WANT.swap(on, Ordering::AcqRel);
    let ev = WAKE.load(Ordering::Acquire);
    if on && !was && !ev.is_null() {
        unsafe { _ = SetEvent(HANDLE(ev)) };
    }
}

unsafe extern "system" fn on_quiet_hours(_name: u64, _stamp: u32, _type_id: *const c_void, ctx: *mut c_void, _buf: *const c_void, _len: u32) -> i32 {
    unsafe { _ = SetEvent(HANDLE(ctx)) };
    0
}

/// Calls `on` with the state now, then on every change: the notification database written (a
/// notification came or went: re-counted a moment later, once per burst), or Do not disturb
/// switched (the shell's WNF notification). Once; runs for good, asleep in the kernel meanwhile.
/// The directory's notification alone is slow (the database's directory entry is updated lazily),
/// so while the bell shows it also looks at the files every `POLL` (cheap: their sizes and times)
/// and re-counts when they changed, and every `SAFETY` regardless; a missing WNF export leaves Do
/// not disturb to those timers.
pub fn watch(on: fn(NotifyNow)) {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED); // WinRT: the listener
        // Windows' own states: asleep until the count or Do not disturb changes, nothing polled.
        if let Ok(ev) = CreateEventW(None, false, false, PCWSTR::null())
            && wnf_subscribe(QUIET_HOURS, on_quiet_hours, ev.0)
            && wnf_subscribe(COUNT, on_quiet_hours, ev.0)
        {
            WAKE.store(ev.0, Ordering::Release);
            let mut last: Option<NotifyNow> = None;
            loop {
                if WANT.load(Ordering::Acquire) {
                    let n = now();
                    if last != Some(n) {
                        on(n);
                        last = Some(n);
                    }
                } else {
                    last = None; // shown again: tell the state at once
                }
                WaitForSingleObject(ev, INFINITE);
                std::thread::sleep(Duration::from_millis(50)); // a post publishes more than once: one read
            }
        }
        // Else the database's files, watched and polled.
        let dir = std::env::var_os("LOCALAPPDATA").map(|d| HSTRING::from(std::path::Path::new(&d).join(r"Microsoft\Windows\Notifications").as_os_str()));
        let open = || dir.as_ref().and_then(|d| FindFirstChangeNotificationW(d, false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE).ok());
        // Signalled by Do not disturb's WNF callback, and by `set_wanted` (the bell shown again).
        let Ok(quiet) = CreateEventW(None, false, false, PCWSTR::null()) else { return };
        WAKE.store(quiet.0, Ordering::Release);
        if let Some(f) = ntdll(s!("RtlSubscribeWnfStateChangeNotification")) {
            let f: SubscribeWnf = std::mem::transmute(f);
            let mut sub = std::ptr::null_mut();
            let stamp = quiet_hours().map_or(0, |q| q.1);
            _ = f(&mut sub, QUIET_HOURS, stamp, on_quiet_hours, quiet.0, std::ptr::null(), 0, 0);
        }
        let mut db = open();
        let mut last: Option<NotifyNow> = None;
        let mut counted: Option<Option<u32>> = None;
        // The database files as last seen by `stamp`, and when the count was last read.
        let mut seen = stamp();
        let mut read_at = Instant::now();
        // What woke us: 0 the database, 1 Do not disturb, 2 a poll that found nothing new, else the
        // timer (or the first pass).
        let mut why = u32::MAX;
        loop {
            let want = WANT.load(Ordering::Acquire);
            if why == 2 {
                // Nothing changed: back to sleep (no count, the database's handle stays armed).
                let handles: Vec<HANDLE> = db.into_iter().chain([quiet]).collect();
                why = wake(&handles, db.is_some(), want);
                why = poll(why, want, &mut seen, read_at);
                continue;
            }
            if want && why == 0 {
                std::thread::sleep(Duration::from_millis(300)); // a burst of writes: let it settle
            }
            // The database's handle is re-armed by opening it again (a signalled one would wake us at
            // once forever), after counting: a write the count itself made doesn't wake us again.
            if why != 1 || db.is_none() {
                if let Some(h) = db.take() {
                    _ = FindCloseChangeNotification(h);
                }
                if want {
                    counted = Some(count());
                    (seen, read_at) = (stamp(), Instant::now());
                }
                db = open();
            }
            if want {
                if counted.is_none() {
                    counted = Some(count());
                    (seen, read_at) = (stamp(), Instant::now());
                }
                let n = NotifyNow { count: counted.flatten(), dnd: dnd().unwrap_or(false) };
                if last != Some(n) {
                    on(n);
                    last = Some(n);
                }
            } else {
                // Shown again: read and tell the state at once.
                (last, counted) = (None, None);
            }
            let handles: Vec<HANDLE> = db.into_iter().chain([quiet]).collect();
            why = wake(&handles, db.is_some(), want);
            why = poll(why, want, &mut seen, read_at);
        }
    });
}

/// While the bell shows, how often [`watch`] looks at the database files (`stamp`): dismissing a
/// notification writes them at once, but the directory's change notification only fires when
/// their directory entry catches up (lazily, often tens of seconds later).
const POLL: u32 = 1_000;
/// Re-counts at least this often anyway, in case a change slipped by both.
const SAFETY: u32 = 60_000;

/// Sleeps until the database's directory changes (0), Do not disturb switches (1) or the timer
/// runs out (u32::MAX): `POLL` while the bell shows, else `SAFETY`.
fn wake(handles: &[HANDLE], has_db: bool, want: bool) -> u32 {
    let r = unsafe { WaitForMultipleObjects(handles, false, if want { POLL } else { SAFETY }).0 };
    match (has_db, r) {
        (true, 0) => 0,
        (true, 1) | (false, 0) => 1,
        _ => u32::MAX,
    }
}

/// A timer wake-up while the bell shows: 0 (count) if the database files changed or `SAFETY`
/// passed since the last count, else 2 (nothing new). Other wake-ups pass through.
fn poll(why: u32, want: bool, seen: &mut Option<Stamp>, read_at: Instant) -> u32 {
    if why != u32::MAX || !want {
        return why;
    }
    let now = stamp();
    if now != *seen || read_at.elapsed() >= Duration::from_millis(SAFETY as u64) {
        *seen = now;
        0
    } else {
        2
    }
}

/// The database and its write-ahead log: sizes and last writes.
type Stamp = [(u64, Option<SystemTime>); 2];

/// Read through a handle (std's `metadata` opens the file), so it's current even while the
/// directory entry lags behind. None without the folder.
fn stamp() -> Option<Stamp> {
    let dir = std::path::Path::new(&std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications");
    let one = |f: &str| std::fs::metadata(dir.join(f)).map_or((0, None), |m| (m.len(), m.modified().ok()));
    Some([one("wpndatabase.db"), one("wpndatabase.db-wal")])
}
