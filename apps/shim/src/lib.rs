//! ZLagDockShim.dll — the proxy DLL Explorer loads when the shell starts.
//!
//! Registered per user under `HKCU\...\Explorer\ShellServiceObjects\{CLSID}` (delay-loaded),
//! Explorer creates this COM object as the shell comes up. Creating it starts `ZLagDock.exe
//! --autostart` beside this DLL (if it isn't running already) and watches that process: a
//! crash brings it back (a clean exit — the user chose Exit — stays down). So `explorer.exe`
//! starting is the dock starting, with no logon task in between and no second bar shown.
//!
//! The CLSID here, in `crates/core/src/shell/autostart.rs`, `installer/installer.nsi` and
//! `install.ps1` must agree. This crate is panic-free by construction (the release profile
//! is panic = abort, and an abort inside Explorer would take the shell with it).

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;
use std::time::Duration;

use windows::core::{implement, Interface, Ref, GUID, HRESULT, HSTRING, IUnknown};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HMODULE, BOOL};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Threading::{
    CreateProcessW, CreateToolhelp32Snapshot, GetExitCodeProcess, Process32FirstW, Process32NextW, PROCESS_INFORMATION, PROCESSENTRY32W,
    STARTUPINFOW, TH32CS_SNAPPROCESS, WAIT_OBJECT_0, WaitForSingleObject,
};

/// The ShellServiceObject CLSID (see the module doc).
const CLSID: GUID = GUID::from_u128(0x7c3a9e52_4d6b_4f1a_9e8d_2b5c6a7d8e9f);
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_ICLASSFACTORY: GUID = GUID::from_u128(0x00000001_0000_0000_c000_000000000046);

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
const DOCK_EXE: &str = "ZLagDock.exe";

static MODULE: AtomicUsize = AtomicUsize::new(0);

#[no_mangle]
pub unsafe extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *const c_void) -> BOOL {
    if reason == 1 {
        // DLL_PROCESS_ATTACH
        MODULE.store(hinst.0 as usize, Ordering::Relaxed);
        unsafe { _ = windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls(HMODULE(hinst.0)) };
    }
    BOOL(1)
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER_HR;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if clsid.is_null() || iid.is_null() {
        return E_INVALIDARG_HR;
    }
    if unsafe { *clsid } != CLSID {
        return CLASS_NOT_AVAILABLE_HR;
    }
    let factory: IClassFactory = Factory.into();
    if unsafe { *iid } == IID_IUNKNOWN || unsafe { *iid } == IID_ICLASSFACTORY {
        unsafe { *ppv = factory.into_raw() };
        S_OK_HR
    } else {
        E_NOINTERFACE_HR
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    // Never unload: the watcher thread (respawn on crash) lives in this module.
    S_FALSE_HR
}

#[no_mangle]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    match register() {
        true => S_OK_HR,
        false => HRESULT(-2147467259),
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    unregister();
    S_OK_HR
}

/// The object Explorer keeps: creating it is the trigger, so it starts the watcher.
#[implement(IUnknown)]
struct ShimObject;

impl IUnknown_Impl for ShimObject_Impl {}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, _outer: Ref<'_, IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER_HR;
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if riid.is_null() {
            return E_INVALIDARG_HR;
        }
        start_watcher();
        let obj: IUnknown = ShimObject.into();
        if unsafe { *riid } == IID_IUNKNOWN {
            unsafe { *ppv = obj.into_raw() };
            S_OK_HR
        } else {
            E_NOINTERFACE_HR
        }
    }

    fn LockServer(&self, _lock: BOOL) -> HRESULT {
        S_OK_HR
    }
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
    let n = unsafe { GetModuleFileNameW(Some(HMODULE(h as *mut c_void)), &mut buf) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

fn clsid_braced() -> String {
    // GUID's Display already includes the braces a registry CLSID key wants.
    format!("{CLSID}")
}

fn register() -> bool {
    let Some(dll) = own_path() else { return false };
    let key = format!("{SSO}\\{}", clsid_braced());
    let server = format!("{key}\\InprocServer32");
    set_at(&server, "", &dll) && set_at(&server, "ThreadingModel", "Apartment") && set_at(DELAY, "ZLagDock", &clsid_braced())
}

fn unregister() {
    let key = format!("{SSO}\\{}", clsid_braced());
    unsafe {
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&key));
        _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(DELAY), &HSTRING::from("ZLagDock"));
    }
}

