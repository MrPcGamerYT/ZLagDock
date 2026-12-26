//! What a toast carries beyond its text, for Z LAG Dock's notifications panel and banners: its
//! picture, what its click and its buttons do, and its quick reply box. The notification listener
//! only hands out the text, but Windows keeps each toast's whole XML in its notification database
//! (%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db, SQLite, keyed by the same Id),
//! read here with Windows' own SQLite (System32\winsqlite3.dll, loaded at run time: no
//! dependency) and parsed with Windows' XML DOM.
//! Safe by construction: the database is opened read-only with a short busy timeout; anything
//! missing or unexpected (no DLL, a schema change, a malformed toast, an unreadable picture) just
//! leaves that part out, as before.
//! Pressing a part does what Windows does ([`run`]): a `protocol` one opens its link through the
//! same `Launcher` Windows uses ([`open`]); a `foreground` / `background` one (the default: the
//! app handles it, a quick reply too) hands its arguments and what was typed in the toast's box
//! to the app's toast activator, the COM class Windows itself calls
//! (`INotificationActivationCallback::Activate`). An app registers it in its package's manifest
//! (`ToastActivatorCLSID`), under `HKCR\AppUserModelId\<AUMID>` (`CustomActivator`) or on its
//! Start shortcut (`System.AppUserModel.ToastActivatorCLSID`): [`activator`]. An app with none
//! (a UWP app, activated by Windows only) keeps those parts in Windows' panel.
// ponytail: web pictures (http/https) and ms-appx ones are left out; local files and an app's
// ms-appdata folders are read. Download them if apps that use them show up.
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Data::Xml::Dom::{XmlDocument, XmlElement, XmlNodeList};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HSTRING, Interface, s, w};

/// The width a picture is decoded at, at most (physical px; the panel scales it down to its card).
pub const PIC_W: u32 = 680;

/// A toast's extras.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// The hero / inline picture, RGBA (width, height, pixels).
    pub pic: Option<Arc<(u32, u32, Vec<u8>)>>,
    /// What its click does (None: open the app).
    pub launch: Option<Go>,
    /// Its buttons that can be pressed here: (label, what it does).
    pub buttons: Vec<(String, Go)>,
    /// Its quick reply box, when the app can take what's typed in it.
    pub reply: Option<Reply>,
    /// The app's toast activator (see the module's comment): what takes a [`Go::App`].
    pub activator: Option<GUID>,
    /// It has buttons or a box that can't be pressed here (only in Windows' panel).
    pub held: bool,
}

/// A press on a toast (`go`; None: its body, with nothing of its own): what Windows does, else
/// the app opens (`key`: its Apps folder entry), as a click on a toast without a link does. A
/// reply the app couldn't take opens the app too, to reply there. Blocks: a worker with COM.
pub fn press(aumid: &str, key: &str, e: &Extra, go: Option<&Go>, text: Option<&str>) {
    if !go.is_some_and(|g| run(aumid, e, g, text)) && !key.is_empty() {
        crate::shell::apps::launch(key.to_string());
    }
}

/// What pressing a part of a toast does.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// Opens a link (`protocol`).
    Link(String),
    /// Hands these arguments to the app (`foreground` / `background`).
    App(String),
}

/// A toast's text box (`<input type="text">`) and the button that sends it (the one whose
/// `hint-inputId` names it: Windows draws it beside the box).
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// The box's id: the key of what's typed, handed to the app.
    pub input: String,
    /// Its placeholder ("Type a reply").
    pub hint: String,
    /// The send button's label, and its arguments.
    pub send: String,
    pub args: String,
}

/// Does what pressing `go` on a toast of app `aumid` (its extras `e`) does in Windows, with what
/// was typed in its box (`text`, under the box's id). Blocks: a worker thread with COM. False: the
/// app couldn't be reached.
pub fn run(aumid: &str, e: &Extra, go: &Go, text: Option<&str>) -> bool {
    match go {
        Go::Link(l) => {
            open(l);
            true
        }
        Go::App(args) => {
            let input: Vec<(&str, &str)> = e.reply.as_ref().zip(text).map(|(r, t)| (r.input.as_str(), t)).into_iter().collect();
            e.activator.is_some_and(|c| activate(c, aumid, args, &input))
        }
    }
}

