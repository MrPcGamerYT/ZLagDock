//! The mini engine behind the bar's glass: what's really behind it, drawn by the graphics card
//! (Windows.UI.Composition, on top of DirectComposition). A click-through window right under the bar's
//! with a sheet of glass per bubble; the bar goes on drawing the tint, the light and the rest over it.
//! Nothing here runs per frame: Windows draws it again by itself when what's behind changes. Only the
//! live copy has to be told where the windows are, when one moves (`Watch`).
//! - Blur and vividness: a backdrop brush, documented.
//! - Liquid: Windows takes no lens over that brush, so a shader (platform/lens.rs) bends a live copy of
//!   what's behind: a picture of each window there (dwmapi's undocumented one that is a visual), out of
//!   sight. Only for a glass that asks for it: the shader needs a graphics device of ours.
//!
//! What can't be made here (`CreateRectangleClip` came with Windows 11) is an `Err`: the glass is the wallpaper's then.
use super::lens::Lens;
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionBrush, CompositionEffectBrush, CompositionEffectSourceParameter, Compositor, ContainerVisual, RectangleClip, SpriteVisual, Visual};
use windows::Win32::Foundation::{COLORREF, E_BOUNDS, E_FAIL, E_INVALIDARG, HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions, RoGetActivationFactory};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, Result, h, w};
use windows_core::implement;
use windows_numerics::{Vector2, Vector3};

/// What the glass does to what's behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// The blur's standard deviation, px.
    pub blur: f32,
    pub sat: f32,
    /// How much the edge bends (0-1).
    pub liquid: f32,
    /// How strong the light on a lens' rim is (0-1). 0: none.
    pub rim: f32,
}

/// A sheet of glass: its box and corners (px of the bar's window) and how much of it shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pane {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub o: f32,
}

/// A pane's visual, over what's right behind it.
struct Sheet {
    visual: SpriteVisual,
    clip: RectangleClip,
}

enum Paint {
    Behind(CompositionBrush),
    Live(Live),
}

/// The live copy of what's behind, and the lens over it.
struct Live {
    lens: Lens,
    /// The lens' picture, as big as the window.
    drawn: SpriteVisual,
    /// The blur, if any, over the bent picture.
    soft: Option<CompositionBrush>,
    hwnd: HWND,
    /// The strip of the screen it shows.
    of: RECT,
}

impl Drop for Live {
    fn drop(&mut self) {
        Watch::forget(self.hwnd);
    }
}

pub struct Backdrop {
    hwnd: HWND,
    dock: HWND,
    look: Look,
    comp: Compositor,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    paint: Paint,
    sheets: Vec<(Pane, Sheet)>,
    at: RECT,
    /// Where the bar is in the window (what the live copy shows).
    strip: RECT,
    alpha: u8,
}

