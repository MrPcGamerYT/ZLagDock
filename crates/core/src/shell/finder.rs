//! What Start's search finds besides apps, as Windows' Start does: Windows' settings
//! (winsettings.rs: the ones Windows itself searches; here, the short table of `ms-settings:`
//! links for a Windows that keeps none) and files, folders and loose programs from the Windows
//! Search index (the one Explorer and Windows' Start search: the user's folders by default, plus
//! whatever the user added to it in Settings > Privacy > Searching Windows).

use super::winsettings::{Icon, Open, Setting};
use std::mem::ManuallyDrop;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Search::*;
use windows::core::{GUID, HSTRING, Interface};

/// The Settings app's Apps-folder key: the icon of its pages' results.
pub const SETTINGS_APP: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// (English name, Spanish name as Windows 11 writes it, other words people type, link).
const PAGES: &[(&str, &str, &str, &str)] = &[
    ("Bluetooth & devices", "Bluetooth y dispositivos", "bt devices dispositivos", "ms-settings:bluetooth"),
    ("Printers & scanners", "Impresoras y escáneres", "printer impresora scanner", "ms-settings:printers"),
    ("Mouse", "Mouse", "raton ratón cursor pointer puntero", "ms-settings:mousetouchpad"),
    ("Touchpad", "Panel táctil", "touchpad trackpad", "ms-settings:devices-touchpad"),
    ("Display", "Pantalla", "monitor screen resolution resolucion scale escala brightness brillo hdr", "ms-settings:display"),
    ("Night light", "Luz nocturna", "night light blue light luz azul", "ms-settings:nightlight"),
    ("Sound", "Sonido", "audio volume volumen speakers altavoces microphone microfono", "ms-settings:sound"),
    ("Volume mixer", "Mezclador de volumen", "mixer mezclador volume volumen", "ms-settings:apps-volume"),
    ("Notifications", "Notificaciones", "notifications avisos do not disturb no molestar", "ms-settings:notifications"),
    ("Focus", "Concentración", "focus foco", "ms-settings:focus"),
    ("Power & battery", "Energía y batería", "power energia battery bateria sleep suspender", "ms-settings:powersleep"),
    ("Storage", "Almacenamiento", "disk disco space espacio storage sense", "ms-settings:storagesense"),
    ("Multitasking", "Multitarea", "snap alt tab desktops escritorios", "ms-settings:multitasking"),
    ("Clipboard", "Portapapeles", "clipboard history historial", "ms-settings:clipboard"),
    ("About", "Información", "about acerca pc name nombre del equipo specs rename", "ms-settings:about"),
    ("Windows Update", "Windows Update", "update actualizar actualizaciones", "ms-settings:windowsupdate"),
    ("Wi-Fi", "Wi-Fi", "wifi wireless inalambrica network red", "ms-settings:network-wifi"),
    ("Network & internet", "Red e Internet", "network red internet ethernet", "ms-settings:network"),
    ("VPN", "VPN", "vpn", "ms-settings:network-vpn"),
    ("Proxy", "Proxy", "proxy", "ms-settings:network-proxy"),
    ("Airplane mode", "Modo avión", "airplane avion flight", "ms-settings:network-airplanemode"),
    ("Mobile hotspot", "Zona con cobertura inalámbrica móvil", "hotspot tethering compartir", "ms-settings:network-mobilehotspot"),
    ("Background", "Fondo", "wallpaper fondo de pantalla background", "ms-settings:personalization-background"),
    ("Colors", "Colores", "colors accent acento dark mode modo oscuro light claro theme", "ms-settings:colors"),
    ("Themes", "Temas", "themes temas", "ms-settings:themes"),
    ("Lock screen", "Pantalla de bloqueo", "lock screen bloqueo", "ms-settings:lockscreen"),
    ("Fonts", "Fuentes", "fonts fuentes tipografias", "ms-settings:fonts"),
    ("Taskbar", "Barra de tareas", "taskbar barra", "ms-settings:taskbar"),
    ("Installed apps", "Aplicaciones instaladas", "uninstall desinstalar programs programas apps aplicaciones", "ms-settings:appsfeatures"),
    ("Default apps", "Aplicaciones predeterminadas", "default predeterminadas open with abrir con", "ms-settings:defaultapps"),
    ("Startup apps", "Aplicaciones de arranque", "startup inicio arranque autostart", "ms-settings:startupapps"),
    ("Optional features", "Características opcionales", "features caracteristicas", "ms-settings:optionalfeatures"),
    ("Your info", "Tu información", "account cuenta profile perfil picture foto", "ms-settings:yourinfo"),
    ("Sign-in options", "Opciones de inicio de sesión", "password contrasena pin hello fingerprint huella login", "ms-settings:signinoptions"),
    ("Email & accounts", "Correo electrónico y cuentas", "email correo accounts cuentas", "ms-settings:emailandaccounts"),
    ("Date & time", "Fecha y hora", "date fecha time hora clock reloj timezone zona horaria", "ms-settings:dateandtime"),
    ("Language & region", "Idioma y región", "language idioma region keyboard teclado", "ms-settings:regionlanguage"),
    ("Typing", "Escritura", "typing escritura autocorrect autocorreccion", "ms-settings:typing"),
    ("Game Mode", "Modo de juego", "game juego gaming", "ms-settings:gaming-gamemode"),
    ("Accessibility", "Accesibilidad", "accessibility accesibilidad", "ms-settings:easeofaccess"),
    ("Text size", "Tamaño del texto", "text size tamano letra font", "ms-settings:easeofaccess-display"),
    ("Magnifier", "Lupa", "magnifier lupa zoom", "ms-settings:easeofaccess-magnifier"),
    ("Narrator", "Narrador", "narrator narrador screen reader", "ms-settings:easeofaccess-narrator"),
    ("Privacy & security", "Privacidad y seguridad", "privacy privacidad security seguridad permissions permisos", "ms-settings:privacy"),
    ("Windows Security", "Seguridad de Windows", "defender antivirus firewall security seguridad", "ms-settings:windowsdefender"),
    ("Camera", "Cámara", "camera camara webcam", "ms-settings:privacy-webcam"),
    ("Microphone", "Micrófono", "microphone microfono mic", "ms-settings:privacy-microphone"),
    ("Location", "Ubicación", "location ubicacion gps", "ms-settings:privacy-location"),
    ("Recovery", "Recuperación", "recovery recuperacion reset restablecer", "ms-settings:recovery"),
    ("Activation", "Activación", "activation activacion product key clave", "ms-settings:activation"),
    ("Troubleshoot", "Solucionar problemas", "troubleshoot solucionar problemas", "ms-settings:troubleshoot"),
    ("For developers", "Para programadores", "developer developers desarrolladores programadores", "ms-settings:developers"),
];