/// Windows' own call: the app's activator gets the arguments and the typed values. It may come
/// to the front (a `foreground` part): it's allowed to, as the shell allows it.
fn activate(clsid: GUID, aumid: &str, args: &str, input: &[(&str, &str)]) -> bool {
    use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow, CoCreateInstance};
    use windows::Win32::UI::Notifications::{INotificationActivationCallback, NOTIFICATION_USER_INPUT_DATA};
    use windows::core::PCWSTR;
    let strs: Vec<(HSTRING, HSTRING)> = input.iter().map(|(k, v)| (HSTRING::from(*k), HSTRING::from(*v))).collect();
    let data: Vec<NOTIFICATION_USER_INPUT_DATA> = strs.iter().map(|(k, v)| NOTIFICATION_USER_INPUT_DATA { Key: PCWSTR(k.as_ptr()), Value: PCWSTR(v.as_ptr()) }).collect();
    unsafe {
        let Ok(cb) = CoCreateInstance::<_, INotificationActivationCallback>(&clsid, None, CLSCTX_LOCAL_SERVER) else { return false };
        _ = CoAllowSetForegroundWindow(&cb, None);
        cb.Activate(&HSTRING::from(aumid), &HSTRING::from(args), &data).is_ok()
    }
}

/// App `aumid`'s toast activator (see the module's comment), looked up once per app.
pub fn activator(aumid: &str) -> Option<GUID> {
    static CACHE: Mutex<Option<HashMap<String, Option<GUID>>>> = Mutex::new(None);
    if aumid.is_empty() {
        return None;
    }
    if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(aumid) {
        return *c;
    }
    let c = registered(aumid).or_else(|| packaged(aumid)).or_else(|| shortcut(aumid));
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(aumid.to_string(), c);
    c
}

/// Reads the Start shortcuts' activators ahead (~1 s the first time), so a desktop app's first
/// toast isn't held for it. Blocks: a worker with COM.
pub fn warm() {
    shortcut("");
}

/// "{xxxxxxxx-...}" or without braces.
fn guid(s: &str) -> Option<GUID> {
    GUID::try_from(s.trim().trim_start_matches('{').trim_end_matches('}')).ok().filter(|g| *g != GUID::zeroed())
}

/// `HKCU` / `HKLM\Software\Classes\AppUserModelId\<AUMID>`'s `CustomActivator`.
fn registered(aumid: &str) -> Option<GUID> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{aumid}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| unsafe {
        let mut buf = [0u16; 64];
        let mut bytes = (buf.len() * 2) as u32;
        RegGetValueW(root, &key, w!("CustomActivator"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)).ok().ok()?;
        guid(&String::from_utf16_lossy(&buf[..(bytes as usize / 2).saturating_sub(1)]))
    })
}

/// A packaged app's (`<family>!<app>`): its manifest's `ToastActivatorCLSID`.
/// ponytail: the manifest's first one; a package with several apps that each have their own
/// would need its `Application` elements told apart.
fn packaged(aumid: &str) -> Option<GUID> {
    use windows::Win32::Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily};
    use windows::core::PWSTR;
    let family = HSTRING::from(aumid.split_once('!')?.0);
    unsafe {
        let (mut n, mut len) = (0u32, 0u32);
        _ = GetPackagesByPackageFamily(&family, &mut n, None, &mut len, None);
        if n == 0 || len == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); n as usize];
        let mut buf = vec![0u16; len as usize];
        GetPackagesByPackageFamily(&family, &mut n, Some(names.as_mut_ptr()), &mut len, Some(PWSTR(buf.as_mut_ptr()))).ok().ok()?;
        let full = names.first()?.to_hstring();
        let mut plen = 0u32;
        _ = GetPackagePathByFullName(&full, &mut plen, None);
        let mut path = vec![0u16; plen as usize];
        GetPackagePathByFullName(&full, &mut plen, Some(PWSTR(path.as_mut_ptr()))).ok().ok()?;
        let dir = String::from_utf16_lossy(&path[..(plen as usize).saturating_sub(1)]);
        let m = std::fs::read_to_string(std::path::Path::new(&dir).join("AppxManifest.xml")).ok()?;
        let at = m.find("ToastActivatorCLSID=\"")? + "ToastActivatorCLSID=\"".len();
        guid(m[at..].split('"').next()?)
    }
}