impl Backdrop {
    /// Under `dock`, whose window it stays with from then on, at `at` like it, with the bar at `strip`
    /// of it. Not shown yet.
    pub fn new(dock: HWND, at: RECT, strip: RECT, look: Look) -> Result<Self> {
        let comp = compositor(false)?;
        comp.CreateRectangleClip()?; // Windows 11's: without it there's nothing to do here
        let hwnd = unsafe {
            // (No surface of its own: that one is only said on making it.)
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("Z LAG Dock-layered"), w!("Z LAG Dock"), WS_POPUP, at.left, at.top, at.right - at.left, at.bottom - at.top, None, None, Some(crate::platform::module()), None)?;
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize);
            _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            h
        };
        let made: Result<_> = (|| {
            let root = comp.CreateContainerVisual()?;
            let target = unsafe { comp.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
            target.SetRoot(&root)?;
            Ok((root, target, paint(&comp, look, hwnd)?))
        })();
        let (root, target, mut paint) = match made {
            Ok(v) => v,
            Err(e) => {
                unsafe { _ = DestroyWindow(hwnd) };
                return Err(e);
            }
        };
        if let Paint::Live(c) = &mut paint {
            _ = root.Children().and_then(|k| k.InsertAtBottom(&c.drawn));
            c.show(at, strip);
        }
        // Owned by it, the bar takes it along whenever it comes up: always right behind.
        unsafe { SetWindowLongPtrW(dock, GWLP_HWNDPARENT, hwnd.0 as isize) };
        Ok(Backdrop { hwnd, dock, look, comp, _target: target, root, paint, sheets: Vec::new(), at, strip, alpha: 255 })
    }

    /// Another look on the same window. False: it needs a new one.
    pub fn relook(&mut self, look: Look) -> bool {
        if self.lost() {
            return false;
        }
        if look == self.look {
            return true;
        }
        if (look.liquid > 0.0) != (self.look.liquid > 0.0) {
            return false;
        }
        if (look.blur, look.sat) != (self.look.blur, self.look.sat) {
            match &mut self.paint {
                Paint::Live(c) => {
                    let Ok(new) = soft(&self.comp, look) else { return false };
                    c.soft = new;
                }
                was => {
                    let Ok(new) = paint(&self.comp, look, self.hwnd) else { return false };
                    *was = new;
                }
            }
        }
        if let Paint::Live(c) = &self.paint {
            c.lens.look(look);
        }
        self.look = look;
        self.clear();
        true
    }

    fn clear(&mut self) {
        for (_, s) in self.sheets.drain(..) {
            _ = self.root.Children().and_then(|c| c.Remove(&s.visual));
        }
    }

    /// It bends what's behind, and lights its own rim.
    pub fn is_lens(&self) -> bool {
        matches!(self.paint, Paint::Live(_))
    }

    /// The graphics card went away (a new driver, a laptop's other one): it takes a new one.
    pub fn lost(&self) -> bool {
        matches!(&self.paint, Paint::Live(c) if c.lens.lost())
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn show(&self, on: bool) {
        unsafe { _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if let Paint::Live(c) = &self.paint {
            c.lens.run(on);
            if on {
                on_glass(|| WATCH.with_borrow_mut(|w| w.stir(None))); // (what moved meanwhile)
            }
        }
    }

    /// Where the bar's window is now (screen px), where the bar is in it, how much of it shows, and its
    /// bubbles. Only what changed is told to Windows.
    pub fn follow(&mut self, pos: POINT, size: SIZE, alpha: u8, strip: RECT, panes: &[Pane]) {
        let at = RECT { left: pos.x, top: pos.y, right: pos.x + size.cx, bottom: pos.y + size.cy };
        if at != self.at {
            unsafe { _ = SetWindowPos(self.hwnd, None, at.left, at.top, size.cx, size.cy, SWP_NOZORDER | SWP_NOACTIVATE) };
            self.at = at;
        }
        if alpha != self.alpha {
            _ = self.root.SetOpacity(alpha as f32 / 255.0);
            self.alpha = alpha;
        }
        self.strip = strip;
        if let Paint::Live(c) = &mut self.paint {
            c.show(at, strip);
            c.lens.lay(panes);
            if c.soft.is_none() {
                return;
            }
        }
        if self.sheets.len() != panes.len() {
            self.clear();
            let made: Result<Vec<_>> = panes.iter().map(|_| self.sheet().map(|s| (Pane { x: f32::NAN, y: 0.0, w: 0.0, h: 0.0, r: 0.0, o: 0.0 }, s))).collect();
            let Ok(made) = made else { return };
            self.sheets = made;
        }
        for (was, p) in self.sheets.iter_mut().zip(panes).filter(|(s, p)| s.0 != **p) {
            _ = lay(p, &was.1, self.look);
            was.0 = *p;
        }
    }

    /// One pane's visual, not placed yet.
    fn sheet(&self) -> Result<Sheet> {
        let (visual, clip) = (self.comp.CreateSpriteVisual()?, self.comp.CreateRectangleClip()?);
        match &self.paint {
            Paint::Behind(b) => visual.SetBrush(b)?,
            Paint::Live(c) => visual.SetBrush(c.soft.as_ref())?,
        }
        visual.SetClip(&clip)?;
        self.root.Children()?.InsertAtTop(&visual)?;
        Ok(Sheet { visual, clip })
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.dock, GWLP_HWNDPARENT, 0); // a window goes with its owner
            _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Put `p`'s visual in its place.
fn lay(p: &Pane, s: &Sheet, look: Look) -> Result<()> {
    let seen = p.o > 0.0 && p.w > 0.0 && p.h > 0.0;
    s.visual.SetIsVisible(seen)?;
    if !seen {
        return Ok(());
    }
    let pad = (3.0 * look.blur).ceil(); // past its edges, for the blur to have something to read there
    let d = if look.liquid > 0.0 { 1.0 } else { 0.0 }; // (the light on a lens' rim stays sharp)
    s.visual.SetOpacity(p.o)?;
    s.visual.SetOffset(Vector3 { X: p.x - pad, Y: p.y - pad, Z: 0.0 })?;
    s.visual.SetSize(Vector2 { X: p.w + 2.0 * pad, Y: p.h + 2.0 * pad })?;
    clip(&s.clip, (pad + d, pad + d, pad + p.w - d, pad + p.h - d), (p.r.min(p.w.min(p.h) / 2.0) - d).max(0.0))
}

fn clip(c: &RectangleClip, (l, t, r, b): (f32, f32, f32, f32), corner: f32) -> Result<()> {
    let v = Vector2 { X: corner, Y: corner };
    c.SetLeft(l)?;
    c.SetTop(t)?;
    c.SetRight(r)?;
    c.SetBottom(b)?;
    c.SetTopLeftRadius(v)?;
    c.SetTopRightRadius(v)?;
    c.SetBottomRightRadius(v)?;
    c.SetBottomLeftRadius(v)
}

/* ---------------- what the sheets are painted with ---------------- */

fn paint(comp: &Compositor, look: Look, hwnd: HWND) -> Result<Paint> {
    if look.liquid > 0.0 {
        return Ok(Paint::Live(copy(comp, look, hwnd)?));
    }
    Ok(Paint::Behind(match soft(comp, look)? {
        Some(b) => b,
        None => comp.CreateBackdropBrush()?.cast()?,
    }))
}

/// What's drawn so far under a visual, blurred and made more vivid. None: neither.
fn soft(comp: &Compositor, look: Look) -> Result<Option<CompositionBrush>> {
    let Some(b) = effect(comp, look)? else { return Ok(None) };
    b.SetSourceParameter(h!("behind"), &comp.CreateBackdropBrush()?)?;
    b.cast().map(Some)
}

/// The blur, then the vividness, of what "behind" is. None: neither.
fn effect(comp: &Compositor, look: Look) -> Result<Option<CompositionEffectBrush>> {
    let source: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("behind"))?.cast()?;
    let number = |v: f32| PropertyValue::CreateSingle(v)?.cast::<IPropertyValue>();
    let mode = |v: u32| PropertyValue::CreateUInt32(v)?.cast::<IPropertyValue>();
    let mut top: Option<IGraphicsEffect> = None;
    if look.blur > 0.0 {
        // CLSID_D2D1GaussianBlur: deviation, optimization (speed), border (hard).
        let id = GUID::from_u128(0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5);
        top = Some(Effect { id, props: vec![number(look.blur)?, mode(0)?, mode(1)?], source: source.clone() }.into());
    }
    if look.sat != 1.0 && look.liquid == 0.0 {
        let source = top.as_ref().map_or(Ok(source), |t| t.cast())?;
        // CLSID_D2D1Saturation, which takes 0 to 2.
        let id = GUID::from_u128(0x5cb2d9cf_327d_459f_a0ce_40c0b2086bf7);
        top = Some(Effect { id, props: vec![number(look.sat.clamp(0.0, 2.0))?], source }.into());
    }
    top.map(|t| comp.CreateEffectFactory(&t)?.CreateBrush()).transpose()
}

/// A Direct2D effect described to the compositor, which builds its own.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    props: Vec<IPropertyValue>,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.props.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        self.props.get(i as usize).cloned().ok_or_else(|| E_BOUNDS.into())
    }
    fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
        if i == 0 { Ok(self.source.clone()) } else { Err(E_BOUNDS.into()) }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/* ---------------- the live copy (undocumented) ---------------- */

