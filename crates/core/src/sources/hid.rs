//! One HID collection opened to ask it something (its battery: sources::receiver and
//! sources::brands): output and input reports with a timeout, feature reports, and its descriptor.
//! Every device has its own handle and report queue, so nothing here takes a report from another
//! program (G HUB, Synapse, a game). Everything blocks, at most the milliseconds it's given.
use std::time::{Duration, Instant};
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

/// One top-level HID collection of a device.
#[derive(Default)]
pub(super) struct Coll {
    /// Its interface path, NUL-terminated.
    pub path: Vec<u16>,
    /// Its instance id ("HID\VID_046D&PID_0AB5&MI_03&COL02\…"): the device's order.
    pub inst: String,
    pub page: u16,
    pub usage: u16,
    /// Its reports' lengths, the report id's byte included (0: it has none).
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
}

impl Coll {
    pub fn is(&self, page: u16, usage: u16) -> bool {
        (self.page, self.usage) == (page, usage)
    }

    /// The USB interface it's on ("&MI_03"); 0 on a device with only one.
    pub fn iface(&self) -> u8 {
        let u = self.inst.to_ascii_uppercase();
        u.find("&MI_").and_then(|i| u.get(i + 4..i + 6)).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0)
    }
}

/// An open handle, closed on drop.
pub(super) struct H(pub HANDLE);
impl Drop for H {
    fn drop(&mut self) {
        unsafe { _ = CloseHandle(self.0) };
    }
}