/// A desktop app's Start shortcut (the user's or all users' Start Menu) with this AUMID. The
/// shortcuts are read once, again when Start's list changed (`startdata::apps_stamp`).
fn shortcut(aumid: &str) -> Option<GUID> {
    static MAP: Mutex<Option<(u64, HashMap<String, GUID>)>> = Mutex::new(None);
    let stamp = crate::shell::startdata::apps_stamp();
    let mut m = MAP.lock().unwrap_or_else(|e| e.into_inner());
    if m.as_ref().is_none_or(|(s, _)| *s != stamp) {
        *m = Some((stamp, shortcuts()));
    }
    m.as_ref()?.1.get(aumid).copied()
}

/// Each Start shortcut's (AUMID, toast activator), read with the shell link object itself (the
/// shell namespace's parsing is ~10x slower).
fn shortcuts() -> HashMap<String, GUID> {
    use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs, ShellLink};
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                out.push(p);
            }
        }
    }
    let mut links = Vec::new();
    for id in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
        if let Some(d) = crate::shell::startdata::known(&id) {
            walk(std::path::Path::new(&d), &mut links);
        }
    }
    links
        .into_iter()
        .filter_map(|l| unsafe {
            let link: IPersistFile = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.Load(&HSTRING::from(l.as_os_str()), STGM_READ).ok()?;
            let store: IPropertyStore = link.cast().ok()?;
            let c = guid(&store.GetValue(&PKEY_AppUserModel_ToastActivatorCLSID).ok()?.to_string())?;
            let id = store.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
            (!id.is_empty()).then_some((id, c))
        })
        .collect()
}

/// The extras of toasts `ids` (of app `aumid` each): read once per toast, then kept while it lives.
pub fn extras(ids: &[(u32, String)]) -> HashMap<u32, Arc<Extra>> {
    static CACHE: Mutex<Option<HashMap<u32, Arc<Extra>>>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    cache.retain(|id, _| ids.iter().any(|(i, _)| i == id)); // gone toasts
    let new: Vec<&(u32, String)> = ids.iter().filter(|(id, _)| !cache.contains_key(id)).collect();
    let mut out = HashMap::new();
    if !new.is_empty() {
        let xml = payloads(&new.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        for (id, aumid) in new {
            let e = Arc::new(xml.get(id).and_then(|x| parse(x, aumid, activator(aumid))).unwrap_or_default());
            // Not written to the database yet (read the moment it arrived): asked again next time.
            if xml.contains_key(id) {
                cache.insert(*id, e);
            } else {
                out.insert(*id, e);
            }
        }
    }
    out.extend(cache.iter().map(|(k, v)| (*k, v.clone())));
    out
}

/// Opens a toast's link as Windows does (`Launcher.LaunchUriAsync`). Blocks: a worker thread with COM.
pub fn open(link: &str) {
    use windows::Foundation::Uri;
    use windows::System::Launcher;
    if let Ok(u) = Uri::CreateUri(&HSTRING::from(link)) {
        _ = Launcher::LaunchUriAsync(&u).and_then(|op| op.join());
    }
}

/* ---------------- the database ---------------- */

type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type Timeout = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Prepare = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type BindInt = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type Step = unsafe extern "C" fn(*mut c_void) -> c_int;
type Reset = unsafe extern "C" fn(*mut c_void) -> c_int;
type Blob = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type Bytes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Finalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type Close = unsafe extern "C" fn(*mut c_void) -> c_int;

struct Sqlite {
    open: Open,
    timeout: Timeout,
    prepare: Prepare,
    bind_int: BindInt,
    step: Step,
    reset: Reset,
    blob: Blob,
    bytes: Bytes,
    finalize: Finalize,
    close: Close,
}

/// Windows' SQLite, from System32 only (None: this Windows hasn't it).
#[allow(clippy::missing_transmute_annotations)] // each to its field's type in `Sqlite`
fn sqlite() -> Option<&'static Sqlite> {
    static S: OnceLock<Option<Sqlite>> = OnceLock::new();
    S.get_or_init(|| unsafe {
        let m = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! f {
            ($n:literal) => {
                std::mem::transmute(GetProcAddress(m, s!($n))?)
            };
        }
        Some(Sqlite {
            open: f!("sqlite3_open_v2"),
            timeout: f!("sqlite3_busy_timeout"),
            prepare: f!("sqlite3_prepare_v2"),
            bind_int: f!("sqlite3_bind_int"),
            step: f!("sqlite3_step"),
            reset: f!("sqlite3_reset"),
            blob: f!("sqlite3_column_blob"),
            bytes: f!("sqlite3_column_bytes"),
            finalize: f!("sqlite3_finalize"),
            close: f!("sqlite3_close"),
        })
    })
    .as_ref()
}