// dwmapi by number, as Windows 11 has it: a live picture of a window, as a visual of ours.
type Picture = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT; // 147

/// `IDCompositionDesktopDevice`, which the compositor of [`live_compositor`] is too.
const DESKTOP_DEVICE: GUID = GUID::from_u128(0x5f4633fe_1e08_4cb8_8c75_ce24333f5602);
/// DWM_TNP_ENABLE3D (undocumented): without it a picture that is a visual can't be changed (E_INVALIDARG).
const ENABLE3D: u32 = 0x400_0000;

fn copy(comp: &Compositor, look: Look, hwnd: HWND) -> Result<Live> {
    let (to, made) = channel();
    let glass = hwnd.0 as isize;
    on_glass(move || _ = to.send(scene(HWND(glass as _))));
    let holder = made.recv().unwrap_or_else(|_| Err(E_FAIL.into()))?;
    let made: Result<_> = (|| {
        let lens = Lens::new(comp, &holder, look)?;
        let drawn = comp.CreateSpriteVisual()?;
        drawn.SetBrush(&lens.brush)?;
        Ok(Live { lens, drawn, soft: soft(comp, look)?, hwnd, of: RECT::default() })
    })();
    if made.is_err() {
        Watch::forget(hwnd);
    }
    made
}

/// Watch what's behind that glass (on the glass' thread). What it gives, on no window, is what the lens
/// takes its pictures of.
fn scene(hwnd: HWND) -> Result<ContainerVisual> {
    let picture: Picture = unsafe {
        let f = GetProcAddress(LoadLibraryW(w!("dwmapi.dll"))?, PCSTR(147 as *const u8)).ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Picture>(f)
    };
    let comp = compositor(true)?;
    let device = unsafe {
        let mut device = std::ptr::null_mut();
        comp.query(&DESKTOP_DEVICE, &mut device).ok()?;
        IUnknown::from_raw(device)
    };
    let holder = comp.CreateContainerVisual()?;
    let scene = Scene { hwnd, picture, comp, device, holder: holder.clone(), of: RECT::default(), seen: Default::default(), shots: Vec::new(), desktop: None };
    WATCH.with_borrow_mut(|w| w.keep(scene));
    Ok(holder)
}