/* ---------------- the watcher ---------------- */

fn start_watcher() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(watch);
    });
}

/// The switch, as the dock's autostart reads it: the Run value points at ZLagDock.exe and
/// Windows' Startup apps hasn't turned it off.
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

/// `ZLagDock.exe` next to this DLL (the installed layout, with or without spaces in the folder).
fn dock_exe() -> Option<PathBuf> {
    let dir = own_path().and_then(|p| PathBuf::from(p).parent().map(|d| d.to_path_buf()))?;
    let exe = dir.join(DOCK_EXE);
    exe.exists().then_some(exe)
}

fn dock_running() -> bool {
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return false };
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    let mut first = true;
    loop {
        let ok = if first { unsafe { Process32FirstW(snap, &mut entry) } } else { unsafe { Process32NextW(snap, &mut entry) } };
        first = false;
        if ok.is_err() {
            break;
        }
        let name = String::from_utf16_lossy(entry.szExeFile.split(|&c| c == 0).next().unwrap_or(&[]));
        if name.eq_ignore_ascii_case(DOCK_EXE) {
            found = true;
            break;
        }
    }
    unsafe { _ = CloseHandle(snap) };
    found
}

/// Start the dock beside this DLL; its process handle when started. None: couldn't.
fn spawn_dock(exe: &std::path::Path) -> Option<windows::Win32::Foundation::HANDLE> {
    let dir = exe.parent()?;
    let cmd = format!("\"{}\" --autostart", exe.display());
    let mut wide: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
    let cwd: Vec<u16> = dir.display().to_string().encode_utf16().chain([0]).collect();
    let mut si = STARTUPINFOW::default();
    si.cb = size_of::<STARTUPINFOW>() as u32;
    let mut pi = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessW(
            None,
            windows::core::PCWSTR(wide.as_mut_ptr()),
            None,
            None,
            BOOL(0),
            windows::Win32::System::Threading::CREATE_NO_WINDOW,
            None,
            windows::core::PCWSTR(cwd.as_ptr()),
            &mut si,
            &mut pi,
        )
    };
    match ok {
        Ok(()) => {
            unsafe { _ = CloseHandle(pi.hThread) };
            Some(pi.hProcess)
        }
        Err(_) => None,
    }
}

/// Wait until `handle` exits, checking the switch on the way. `None`: the switch went off.
fn wait_exit(handle: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    loop {
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
            let mut code = 0u32;
            unsafe { _ = GetExitCodeProcess(handle, &mut code) };
            return Some(code);
        }
        if !autostart_on() {
            return None;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn watch() {
    let Some(exe) = dock_exe() else { return };
    let mut respawns = 0u32;
    loop {
        if !autostart_on() {
            return;
        }
        if dock_running() {
            // Already up (the logon task or a manual start beat the shell to it). If it was
            // started by hand and its owner closes it, that is a choice: stay down until the
            // next Explorer start. Only a dock WE spawned is watched for crashes (below).
            std::thread::sleep(Duration::from_secs(3));
            if !dock_running() {
                return;
            }
            continue;
        }
        let Some(handle) = spawn_dock(&exe) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        let code = wait_exit(handle);
        unsafe { _ = CloseHandle(handle) };
        let Some(code) = code else { return }; // the switch went off
        if code == 0 {
            return; // a clean exit is the user closing the dock: Explorer restarting brings it back
        }
        respawns += 1;
        if respawns > 5 {
            return; // crashing in a loop: leave the shell in peace
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