/// The XML payload of each toast in `ids` that the database has.
fn payloads(ids: &[u32]) -> HashMap<u32, String> {
    const READONLY: c_int = 1;
    const ROW: c_int = 100;
    let mut out = HashMap::new();
    let (Some(q), Some(dir)) = (sqlite(), std::env::var_os("LOCALAPPDATA")) else { return out };
    let path = std::path::Path::new(&dir).join(r"Microsoft\Windows\Notifications\wpndatabase.db");
    let Some(path) = path.to_str().and_then(|p| std::ffi::CString::new(p).ok()) else { return out };
    unsafe {
        let mut db = std::ptr::null_mut();
        if (q.open)(path.as_ptr(), &mut db, READONLY, std::ptr::null()) != 0 {
            if !db.is_null() {
                (q.close)(db);
            }
            return out;
        }
        (q.timeout)(db, 250); // Windows writing it: wait a moment, never long
        let sql = c"SELECT Payload FROM Notification WHERE Id = ? AND Type = 'toast'";
        let mut st = std::ptr::null_mut();
        if (q.prepare)(db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) == 0 && !st.is_null() {
            for &id in ids {
                (q.bind_int)(st, 1, id as c_int);
                if (q.step)(st) == ROW {
                    let (p, n) = ((q.blob)(st, 0), (q.bytes)(st, 0));
                    if !p.is_null() && n > 0 {
                        let b = std::slice::from_raw_parts(p as *const u8, n as usize);
                        out.insert(id, String::from_utf8_lossy(b).into_owned());
                    }
                }
                (q.reset)(st);
            }
            (q.finalize)(st);
        }
        (q.close)(db);
    }
    out
}

/* ---------------- the toast ---------------- */

/// `act`: the app's activator ([`activator`]).
fn parse(xml: &str, aumid: &str, act: Option<GUID>) -> Option<Extra> {
    let doc = XmlDocument::new().ok()?;
    doc.LoadXml(&HSTRING::from(xml)).ok()?;
    let els = |tag: &str| elements(doc.GetElementsByTagName(&HSTRING::from(tag)));
    let mut e = Extra { activator: act, ..Default::default() };
    // What a part does: a link, or the app's (only with its activator); `system` ones (snooze,
    // dismiss) and the rest are left out.
    let go = |kind: &str, args: String| match kind {
        "protocol" => (!args.is_empty()).then_some(Go::Link(args)),
        "" | "foreground" | "background" => act.is_some().then_some(Go::App(args)),
        _ => None,
    };
    if let Some(t) = els("toast").first() {
        e.launch = go(&attr(t, "activationType"), attr(t, "launch"));
    }
    e.pic = pic_src(&doc).and_then(|s| local(&s, aumid)).and_then(|p| decode(&p)).map(Arc::new);
    // Its text box (the first: Windows' toasts have one at most in practice).
    let input = els("input").into_iter().find(|i| attr(i, "type") == "text").map(|i| (attr(&i, "id"), attr(&i, "placeHolderContent")));
    // Buttons, not its context menu's items; the one that sends the box goes beside it.
    for a in els("action") {
        let label = attr(&a, "content");
        if !attr(&a, "placement").is_empty() || label.is_empty() {
            continue;
        }
        let Some(g) = go(&attr(&a, "activationType"), attr(&a, "arguments")) else {
            e.held = true;
            continue;
        };
        match (&input, g) {
            (Some((id, hint)), Go::App(args)) if attr(&a, "hint-inputId") == *id && e.reply.is_none() => {
                e.reply = Some(Reply { input: id.clone(), hint: hint.clone(), send: label, args });
            }
            (_, g) => e.buttons.push((label, g)),
        }
    }
    e.held |= input.is_some() && e.reply.is_none();
    Some(e)
}

fn attr(e: &XmlElement, n: &str) -> String {
    e.GetAttribute(&HSTRING::from(n)).map(|v| v.to_string()).unwrap_or_default()
}

/// A `GetElementsByTagName`'s elements.
fn elements(l: windows::core::Result<XmlNodeList>) -> Vec<XmlElement> {
    let Ok(l) = l else { return Vec::new() };
    (0..l.Length().unwrap_or(0)).filter_map(|i| l.Item(i).ok()?.cast::<XmlElement>().ok()).collect()
}

