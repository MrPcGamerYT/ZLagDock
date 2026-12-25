//! The mini engine behind the bar's glass: what's really behind it, drawn by the graphics card
//! (Windows.UI.Composition, on top of DirectComposition). A click-through window right under the bar's
//! with a sheet of glass per bubble; the bar goes on drawing the tint, the light and the rest over it.
//! Nothing here runs per frame: Windows draws it again by itself when what's behind changes. Only the
//! live copy has to be told which windows are there, when one behind the bar moves (`Watch`).
//! - Blur and vividness: a backdrop brush, documented.
//! - Liquid: Windows takes no lens over that brush, so it bends a live copy of the windows behind
//!   (dwmapi's shared multi-window visual, undocumented: only for a glass that asks for it), in rings
//!   that each show it from a little further in, as a rounded edge of glass does. Light runs along the
//!   rim and a soft shadow lies under it: without them it doesn't read as glass.
//!
//! What can't be made here (`CreateRectangleClip` came with Windows 11) is an `Err`: the glass is the wallpaper's then.
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl};
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionBrush, CompositionEffectBrush, CompositionEffectSourceParameter, CompositionStretch, CompositionSurfaceBrush, CompositionVisualSurface, Compositor, ContainerVisual, RectangleClip, SpriteVisual, Visual};
use windows::Win32::Foundation::{COLORREF, E_BOUNDS, E_FAIL, E_INVALIDARG, HWND, LPARAM, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions, RoGetActivationFactory};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, Result, h, s, w};
use windows_core::implement;
use windows_numerics::{Matrix3x2, Vector2, Vector3};

/// What the glass does to what's behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// The blur's standard deviation, px.
    pub blur: f32,
    pub sat: f32,
    /// How much the edge bends and shines (0-1).
    pub liquid: f32,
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

/// A pane's visuals, in a group of their own (its place, and for a lens how much of it shows).
struct Sheet {
    group: ContainerVisual,
    bits: Vec<Bit>,
}

struct Bit {
    visual: SpriteVisual,
    clip: RectangleClip,
    part: Part,
}

enum Part {
    /// The whole of it, with what's right behind.
    Flat,
    /// A step of the shadow (`SHADE`).
    Shade(usize),
    /// A ring of the lens: one end (0, 2) or the stretch between them (1), with its view of the copy.
    Ring(usize, usize, CompositionSurfaceBrush),
    /// The light on a ring's edge (`LIGHT`).
    Light(usize),
}

enum Paint {
    Behind(CompositionBrush),
    Live(Live),
}

/// The live copy of what's behind: the windows, over the desktop (never among them).
struct Live {
    thumb: isize,
    desktop: Option<(HWND, isize)>,
    update: Update,
    /// Holds the copy.
    holder: ContainerVisual,
    surface: CompositionVisualSurface,
    /// The blur and the vividness, if any, over the bent picture.
    soft: Option<CompositionBrush>,
    light: CompositionBrush,
    dark: CompositionBrush,
    /// The strip of the screen it shows, and how much smaller the copy is along each axis.
    of: RECT,
    scale: (f32, f32),
}

impl Drop for Live {
    fn drop(&mut self) {
        Watch::forget(self.thumb);
        for t in [Some(self.thumb), self.desktop.map(|d| d.1)].into_iter().flatten() {
            unsafe { _ = DwmUnregisterThumbnail(t) };
        }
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
        let comp = compositor(look.liquid > 0.0)?;
        comp.CreateRectangleClip()?; // Windows 11's: without it there's nothing to do here
        let hwnd = unsafe {
            // (No surface of its own: that one is only said on making it.)
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("ZLagDock-layered"), w!("ZLagDock"), WS_POPUP, at.left, at.top, at.right - at.left, at.bottom - at.top, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize);
            _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            h
        };
        let made: Result<_> = (|| {
            let root = comp.CreateContainerVisual()?;
            let target = unsafe { comp.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
            target.SetRoot(&root)?;
            Ok((root, target, paint(&comp, look, hwnd, dock)?))
        })();
        let (root, target, mut paint) = match made {
            Ok(v) => v,
            Err(e) => {
                unsafe { _ = DestroyWindow(hwnd) };
                return Err(e);
            }
        };
        // Before the window shows: told right after, Windows leaves the copy empty.
        if let Paint::Live(c) = &mut paint {
            c.show(on_screen(at, strip), hwnd, dock);
        }
        // Owned by it, the bar takes it along whenever it comes up: always right behind.
        unsafe { SetWindowLongPtrW(dock, GWLP_HWNDPARENT, hwnd.0 as isize) };
        Ok(Backdrop { hwnd, dock, look, comp, _target: target, root, paint, sheets: Vec::new(), at, strip, alpha: 255 })
    }

