//! The sound widget: output volume, microphone mute, output device and per-app volumes (WASAPI).
//! Volume and mutes are pushed ("sound") by one COM thread on Windows' notifications; devices and
//! per-app sessions are only read on request, while the popover is up.
//!
//! "The microphone" is the one in use: the microphones apps are capturing from right now (a call,
//! a recording: what Windows' "X is using your microphone" tells), else the default one. A call
//! app usually takes the *communications* default (a headset), not the default the sound settings
//! show first, so following only that one missed a call's microphone. The same thread follows the
//! capture sessions (their start and stop, new ones), so `Sound::mic_apps` is pushed too.
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_FileDescription;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement};

#[derive(Serialize, Clone, PartialEq)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    /// The microphone in use (see the module's notes) is muted; with several in use, all of them.
    /// None = no microphone.
    pub mic_muted: Option<bool>,
    /// The apps capturing from a microphone right now, by their names for people ("Contoso Meet"):
    /// in a call (or recording). Never Z LAG Dock itself.
    pub mic_apps: Vec<String>,
    /// Only filled when asked for the details (the popover is open).
    pub devices: Vec<Device>,
    pub apps: Vec<App>,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct App {
    /// Exe name without ".exe" (what `sound_set` matches); "" = Windows' system sounds.
    pub name: String,
    /// What the mixer shows: the exe's description ("Contoso Player"), else its name capitalized.
    /// "" for the system sounds: each UI names them in its own language.
    pub label: String,
    /// Exe path, for its icon.
    pub path: String,
    pub volume: f32,
    pub muted: bool,
}

unsafe fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

unsafe fn endpoint(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)?.Activate(CLSCTX_ALL, None) }
}

/// The microphone in use: the ones apps capture from now, with those apps' names; else the default.
struct MicNow {
    vols: Vec<IAudioEndpointVolume>,
    apps: Vec<String>,
}

/// The exe paths of the other processes capturing from microphone `d` right now (an active
/// session; not the system sounds, not Z LAG Dock).
unsafe fn capturing(d: &IMMDevice) -> Vec<String> {
    unsafe {
        // Hosted inside Explorer, the dock's own sessions are Explorer's: exempting our pid
        // would exempt the shell's, so nobody is exempted (the dock captures no microphone).
        let me = if crate::shell::apps::hosted() { u32::MAX } else { std::process::id() };
        let Ok(manager) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return Vec::new() };
        let Ok(list) = manager.GetSessionEnumerator() else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(c) = list.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
            if c.GetState().ok() != Some(AudioSessionStateActive) || c.IsSystemSoundsSession() == S_OK {
                continue;
            }
            if let Some(path) = c.GetProcessId().ok().filter(|&p| p != 0 && p != me).and_then(exe)
                && !out.contains(&path)
            {
                out.push(path);
            }
        }
        out
    }
}

unsafe fn mic_now(en: &IMMDeviceEnumerator) -> MicNow {
    unsafe {
        let (mut vols, mut apps) = (Vec::new(), Vec::new());
        if let Ok(list) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) {
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(d) = list.Item(i) else { continue };
                let users = capturing(&d);
                if users.is_empty() {
                    continue;
                }
                if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    vols.push(v);
                }
                for p in users {
                    let l = label(&p);
                    if !apps.contains(&l) {
                        apps.push(l);
                    }
                }
            }
        }
        if vols.is_empty()
            && let Ok(v) = en.GetDefaultAudioEndpoint(eCapture, eConsole).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
        {
            vols.push(v);
        }
        MicNow { vols, apps }
    }
}

fn exe(pid: u32) -> Option<String> {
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

fn stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

static LABELS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// An exe's name for people: its file description ("msedgewebview2" is "Microsoft Edge WebView2"),
/// else its file name capitalized. Cached: the popover asks on every hover. Needs COM (the callers
/// have it from `enumerator`).
fn label(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    if let Some(l) = LABELS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(path) {
        return l.clone();
    }
    let l = description(path).unwrap_or_else(|| {
        let s = stem(path);
        let mut c = s.chars();
        c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    });
    LABELS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(path.to_owned(), l.clone());
    l
}

/// An exe's name for people, as the microphone's users get it (`Sound::mic_apps`): the privacy
/// widget names the camera's desktop apps the same way. Cached; needs COM.
pub fn exe_label(path: &str) -> String {
    label(path)
}

/// The exe's System.FileDescription (its version info's FileDescription).
fn description(path: &str) -> Option<String> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let p = item.GetString(&PKEY_FileDescription).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }
}