/// The source of the toast's picture: its hero, else its first inline one (not the app logo
/// override). Only a `ToastGeneric` binding has them: in the older templates
/// (`ToastImageAndText02`..., which Windows uses for tray icons' balloons) the image is the
/// toast's logo, drawn small at its side, never the card-wide picture.
fn pic_src(doc: &XmlDocument) -> Option<String> {
    let bindings = elements(doc.GetElementsByTagName(&HSTRING::from("binding")));
    let imgs: Vec<XmlElement> = bindings.iter().filter(|b| attr(b, "template") == "ToastGeneric").flat_map(|b| elements(b.GetElementsByTagName(&HSTRING::from("image")))).collect();
    let pic = imgs.iter().find(|i| attr(i, "placement") == "hero").or_else(|| imgs.iter().find(|i| attr(i, "placement").is_empty()))?;
    Some(attr(pic, "src")).filter(|s| !s.is_empty())
}

/// A picture's file on this PC: `file:` URLs and plain paths, an app's `ms-appdata:` folders.
fn local(src: &str, aumid: &str) -> Option<std::path::PathBuf> {
    let lower = src.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("file:///").map(|_| &src[8..]) {
        return Some(unescape(rest).into());
    }
    if let Some(rest) = lower.strip_prefix("ms-appdata:///").map(|_| &src[14..]) {
        // The package's folder: its family name is the AUMID up to "!".
        let family = aumid.split('!').next().filter(|f| f.contains('_'))?;
        let (kind, file) = rest.split_once('/')?;
        let folder = match kind.to_ascii_lowercase().as_str() {
            "local" => "LocalState",
            "roaming" => "RoamingState",
            "temp" => "TempState",
            _ => return None,
        };
        let base = std::env::var_os("LOCALAPPDATA")?;
        return Some(std::path::Path::new(&base).join("Packages").join(family).join(folder).join(unescape(file).replace('/', "\\")));
    }
    let p = std::path::Path::new(src);
    (p.is_absolute() && !lower.contains("://")).then(|| p.to_path_buf())
}

/// %XX escapes decoded (UTF-8).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' {
            if let (Some(h), Some(l)) = (b.get(i + 1).and_then(|&c| hex(c)), b.get(i + 2).and_then(|&c| hex(c))) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A picture file, RGBA, at most `PIC_W` wide (and never taller than wide), keeping its shape.
