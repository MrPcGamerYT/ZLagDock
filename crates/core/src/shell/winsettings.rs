//! Windows' own settings, as Windows' Start finds them: every page of Settings, the settings in
//! them ("Add or remove programs"), Control Panel's items and tasks, Windows Security's pages.
//! Some thousand of them, each with the title Windows shows and the words it is found by, in
//! Windows' language (English ones among them).
//!
//! Read from what the Settings app itself keeps for the search: its
//! `DeviceSearchCache\SettingsCache.txt` (Windows 11: one JSON list) or, before that, its
//! `Indexed\Settings\<language>` folder (a `.settingcontent-ms` file each). Neither there: Start
//! falls back to its own short table (finder.rs `pages`).
//!
//! How each opens is what Windows does with them (shell32's own formats): a page or a setting of
//! Settings by activating the app with `page=…&target=…`, a Control Panel item by its canonical
//! name, a task by its command line, a Windows Security page by its `windowsdefender:` link.

use super::appsearch::{Index, fold};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, REG_VALUE_TYPE, RRF_RT_ANY, RegCloseKey, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{AO_NONE, ApplicationActivationManager, IApplicationActivationManager};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_DIGITIZER};
use windows::core::{HSTRING, w};

/// The Settings app, as it is activated.
const SETTINGS: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
/// Its folder of what it keeps, under %LOCALAPPDATA%.
const STATE_DIR: &str = r"Packages\windows.immersivecontrolpanel_cw5n1h2txyewy\LocalState";

/// What hosts a setting (`System.Setting.HostID`): Control Panel by an item's canonical name, the
/// Settings app (Windows Security's pages among its own). Any other: a command line.
const HOST_PANEL: &str = "{7E0522FC-1AC4-41CA-AFD0-3610417A9C41}";
const HOST_SETTINGS: &str = "{6E6DDBCB-9C89-434B-A994-D5F22239523B}";

/// Settings' sections that are no page of their own (`PageGroupID`): the link that opens them.
const GROUPS: &[(&str, &str)] = &[("SettingsPageGroupNetwork", "ms-settings:network"), ("SettingsPageGroupPrivacy", "ms-settings:privacy")];

/// The fonts a setting's glyph can be drawn with: Windows' own two. Settings' private one
/// ("Settings Fluent Icons", a file inside the app) isn't installed: those show Settings' icon.
const FONTS: &[&str] = &["Segoe Fluent Icons", "Segoe MDL2 Assets"];

/// How a setting opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    /// The Settings app, activated with these arguments (`page=…`).
    Page(String),
    /// A Control Panel item by its canonical name (`Microsoft.Keyboard`), a page of it after a `\`.
    Panel(String),
    /// A command line, a `shell:` path or a link, its variables expanded.
    Run(String),
    /// A link (`ms-settings:`, `windowsdefender:`).
    Link(String),
}

/// What a setting shows beside its name.
#[derive(Debug, Clone, PartialEq)]
pub enum Icon {
    /// Its own glyph, and the font it is in.
    Glyph(String, String),
    /// The Settings app's.
    Settings,
    /// Control Panel's.
    Panel,
}

#[derive(Debug, Clone)]
pub struct Setting {
    /// Its title, as Windows' search shows it.
    pub name: String,
    /// The phrases it is also found by, a line each.
    pub words: String,
    pub open: Open,
    pub icon: Icon,
    /// A whole page of Settings (not one setting in it): first among equals.
    pub page: bool,
}

/// The settings and their search index, in the same order.
pub struct Catalog {
    pub list: Vec<Setting>,
    pub index: Index,
}

impl Catalog {
    pub fn new(mut list: Vec<Setting>) -> Catalog {
        // A–Z (the order equal matches keep), one of each title: the first read, Settings' own
        // before Control Panel's.
        list.sort_by_cached_key(|s| fold(&s.name));
        list.dedup_by(|b, a| fold(&a.name) == fold(&b.name));
        let index = Index::with_phrases(list.iter().map(|s| (s.name.as_str(), s.words.as_str())));
        Catalog { list, index }
    }
}