impl Live {
    /// The window is here and the bar at `strip` of it.
    fn show(&mut self, at: RECT, strip: RECT) {
        let of = RECT { left: at.left + strip.left, top: at.top + strip.top, right: at.left + strip.right, bottom: at.top + strip.bottom };
        if of.right <= of.left || of.bottom <= of.top {
            return;
        }
        if of != self.of {
            let glass = self.hwnd.0 as isize;
            on_glass(move || {
                WATCH.with_borrow_mut(|w| {
                    if let Some(s) = w.scenes.iter_mut().find(|s| s.hwnd.0 as isize == glass) {
                        s.of = of;
                        _ = s.holder.SetSize(Vector2 { X: (of.right - of.left) as f32, Y: (of.bottom - of.top) as f32 });
                        s.look(&there());
                    }
                })
            });
            self.of = of;
        }
        let size = (at.right - at.left, at.bottom - at.top);
        if self.lens.fit(size, strip) {
            _ = self.drawn.SetSize(Vector2 { X: size.0 as f32, Y: size.1 as f32 });
        }
    }
}

/// What's behind one bar's glass: a live picture of each window there. Windows keeps what's inside them
/// up to date; where they are and which there are is told by `Watch`. (Its own picture of several
/// windows at once, dwmapi 163, goes blank for a frame each time one moves.)
struct Scene {
    /// The glass: only what's under it counts.
    hwnd: HWND,
    picture: Picture,
    comp: Compositor,
    device: IUnknown,
    holder: ContainerVisual,
    of: RECT,
    /// What there was the last time: this part of the screen, all the screens and the windows.
    seen: (RECT, RECT, Vec<Seen>),
    /// From the front.
    shots: Vec<Shot>,
    desktop: Option<Shot>,
}

