//! ZLagDockShim.dll — the proxy DLL Explorer loads when the shell starts.
//!
//! Registered per user as a shell service object: `HKCU\...\Explorer\ShellServiceObjects\{CLSID}`
//! (name + `AutoStart`), the delay-load list, and the COM class under
//! `HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32`. Explorer creates this COM object as the
//! shell comes up (asking for `IUnknown` or `IOleCommandTarget`), and creating it starts the
//! dock library (zlagdock-dock, linked into this DLL) on a thread of Explorer's own process: no
//! ZLagDock.exe process runs at all — no tray-resident exe, nothing to taskkill. Explorer
//! starting is the dock starting, with no logon task in between and no second bar shown.
//! Quitting the dock (its tray menu) leaves this DLL loaded and dormant (`hosted_entry`
//! waits) until `ZLagDock.exe --autostart` asks for it again, or Explorer restarts.
//!
//! The CLSID here, in `crates/core/src/shell/autostart.rs`, `installer/installer.nsi` and
//! `install.ps1` must agree. A panic in the hosted dock unwinds to its catch in
//! `zlagdock_dock::hosted_entry` (logged, shell given back, dormant) — never an abort inside
//! Explorer, hence panic = "unwind" workspace-wide.
//!
//! The COM objects are hand-rolled vtables: IUnknown + IOleCommandTarget for the service object
//! Explorer keeps, and IClassFactory over IUnknown for the class factory.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use windows::Win32::Foundation::{CloseHandle, HINSTANCE};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};
use windows::core::{BOOL, GUID, HRESULT, HSTRING};

/// {7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F} (see the module doc).
const CLSID: GUID = GUID {
    data1: 0x7c3a9e52,
    data2: 0x4d6b,
    data3: 0x4f1a,
    data4: [0x9e, 0x8d, 0x2b, 0x5c, 0x6a, 0x7d, 0x8e, 0x9f],
};
/// IUnknown {00000000-0000-0000-C000-000000000046}; IClassFactory {00000001-0000-0000-C000-000000000046}.
const IID_IUNKNOWN: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_ICLASSFACTORY: GUID = GUID {
    data1: 1,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
/// IOleCommandTarget {B722BCCB-4E68-101B-A2BC-00AA00404770}: the interface Explorer asks a
/// shell service object for (`Exec(OLECMDID_NEW)` starts it).
const IID_IOLE_COMMAND_TARGET: GUID = GUID {
    data1: 0xb722bccb,
    data2: 0x4e68,
    data3: 0x101b,
    data4: [0xa2, 0xbc, 0x00, 0xaa, 0x00, 0x40, 0x47, 0x70],
};

const S_OK_HR: HRESULT = HRESULT(0);
const S_FALSE_HR: HRESULT = HRESULT(1);
const E_INVALIDARG_HR: HRESULT = HRESULT(-2147024809);
const E_POINTER_HR: HRESULT = HRESULT(-2147467263);
const E_NOINTERFACE_HR: HRESULT = HRESULT(-2147467262);
const CLASS_NOT_AVAILABLE_HR: HRESULT = HRESULT(-2147221231);

const SSO: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects";
const DELAY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const DOCK_NAME: &str = "Z LAG Dock";

static MODULE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" {
    // Declared directly: two calls whose windows-crate shapes are the only ones this crate
    // has no in-repo precedent for. kernel32, plain Win32.
    fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
    fn DisableThreadLibraryCalls(module: *mut c_void) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == 1 {
        // DLL_PROCESS_ATTACH
        MODULE.store(hinst.0 as usize, Ordering::Relaxed);
        unsafe { _ = DisableThreadLibraryCalls(hinst.0) };
    }
    BOOL(1)
}