struct State {
    /// What was last read, and when it was written: read again only once it changes.
    stamp: Option<(PathBuf, SystemTime)>,
    catalog: Option<Arc<Catalog>>,
    busy: bool,
}

static STATE: Mutex<State> = Mutex::new(State { stamp: None, catalog: None, busy: false });

/// Windows' settings as last read (`refresh`). None: not read yet, or this Windows keeps none.
pub fn current() -> Option<Arc<Catalog>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).catalog.clone()
}

/// Read Windows' settings if they changed since the last time (or never were), on a thread of
/// its own: a megabyte of JSON, or a thousand small files. Start asks each time it opens.
pub fn refresh() {
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut st.busy, true) {
            return;
        }
    }
    std::thread::spawn(|| {
        let found = source();
        let known = STATE.lock().unwrap_or_else(|e| e.into_inner()).stamp.clone();
        let read = match &found {
            Some((path, at, json)) if known.as_ref() != Some(&(path.clone(), *at)) => {
                let list = if *json { read_cache(path) } else { read_indexed(path) };
                Some(list.filter(|l| !l.is_empty()).map(|l| Arc::new(Catalog::new(l))))
            }
            _ => None,
        };
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(catalog) = read {
            st.stamp = found.map(|(path, at, _)| (path, at));
            // Unreadable this time (being rewritten): the last one stays.
            if catalog.is_some() {
                st.catalog = catalog;
            }
        }
        st.busy = false;
    });
}

/// Where this Windows keeps its settings for the search: (the file or folder, when it was
/// written, the file is the JSON cache).
fn source() -> Option<(PathBuf, SystemTime, bool)> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(STATE_DIR);
    let written = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let cache = dir.join(r"DeviceSearchCache\SettingsCache.txt");
    if let Some(at) = written(cache.as_path()) {
        return Some((cache, at, true));
    }
    // One folder a language: the one written last (the language Windows is in now).
    let langs = std::fs::read_dir(dir.join(r"Indexed\Settings")).ok()?;
    langs.flatten().map(|e| e.path()).filter(|p| p.is_dir()).filter_map(|p| written(p.as_path()).map(|at| (p, at, false))).max_by_key(|l| l.1)
}

/// A setting as its source gives it; "" for what it lacks.
#[derive(Default)]
struct Raw<'a> {
    name: &'a str,
    words: &'a str,
    font: &'a str,
    glyph: &'a str,
    host: &'a str,
    link: &'a str,
    cond: &'a str,
    page: &'a str,
    setting: &'a str,
    group: &'a str,
    page_group: &'a str,
}

