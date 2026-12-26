//! Drags onto one of Z LAG Dock's windows (the dock, the window previews): an OLE drop target that
//! reports where the pointer is while a drag is over the window, when it leaves, and what was
//! dropped. Any drag counts (files, text or an image from a browser): held over an app, Windows'
//! taskbar brings its window up whatever is dragged. Only files can be dropped, and only on a
//! window that takes them (`pin`). The frontend decides what that means (the dock pins them).
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{FORMATETC, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP, IShellItemArray, SHCreateShellItemArrayFromDataObject, SIGDN_DESKTOPABSOLUTEPARSING};
use windows::core::{Ref, Result, implement};

/// What happened to a drag over the window. Points are screen px.
pub enum Drag {
    /// A drag is over the window at this point (first time, then each move).
    Over(i32, i32),
    /// It left without dropping (or dropped what isn't files).
    Leave,
    /// Dropped at this point: the files' paths.
    Drop(i32, i32, Vec<String>),
}

#[implement(IDropTarget)]
struct Target {
    on: Box<dyn Fn(Drag)>,
    /// The window takes dropped files.
    pin: bool,
    /// A drag is over the window.
    over: Cell<bool>,
    /// What's being dragged has files (a drag of text or an image can't be dropped here).
    files: Cell<bool>,
}

/// A CF_HDROP (file list) in HGLOBAL form.
fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: 15, ptd: std::ptr::null_mut(), dwAspect: 1, lindex: -1, tymed: 1 }
}

/// Files, or shell items that aren't files (the Recycle Bin, This PC: `::{GUID}`).
fn has_files(data: &IDataObject) -> bool {
    unsafe { data.QueryGetData(&hdrop_format()).is_ok() || SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data).is_ok() }
}

/// The parsing names of dragged shell items with no file behind them (`::{GUID}`).
fn virtual_items(data: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data) else { return out };
        for i in 0..items.GetCount().unwrap_or(0) {
            if let Ok(name) = items.GetItemAt(i).and_then(|it| it.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)) {
                out.push(name.to_string().unwrap_or_default());
                windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as _));
            }
        }
    }
    out.retain(|n| n.starts_with("::{"));
    out
}

/// The paths of the dragged files and folders (else the shell items without a file).
fn paths(data: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&hdrop_format()) else { return virtual_items(data) };
        let drop = HDROP(medium.u.hGlobal.0);
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let mut buf = [0u16; 1024];
            let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            if n > 0 {
                out.push(String::from_utf16_lossy(&buf[..n.min(buf.len())]));
            }
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

impl Target {
    /// The drag's cursor: a link (the arrow) for files where they can be dropped, else "not here".
    fn show(&self, effect: *mut DROPEFFECT) {
        if !effect.is_null() {
            unsafe { *effect = if self.pin && self.files.get() { DROPEFFECT_LINK } else { DROPEFFECT_NONE } };
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.files.set(data.as_ref().is_some_and(has_files));
        self.over.set(true);
        self.show(effect);
        (self.on)(Drag::Over(pt.x, pt.y));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.show(effect);
        if self.over.get() {
            (self.on)(Drag::Over(pt.x, pt.y));
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.files.set(false);
        if self.over.replace(false) {
            (self.on)(Drag::Leave);
        }
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.show(effect);
        let files = if self.pin && self.files.replace(false) { data.as_ref().map(paths).unwrap_or_default() } else { Vec::new() };
        if self.over.replace(false) {
            (self.on)(if files.is_empty() { Drag::Leave } else { Drag::Drop(pt.x, pt.y, files) });
        }
        Ok(())
    }
}

/// Make `hwnd` hear drags (and take dropped files, with `pin`); `on` runs on its thread, which
/// needs OLE (`OleInitialize`) and a message loop. False if the window refused.
pub fn accept(hwnd: HWND, pin: bool, on: impl Fn(Drag) + 'static) -> bool {
    let target: IDropTarget = Target { on: Box::new(on), pin, over: Cell::new(false), files: Cell::new(false) }.into();
    unsafe { RegisterDragDrop(hwnd, &target).is_ok() }
}

/// Stop taking them (before the window is destroyed).
pub fn refuse(hwnd: HWND) {
    unsafe { _ = RevokeDragDrop(hwnd) };
}