/// Best-effort trace to %TEMP%\zlagdock-shim.log: Explorer swallows activation failures
/// silently, so the visual test reads this to see how far loading got.
fn shimlog(msg: &str) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var_os("TEMP").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("zlagdock-shim.log")) {
        use std::io::Write;
        let _ = writeln!(f, "pid={} {msg}", std::process::id());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER_HR;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if clsid.is_null() || iid.is_null() {
        return E_INVALIDARG_HR;
    }
    if unsafe { *clsid } != CLSID {
        shimlog("DllGetClassObject: CLSID mismatch");
        return CLASS_NOT_AVAILABLE_HR;
    }
    if unsafe { *iid } != IID_IUNKNOWN && unsafe { *iid } != IID_ICLASSFACTORY {
        shimlog("DllGetClassObject: IID mismatch");
        return E_NOINTERFACE_HR;
    }
    shimlog("DllGetClassObject: factory ok");
    let factory = unsafe { Box::into_raw(Box::new(Factory { vtable: &FACTORY_VTABLE, refs: AtomicU32::new(1) })) };
    unsafe { *ppv = factory as *mut c_void };
    S_OK_HR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    // Never unload: the hosted dock thread lives in this module and in Explorer's process.
    S_FALSE_HR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    match register() {
        true => S_OK_HR,
        false => HRESULT(-2147467259),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    unregister();
    S_OK_HR
}

/* ---------------- the COM objects (hand-rolled) ---------------- */

type QueryInterfaceFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type AddRefFn = unsafe extern "system" fn(*mut c_void) -> u32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type CreateInstanceFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type LockServerFn = unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT;
type QueryStatusFn = unsafe extern "system" fn(*mut c_void, *const GUID, u32, *mut c_void, *mut c_void) -> HRESULT;
type ExecFn = unsafe extern "system" fn(*mut c_void, *const GUID, u32, u32, *mut c_void, *mut c_void) -> HRESULT;

#[repr(C)]
struct UnknownVTable {
    query_interface: QueryInterfaceFn,
    add_ref: AddRefFn,
    release: ReleaseFn,
}

#[repr(C)]
struct FactoryVTable {
    unknown: UnknownVTable,
    create_instance: CreateInstanceFn,
    lock_server: LockServerFn,
}

#[repr(C)]
struct ShimVTable {
    unknown: UnknownVTable,
    query_status: QueryStatusFn,
    exec: ExecFn,
}

/// The object Explorer keeps: creating it is the trigger, so it starts the watcher.
struct ShimObject {
    vtable: &'static ShimVTable,
    refs: AtomicU32,
}

struct Factory {
    vtable: &'static FactoryVTable,
    refs: AtomicU32,
}

static SHIM_VTABLE: ShimVTable = ShimVTable {
    unknown: UnknownVTable { query_interface: shim_qi, add_ref: shim_add_ref, release: shim_release },
    query_status: shim_query_status,
    exec: shim_exec,
};
static FACTORY_VTABLE: FactoryVTable = FactoryVTable {
    unknown: UnknownVTable { query_interface: factory_qi, add_ref: factory_add_ref, release: factory_release },
    create_instance: factory_create_instance,
    lock_server: factory_lock_server,
};

unsafe extern "system" fn shim_qi(this: *mut c_void, iid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER_HR;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if iid.is_null() {
        return E_INVALIDARG_HR;
    }
    if unsafe { *iid } == IID_IUNKNOWN || unsafe { *iid } == IID_IOLE_COMMAND_TARGET {
        shim_add_ref(this);
        unsafe { *ppv = this };
        S_OK_HR
    } else {
        E_NOINTERFACE_HR
    }
}

/// Nothing is asked of the service object's commands: E_NOTIMPL.
unsafe extern "system" fn shim_query_status(_this: *mut c_void, _group: *const GUID, _count: u32, _cmds: *mut c_void, _text: *mut c_void) -> HRESULT {
    HRESULT(-2147467263)
}

/// `Exec(OLECMDID_NEW)` starts the service object (the host thread already runs): S_OK.
unsafe extern "system" fn shim_exec(_this: *mut c_void, _group: *const GUID, _id: u32, _opt: u32, _in: *mut c_void, _out: *mut c_void) -> HRESULT {
    S_OK_HR
}

unsafe extern "system" fn shim_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ShimObject) };
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn shim_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ShimObject) };
    let left = obj.refs.fetch_sub(1, Ordering::Relaxed) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this as *mut ShimObject) });
    }
    left
}

unsafe extern "system" fn factory_qi(this: *mut c_void, iid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER_HR;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if iid.is_null() {
        return E_INVALIDARG_HR;
    }
    if unsafe { *iid } == IID_IUNKNOWN || unsafe { *iid } == IID_ICLASSFACTORY {
        factory_add_ref(this);
        unsafe { *ppv = this };
        S_OK_HR
    } else {
        E_NOINTERFACE_HR
    }
}