/// The Settings pages of the table, named in `es`'s language and found by that name, the other
/// language's and the words people type: what Start's search has until Windows' own settings
/// are read (winsettings.rs), and all it has on a Windows that keeps none.
pub fn pages(es: bool) -> Vec<Setting> {
    PAGES
        .iter()
        .map(|p| {
            let (name, other) = if es { (p.1, p.0) } else { (p.0, p.1) };
            let words = std::iter::once(other).chain(p.2.split_whitespace()).collect::<Vec<_>>().join("\n");
            Setting { name: name.to_string(), words, open: Open::Link(p.3.to_string()), icon: Icon::Settings, page: true }
        })
        .collect()
}

/// CLSID_CollatorDataSource ("Search.CollatorDSO"), DBGUID_DEFAULT: not in the windows crate.
const COLLATOR: GUID = GUID::from_u128(0x9E175B8B_F52A_11D8_B9A5_505054503030);
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xC8B521FB_5CF3_11CE_ADE5_00AA0044773D);

/// The words of `q` as the index's query reads them: letters, digits and `-_.` only (nothing
/// that could end the query's string or its quotes).
fn words(q: &str) -> Vec<String> {
    q.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric() || "-_.".contains(*c)).collect::<String>()).filter(|w| !w.is_empty()).collect()
}

/// The index's query: up to `max` items (their URL, `file:C:/Users/...`, and the name Explorer
/// shows) whose file name (`in` "System.FileName") or text ("System.Search.Contents": what the
/// index read of it, PDFs and Office files included) has a word starting with each of `q`'s,
/// latest changed first; none under AppData (apps' own files), the Start Menu (the apps already listed) or the Default
/// profile, and no desktop.ini (`rows` drops node_modules and .git). None for an empty query.
/// Folders left out by SCOPE, which the index resolves in its own tree: `ItemUrl NOT LIKE '%…%'`
/// tested every match's URL and took 3+ s for a one-letter query (~100 ms this way).
fn sql(q: &str, max: usize, within: &str) -> Option<String> {
    let w = words(q);
    if w.is_empty() {
        return None;
    }
    let cond = w.iter().map(|w| format!("\"{w}*\"")).collect::<Vec<_>>().join(" AND ");
    let home = std::env::var("USERPROFILE").unwrap_or_default().replace('\\', "/").replace('\'', "''");
    let data = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into()).replace('\\', "/");
    let drive = data.get(..2).unwrap_or("C:");
    let out: String = [format!("{home}/AppData"), format!("{data}/Microsoft/Windows/Start Menu"), format!("{drive}/Users/Default")]
        .iter()
        .map(|s| format!(" AND NOT SCOPE='file:{s}'"))
        .collect();
    Some(format!(
        "SELECT TOP {max} System.ItemUrl, System.ItemNameDisplay FROM SystemIndex WHERE SCOPE='file:' AND CONTAINS({within}, '{cond}'){out} \
         AND System.FileName <> 'desktop.ini' ORDER BY System.DateModified DESC"
    ))
}