/// Every live audio session of the default output, with the exe it belongs to ("" = system).
unsafe fn sessions() -> Result<Vec<(String, ISimpleAudioVolume)>> {
    unsafe {
        let manager: IAudioSessionManager2 =
            enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        let mut out = Vec::new();
        for i in 0..list.GetCount()? {
            let control: IAudioSessionControl2 = list.GetSession(i)?.cast()?;
            if control.GetState()? == AudioSessionStateExpired {
                continue;
            }
            let path = if control.IsSystemSoundsSession() == S_OK {
                String::new()
            } else {
                let Some(path) = control.GetProcessId().ok().and_then(exe) else { continue };
                path
            };
            out.push((path, control.cast()?));
        }
        Ok(out)
    }
}

unsafe fn devices() -> Result<Vec<Device>> {
    unsafe {
        let en = enumerator()?;
        let default = en.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?.to_string()?;
        let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        (0..list.GetCount()?)
            .map(|i| {
                let d = list.Item(i)?;
                let id = d.GetId()?.to_string()?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                Ok(Device { active: id == default, id, name })
            })
            .collect()
    }
}

/// Volume and mutes only (and who uses the microphone).
unsafe fn levels(out: &IAudioEndpointVolume, mic: &MicNow) -> Option<Sound> {
    unsafe {
        let mutes: Vec<bool> = mic.vols.iter().filter_map(|m| m.GetMute().ok()).map(|m| m.as_bool()).collect();
        Some(Sound {
            volume: out.GetMasterVolumeLevelScalar().ok()?,
            muted: out.GetMute().ok()?.as_bool(),
            mic_muted: (!mutes.is_empty()).then(|| mutes.iter().all(|&m| m)),
            mic_apps: mic.apps.clone(),
            devices: Vec::new(),
            apps: Vec::new(),
        })
    }
}

fn state(details: bool) -> Option<Sound> {
    unsafe {
        let out = endpoint(eRender).ok()?;
        let mut s = levels(&out, &mic_now(&enumerator().ok()?))?;
        if details {
            let mut apps: Vec<App> = Vec::new();
            // An app may own several sessions: one row each.
            for (path, v) in sessions().unwrap_or_default() {
                let name = stem(&path);
                if apps.iter().all(|a| a.name != name) {
                    let volume = v.GetMasterVolume().unwrap_or(1.);
                    apps.push(App { label: label(&path), name, path, volume, muted: v.GetMute().is_ok_and(|m| m.as_bool()) });
                }
            }
            // By what they show; the system sounds ("") first.
            apps.sort_by_key(|a| a.label.to_lowercase());
            s.apps = apps;
            s.devices = devices().unwrap_or_default();
        }
        Some(s)
    }
}

/// Windows' callbacks only wake the sound thread (they must not block or re-register):
/// false = a volume or mute changed, true = the devices did (re-hook the defaults).
#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume(Sender<bool>);
impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        _ = self.0.send(false);
        Ok(())
    }
}

/// A microphone got a new capture session (an app opened it): re-hook, so its start and stop
/// are followed too.
#[implement(IAudioSessionNotification)]
struct OnSessionNew(Sender<bool>);
impl IAudioSessionNotification_Impl for OnSessionNew_Impl {
    fn OnSessionCreated(&self, _: Ref<'_, IAudioSessionControl>) -> Result<()> {
        _ = self.0.send(true);
        Ok(())
    }
}

/// A capture session started, stopped or went away: who uses the microphone changed.
#[implement(IAudioSessionEvents)]
struct OnSession(Sender<bool>);
impl IAudioSessionEvents_Impl for OnSession_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        _ = self.0.send(false);
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        _ = self.0.send(false);
        Ok(())
    }
}