struct Shot {
    of: HWND,
    thumb: isize,
    /// Holds the picture, which is Windows': hiding that one ends the process.
    frame: ContainerVisual,
    at: RECT,
    opacity: u8,
    shown: bool,
}

impl Drop for Shot {
    fn drop(&mut self) {
        unsafe { _ = DwmUnregisterThumbnail(self.thumb) };
        if let Ok(p) = self.frame.Parent() {
            _ = p.Children().and_then(|c| c.Remove(&self.frame));
        }
    }
}

impl Scene {
    fn shoot(&self, of: HWND) -> Result<Shot> {
        let (mut v, mut thumb) = (std::ptr::null_mut(), 0);
        let one = props(1, 1, 255);
        unsafe { (self.picture)(self.hwnd, of, 2, &one, self.device.as_raw(), &mut v, &mut thumb).ok()? };
        let (visual, frame) = (unsafe { IUnknown::from_raw(v) }.cast::<Visual>()?, self.comp.CreateContainerVisual()?);
        frame.Children()?.InsertAtTop(&visual)?;
        frame.SetIsVisible(false)?; // until it's placed
        Ok(Shot { of, thumb, frame, at: RECT::default(), opacity: 255, shown: false })
    }

    /// The windows as they are now, each picture in its place. False: as they were.
    fn look(&mut self, windows: &[Seen]) -> bool {
        // The desktop's window, every screen big: there may be none yet at login, and Explorer makes another when it restarts.
        let mut new = false;
        if self.desktop.as_ref().is_none_or(|d| !unsafe { IsWindow(Some(d.of)) }.as_bool()) {
            self.desktop = unsafe { FindWindowW(w!("Progman"), None) }.and_then(|h| self.shoot(h)).ok();
            if let Some(d) = &self.desktop {
                new = self.holder.Children().and_then(|k| k.InsertAtBottom(&d.frame)).is_ok();
            }
        }
        let size = |n| unsafe { GetSystemMetrics(n) };
        let (x, y) = (size(SM_XVIRTUALSCREEN), size(SM_YVIRTUALSCREEN));
        let all = RECT { left: x, top: y, right: x + size(SM_CXVIRTUALSCREEN), bottom: y + size(SM_CYVIRTUALSCREEN) };
        let there = self.under(windows);
        let now = (self.of, all, there.clone());
        if self.seen == now && !new {
            return false;
        }
        let moved = (self.seen.0, self.seen.1) != (now.0, now.1);
        self.seen = now;
        let Ok(kids) = self.holder.Children() else { return false };
        let mut old = std::mem::take(&mut self.shots);
        let same = old.len() == there.len() && old.iter().zip(&there).all(|(s, t)| s.of == t.0);
        for (h, at, opacity) in there {
            let kept = old.iter().position(|s| s.of == h).map(|i| old.remove(i));
            let Some(mut s) = kept.or_else(|| self.shoot(h).ok()) else { continue };
            if moved || (s.at, s.opacity) != (at, opacity) {
                s.place(at, opacity, self.of);
            }
            self.shots.push(s);
        }
        if !same {
            for s in self.shots.iter().rev() {
                if s.frame.Parent().is_ok() {
                    _ = kids.Remove(&s.frame);
                }
                _ = kids.InsertAtTop(&s.frame);
            }
        }
        if let Some(d) = self.desktop.as_mut().filter(|d| moved || new || d.at != all) {
            d.place(all, 255, self.of);
        }
        true
    }

    /// The ones under the glass, of all its screen: a new picture takes a frame to have something in it, so
    /// not when it's already here.
    fn under(&self, windows: &[Seen]) -> Vec<Seen> {
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let of = unsafe { GetMonitorInfoW(MonitorFromRect(&self.of, MONITOR_DEFAULTTONEAREST), &mut screen) }.as_bool().then_some(screen.rcMonitor).unwrap_or(self.of);
        let below = windows.iter().position(|w| w.0 == self.hwnd).map_or(0, |i| i + 1); // (not shown yet: all)
        windows[below..].iter().filter(|w| w.2 > 0 && meet(&w.1, &of)).copied().collect()
    }
}