/// The setting `r` is, None if it isn't one to show: without a title, for a headset, not for
/// this PC (its condition), or opening something that isn't there.
fn make(r: &Raw) -> Option<Setting> {
    if r.name.is_empty() || r.name.starts_with('@') || r.font.contains("HoloLens") || !holds(r.cond) {
        return None;
    }
    let glyph = if !r.glyph.is_empty() && FONTS.contains(&r.font) { Icon::Glyph(r.glyph.to_string(), r.font.to_string()) } else { Icon::Settings };
    // Control Panel's own pages are GUIDs: those open by their link.
    let page = if r.page.starts_with('{') { "" } else { r.page };
    let (open, icon) = if !page.is_empty() {
        // shell32's formats for a search result.
        let args = match (r.setting, r.group) {
            ("", "") => format!("page={page}&ActivationType=Search"),
            ("", group) => format!("page={page}&group={group}"),
            (setting, _) => format!("page={page}&target={setting}&ActivationType=Search"),
        };
        (Open::Page(args), glyph)
    } else if r.link.is_empty() {
        (Open::Link(GROUPS.iter().find(|g| g.0 == r.page_group)?.1.to_string()), glyph)
    } else if r.host.eq_ignore_ascii_case(HOST_PANEL) || (r.link.starts_with("Microsoft.") && !r.link.to_ascii_lowercase().contains(".exe")) {
        (Open::Panel(r.link.to_string()), Icon::Panel)
    } else if r.host.eq_ignore_ascii_case(HOST_SETTINGS) {
        // A link as it is, else one of Windows Security's pages by its name ("None": its home).
        let link = match r.link {
            l if l.contains(':') => l.to_string(),
            l if l.eq_ignore_ascii_case("none") => "windowsdefender:".to_string(),
            l => format!("windowsdefender://{l}"),
        };
        (Open::Link(link), glyph)
    } else {
        let run = expand(r.link);
        let program = split(&run).0;
        if program.contains(":\\") && !Path::new(program).exists() {
            return None; // Server Manager on a PC that isn't a server
        }
        (Open::Run(run), Icon::Panel)
    };
    let words = r.words.split(';').map(str::trim).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n");
    Some(Setting { name: r.name.to_string(), words, page: matches!(open, Open::Page(_)) && r.setting.is_empty() && r.group.is_empty(), open, icon })
}

/// Windows 11's cache: a JSON list, each setting an object of `"<property>": {"Value": …}`.
fn read_cache(path: &Path) -> Option<Vec<Setting>> {
    let bytes = std::fs::read(path).ok()?;
    let json: Value = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes[..])).ok()?;
    Some(json.as_array()?.iter().filter_map(from_json).collect())
}

fn from_json(e: &Value) -> Option<Setting> {
    fn text<'a>(e: &'a Value, key: &str) -> &'a str {
        e.get(key).and_then(|v| v.get("Value")).and_then(Value::as_str).map_or("", str::trim)
    }
    // Where it is in Settings: the first place with a page, else a section.
    let none: &[Value] = &[];
    let paths = e.get("SettingPaths").and_then(Value::as_array).map_or(none, |v| v.as_slice());
    let at = paths.iter().find(|p| !text(p, "System.Setting.PageID").is_empty()).or_else(|| paths.first());
    let part = |key: &str| at.map_or("", |p| text(p, key));
    let page = part("System.Setting.PageID");
    make(&Raw {
        name: text(e, "System.Comment"),
        words: text(e, "System.HighKeywords"),
        font: text(e, "System.Setting.FontFamily"),
        glyph: text(e, "System.Setting.Glyph"),
        host: text(e, "System.Setting.HostID"),
        link: text(e, "System.AppUserModel.ActivationContext"),
        cond: text(e, "System.Setting.Condition"),
        page: if page.is_empty() { text(e, "System.Setting.PageID") } else { page },
        setting: part("System.Setting.SettingID"),
        group: part("System.Setting.GroupID"),
        page_group: part("System.Setting.PageGroupID"),
    })
}

/// Before the cache: a folder of `.settingcontent-ms` files, one setting each, its texts in the
/// folder's language.
// ponytail: written from the format's tags (the same ones Settings' own AllSystemSettings XML has), not tried on a Windows 10: nothing read there means the short table.
fn read_indexed(dir: &Path) -> Option<Vec<Setting>> {
    let files = std::fs::read_dir(dir).ok()?;
    let list = files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("settingcontent-ms")))
        .filter_map(|f| {
            let bytes = std::fs::read(f.path()).ok()?;
            // UTF-16 with its mark, else UTF-8.
            let xml = match bytes.strip_prefix(b"\xFF\xFE") {
                Some(wide) => String::from_utf16_lossy(&wide.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
                None => String::from_utf8_lossy(&bytes).into_owned(),
            };
            from_xml(&xml)
        })
        .collect();
    Some(list)
}