fn decode(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    // A picture over 64 MB isn't a toast's: skip it.
    if std::fs::metadata(path).ok()?.len() > 64 << 20 {
        return None;
    }
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut sw, mut sh) = (0, 0);
        frame.GetSize(&mut sw, &mut sh).ok()?;
        if sw == 0 || sh == 0 {
            return None;
        }
        let w = sw.min(PIC_W);
        let h = ((sh as u64 * w as u64 / sw as u64) as u32).clamp(1, w);
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let scaled = f.CreateBitmapScaler().ok()?;
        // Taller than wide: scaled to the width, its middle kept (cropped by the clipper below).
        let full_h = (sh as u64 * w as u64 / sw as u64).max(1) as u32;
        scaled.Initialize(&conv, w, full_h, WICBitmapInterpolationModeFant).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let rect = windows::Win32::Graphics::Imaging::WICRect { X: 0, Y: ((full_h - h) / 2) as i32, Width: w as i32, Height: h as i32 };
        scaled.CopyPixels(&rect, w * 4, &mut px).ok()?;
        // BGRA: WIC's scaler hands RGBA back with red and blue swapped, so it's asked for its own order.
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some((w, h, px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        assert_eq!(unescape("C%3A%5CUsers%5CA%20b.png"), r"C:\Users\A b.png");
        assert_eq!(unescape("bad%zz%4"), "bad%zz%4");
        assert_eq!(local("file:///C%3A%5Cx.png", "").unwrap(), std::path::PathBuf::from(r"C:\x.png"));
        assert!(local("https://e.com/a.png", "").is_none());
        let p = local("ms-appdata:///local/img/a%20b.png", "Pkg.Name_8wekyb3d8bbwe!App").unwrap();
        assert!(p.ends_with(r"Packages\Pkg.Name_8wekyb3d8bbwe\LocalState\img\a b.png"));
        assert!(local("ms-appdata:///local/a.png", "NoFamily").is_none());
    }

    #[test]
    fn toast_xml() {
        let x = r#"<toast launch="ms-screensketch:edit?a=1&amp;b=2" activationType="protocol"><visual><binding template="ToastGeneric"><image placement="appLogoOverride" src="file:///C%3A%5Clogo.png"/><text>T</text></binding></visual><actions><action content="Mark" arguments="ms-screensketch:edit?x" activationType="protocol"/><action content="Reply" arguments="r" activationType="background"/><action content="Ctx" arguments="ms-x:y" activationType="protocol" placement="contextMenu"/></actions></toast>"#;
        let e = parse(x, "", None).unwrap();
        assert_eq!(e.launch, Some(Go::Link("ms-screensketch:edit?a=1&b=2".into())));
        // Without the app's activator, its own button ("Reply") can't be pressed here.
        assert_eq!(e.buttons, vec![("Mark".to_string(), Go::Link("ms-screensketch:edit?x".into()))]);
        assert!(e.pic.is_none()); // the logo override isn't the picture (and the file is missing)
        assert!(parse("<not xml", "", None).is_none());
    }

    #[test]
    fn quick_reply() {
        // A messaging app's toast (as WhatsApp's): a click, a box and its send button, a context menu item.
        let x = r#"<toast launch="action=Click&amp;key=1"><visual><binding template="ToastGeneric"><text>Ann</text><text>hi</text></binding></visual><actions><input id="box" type="text" placeHolderContent="Type a reply"/><action content="Send" arguments="action=Click&amp;key=1" activationType="background" hint-inputId="box"/><action content="Like" arguments="like" activationType="background"/><action content="Mute" arguments="mute" activationType="background" placement="contextMenu"/></actions></toast>"#;
        let act = Some(GUID::from_u128(0xbebd6a5e_1b14_4a57_a195_c772d28b6d15));
        let e = parse(x, "Pkg_x!App", act).unwrap();
        assert_eq!(e.launch, Some(Go::App("action=Click&key=1".into())));
        assert_eq!(e.reply, Some(Reply { input: "box".into(), hint: "Type a reply".into(), send: "Send".into(), args: "action=Click&key=1".into() }));
        assert_eq!(e.buttons, vec![("Like".to_string(), Go::App("like".into()))]);
        // No activator: the app's parts stay in Windows' panel; its click opens the app.
        assert!(!e.held);
        let e = parse(x, "Pkg_x!App", None).unwrap();
        assert!(e.launch.is_none() && e.reply.is_none() && e.buttons.is_empty() && e.held);
        assert_eq!(guid("{BEBD6A5E-1B14-4A57-A195-C772D28B6D15}"), act);
        assert_eq!(guid("nope"), None);
    }

    /// The activator of the apps that notify here: `cargo test -p zlagdock-core activators_here -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn activators_here() {
        unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for a in ["5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "MSEdge", "com.squirrel.Discord.Discord", "Adobe.Acrobat.Notification.Manager", "Microsoft.Windows.Explorer"] {
            let t = std::time::Instant::now();
            println!("{a}: {:?} ({:?})", activator(a), t.elapsed());
        }
    }

    #[test]
    fn picture() {
        let src = |x: &str| {
            let doc = XmlDocument::new().unwrap();
            doc.LoadXml(&HSTRING::from(x)).unwrap();
            pic_src(&doc)
        };
        // A tray icon's balloon, as Windows turns it into a toast: its image is the logo.
        let balloon = r#"<toast><visual><binding template="ToastImageAndText02"><image id="1" src="file:///C:/t/b.png"/><text id="1">VPN</text><text id="2">Connected</text></binding></visual></toast>"#;
        assert_eq!(src(balloon), None);
        let generic = |imgs: &str| format!(r#"<toast><visual><binding template="ToastGeneric">{imgs}<text>T</text></binding></visual></toast>"#);
        assert_eq!(src(generic(r#"<image placement="appLogoOverride" src="l.png"/><image src="i.png"/><image placement="hero" src="h.png"/>"#).as_str()).as_deref(), Some("h.png"));
        assert_eq!(src(generic(r#"<image placement="appLogoOverride" src="l.png"/><image src="i.png"/>"#).as_str()).as_deref(), Some("i.png"));
        assert_eq!(src(generic(r#"<image placement="appLogoOverride" src="l.png"/>"#).as_str()), None);
    }
}