/// A window, where it is and how much of it shows (0: a bar's glass, only here to know what's under it).
type Seen = (HWND, RECT, u8);

fn meet(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

/// What is seen of a window: without the border that only takes the pointer.
fn bounds(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) }.ok().map(|_| r)
}

/// The windows that can be seen, from the front. Once for all the bars.
fn there() -> Vec<Seen> {
    let mut all = Vec::new();
    let mut next = unsafe { GetTopWindow(None) };
    for _ in 0..5000 {
        let Ok(h) = next else { break };
        next = unsafe { GetWindow(h, GW_HWNDNEXT) };
        let mut r = RECT::default();
        unsafe {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
                continue;
            }
            let (mut cloaked, mut kept) = (0u32, 0);
            _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            if cloaked != 0 {
                continue;
            }
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            if ex.contains(WS_EX_LAYERED | WS_EX_TRANSPARENT) {
                all.push((h, r, 0)); // a glass, or what an app lays over the whole screen, click-through
                continue;
            }
            if is_desktop(h) || GetWindowDisplayAffinity(h, &mut kept).is_ok() && kept != 0 {
                continue; // (kept from pictures, as a password manager does: it would be black)
            }
            r = bounds(h).unwrap_or(r);
            let (mut opacity, mut how) = (255, Default::default());
            if ex.contains(WS_EX_LAYERED) && GetLayeredWindowAttributes(h, None, Some(&mut opacity), Some(&mut how)).is_ok() && how & LWA_ALPHA != LWA_ALPHA {
                opacity = 255;
            }
            if opacity > 0 {
                all.push((h, r, opacity));
            }
        }
    }
    all
}

fn is_desktop(h: HWND) -> bool {
    let mut name = [0u16; 16];
    let n = unsafe { GetClassNameW(h, &mut name) } as usize;
    matches!(String::from_utf16_lossy(&name[..n]).as_str(), "Progman" | "WorkerW")
}

fn props(w: i32, h: i32, opacity: u8) -> DWM_THUMBNAIL_PROPERTIES {
    DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | ENABLE3D,
        rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
        opacity,
        fVisible: true.into(),
        ..Default::default()
    }
}