fn from_xml(xml: &str) -> Option<Setting> {
    // The first <tag>…</tag>'s text, or the first <Node Type="…">'s.
    let between = |open: &str, close: &str| -> String {
        let text = xml.find(open).and_then(|a| {
            let rest = &xml[a + open.len()..];
            rest.find(close).map(|b| rest[..b].trim())
        });
        unescape(text.unwrap_or(""))
    };
    let tag = |name: &str| between(&format!("<{name}>"), &format!("</{name}>"));
    let node = |kind: &str| between(&format!("<Node Type=\"{kind}\">"), "</Node>");
    let or = |a: String, b: String| if a.is_empty() { b } else { a };
    let words = [tag("HighKeywords"), tag("Keywords")].join(";");
    let (name, font, glyph, host, link, cond) = (tag("Description"), tag("FontFamily"), tag("Glyph"), tag("HostID"), tag("DeepLink"), tag("Condition"));
    let (page, setting, group, page_group) = (or(node("Page"), tag("PageID")), or(node("Setting"), tag("SettingID")), or(node("Group"), tag("GroupID")), node("PageGroup"));
    make(&Raw { name: &name, words: &words, font: &font, glyph: &glyph, host: &host, link: &link, cond: &cond, page: &page, setting: &setting, group: &group, page_group: &page_group })
}