/// Also levels.rs's: its capture re-checks the default output when this fires.
#[implement(IMMNotificationClient)]
pub(crate) struct OnDevice(pub(crate) Sender<bool>);
impl IMMNotificationClient_Impl for OnDevice_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        _ = self.0.send(true);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        _ = self.0.send(true);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        _ = self.0.send(true);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        _ = self.0.send(true);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// The long-lived COM thread: emits `Event::Sound` (volume, mutes; no devices/apps) on every change.
/// Runs for good once started; a failure lets the next sound_state retry.
pub fn watch() {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(move || unsafe {
        let run = || -> Result<()> {
            let en = enumerator()?;
            let (tx, rx) = channel();
            let devices: IMMNotificationClient = OnDevice(tx.clone()).into();
            en.RegisterEndpointNotificationCallback(&devices)?;
            let volume: IAudioEndpointVolumeCallback = OnVolume(tx.clone()).into();
            let created: IAudioSessionNotification = OnSessionNew(tx.clone()).into();
            let session: IAudioSessionEvents = OnSession(tx).into();
            let mut last = None;
            loop {
                let out: Option<IAudioEndpointVolume> = en.GetDefaultAudioEndpoint(eRender, eConsole).and_then(|d| d.Activate(CLSCTX_ALL, None)).ok();
                // Every microphone, not only the default: any may be the one a call uses. Its mute,
                // its sessions starting and stopping, and new sessions.
                let mut vols: Vec<IAudioEndpointVolume> = out.iter().cloned().collect();
                let (mut managers, mut controls) = (Vec::new(), Vec::new());
                if let Ok(list) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) {
                    for i in 0..list.GetCount().unwrap_or(0) {
                        let Ok(d) = list.Item(i) else { continue };
                        if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                            vols.push(v);
                        }
                        let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                        // Windows sends new sessions only once the list was asked for (documented).
                        if let Ok(list) = m.GetSessionEnumerator() {
                            for k in 0..list.GetCount().unwrap_or(0) {
                                if let Ok(c) = list.GetSession(k)
                                    && c.RegisterAudioSessionNotification(&session).is_ok()
                                {
                                    controls.push(c);
                                }
                            }
                        }
                        if m.RegisterSessionNotification(&created).is_ok() {
                            managers.push(m);
                        }
                    }
                }
                vols.retain(|v| v.RegisterControlChangeNotify(&volume).is_ok());
                loop {
                    if let Some(s) = out.as_ref().and_then(|o| levels(o, &mic_now(&en)))
                        && last.as_ref() != Some(&s)
                    {
                        crate::bus::emit(crate::bus::Event::Sound(s.clone()));
                        last = Some(s);
                    }
                    // Asleep until Windows reports something; a slider drag sends a burst: coalesced.
                    let Ok(mut rehook) = rx.recv() else { return Ok(()) };
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    while let Ok(r) = rx.try_recv() {
                        rehook |= r;
                    }
                    if rehook {
                        break;
                    }
                }
                for e in &vols {
                    _ = e.UnregisterControlChangeNotify(&volume);
                }
                for c in &controls {
                    _ = c.UnregisterAudioSessionNotification(&session);
                }
                for m in &managers {
                    _ = m.UnregisterSessionNotification(&created);
                }
            }
        };
        if run().is_err() {
            ON.store(false, Relaxed);
        }
    });
}

/// `details`: also the output devices and per-app volumes. Starts the `Event::Sound` pushes.
pub fn sound_state(details: bool) -> Option<Sound> {
    watch();
    state(details)
}

/// The volume mixer's row of the first of `exes` (exe paths) that has an audio session on the
/// default output, as (its name for `sound_set`, volume, muted); None: none plays there (or has
/// yet). A browser's sound comes from a child process of the same exe: the name finds it.
/// Blocks (COM): not on a UI thread.
pub fn app_level(exes: &[String]) -> Option<(String, f32, bool)> {
    let names: Vec<String> = exes.iter().map(|p| stem(p).to_lowercase()).filter(|n| !n.is_empty()).collect();
    unsafe {
        let list = sessions().ok()?;
        names.iter().find_map(|n| {
            let (path, v) = list.iter().find(|(p, _)| !p.is_empty() && stem(p).to_lowercase() == *n)?;
            Some((stem(path), v.GetMasterVolume().unwrap_or(1.), v.GetMute().is_ok_and(|m| m.as_bool())))
        })
    }
}