impl Shot {
    fn place(&mut self, at: RECT, opacity: u8, of: RECT) {
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        if (w, h, opacity) != (self.at.right - self.at.left, self.at.bottom - self.at.top, self.opacity) {
            unsafe { _ = DwmUpdateThumbnailProperties(self.thumb, &props(w, h, opacity)) };
        }
        // One that isn't behind the bar is kept but not drawn: the copy would be made again for all it paints.
        // Nor is it moved then, for Windows to have nothing to do.
        let shown = meet(&at, &of);
        if shown {
            _ = self.frame.SetOffset(Vector3 { X: (at.left - of.left) as f32, Y: (at.top - of.top) as f32, Z: 0.0 });
        }
        if shown != self.shown {
            _ = self.frame.SetIsVisible(shown);
        }
        (self.at, self.opacity, self.shown) = (at, opacity, shown);
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// Do it on the glass' own thread, which watches the windows: at each move of one the bar's would wake
/// up, and draw the bar again if anything in it was moving; and the glass goes on while the bar is busy.
fn on_glass(job: impl FnOnce() + Send + 'static) {
    static THREAD: OnceLock<(u32, Mutex<Sender<Job>>)> = OnceLock::new();
    let (id, jobs) = THREAD.get_or_init(|| {
        let ((to, jobs), (ready, started)) = (channel::<Job>(), channel());
        _ = std::thread::Builder::new().name("glass".into()).spawn(move || unsafe {
            _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let mut m = MSG::default();
            _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE); // from here on it takes messages
            _ = ready.send(GetCurrentThreadId());
            let sleeper = super::Sleeper::new();
            loop {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                jobs.try_iter().for_each(|job| job());
                sleeper.sleep(WATCH.with_borrow_mut(|w| w.step()));
            }
        });
        (started.recv().unwrap_or(0), Mutex::new(to))
    });
    _ = jobs.lock().unwrap_or_else(|e| e.into_inner()).send(Box::new(job));
    unsafe { _ = PostThreadMessageW(*id, WM_NULL, WPARAM(0), LPARAM(0)) };
}

// The glass' thread's.
thread_local! {
    static WATCH: RefCell<Watch> = RefCell::default();
}

/// Tells the live copies when the windows behind the bar change. It hears of windows that come and go
/// and of the front one moving, never of every move on the screen: the pointer's come with those.
/// A window that moves says so up to a thousand times a second, and hearing it costs more than looking:
/// from the first time on nobody listens, and it's looked at as often as the lens takes pictures.
// ponytail: a window that moves by itself while another is in front is seen at the next change.
#[derive(Default)]
struct Watch {
    scenes: Vec<Scene>,
    /// The windows as of the last look.
    windows: Vec<Seen>,
    hooks: Vec<HWINEVENTHOOK>,
    /// The moves of the front window's thread, until one of its windows moves.
    front: Option<HWINEVENTHOOK>,
    /// The window that is moving and its thread's others (some apps draw their shadow with a few), the
    /// only ones to look at; and that the next look is at all of them anyway.
    moving: Vec<HWND>,
    whole: bool,
    /// When to look again (None: with the next change).
    next: Option<Instant>,
    last: Option<Instant>,
    /// Looks since something last moved.
    still: u32,
}

/// Go on looking this many times once nothing moves: what Windows slides into place by itself says
/// little along the way.
const LOOKS: u32 = 12;
/// The least time between two looks: the lens takes no more pictures a second than this (120).
const PACE: Duration = Duration::from_micros(8333);

impl Watch {
    fn keep(&mut self, s: Scene) {
        self.scenes.retain(|c| c.hwnd != s.hwnd);
        self.scenes.push(s);
        if self.hooks.is_empty() {
            let on = [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED];
            self.hooks = on.map(|e| unsafe { SetWinEventHook(e, e, None, Some(on_window), 0, 0, WINEVENT_OUTOFCONTEXT) }).into();
            self.hear_front();
        }
    }

    fn forget(hwnd: HWND) {
        let glass = hwnd.0 as isize;
        on_glass(move || {
            WATCH.with_borrow_mut(|w| {
                w.scenes.retain(|c| c.hwnd.0 as isize != glass);
                if w.scenes.is_empty() {
                    let front = w.front.take();
                    (w.next, w.moving) = Default::default();
                    w.hooks.drain(..).chain(front).for_each(|h| unsafe { _ = UnhookWinEvent(h) });
                }
            })
        });
    }

    /// At all the windows, or only at the ones that are moving (asking Windows about each takes a while).
    /// Whether anything had moved.
    fn look(&mut self) -> bool {
        self.last = Some(Instant::now());
        if self.moving.is_empty() || std::mem::take(&mut self.whole) {
            self.windows = there();
        } else {
            for w in self.windows.iter_mut().filter(|w| self.moving.contains(&w.0)) {
                w.1 = bounds(w.0).unwrap_or(w.1);
            }
        }
        let windows = &self.windows;
        self.scenes.iter_mut().fold(false, |moved, s| (unsafe { IsWindowVisible(s.hwnd) }.as_bool() && s.look(windows)) || moved)
    }