/// XML's escapes in a tag's text: the five named ones and characters by number (a glyph).
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        let tail = &rest[a + 1..];
        let named = tail.find(';').filter(|&b| b <= 8).and_then(|b| {
            let c = match &tail[..b] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                n => {
                    let n = n.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, b))
        });
        match named {
            Some((c, b)) => {
                out.push(c);
                rest = &tail[b + 1..];
            }
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `s` with its `%variables%` filled in; one this PC doesn't have stays as written.
fn expand(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let tail = &rest[a + 1..];
        let value = tail.find('%').filter(|&b| b > 0).and_then(|b| std::env::var(&tail[..b]).ok().map(|v| (v, b)));
        match value {
            Some((v, b)) => {
                out.push_str(&v);
                rest = &tail[b + 1..];
            }
            None => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A command line's program and its arguments: up to its closing quote, or to its `.exe`; a
/// `shell:` path or a link is all program.
fn split(cmd: &str) -> (&str, &str) {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"')
        && let Some(e) = rest.find('"')
    {
        return (&rest[..e], rest[e + 1..].trim_start());
    }
    // ASCII lowercase: the same length, so the index holds in `cmd`.
    match cmd.to_ascii_lowercase().find(".exe ") {
        Some(i) => (&cmd[..i + 4], cmd[i + 5..].trim_start()),
        None => (cmd, ""),
    }
}

/// A setting's condition holds on this PC: `shcond://v1#<what>;<1: not>;<name>;<value>…`. None:
/// it always does. What can't be told from here counts as holding: the setting shows.
fn holds(cond: &str) -> bool {
    let Some(cond) = cond.strip_prefix("shcond://v1#") else { return true };
    let mut parts = cond.split(';');
    let what = parts.next().unwrap_or("");
    let not = parts.next() == Some("1");
    let args: Vec<&str> = parts.collect();
    let arg = |name: &str| args.chunks(2).find(|p| p[0].eq_ignore_ascii_case(name)).and_then(|p| p.get(1).copied());
    const WINDOWS: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    // SM_DIGITIZER's bits: a touch screen (built in or plugged), a pen.
    let digitizer = unsafe { GetSystemMetrics(SM_DIGITIZER) };
    let is = match what {
        "IsServer" => reg_value(r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\ProductOptions", "ProductType").is_some_and(|t| !t.eq_ignore_ascii_case("WinNT")),
        "IsMachineOnDomain" => reg_value(r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "Domain").is_some_and(|d| !d.is_empty()),
        "IsMobilePC" | "IsMobilityCenterEnabled" | "IsPresentationSettingsEnabled" => super::sysicons::battery().is_some(),
        "IsTouchAvailable" => digitizer & 0x03 != 0,
        "IsPenAvailable" => digitizer & 0x0C != 0,
        // Hardware and features hardly any PC has.
        "IsIrDASupported" | "IsProximityProviderAvailable" | "IsOfflineFilesEnabled" => false,
        "RegkeyExists" => arg("Regkey").is_some_and(key_exists),
        "RegvalExists" => arg("Regkey").zip(arg("Regval")).is_some_and(|(k, v)| reg_value(k, v).is_some()),
        "RegvalEquals" => arg("Regkey").zip(arg("Regval")).zip(arg("RegvalExpected")).is_some_and(|((k, v), want)| reg_value(k, v).is_some_and(|got| got.eq_ignore_ascii_case(want))),
        // Home editions are "Core…"; Starter is long gone.
        "SkuEquals" => arg("Sku") == Some("anyhome") && reg_value(WINDOWS, "EditionID").is_some_and(|e| e.starts_with("Core")),
        // IsUserAdmin (it asks for elevation), COMCondition (BitLocker's own checks), what is to come.
        _ => return true,
    };
    is != not
}

/// A registry path's root and the rest: `HKEY_LOCAL_MACHINE\SOFTWARE\…`.
fn root_of(key: &str) -> Option<(HKEY, &str)> {
    let (root, sub) = key.split_once('\\')?;
    let root = match root.to_ascii_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" => HKEY_LOCAL_MACHINE,
        "HKEY_CURRENT_USER" => HKEY_CURRENT_USER,
        "HKEY_CLASSES_ROOT" => HKEY_CLASSES_ROOT,
        _ => return None,
    };
    Some((root, sub))
}

fn key_exists(key: &str) -> bool {
    let Some((root, sub)) = root_of(key) else { return false };
    let mut h = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(root, &HSTRING::from(sub), None, KEY_READ, &mut h).is_ok();
        if ok {
            _ = RegCloseKey(h);
        }
        ok
    }
}

/// A registry value as text (a number in decimal). None: not there.
fn reg_value(key: &str, name: &str) -> Option<String> {
    let (root, sub) = root_of(key)?;
    let (sub, name) = (HSTRING::from(sub), HSTRING::from(name));
    let mut buf = [0u16; 512];
    let mut bytes = (buf.len() * 2) as u32;
    let mut kind = REG_VALUE_TYPE::default();
    unsafe {
        RegGetValueW(root, &sub, &name, RRF_RT_ANY, Some(&mut kind), Some(buf.as_mut_ptr().cast()), Some(&mut bytes)).ok().ok()?;
    }
    if kind == REG_DWORD {
        return Some((buf[0] as u32 | (buf[1] as u32) << 16).to_string());
    }
    let n = (bytes as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
}

/// Open a setting, as Windows' Start does.
pub fn open(how: &Open) {
    match how {
        Open::Link(link) => shell(link, ""),
        Open::Panel(item) => {
            let (name, page) = item.split_once('\\').unwrap_or((item.as_str(), ""));
            let page = if page.is_empty() { String::new() } else { format!(" /page {page}") };
            shell("control.exe", &format!("/name {name}{page}"));
        }
        Open::Run(cmd) => {
            let (program, args) = split(cmd);
            shell(program, args);
        }
        // Off the UI thread: it waits for the Settings app to start. Settings' home if it can't.
        Open::Page(args) => {
            let args = args.clone();
            std::thread::spawn(move || {
                if !activate(&args) {
                    shell("ms-settings:", "");
                }
            });
        }
    }
}

fn shell(what: &str, args: &str) {
    let (what, args) = (what.to_string(), args.to_string());
    std::thread::spawn(move || super::apps::shell(w!("open"), &what, &args));
}

/// The Settings app activated with `args` (`page=…`): the page it names, in front.
fn activate(args: &str) -> bool {
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let manager: IApplicationActivationManager = match CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL) {
            Ok(m) => m,
            Err(_) => return false,
        };
        _ = CoAllowSetForegroundWindow(&manager, None);
        manager.ActivateApplication(&HSTRING::from(SETTINGS), &HSTRING::from(args), AO_NONE).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Invented entries in the cache's shape.
    const CACHE: &str = r#"[
      {"System.ParsingName":{"Type":12,"Value":"AAA_SettingsPageExample.settingcontent-ms"},"System.Setting.FontFamily":{"Type":12,"Value":"Segoe Fluent Icons"},"System.Setting.Glyph":{"Type":12,"Value":"\ue765"},
       "SettingPaths":[{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageExample"}}],"System.Comment":{"Type":12,"Value":"Example keyboard settings"},"System.HighKeywords":{"Type":12,"Value":"keyboards; typing ;;key repeat"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Example_Toggle.settingcontent-ms"},"System.Setting.FontFamily":{"Type":12,"Value":"Settings Fluent Icons"},"System.Setting.Glyph":{"Type":12,"Value":"\uf000"},
       "SettingPaths":[{"System.Setting.PageGroupID":{"Type":12,"Value":"SettingsPageGroupExample"}},{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageExample"},"System.Setting.SettingID":{"Type":12,"Value":"SystemSettings_Example_Toggle"},"System.Setting.GroupID":{"Type":12,"Value":"SettingsGroupExample"}}],
       "System.Comment":{"Type":12,"Value":"Show the example toggle"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Example_Group.settingcontent-ms"},"SettingPaths":[{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageExample"},"System.Setting.GroupID":{"Type":12,"Value":"SettingsGroupExample"}}],"System.Comment":{"Type":12,"Value":"Add or remove examples"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Network.settingcontent-ms"},"SettingPaths":[{"System.Setting.PageGroupID":{"Type":12,"Value":"SettingsPageGroupNetwork"}}],"System.Comment":{"Type":12,"Value":"Network & internet"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Unknown.settingcontent-ms"},"SettingPaths":[{"System.Setting.PageGroupID":{"Type":12,"Value":"SettingsPageGroupExample"}}],"System.Comment":{"Type":12,"Value":"A section nothing opens"}},
      {"System.ParsingName":{"Type":12,"Value":"Classic_{0}.settingcontent-ms"},"System.AppUserModel.ActivationContext":{"Type":12,"Value":"Microsoft.Example\\2"},"System.Setting.PageID":{"Type":12,"Value":"{00000000-0000-0000-0000-000000000001}"},
       "System.Setting.HostID":{"Type":16,"Value":"{7E0522FC-1AC4-41CA-AFD0-3610417A9C41}"},"System.Comment":{"Type":12,"Value":"Example options"}},
      {"System.ParsingName":{"Type":12,"Value":"Classic_{1}.settingcontent-ms"},"System.AppUserModel.ActivationContext":{"Type":12,"Value":"shell:::{00000000-0000-0000-0000-000000000002}"},
       "System.Setting.HostID":{"Type":16,"Value":"{12B1697E-D3A0-4DBC-B568-CCF64A3F934D}"},"System.Comment":{"Type":12,"Value":"View example connections"}},
      {"System.ParsingName":{"Type":12,"Value":"Classic_{2}.settingcontent-ms"},"System.AppUserModel.ActivationContext":{"Type":12,"Value":"Z:\\nowhere\\example.exe -x"},
       "System.Setting.HostID":{"Type":16,"Value":"{12B1697E-D3A0-4DBC-B568-CCF64A3F934D}"},"System.Comment":{"Type":12,"Value":"A program that isn't there"}},
      {"System.ParsingName":{"Type":12,"Value":"Defender_Example.settingcontent-ms"},"System.AppUserModel.ActivationContext":{"Type":12,"Value":"ExampleProtection"},"System.Setting.FontFamily":{"Type":12,"Value":"Segoe MDL2 Assets"},"System.Setting.Glyph":{"Type":12,"Value":"\ue72e"},
       "System.Setting.PageID":{"Type":12,"Value":"{6E6DDBCB-9C89-434B-A994-D5F22239523B}"},"System.Setting.HostID":{"Type":16,"Value":"{6E6DDBCB-9C89-434B-A994-D5F22239523B}"},"System.Comment":{"Type":12,"Value":"Example protection"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Headset.settingcontent-ms"},"System.Setting.FontFamily":{"Type":12,"Value":"HoloLens MDL2 Assets"},"SettingPaths":[{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageHeadset"}}],"System.Comment":{"Type":12,"Value":"Headset display"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Never.settingcontent-ms"},"System.Setting.Condition":{"Type":12,"Value":"shcond://v1#IsIrDASupported;0"},"SettingPaths":[{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageNever"}}],"System.Comment":{"Type":12,"Value":"Send a file by infrared"}},
      {"System.ParsingName":{"Type":12,"Value":"AAA_Untitled.settingcontent-ms"},"SettingPaths":[{"System.Setting.PageID":{"Type":12,"Value":"SettingsPageUntitled"}}]}
    ]"#;

    fn cache() -> Vec<Setting> {
        let json: Value = serde_json::from_str(CACHE).unwrap();
        json.as_array().unwrap().iter().filter_map(from_json).collect()
    }

    #[test]
    fn each_kind_opens_its_way() {
        let list = cache();
        let of = |name: &str| list.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("{name}: {:?}", list.iter().map(|s| &s.name).collect::<Vec<_>>()));
        let page = of("Example keyboard settings");
        assert_eq!(page.open, Open::Page("page=SettingsPageExample&ActivationType=Search".into()));
        assert_eq!((page.words.as_str(), page.page), ("keyboards\ntyping\nkey repeat", true));
        assert_eq!(page.icon, Icon::Glyph("\u{e765}".into(), "Segoe Fluent Icons".into()));
        // One setting of a page: the place that names its page, not the section listed first.
        let one = of("Show the example toggle");
        assert_eq!(one.open, Open::Page("page=SettingsPageExample&target=SystemSettings_Example_Toggle&ActivationType=Search".into()));
        assert_eq!((&one.icon, one.page), (&Icon::Settings, false), "a glyph of Settings' private font: the app's icon");
        assert_eq!(of("Add or remove examples").open, Open::Page("page=SettingsPageExample&group=SettingsGroupExample".into()));
        assert_eq!(of("Network & internet").open, Open::Link("ms-settings:network".into()));
        assert_eq!(of("Example options").open, Open::Panel("Microsoft.Example\\2".into()));
        assert_eq!(of("Example options").icon, Icon::Panel);
        assert_eq!(of("View example connections").open, Open::Run("shell:::{00000000-0000-0000-0000-000000000002}".into()));
        assert_eq!(of("Example protection").open, Open::Link("windowsdefender://ExampleProtection".into()));
        // Not shown: a section no link opens, a program that isn't there, a headset's, one whose
        // condition fails, one without a title.
        assert_eq!(list.len(), 7, "{:?}", list.iter().map(|s| &s.name).collect::<Vec<_>>());
    }

    #[test]
    fn found_as_windows_finds_them() {
        let c = Catalog::new(cache());
        let top = |q: &str| c.index.search(q, |_| 0).first().map_or("", |&i| c.list[i].name.as_str());
        assert_eq!(top("keyboard"), "Example keyboard settings");
        assert_eq!(top("key repeat"), "Example keyboard settings");
        assert_eq!(top("add or remove"), "Add or remove examples");
        assert_eq!(top("network"), "Network & internet");
        assert!(c.list.windows(2).all(|w| fold(&w[0].name) < fold(&w[1].name)), "A–Z, one of each");
    }

    #[test]
    fn the_older_format_reads_the_same() {
        let page = from_xml(
            r#"<?xml version="1.0" encoding="UTF-8"?><PCSettings><SearchableContent xmlns="http://schemas.microsoft.com/Search/2013/SettingContent">
            <ApplicationInformation><FontFamily>Segoe MDL2 Assets</FontFamily><Glyph>&#xE765;</Glyph></ApplicationInformation>
            <SettingIdentity><PageID>SettingsPageExample</PageID><HostID>{6E6DDBCB-9C89-434B-A994-D5F22239523B}</HostID></SettingIdentity>
            <SettingInformation><Description>Mouse &amp; example settings</Description><HighKeywords>pointer;cursor</HighKeywords><Keywords>wheel</Keywords></SettingInformation>
            </SearchableContent></PCSettings>"#,
        )
        .unwrap();
        assert_eq!((page.name.as_str(), page.words.as_str()), ("Mouse & example settings", "pointer\ncursor\nwheel"));
        assert_eq!(page.open, Open::Page("page=SettingsPageExample&ActivationType=Search".into()));
        assert_eq!(page.icon, Icon::Glyph("\u{e765}".into(), "Segoe MDL2 Assets".into()));
        let item = from_xml(
            "<PCSettings><SearchableContent><ApplicationInformation><DeepLink>Microsoft.Example</DeepLink></ApplicationInformation>\
             <SettingIdentity><PageID>{00000000-0000-0000-0000-000000000001}</PageID><HostID>{7E0522FC-1AC4-41CA-AFD0-3610417A9C41}</HostID></SettingIdentity>\
             <SettingInformation><Description>Example</Description></SettingInformation></SearchableContent></PCSettings>",
        )
        .unwrap();
        assert_eq!(item.open, Open::Panel("Microsoft.Example".into()));
        // A text Windows never filled in (a resource's name) is no setting.
        assert!(from_xml("<Description>@shell32.dll,-24153</Description><PageID>SettingsPageExample</PageID>").is_none());
    }

    #[test]
    fn commands_and_conditions() {
        assert_eq!(split(r"C:\Windows\system32\rundll32.exe shell32.dll,Control_RunDLL example.cpl,,2"), (r"C:\Windows\system32\rundll32.exe", "shell32.dll,Control_RunDLL example.cpl,,2"));
        assert_eq!(split(r#""C:\Program Files\x\example.exe" /a"#), (r"C:\Program Files\x\example.exe", "/a"));
        assert_eq!(split(r"C:\Windows\system32\example.exe"), (r"C:\Windows\system32\example.exe", ""));
        assert_eq!(split("shell:::{00000000-0000-0000-0000-000000000002}"), ("shell:::{00000000-0000-0000-0000-000000000002}", ""));
        // A variable every Windows has, in any case; one it doesn't have stays as written.
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand(r"%systemroot%\a.exe %1 %zlagdock_no_such_variable% 100%"), format!(r"{root}\a.exe %1 %zlagdock_no_such_variable% 100%"));
        assert_eq!(unescape("a &amp; b &lt;c&gt; &#65;&#x42; & d &nope;"), "a & b <c> AB & d &nope;");
        assert!(holds("") && holds("shcond://v1#SomethingNew;0") && holds("shcond://v1#IsUserAdmin;0"));
        assert!(!holds("shcond://v1#IsIrDASupported;0") && holds("shcond://v1#IsIrDASupported;1"));
        // The registry: Windows' own version key is on every PC.
        let key = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(holds(&format!("shcond://v1#RegkeyExists;0;Regkey;{key}")) && !holds(&format!("shcond://v1#RegkeyExists;1;Regkey;{key}")));
        assert!(!holds(r"shcond://v1#RegkeyExists;0;Regkey;HKEY_LOCAL_MACHINE\SOFTWARE\Z LAG Dock\NoSuchKey"));
        assert!(holds(&format!("shcond://v1#RegvalExists;0;Regkey;{key};Regval;CurrentBuild")));
        assert!(!holds(&format!("shcond://v1#RegvalEquals;0;Regkey;{key};Regval;CurrentBuild;RegvalExpected;not-a-build")));
    }
}