unsafe extern "system" fn factory_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const Factory) };
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn factory_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const Factory) };
    let left = obj.refs.fetch_sub(1, Ordering::Relaxed) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this as *mut Factory) });
    }
    left
}

unsafe extern "system" fn factory_create_instance(_this: *mut c_void, _outer: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER_HR;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if riid.is_null() {
        return E_INVALIDARG_HR;
    }
    shimlog("CreateInstance called");
    if unsafe { *riid } != IID_IUNKNOWN && unsafe { *riid } != IID_IOLE_COMMAND_TARGET {
        shimlog("CreateInstance: IID not IUnknown");
        return E_NOINTERFACE_HR;
    }
    start_host();
    shimlog("CreateInstance: object ok");
    let obj = unsafe { Box::into_raw(Box::new(ShimObject { vtable: &SHIM_VTABLE, refs: AtomicU32::new(1) })) };
    unsafe { *ppv = obj as *mut c_void };
    S_OK_HR
}

unsafe extern "system" fn factory_lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    S_OK_HR
}

/* ---------------- registration (HKCU, per user) ---------------- */

fn set_at(key: &str, name: &str, data: &str) -> bool {
    let w: Vec<u16> = data.encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(w.as_ptr().cast()), (w.len() * 2) as u32).is_ok() }
}

/// This DLL's own path, for InprocServer32.
fn own_path() -> Option<String> {
    let h = MODULE.load(Ordering::Relaxed);
    if h == 0 {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetModuleFileNameW(h as *mut c_void, buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

fn clsid_braced() -> String {
    // The registry form, braces included, as written by autostart.rs and the installer.
    "{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}".to_string()
}

fn register() -> bool {
    let Some(dll) = own_path() else { return false };
    let key = format!("{SSO}\\{}", clsid_braced());
    let clsid = format!("Software\\Classes\\CLSID\\{}\\InprocServer32", clsid_braced());
    let ok = set_at(&key, "", "Z LAG Dock")
        && set_at(&key, "AutoStart", "")
        && set_at(DELAY, "ZLagDock", &clsid_braced())
        && set_at(DELAY, &clsid_braced(), "")
        && set_at(&clsid, "", &dll)
        && set_at(&clsid, "ThreadingModel", "Apartment");
    shimlog(if ok { "register ok" } else { "register FAILED" });
    ok
}

fn unregister() {
    let key = format!("{SSO}\\{}", clsid_braced());
    unsafe {
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&key));
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\Classes\\CLSID\\{}", clsid_braced())));
        _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(DELAY), &HSTRING::from("ZLagDock"));
        _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(DELAY), &HSTRING::from(clsid_braced()));
    }
}

/* ---------------- the hosted dock ---------------- */

/// Start the dock library on its own thread inside this process (once: Explorer creating the
/// object again, or after a restart of the shell service, must not double it). The thread runs
/// `hosted_entry` for good: dock up, and on quit/crash dormant until `--autostart` re-asks.
fn start_host() {
    // Spawned once, but the wait for "Start with Windows" is the thread's: Explorer can create
    // this object before the Run value lands (or read it disabled at that instant), and a
    // one-shot check then meant no host for the whole session — the exe docked alone instead.
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let module = MODULE.load(Ordering::Relaxed);
    std::thread::Builder::new()
        .name("zlagdock-host".into())
        .stack_size(8 << 20)
        .spawn(move || {
            while !autostart_on() {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            shimlog("autostart on: hosting");
            zlagdock_dock::hosted_entry(module);
            shimlog("hosted_entry returned");
        })
        .ok();
}

/// The switch, as the dock's autostart reads it: the Run value is there and Windows' Startup
/// apps hasn't turned it off.
fn autostart_on() -> bool {
    let (key, name) = (HSTRING::from(RUN), HSTRING::from(DOCK_NAME));
    let mut bytes = 0u32;
    let has_run = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, None, Some(&mut bytes)).is_ok() };
    if !has_run {
        return false;
    }
    let (key, name) = (HSTRING::from(APPROVED), HSTRING::from(DOCK_NAME));
    let mut buf = [0u8; 16];
    let mut got = buf.len() as u32;
    let off = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr().cast()), Some(&mut got)).is_ok() }
        && got > 0
        && buf[0] & 1 == 1;
    !off
}