    fn hear_front(&mut self) {
        self.moving.clear();
        unsafe {
            if let Some(h) = self.front.take() {
                _ = UnhookWinEvent(h);
            }
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            if thread != 0 {
                self.front = Some(SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_window), pid, thread, WINEVENT_OUTOFCONTEXT));
            }
        }
    }

    /// Something changed (`moved`: only where this window is): look at the lens' pace, and for a moment more.
    fn stir(&mut self, moved: Option<HWND>) {
        self.still = 0;
        if !self.scenes.iter().any(|s| unsafe { IsWindowVisible(s.hwnd) }.as_bool()) {
            return; // (no bar with it, or all away)
        }
        if let Some(h) = moved.filter(|_| self.moving.is_empty()) {
            let thread = |h| unsafe { GetWindowThreadProcessId(h, None) };
            // (Itself first: the list leaves some out, such as those kept from pictures.)
            self.moving = std::iter::once(h).chain(self.windows.iter().map(|w| w.0).filter(|&w| thread(w) == thread(h))).collect();
            if let Some(hook) = self.front.take() {
                unsafe { _ = UnhookWinEvent(hook) };
            }
        }
        self.whole = true;
        let now = Instant::now();
        self.next = Some(self.last.map_or(now, |t| (t + PACE).max(now)));
    }

    /// Look, if it's time. How long until the next one.
    fn step(&mut self) -> Option<Duration> {
        let (now, due) = (Instant::now(), self.next?);
        if due > now {
            return Some(due - now);
        }
        self.still = if self.look() { 0 } else { self.still + 1 };
        if self.still < LOOKS {
            // (From when it was due, not from when it woke up: a little late each time adds up.)
            self.next = Some((due + if self.moving.is_empty() { 2 * PACE } else { PACE }).max(now));
        } else if !self.moving.is_empty() {
            self.hear_front(); // it stopped: listen again, and see that all is in its place
            (self.still, self.next) = (0, Some(now + PACE));
        } else {
            self.next = None;
        }
        self.next.map(|t| t.saturating_duration_since(Instant::now()))
    }
}

unsafe extern "system" fn on_window(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    WATCH.with_borrow_mut(|w| {
        if w.scenes.is_empty() {
            return;
        }
        if event == EVENT_SYSTEM_FOREGROUND {
            w.hear_front();
        } else if object != OBJID_WINDOW.0 || child != 0 || unsafe { GetAncestor(h, GA_ROOT) } != h {
            return; // a part of a window
        }
        w.stir((event == EVENT_OBJECT_LOCATIONCHANGE).then_some(h));
    });
}

/* ---------------- the compositor ---------------- */

thread_local! {
    /// The thread's, made with the first (the queue it works from; the bars' is a plain one, the glass'
    /// thread's one that can hold the live copy). Never let go: the thread's last moments are no time for COM.
    static ENGINE: RefCell<ManuallyDrop<Engine>> = RefCell::default();
}

#[derive(Default)]
struct Engine {
    queue: Option<DispatcherQueueController>,
    plain: Option<Compositor>,
    live: Option<Compositor>,
}

fn compositor(live: bool) -> Result<Compositor> {
    ENGINE.with_borrow_mut(|e| {
        let e = &mut **e;
        if e.queue.is_none() {
            let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
            e.queue = unsafe { CreateDispatcherQueueController(o) }.ok(); // (one already there does)
        }
        let kept = if live { &mut e.live } else { &mut e.plain };
        if kept.is_none() {
            *kept = Some(if live { live_compositor()? } else { Compositor::new()? });
        }
        kept.clone().ok_or_else(|| E_FAIL.into())
    })
}

/// A compositor that is a DirectComposition device too (`IInteropCompositorFactoryPartner::CreateInteropCompositor`).
fn live_compositor() -> Result<Compositor> {
    type Make = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    const FACTORY: GUID = GUID::from_u128(0x22118adf_23f1_4801_bcfa_66cbf48cc51b);
    unsafe {
        let any: IUnknown = RoGetActivationFactory(h!("Windows.UI.Composition.Compositor"))?;
        let (mut f, mut made) = (std::ptr::null_mut(), std::ptr::null_mut());
        any.query(&FACTORY, &mut f).ok()?;
        let _f = IUnknown::from_raw(f);
        // Its first method, after IInspectable's six: (device, callback, iid, out).
        let table = *(f as *const *const Make);
        (*table.add(6))(f, std::ptr::null_mut(), std::ptr::null_mut(), &Compositor::IID, &mut made).ok()?;
        Ok(Compositor::from_raw(made))
    }
}