fn open(path: &[u16], access: u32, flags: FILE_FLAGS_AND_ATTRIBUTES) -> Option<H> {
    unsafe { CreateFileW(PCWSTR(path.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, flags, None) }.ok().map(H)
}

/// A collection opened with no access asked: enough for the descriptor and get / set report, also
/// on a mouse or keyboard Windows holds.
pub(super) fn open_quiet(path: &[u16]) -> Option<H> {
    open(path, 0, FILE_FLAGS_AND_ATTRIBUTES(0))
}

/// A collection's preparsed data, freed on drop.
pub(super) struct Pp(pub PHIDP_PREPARSED_DATA);
impl Drop for Pp {
    fn drop(&mut self) {
        unsafe { _ = HidD_FreePreparsedData(self.0) };
    }
}

pub(super) fn preparsed(h: &H) -> Option<(Pp, HIDP_CAPS)> {
    let mut pp = PHIDP_PREPARSED_DATA::default();
    if !unsafe { HidD_GetPreparsedData(h.0, &mut pp) } {
        return None;
    }
    let pp = Pp(pp);
    let mut c = HIDP_CAPS::default();
    unsafe { HidP_GetCaps(pp.0, &mut c) }.is_ok().then_some((pp, c))
}

/// Reports are handed over at least this long (zeros past their end), so a reader can look at any
/// byte its protocol documents on a device whose reports are shorter.
const ROOM: usize = 64;

/// A collection opened for queries.
pub(super) struct Io {
    /// For output and input reports, and the event of the I/O in flight; None on a collection
    /// Windows keeps for itself (a mouse, a keyboard) or a program holds alone.
    rw: Option<(H, H)>,
    /// For feature reports and get input report.
    quiet: H,
    in_len: usize,
    out_len: usize,
    feat_len: usize,
}

impl Io {
    pub fn open(c: &Coll) -> Option<Io> {
        let quiet = open_quiet(&c.path)?;
        // Read only where it takes no output reports (a game controller's stream).
        let access = if c.out_len > 0 { GENERIC_READ.0 | GENERIC_WRITE.0 } else { GENERIC_READ.0 };
        let rw = open(&c.path, access, FILE_FLAG_OVERLAPPED).and_then(|h| Some((h, H(unsafe { CreateEventW(None, true, false, None) }.ok()?))));
        Some(Io { rw, quiet, in_len: c.in_len.into(), out_len: c.out_len.into(), feat_len: c.feat_len.into() })
    }

    pub fn out_len(&self) -> usize {
        self.out_len
    }

    /// Waits for the overlapped I/O just started (`started`: what starting it returned); cancels it
    /// (and waits for that) on timeout. Err: whether it was refused, not just late.
    fn wait(h: &H, ov: &mut OVERLAPPED, started: windows::core::Result<()>, ms: u32) -> Result<usize, bool> {
        let (mut n, mut late) = (0, false);
        if let Err(e) = started {
            if e.code() != ERROR_IO_PENDING.to_hresult() {
                return Err(true);
            }
            late = unsafe { WaitForSingleObject(ov.hEvent, ms) } != WAIT_OBJECT_0;
            if late {
                // A report that came just before the cancel isn't lost: it's what is read below.
                unsafe { _ = CancelIoEx(h.0, Some(ov)) };
            }
        }
        unsafe { GetOverlappedResult(h.0, ov, &mut n, true) }.map(|_| n as usize).map_err(|_| !late)
    }

    /// An output report, zero-padded to the collection's length; `b[0]` is its report id (0 on a
    /// collection without them). None: not sent.
    pub fn write(&self, b: &[u8]) -> Option<()> {
        let (h, ev) = self.rw.as_ref()?;
        if self.out_len == 0 || b[self.out_len.min(b.len())..].iter().any(|&x| x != 0) {
            return None;
        }
        let mut buf = vec![0u8; self.out_len];
        let n = b.len().min(self.out_len);
        buf[..n].copy_from_slice(&b[..n]);
        unsafe { _ = ResetEvent(ev.0) };
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let started = unsafe { WriteFile(h.0, Some(&buf), None, Some(&mut ov)) };
        match Self::wait(h, &mut ov, started, 300) {
            Ok(_) => Some(()),
            // Some receivers only take it as a set report.
            Err(true) => unsafe { HidD_SetOutputReport(self.quiet.0, buf.as_ptr().cast(), buf.len() as u32) }.then_some(()),
            Err(false) => None,
        }
    }

    /// The next input report, None without one in `ms`. On a collection without report ids their
    /// zero byte is dropped, so its first byte is the protocol's own.
    pub fn read(&self, ms: u32) -> Option<Vec<u8>> {
        let (h, ev) = self.rw.as_ref()?;
        if self.in_len == 0 {
            return None;
        }
        let mut buf = vec![0u8; self.in_len];
        unsafe { _ = ResetEvent(ev.0) };
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let started = unsafe { ReadFile(h.0, Some(&mut buf), None, Some(&mut ov)) };
        let n = Self::wait(h, &mut ov, started, ms).ok()?;
        if n == 0 {
            return None;
        }
        buf.truncate(n);
        if buf[0] == 0 {
            buf.remove(0);
        }
        buf.resize(buf.len().max(ROOM), 0);
        Some(buf)
    }

    /// Input reports until `f` takes one, for `ms`; nothing is sent.
    pub fn hear<T>(&self, ms: u32, mut f: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        let end = Instant::now() + Duration::from_millis(ms.into());
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            if left == 0 {
                return None;
            }
            if let Some(t) = f(&self.read(left)?) {
                return Some(t);
            }
        }
    }

    /// Sends `q`, then the input reports until `f` takes one, for `ms`.
    pub fn ask<T>(&self, q: &[u8], ms: u32, f: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        self.write(q)?;
        self.hear(ms, f)
    }

    /// Set feature report, zero-padded; `b[0]` is its report id.
    pub fn set(&self, b: &[u8]) -> Option<()> {
        if self.feat_len == 0 || b.len() > self.feat_len {
            return None;
        }
        let mut buf = vec![0u8; self.feat_len];
        buf[..b.len()].copy_from_slice(b);
        unsafe { HidD_SetFeature(self.quiet.0, buf.as_ptr().cast(), buf.len() as u32) }.then_some(())
    }

    /// Get feature report `id` (its first byte).
    pub fn get(&self, id: u8) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.feat_len];
        *buf.first_mut()? = id;
        let ok = unsafe { HidD_GetFeature(self.quiet.0, buf.as_mut_ptr().cast(), buf.len() as u32) };
        buf.resize(buf.len().max(ROOM), 0);
        ok.then_some(buf)
    }

    /// Get input report `id` (its first byte): the last one the device keeps.
    pub fn input(&self, id: u8) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.in_len];
        *buf.first_mut()? = id;
        let ok = unsafe { HidD_GetInputReport(self.quiet.0, buf.as_mut_ptr().cast(), buf.len() as u32) };
        buf.resize(buf.len().max(ROOM), 0);
        ok.then_some(buf)
    }
}