    /// Another look on the same window. False: it needs a new one.
    pub fn relook(&mut self, look: Look) -> bool {
        // (Explorer came back with another desktop.)
        if matches!(&self.paint, Paint::Live(Live { desktop: Some((d, _)), .. }) if !unsafe { IsWindow(Some(*d)) }.as_bool()) {
            return false;
        }
        if look == self.look {
            return true;
        }
        if (look.liquid > 0.0) != (self.look.liquid > 0.0) {
            return false;
        }
        if (look.blur, look.sat) != (self.look.blur, self.look.sat) {
            let Ok(new) = paint(&self.comp, look, self.hwnd, self.dock) else { return false };
            self.paint = new;
        }
        self.look = look;
        self.clear();
        true
    }

    fn clear(&mut self) {
        self.sheets.clear();
        _ = self.root.Children().and_then(|c| c.RemoveAll());
    }

    pub fn show(&self, on: bool) {
        unsafe { _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if on && matches!(self.paint, Paint::Live(_)) {
            stir(); // (what moved meanwhile)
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
        if strip != self.strip {
            self.strip = strip;
            self.clear(); // a lens counts from the strip's corner
        }
        if let Paint::Live(c) = &mut self.paint {
            c.show(on_screen(at, strip), self.hwnd, self.dock);
        }
        if self.sheets.len() != panes.len() {
            self.clear();
            let made: Result<Vec<_>> = panes.iter().map(|_| self.sheet().map(|s| (Pane { x: f32::NAN, y: 0.0, w: 0.0, h: 0.0, r: 0.0, o: 0.0 }, s))).collect();
            let Ok(made) = made else { return };
            self.sheets = made;
        }
        let scale = if let Paint::Live(c) = &self.paint { c.scale } else { (1.0, 1.0) };
        for (was, p) in self.sheets.iter_mut().zip(panes).filter(|(s, p)| s.0 != **p) {
            _ = lay(p, &was.1, self.look, self.strip, scale);
            was.0 = *p;
        }
    }

    /// The visuals of one pane, not placed yet, from the furthest back.
    fn sheet(&self) -> Result<Sheet> {
        let group = self.comp.CreateContainerVisual()?;
        self.root.Children()?.InsertAtTop(&group)?;
        let mut s = Sheet { group, bits: Vec::new() };
        let kids = s.group.Children()?;
        let mut add = |brush: &CompositionBrush, part: Part| -> Result<()> {
            let (visual, clip) = (self.comp.CreateSpriteVisual()?, self.comp.CreateRectangleClip()?);
            visual.SetBrush(brush)?;
            visual.SetClip(&clip)?;
            kids.InsertAtTop(&visual)?;
            s.bits.push(Bit { visual, clip, part });
            Ok(())
        };
        match &self.paint {
            Paint::Behind(b) => add(b, Part::Flat)?,
            Paint::Live(c) => {
                for i in 0..SHADE.len() {
                    add(&c.dark, Part::Shade(i))?;
                }
                for i in 0..=RINGS {
                    for piece in 0..3 {
                        let b = self.comp.CreateSurfaceBrushWithSurface(&c.surface)?;
                        b.SetStretch(CompositionStretch::None)?;
                        b.SetHorizontalAlignmentRatio(0.0)?;
                        b.SetVerticalAlignmentRatio(0.0)?;
                        add(&b.cast()?, Part::Ring(i, piece, b))?;
                    }
                    if i < LIGHT.len() {
                        add(&c.light, Part::Light(i))?; // the next ring leaves only its edge
                    }
                }
                if let Some(b) = &c.soft {
                    add(b, Part::Flat)?;
                }
            }
        }
        Ok(s)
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

fn on_screen(at: RECT, strip: RECT) -> RECT {
    RECT { left: at.left + strip.left, top: at.top + strip.top, right: at.left + strip.right, bottom: at.top + strip.bottom }
}

/// Put `p`'s visuals in their place.
fn lay(p: &Pane, s: &Sheet, look: Look, strip: RECT, (kx, ky): (f32, f32)) -> Result<()> {
    let seen = p.o > 0.0 && p.w > 0.0 && p.h > 0.0;
    s.group.SetIsVisible(seen)?;
    if !seen {
        return Ok(());
    }
    let lens = look.liquid > 0.0;
    s.group.SetOffset(Vector3 { X: p.x, Y: p.y, Z: 0.0 })?;
    s.group.SetOpacity(if lens { p.o } else { 1.0 })?; // (nothing's behind a group being faded)
    let least = p.w.min(p.h);
    let r = p.r.min(least / 2.0).max(0.0);
    let grown = |b: &Bit, by: f32, down: f32| -> Result<()> {
        b.visual.SetOffset(Vector3 { X: -by, Y: down - by, Z: 0.0 })?;
        let (w, h) = (p.w + 2.0 * by, p.h + 2.0 * by);
        b.visual.SetSize(Vector2 { X: w, Y: h })?;
        clip(&b.clip, (0.0, 0.0, w, h), [(r + by).max(0.0); 4])
    };
    for b in &s.bits {
        match &b.part {
            Part::Flat => {
                let pad = (3.0 * look.blur).ceil(); // past its edges, for the blur to have something to read there
                let d = if lens { ring(least, look.liquid, 1).0 } else { 0.0 }; // (the light on the rim stays sharp)
                b.visual.SetOpacity(if lens { 1.0 } else { p.o })?;
                b.visual.SetOffset(Vector3 { X: -pad, Y: -pad, Z: 0.0 })?;
                b.visual.SetSize(Vector2 { X: p.w + 2.0 * pad, Y: p.h + 2.0 * pad })?;
                clip(&b.clip, (pad + d, pad + d, pad + p.w - d, pad + p.h - d), [(r - d).max(0.0); 4])?;
            }
            Part::Shade(i) => {
                let (by, much) = SHADE[*i];
                b.visual.SetOpacity(much)?;
                grown(b, by * least, 0.06 * least)?;
            }
            Part::Light(i) => {
                b.visual.SetOpacity(LIGHT[*i] * (0.4 + 0.6 * look.liquid))?;
                grown(b, -ring(least, look.liquid, *i).0, 0.0)?;
            }
            Part::Ring(i, piece, brush) => {
                let (d, bend) = ring(least, look.liquid, *i);
                let Some(v) = view(p.w, p.h, d, bend, *piece) else {
                    b.visual.SetIsVisible(false)?;
                    continue;
                };
                b.visual.SetIsVisible(true)?;
                let (l, t, w, h) = v.at;
                b.visual.SetOffset(Vector3 { X: l, Y: t, Z: 0.0 })?;
                b.visual.SetSize(Vector2 { X: w, Y: h })?;
                let c = (r - d).max(0.0);
                // Corners from the top left, clockwise: only the bubble's own.
                let ends = if p.w >= p.h { [[c, 0.0, 0.0, c], [0.0; 4], [0.0, c, c, 0.0]] } else { [[c, c, 0.0, 0.0], [0.0; 4], [0.0, 0.0, c, c]] };
                clip(&b.clip, (0.0, 0.0, w, h), ends[*piece])?;
                // The copy's point under `still` stays there; the rest comes from closer to it.
                let ((fx, fy), (sx, sy)) = (v.still, v.shrunk);
                let (cx, cy) = (p.x + fx - strip.left as f32, p.y + fy - strip.top as f32);
                brush.SetTransformMatrix(Matrix3x2 { M11: 1.0 / (sx * kx), M12: 0.0, M21: 0.0, M22: 1.0 / (sy * ky), M31: fx - l - cx / sx, M32: fy - t - cy / sy })?;
            }
        }
    }
    Ok(())
}

fn clip(c: &RectangleClip, (l, t, r, b): (f32, f32, f32, f32), corners: [f32; 4]) -> Result<()> {
    let [tl, tr, br, bl] = corners.map(|v| Vector2 { X: v, Y: v });
    c.SetLeft(l)?;
    c.SetTop(t)?;
    c.SetRight(r)?;
    c.SetBottom(b)?;
    c.SetTopLeftRadius(tl)?;
    c.SetTopRightRadius(tr)?;
    c.SetBottomRightRadius(br)?;
    c.SetBottomLeftRadius(bl)
}

/// The rings a lens' edge is made of, around its flat middle.
const RINGS: usize = 8;
/// How big the live copy is: small, it comes out soft for free (a blur under the rings is ten times the work).
const SMALL: f32 = 0.4;
/// How strong the light is on the first rings' edges, from the rim in.
const LIGHT: [f32; 3] = [0.75, 0.2, 0.08];
/// The shadow, from its edge in: how far past the bubble (of its thickness) and how dark each step is.
const SHADE: [(f32, f32); 5] = [(0.25, 0.02), (0.19, 0.025), (0.14, 0.03), (0.08, 0.035), (0.04, 0.04)];

/// Ring `i`, from the edge in, of a lens `least` px thick: how far in it is and how much further in
/// the picture on it comes from. The edge is a quarter of a circle, 0.3 of the thickness wide: steep at
/// the rim, flat where the middle begins.
fn ring(least: f32, liquid: f32, i: usize) -> (f32, f32) {
    let t = i as f32 / RINGS as f32;
    (0.3 * least * t, 0.5 * least * liquid.clamp(0.0, 1.0) * (1.0 - (1.0 - (1.0 - t).powi(2)).max(0.0).sqrt()))
}

/// What a piece of a ring shows.
#[derive(Debug)]
struct View {
    /// Its box in the bubble (x, y, w, h).
    at: (f32, f32, f32, f32),
    /// The point the picture is drawn in towards, and how much smaller along each axis what it shows is.
    still: (f32, f32),
    shrunk: (f32, f32),
}

/// Piece `piece` (0 one end, 1 the stretch between, 2 the other end) of the ring `d` in, of a `w` x `h`
/// bubble. The ends bend towards their own middle, a round one's centre; between them the picture only
/// moves across. None: there's nothing of it.
fn view(w: f32, h: f32, d: f32, bend: f32, piece: usize) -> Option<View> {
    let (long, least) = (w.max(h), w.min(h));
    let cap = (least / 2.0).ceil();
    let far = (long - cap).max(cap);
    let (from, to, still) = [(d, cap, cap), (cap, far, cap), (far, long - d, far)][piece];
    if to - from <= 0.0 || least <= 2.0 * d {
        return None;
    }
    // Past the middle the picture is mirrored, as in glass; never flattened to a line.
    let shrunk = |half: f32| {
        let s = 1.0 - bend / half.max(1.0);
        if s.abs() < 0.05 { 0.05 } else { s }
    };
    let (along, across) = (if piece == 1 { 1.0 } else { shrunk(cap - d) }, shrunk(least / 2.0 - d));
    Some(if w >= h {
        View { at: (from, d, to - from, h - 2.0 * d), still: (still, h / 2.0), shrunk: (along, across) }
    } else {
        View { at: (d, from, w - 2.0 * d, to - from), still: (w / 2.0, still), shrunk: (across, along) }
    })
}

/* ---------------- what the sheets are painted with ---------------- */

fn paint(comp: &Compositor, look: Look, hwnd: HWND, dock: HWND) -> Result<Paint> {
    if look.liquid > 0.0 {
        return Ok(Paint::Live(copy(comp, look, hwnd, dock)?));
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
    if look.sat != 1.0 {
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

/// Light from above: the most on the top edge, some coming out at the bottom, little on the sides.
fn light(comp: &Compositor) -> Result<CompositionBrush> {
    let b = comp.CreateLinearGradientBrush()?;
    b.SetStartPoint(Vector2 { X: 0.5, Y: 0.0 })?;
    b.SetEndPoint(Vector2 { X: 0.5, Y: 1.0 })?;
    for (at, a) in [(0.0, 255), (0.5, 90), (1.0, 205)] {
        b.ColorStops()?.Append(&comp.CreateColorGradientStopWithOffsetAndColor(at, Color { A: a, R: 255, G: 255, B: 255 })?)?;
    }
    b.cast()
}

/* ---------------- the live copy (undocumented) ---------------- */

// dwmapi by number, as Windows 11 has them (another meaning before build 20000: `Backdrop::new` stops there).
type One = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT; // 147
type Create = unsafe extern "system" fn(HWND, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT; // 163
type Update = unsafe extern "system" fn(isize, *const HWND, u32, *const HWND, u32, *const RECT, *const SIZE, u32) -> HRESULT; // 164

/// `IDCompositionDesktopDevice`, which the compositor of [`live_compositor`] is too.
const DESKTOP_DEVICE: GUID = GUID::from_u128(0x5f4633fe_1e08_4cb8_8c75_ce24333f5602);

fn copy(comp: &Compositor, look: Look, hwnd: HWND, dock: HWND) -> Result<Live> {
    type Raw = unsafe extern "system" fn() -> isize;
    let (one, create, update) = unsafe {
        let m = LoadLibraryW(w!("dwmapi.dll"))?;
        let f = |n: usize| GetProcAddress(m, PCSTR(n as *const u8)).ok_or_else(|| windows::core::Error::from(E_FAIL));
        (std::mem::transmute::<Raw, One>(f(147)?), std::mem::transmute::<Raw, Create>(f(163)?), std::mem::transmute::<Raw, Update>(f(164)?))
    };
    // Windows only leaves out of the copy the windows that ask for it.
    leave_out(hwnd)?;
    leave_out(dock)?;
    let (visual, thumb, under) = unsafe {
        let (mut device, mut visual, mut thumb) = (std::ptr::null_mut(), std::ptr::null_mut(), 0);
        comp.query(&DESKTOP_DEVICE, &mut device).ok()?;
        let _device = IUnknown::from_raw(device);
        create(hwnd, device, &mut visual, &mut thumb).ok()?;
        let visual = IUnknown::from_raw(visual);
        let under = FindWindowW(w!("Progman"), None).ok().and_then(|desk| {
            let (mut v, mut t) = (std::ptr::null_mut(), 0);
            let first = on_desktop(RECT { right: 1, bottom: 1, ..Default::default() }, SIZE { cx: 1, cy: 1 });
            one(hwnd, desk, 2, &first, device, &mut v, &mut t).is_ok().then(|| (IUnknown::from_raw(v), desk, t))
        });
        (visual, thumb, under)
    };
    let surface = comp.CreateVisualSurface()?;
    let light = light(comp)?;
    let dark = comp.CreateColorBrushWithColor(Color { A: 255, R: 0, G: 0, B: 0 })?.cast()?;
    let c = Live { thumb, desktop: under.as_ref().map(|u| (u.1, u.2)), update, holder: comp.CreateContainerVisual()?, surface, soft: soft(comp, look)?, light, dark, of: RECT::default(), scale: (1.0, 1.0) };
    c.holder.Children()?.InsertAtTop(&visual.cast::<Visual>()?)?;
    if let Some((v, ..)) = under {
        c.holder.Children()?.InsertAtBottom(&v.cast::<Visual>()?)?;
    }
    c.surface.SetSourceVisual(&c.holder)?;
    Ok(c)
}

/// DWM_TNP_ENABLE3D (undocumented): without it a copy that is a visual can't be changed (E_INVALIDARG).
const ENABLE3D: u32 = 0x400_0000;

/// The part `of` the screen, of the desktop's window, at this size.
fn on_desktop(of: RECT, size: SIZE) -> DWM_THUMBNAIL_PROPERTIES {
    // Its corner is the whole desktop's: the screens to the left or above count too.
    let (x, y) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | ENABLE3D,
        rcDestination: RECT { left: 0, top: 0, right: size.cx, bottom: size.cy },
        rcSource: RECT { left: of.left - x, top: of.top - y, right: of.right - x, bottom: of.bottom - y },
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
    }
}

impl Live {
    /// Show this part of the screen, without the bar and its glass.
    fn show(&mut self, of: RECT, hwnd: HWND, dock: HWND) {
        if of == self.of || of.right <= of.left || of.bottom <= of.top {
            return;
        }
        let (w, h) = ((of.right - of.left) as f32, (of.bottom - of.top) as f32);
        let v = Vector2 { X: (w * SMALL).ceil(), Y: (h * SMALL).ceil() };
        let size = SIZE { cx: v.X as i32, cy: v.Y as i32 };
        self.scale = (v.X / w, v.Y / h);
        let out = [hwnd, dock];
        Watch::keep(Told { thumb: self.thumb, update: self.update, out, of, size, seen: Vec::new() });
        if let Some((_, thumb)) = self.desktop {
            unsafe { _ = DwmUpdateThumbnailProperties(thumb, &on_desktop(of, size)) };
        }
        _ = self.holder.SetSize(v);
        _ = self.surface.SetSourceSize(v);
        self.of = of;
    }
}

/// What a copy was last told: what's inside each window it shows live, but where they are and which
/// ones there are, as they were then.
struct Told {
    thumb: isize,
    update: Update,
    /// The glass and its bar, not to be in it.
    out: [HWND; 2],
    of: RECT,
    size: SIZE,
    /// The windows there, from the front, and their place.
    seen: Vec<(HWND, RECT)>,
}

impl Told {
    fn tell(&mut self) {
        self.seen = self.there();
        unsafe { _ = (self.update)(self.thumb, std::ptr::null(), 0, self.out.as_ptr(), self.out.len() as u32, &self.of, &self.size, 1) };
    }

    fn there(&self) -> Vec<(HWND, RECT)> {
        unsafe extern "system" fn one(h: HWND, all: LPARAM) -> BOOL {
            let mut r = RECT::default();
            unsafe {
                if IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() {
                    (*(all.0 as *mut Vec<(HWND, RECT)>)).push((h, r));
                }
            }
            true.into()
        }
        let mut all: Vec<(HWND, RECT)> = Vec::new();
        unsafe { _ = EnumWindows(Some(one), LPARAM(&raw mut all as isize)) };
        let of = self.of;
        all.retain(|(h, r)| !self.out.contains(h) && r.left < of.right && r.right > of.left && r.top < of.bottom && r.bottom > of.top);
        all
    }
}

thread_local! {
    static WATCH: RefCell<Watch> = RefCell::default();
}

/// Tells the live copies when the windows behind the bar change. It hears of windows coming up and of
/// the front one moving, never of every move on the screen: the pointer's come with those.
// ponytail: a window that moves by itself while another is in front is seen at the next change.
#[derive(Default)]
struct Watch {
    copies: Vec<Told>,
    hooks: Vec<HWINEVENTHOOK>,
    /// The moves of the front window's thread.
    front: Option<HWINEVENTHOOK>,
    timer: usize,
}

impl Watch {
    fn keep(mut t: Told) {
        t.tell();
        WATCH.with_borrow_mut(|w| {
            w.copies.retain(|c| c.thumb != t.thumb);
            w.copies.push(t);
            if w.hooks.is_empty() {
                let on = [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED];
                w.hooks = on.map(|e| unsafe { SetWinEventHook(e, e, None, Some(on_window), 0, 0, WINEVENT_OUTOFCONTEXT) }).into();
                w.hear_front();
            }
        });
    }

    fn forget(thumb: isize) {
        _ = WATCH.try_with(|w| {
            let mut w = w.borrow_mut();
            w.copies.retain(|c| c.thumb != thumb);
            if w.copies.is_empty() {
                let front = w.front.take();
                w.hooks.drain(..).chain(front).for_each(|h| unsafe { _ = UnhookWinEvent(h) });
            }
        });
    }

    fn hear_front(&mut self) {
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
}

/// Look at the windows again in a moment: a drag says it moved hundreds of times a second.
fn stir() {
    WATCH.with_borrow_mut(|w| {
        if w.timer == 0 && !w.copies.is_empty() {
            w.timer = unsafe { SetTimer(None, 0, 16, Some(on_time)) };
        }
    });
}

unsafe extern "system" fn on_window(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if event == EVENT_SYSTEM_FOREGROUND {
        WATCH.with_borrow_mut(|w| {
            if !w.copies.is_empty() {
                w.hear_front();
            }
        });
    } else if object != OBJID_WINDOW.0 || child != 0 || unsafe { GetAncestor(h, GA_ROOT) } != h {
        return; // a part of a window
    }
    stir();
}

unsafe extern "system" fn on_time(_: HWND, _: u32, id: usize, _: u32) {
    WATCH.with_borrow_mut(|w| {
        unsafe { _ = KillTimer(None, id) };
        w.timer = 0;
        for c in &mut w.copies {
            if unsafe { IsWindowVisible(c.out[0]) }.as_bool() && c.there() != c.seen {
                c.tell();
            }
        }
    });
}

/// `SetWindowCompositionAttribute`, WCA_EXCLUDED_FROM_LIVEPREVIEW.
fn leave_out(h: HWND) -> Result<()> {
    #[repr(C)]
    struct Data {
        attribute: u32,
        value: *mut c_void,
        size: usize,
    }
    type Set = unsafe extern "system" fn(HWND, *mut Data) -> i32;
    unsafe {
        let f = GetProcAddress(LoadLibraryW(w!("user32.dll"))?, s!("SetWindowCompositionAttribute")).ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        let mut on = 1i32;
        let mut d = Data { attribute: 0xD, value: (&raw mut on).cast(), size: size_of::<i32>() };
        if std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(f)(h, &mut d) == 0 { Err(E_FAIL.into()) } else { Ok(()) }
    }
}

/* ---------------- the compositor ---------------- */

thread_local! {
    /// One for every bar of the thread, made with the first (the queue it works from, and one that
    /// can hold the live copy). Never let go: the thread's last moments are no time for COM.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The rim shows the picture bent the most and the middle as it is, and the pieces of a ring meet
    /// without a gap, whatever the bubble's shape.
    #[test]
    fn a_lens_bends_at_its_edge_only() {
        for (w, h) in [(420.0, 36.0), (36.0, 36.0), (35.0, 35.0), (44.0, 700.0), (8.0, 36.0)] {
            let least: f32 = f32::min(w, h);
            let bends: Vec<_> = (0..=RINGS).map(|i| ring(least, 1.0, i)).collect();
            assert!(bends[0] == (0.0, 0.5 * least) && bends[RINGS].1 == 0.0);
            assert!(bends.windows(2).all(|p| p[0].0 < p[1].0 && p[0].1 > p[1].1), "{bends:?}");
            for (d, bend) in bends {
                let on: Vec<_> = (0..3).filter_map(|i| view(w, h, d, bend, i)).collect();
                let along = |v: &View| if w >= h { (v.at.0, v.at.2) } else { (v.at.1, v.at.3) };
                assert!(on.windows(2).all(|p| (along(&p[0]).0 + along(&p[0]).1 - along(&p[1]).0).abs() < 0.01), "{w}x{h}: {on:?}");
                let covered: f32 = on.iter().map(|v| along(v).1).sum();
                assert!((covered - (f32::max(w, h) - 2.0 * d)).abs() < 0.01, "{w}x{h}: {on:?}");
                assert!(on.iter().all(|v| v.shrunk.0.abs() >= 0.05 && v.shrunk.1.abs() >= 0.05 && (bend > 0.0 || v.shrunk == (1.0, 1.0))), "{w}x{h}: {on:?}");
            }
        }
    }
}