/// Files, folders and programs whose name matches `q`, from the Windows Search index: (path,
/// name as Explorer shows it), latest changed first. Empty when the index can't be read (its
/// service off). Blocks (~10–150 ms): call it off the UI thread.
pub fn files(q: &str, max: usize) -> Vec<(String, String)> {
    rows(sql(q, max, "System.FileName"))
}

/// The same, folders only: among the files a folder is pushed out of the first ones by the newer
/// files in it that match too (a project's folder by its own files).
pub fn folders(q: &str, max: usize) -> Vec<(String, String)> {
    rows(sql(q, max, "System.FileName").map(|s| s.replace(" ORDER BY", " AND System.ItemType = 'Directory' ORDER BY")))
}

/// The user's own folders (Desktop, Documents, Downloads...) by the name Explorer shows
/// ("Descargas"): the index has them by their file name ("Downloads"). All of them: Start's
/// search keeps those whose name matches.
pub fn user_folders() -> Vec<(String, String)> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem,
        SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    };
    // The known folder's own name, as This PC shows it (a folder's desktop.ini may lack it).
    let text = |it: &IShellItem, how| unsafe {
        let p = it.GetDisplayName(how).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    static LIST: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos, FOLDERID_Profile]
            .iter()
            .filter_map(|id| {
                let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
                let it: IShellItem = unsafe { SHGetKnownFolderItem(id, KF_FLAG_DEFAULT, None) }.ok()?;
                Some((text(&it, SIGDN_FILESYSPATH)?, text(&it, SIGDN_NORMALDISPLAY)?))
            })
            .collect()
    })
    .clone()
}

/// The same, for files whose text holds `q`'s words.
pub fn content(q: &str, max: usize) -> Vec<(String, String)> {
    rows(sql(q, max, "System.Search.Contents"))
}

fn rows(sql: Option<String>) -> Vec<(String, String)> {
    let Some(sql) = sql else { return Vec::new() };
    let rows = unsafe { query(&sql, 2).unwrap_or_default() };
    rows.into_iter()
        .filter_map(|mut r| {
            let name = r.pop()?;
            let path = r.pop()?.strip_prefix("file:")?.replace('/', "\\");
            (!junk(&path)).then_some((path, name))
        })
        .collect()
}

/// Not worth a place in Start's results: libraries and build leftovers (an app's cached .dll,
/// .pdb, .obj...), and what's under node_modules, .git, __pycache__ or a build's deps.
pub fn junk(path: &str) -> bool {
    const EXT: [&str; 13] = ["dll", "pdb", "obj", "o", "rlib", "rmeta", "ilk", "exp", "pyc", "class", "mui", "sys", "tmp"];
    let mut parts = path.split('\\');
    let file = parts.next_back().unwrap_or("");
    if file.rsplit_once('.').is_some_and(|(_, e)| EXT.iter().any(|x| e.eq_ignore_ascii_case(x))) {
        return true;
    }
    let mut target = false; // a build's output folder: its deps are intermediates
    parts.any(|p| {
        let is = |s: &str| p.eq_ignore_ascii_case(s);
        target |= is("target");
        is("node_modules") || is(".git") || is("__pycache__") || (target && (is("deps") || is("incremental") || is(".fingerprint") || is("build")))
    })
}