/// Step by `delta` the volume mixer row of the app that plays media session `source` (an AUMID,
/// see `now_playing::source_matches`), unmuting it, like the mixer's slider. Blocks (COM): not on a
/// UI thread.
pub fn source_step(source: &str, delta: f32) {
    unsafe {
        for (p, s) in sessions().unwrap_or_default() {
            if !p.is_empty() && super::now_playing::source_matches(source, "", &p) {
                let v = s.GetMasterVolume().unwrap_or(1.);
                _ = s.SetMasterVolume((v + delta).clamp(0., 1.), std::ptr::null());
                _ = s.SetMute(false, std::ptr::null());
            }
        }
    }
}

/// The default device `sound_set` changes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Output,
    Mic,
}

/// Change the volume and/or mute of `target`, or (with `app`) of every session of an app.
pub fn sound_set(target: Target, app: Option<String>, volume: Option<f32>, muted: Option<bool>) {
    let volume = volume.map(|v| v.clamp(0., 1.));
    unsafe {
        if let Some(app) = app {
            for (_, s) in sessions().unwrap_or_default().into_iter().filter(|(p, _)| stem(p) == app) {
                if let Some(v) = volume {
                    _ = s.SetMasterVolume(v, std::ptr::null());
                }
                if let Some(m) = muted {
                    _ = s.SetMute(m, std::ptr::null());
                }
            }
        } else {
            // The microphone: every one in use (a call's), else the default.
            let es = match target {
                Target::Mic => enumerator().map(|en| mic_now(&en).vols).unwrap_or_default(),
                Target::Output => endpoint(eRender).into_iter().collect(),
            };
            for e in es {
                if let Some(v) = volume {
                    _ = e.SetMasterVolumeLevelScalar(v, std::ptr::null());
                }
                if let Some(m) = muted {
                    _ = e.SetMute(m, std::ptr::null());
                }
            }
        }
    }
}

/// Make a device the default output. Windows has no public API for this; IPolicyConfig is the
/// undocumented interface its own sound panel (and every audio switcher) uses.
pub fn sound_output(id: String) -> std::result::Result<(), String> {
    const CLSID: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    // IUnknown's 3 methods, then 10 we don't use, then SetDefaultEndpoint.
    const SET_DEFAULT_ENDPOINT: usize = 13;
    type SetDefault = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
    unsafe {
        let run = || -> Result<()> {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let unknown: IUnknown = CoCreateInstance(&CLSID, None, CLSCTX_ALL)?;
            let mut ptr = std::ptr::null_mut();
            unknown.query(&IID, &mut ptr).ok()?;
            let policy = IUnknown::from_raw(ptr); // releases it when dropped
            let vtable = *(ptr as *const *const usize);
            let set: SetDefault = std::mem::transmute(*vtable.add(SET_DEFAULT_ENDPOINT));
            let id = HSTRING::from(id);
            for role in [eConsole, eMultimedia, eCommunications] {
                set(policy.as_raw(), PCWSTR(id.as_ptr()), role).ok()?;
            }
            Ok(())
        };
        run().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Read-only against the real audio stack: `cargo test sound -- --nocapture`.
    #[test]
    fn reads_the_default_output() {
        let Some(s) = state(true) else { return }; // no sound card
        assert!((0. ..=1.).contains(&s.volume));
        assert_eq!(s.devices.iter().filter(|d| d.active).count(), 1);
        assert!(s.devices.iter().all(|d| !d.name.is_empty()));
        assert!(s.apps.iter().all(|a| a.name.is_empty() == a.label.is_empty()));
        println!("{} devices, apps: {:?}", s.devices.len(), s.apps.iter().map(|a| &a.label).collect::<Vec<_>>());
    }
}