/// The rows of `sql`, each its first `cols` columns as strings; a row with a null one is skipped.
unsafe fn query(sql: &str, cols: usize) -> windows::core::Result<Vec<Vec<String>>> {
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let ds: IDBInitialize = CoCreateInstance(&COLLATOR, None, CLSCTX_INPROC_SERVER)?;
        ds.Initialize()?;
        let session = ds.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?;
        let cmd: ICommandText = session.cast::<IDBCreateCommand>()?.CreateCommand(None, &ICommandText::IID)?.cast()?;
        cmd.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))?;
        let mut rs = None;
        cmd.Execute(None, &IRowset::IID, None, None, Some(&mut rs))?;
        let Some(rs) = rs else { return Ok(Vec::new()) };
        let rowset: IRowset = rs.cast()?;
        // Each column: its status (8 bytes), then a string of up to CAP UTF-16 units.
        const CAP: usize = 1024;
        const COL: usize = 8 + CAP * 2;
        let bind = |c: usize| DBBINDING {
            iOrdinal: c + 1,
            obValue: c * COL + 8,
            obLength: 0,
            obStatus: c * COL,
            pTypeInfo: ManuallyDrop::new(None),
            pObject: std::ptr::null_mut(),
            pBindExt: std::ptr::null_mut(),
            dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0) as u32,
            dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
            eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
            cbMaxLen: CAP * 2,
            dwFlags: 0,
            wType: DBTYPE_WSTR.0 as u16,
            bPrecision: 0,
            bScale: 0,
        };
        let acc: IAccessor = rowset.cast()?;
        let mut h = HACCESSOR::default();
        let binds: Vec<DBBINDING> = (0..cols).map(bind).collect();
        acc.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, cols, binds.as_ptr(), cols * COL, &mut h, None)?;
        let mut buf = vec![0u16; cols * COL / 2];
        let mut out = Vec::new();
        loop {
            let mut rows = [0usize; 32];
            let mut p = rows.as_mut_ptr();
            let mut got = 0usize;
            // The crate's wrapper passes its slice as the HROW** itself: the vtable, as C does.
            let hr = (Interface::vtable(&rowset).GetNextRows)(rowset.as_raw(), 0, 0, rows.len() as isize, &mut got, &mut p);
            for &r in &rows[..got] {
                buf.fill(0);
                if rowset.GetData(r, h, buf.as_mut_ptr() as _).is_err() {
                    continue;
                }
                // Each column's status first: DBSTATUS_S_OK (0) or the row is skipped.
                let row: Option<Vec<String>> = buf
                    .chunks(COL / 2)
                    .map(|c| {
                        let v = &c[4..];
                        (c[0] == 0 && c[1] == 0).then(|| String::from_utf16_lossy(&v[..v.iter().position(|&x| x == 0).unwrap_or(v.len())]))
                    })
                    .collect();
                if let Some(row) = row.filter(|r| r.iter().all(|s| !s.is_empty())) {
                    out.push(row);
                }
            }
            if got > 0 {
                _ = rowset.ReleaseRows(got, rows.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
            }
            // S_OK with a full batch: maybe more; DB_S_ENDOFROWSET, an error or a short batch: done.
            if hr.0 != 0 || got < rows.len() {
                break;
            }
        }
        _ = acc.ReleaseAccessor(h, None);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_left_out() {
        assert!(junk(r"C:\Users\a\Downloads\Clancy-1.9.5\cache\images\clancy-image-b99f.dll"));
        assert!(junk(r"C:\src\x\target\debug\deps\clancy-1a2b.exe"));
        assert!(junk(r"C:\src\x\node_modules\a\README.md"));
        assert!(!junk(r"C:\src\x\target\release\clancy.exe"));
        assert!(!junk(r"C:\Users\a\Downloads\Clancy-1.9.5\Clancy Launcher.exe"));
        assert!(!junk(r"C:\Users\a\build\notes.txt"));
    }

    #[test]
    fn query_is_safe_and_word_prefixed() {
        assert_eq!(sql("  ", 5, "System.FileName"), None);
        assert_eq!(sql("'\"", 5, "System.FileName"), None);
        let s = sql("in'forme \"2024", 8, "System.FileName").unwrap();
        assert!(s.starts_with("SELECT TOP 8 ") && s.contains(r#"CONTAINS(System.FileName, '"informe*" AND "2024*"')"#), "{s}");
    }

    #[test]
    fn pages_found_in_both_languages() {
        let c = super::super::winsettings::Catalog::new(pages(true));
        let top = |q: &str| match c.index.search(q, |_| 0).first().map(|&i| &c.list[i].open) {
            Some(Open::Link(l)) => l.as_str(),
            _ => "",
        };
        assert_eq!(top("bluetooth"), "ms-settings:bluetooth");
        assert_eq!(top("pantalla"), "ms-settings:display");
        assert_eq!(top("display"), "ms-settings:display");
        assert_eq!(top("wallpaper"), "ms-settings:personalization-background");
        assert_eq!(top("desinstalar"), "ms-settings:appsfeatures");
        assert_eq!(top("teclado"), "ms-settings:regionlanguage");
    }

    /// The real index (`cargo test -p zlagdock-core finder -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn live_index() {
        let t = std::time::Instant::now();
        let r = files("desktop", 20);
        assert!(!r.is_empty() && r.iter().all(|(p, _)| p.contains(":\\")));
        println!("{:?} {r:#?}", t.elapsed());
    }
}
