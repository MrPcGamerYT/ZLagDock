//! The bar's bent glass (backdrop.rs, liquid): Windows takes pictures of a visual that shows what's behind
//! the bar and one shader (lens.hlsl) draws every bubble from them into a surface of the bar's window.
//! A picture only comes when something in it changed, on a thread of Windows': with nothing moving
//! behind, nothing runs. (Bending it with visuals, a ring of them per pixel, took Windows' compositor so
//! long that the whole desktop fell to 60 frames a second.)
use super::backdrop::{Look, Pane};
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::UI::Composition::{CompositionStretch, CompositionSurfaceBrush, Compositor, ContainerVisual};
use windows::Win32::Foundation::{E_FAIL, FreeLibrary, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCOMPILE_OPTIMIZATION_LEVEL3;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::core::{Error, HRESULT, Interface, PCSTR, Result, s, w};

/// Bubbles a bar can have (lens.hlsl's too).
const MOST: usize = 32;
/// Pictures a second at most, in Windows' units of 100 ns between two.
const PACE: i64 = 10_000_000 / 120;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

pub struct Lens {
    pic: Arc<Mutex<Pic>>,
    card: Shared,
    /// What it draws, as big as the bar's window.
    pub brush: CompositionSurfaceBrush,
    source: ContainerVisual,
    asked: Cell<Instant>,
}

type Shared = Arc<Mutex<Card>>;

/// The graphics device and what doesn't change from bar to bar: one for all of them.
struct Card {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    scene: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    lost: bool,
}

/// One bar's. Locked before the card, never after.
struct Pic {
    card: Shared,
    swap: IDXGISwapChain1,
    target: Option<ID3D11RenderTargetView>,
    scene: Scene,
    panes: usize,
    /// The bar's strip in the window.
    strip: RECT,
    /// The last picture of what's behind. Windows' until the next one comes.
    last: Option<ID3D11ShaderResourceView>,
    frame: Option<Direct3D11CaptureFrame>,
    capture: Option<(Direct3D11CaptureFramePool, GraphicsCaptureSession)>,
    on: bool,
}

// Free-threaded, all of it, and only touched with the lock held.
unsafe impl Send for Card {}
unsafe impl Send for Pic {}

/// lens.hlsl's.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Scene {
    copy: [f32; 4],
    target: [f32; 4],
    look: [f32; 4],
    panes: [[f32; 8]; MOST],
}

static CARD: Mutex<Weak<Mutex<Card>>> = Mutex::new(Weak::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn card() -> Result<Shared> {
    let mut one = lock(&CARD);
    if let Some(c) = one.upgrade().filter(|c| !lock(c).lost) {
        return Ok(c);
    }
    let c = Arc::new(Mutex::new(Card::new()?));
    *one = Arc::downgrade(&c);
    Ok(c)
}

fn made<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| Error::from(E_FAIL))
}

/// One of lens.hlsl's shaders.
fn compile(entry: PCSTR, model: PCSTR) -> Result<Vec<u8>> {
    const TEXT: &str = include_str!("lens.hlsl");
    // Loaded for this and let go: linked, every Z LAG Dock process would hold its 2 MB all day.
    type Compile = unsafe extern "system" fn(*const c_void, usize, PCSTR, *const c_void, *const c_void, PCSTR, PCSTR, u32, u32, *mut *mut c_void, *mut *mut c_void) -> HRESULT;
    unsafe {
        let dll = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let made = GetProcAddress(dll, s!("D3DCompile")).ok_or_else(|| Error::from(E_FAIL)).and_then(|f| {
            let f = std::mem::transmute::<unsafe extern "system" fn() -> isize, Compile>(f);
            let (mut out, mut said) = (std::ptr::null_mut(), std::ptr::null_mut());
            let r = f(TEXT.as_ptr().cast(), TEXT.len(), PCSTR::null(), std::ptr::null(), std::ptr::null(), entry, model, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut out, &mut said);
            let (out, _said) = ((!out.is_null()).then(|| ID3DBlob::from_raw(out)), (!said.is_null()).then(|| ID3DBlob::from_raw(said)));
            r.ok()?;
            let b = made(out)?;
            Ok(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec())
        });
        _ = FreeLibrary(dll);
        made
    }
}

impl Card {
    fn new() -> Result<Self> {
        let (vcode, pcode) = (compile(s!("vs"), s!("vs_4_0"))?, compile(s!("ps"), s!("ps_4_0"))?);
        unsafe {
            let (mut device, mut ctx) = (None, None);
            // (The driver's own thread out of it: passing one small drawing to another thread costs more than doing it.)
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let (device, ctx): (ID3D11Device, ID3D11DeviceContext) = (made(device)?, made(ctx)?);
            _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true); // Windows draws its pictures with it too
            let dxgi: IDXGIDevice1 = device.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            let (mut vs, mut ps, mut scene, mut sampler, mut blend) = (None, None, None, None, None);
            device.CreateVertexShader(&vcode, None, Some(&mut vs))?;
            device.CreatePixelShader(&pcode, None, Some(&mut ps))?;
            device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Scene>() as u32, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut scene))?;
            let edge = D3D11_TEXTURE_ADDRESS_CLAMP;
            device.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: edge, AddressV: edge, AddressW: edge, ..Default::default() }, Some(&mut sampler))?;
            let mut over = D3D11_BLEND_DESC::default();
            let (one, rest, add) = (D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_OP_ADD);
            over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: one, DestBlend: rest, BlendOp: add, SrcBlendAlpha: one, DestBlendAlpha: rest, BlendOpAlpha: add, RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 };
            device.CreateBlendState(&over, Some(&mut blend))?;
            Ok(Card { device, ctx, winrt, vs: made(vs)?, ps: made(ps)?, scene: made(scene)?, sampler: made(sampler)?, blend: made(blend)?, lost: false })
        }
    }

    unsafe fn draw(&self, to: &ID3D11RenderTargetView, scene: &Scene, panes: usize, behind: &ID3D11ShaderResourceView) {
        let c = &self.ctx;
        unsafe {
            c.UpdateSubresource(&self.scene, 0, None, (&raw const *scene).cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            c.ClearRenderTargetView(to, &[0.0; 4]);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: scene.target[0], Height: scene.target[1], MaxDepth: 1.0, ..Default::default() }]));
            c.OMSetBlendState(&self.blend, None, !0);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            let scene = [Some(self.scene.clone())];
            c.VSSetConstantBuffers(0, Some(&scene));
            c.PSSetConstantBuffers(0, Some(&scene));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(behind.clone())]));
            c.DrawInstanced(4, panes as u32, 0, 0);
            c.PSSetShaderResources(0, Some(&[None])); // Windows draws the next one there
        }
    }
}

impl Lens {
    /// Over what `source`, a visual on no window, shows. It draws once it has a place (`fit`) and runs.
    pub fn new(comp: &Compositor, source: &ContainerVisual, look: Look) -> Result<Self> {
        let card = card()?;
        let swap = unsafe {
            let factory: IDXGIFactory2 = lock(&card).device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: 1,
                Height: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            factory.CreateSwapChainForComposition(&lock(&card).device, &d, None)?
        };
        let brush = comp.CreateSurfaceBrushWithSurface(&unsafe { comp.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)? })?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        let scene = Scene { copy: [0.0; 4], target: [0.0; 4], look: said(look), panes: [[0.0; 8]; MOST] };
        let pic = Pic { card: card.clone(), swap, target: None, scene, panes: 0, strip: RECT::default(), last: None, frame: None, capture: None, on: false };
        Ok(Lens { pic: Arc::new(Mutex::new(pic)), card, brush, source: source.clone(), asked: Cell::new(Instant::now()) })
    }

    /// The graphics card went away: it takes a new lens. (Asked at each turn of the bar's: Windows once a second.)
    pub fn lost(&self) -> bool {
        if self.asked.get().elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.asked.set(Instant::now());
        let mut c = lock(&self.card);
        c.lost |= unsafe { c.device.GetDeviceRemovedReason() }.is_err(); // (no picture comes to say so)
        c.lost
    }

    pub fn look(&self, look: Look) {
        let mut p = lock(&self.pic);
        p.scene.look = said(look);
        p.draw();
    }

    /// The window is this big and the bar at `strip` of it, the source's size. True: another size.
    pub fn fit(&self, (w, h): (i32, i32), strip: RECT) -> bool {
        let mut p = lock(&self.pic);
        let other = p.scene.target[..2] != [w as f32, h as f32];
        if other {
            p.scene.target = [w as f32, h as f32, 0.0, 0.0];
            p.target = None;
            let card = p.card.clone();
            let c = lock(&card);
            unsafe {
                c.ctx.OMSetRenderTargets(None, None);
                _ = p.swap.ResizeBuffers(0, w as u32, h as u32, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0));
            }
        }
        if strip == p.strip && !other {
            return false;
        }
        let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
        let grown = size(strip) != size(p.strip);
        p.strip = strip;
        (p.scene.copy[2], p.scene.copy[3]) = (strip.left as f32, strip.top as f32);
        if grown {
            let old = p.capture.take();
            drop(p);
            close(old);
            self.start();
        } else {
            p.draw();
        }
        other
    }

    pub fn lay(&self, panes: &[Pane]) {
        let mut p = lock(&self.pic);
        let was = p.scene;
        let mut n = 0;
        for (to, p) in p.scene.panes.iter_mut().zip(panes.iter().filter(|p| p.o > 0.0)) {
            *to = [p.x, p.y, p.w, p.h, p.r, p.o, 0.0, 0.0];
            n += 1;
        }
        if n != p.panes || p.scene != was {
            p.panes = n;
            p.draw();
        }
    }

    /// Follow what's behind, or rest (the bar is away).
    pub fn run(&self, on: bool) {
        let old = {
            let mut p = lock(&self.pic);
            p.on = on;
            if on { None } else { p.capture.take() }
        };
        let rest = old.is_some();
        close(old);
        if rest {
            // What it saw last is old by the time the bar is back.
            let mut p = lock(&self.pic);
            p.last = None;
            if let Some(f) = p.frame.take() {
                _ = f.Close();
            }
            p.draw();
        }
        self.start();
    }

    fn start(&self) {
        let mut p = lock(&self.pic);
        let size = SizeInt32 { Width: p.strip.right - p.strip.left, Height: p.strip.bottom - p.strip.top };
        if p.on && p.capture.is_none() && size.Width > 0 && size.Height > 0 {
            p.capture = self.capture(size).ok();
        }
    }

    fn capture(&self, size: SizeInt32) -> Result<(Direct3D11CaptureFramePool, GraphicsCaptureSession)> {
        // One picture is kept here till the next comes.
        let winrt = lock(&self.card).winrt.clone();
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, FORMAT, 2, size)?;
        let session = pool.CreateCaptureSession(&GraphicsCaptureItem::CreateFromVisual(&self.source)?)?;
        _ = session.SetMinUpdateInterval(TimeSpan { Duration: PACE }); // (60 a second where it can't be said)
        let pic = Arc::downgrade(&self.pic);
        pool.FrameArrived(&TypedEventHandler::new(move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
            if let (Some(pic), Some(pool)) = (pic.upgrade(), pool.as_ref()) {
                let mut p = lock(&pic);
                while let Ok(f) = pool.TryGetNextFrame() {
                    _ = p.take(f);
                }
                p.draw();
            }
            Ok(())
        }))?;
        session.StartCapture()?;
        Ok((pool, session))
    }
}

impl Drop for Lens {
    fn drop(&mut self) {
        let (capture, frame) = {
            let mut p = lock(&self.pic);
            (p.capture.take(), p.frame.take())
        };
        close(capture);
        frame.map(|f| f.Close());
    }
}

fn said(look: Look) -> [f32; 4] {
    [look.sat, look.liquid.clamp(0.0, 1.0), look.rim.clamp(0.0, 1.0), 0.0]
}

/// (With no lock held: it waits for a picture being taken.)
fn close(capture: Option<(Direct3D11CaptureFramePool, GraphicsCaptureSession)>) {
    if let Some((pool, session)) = capture {
        _ = session.Close();
        _ = pool.Close();
    }
}

impl Pic {
    fn take(&mut self, f: Direct3D11CaptureFrame) -> Result<()> {
        let mut view = None;
        unsafe {
            let t: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            lock(&self.card).device.CreateShaderResourceView(&t, None, Some(&mut view))?;
            (self.scene.copy[0], self.scene.copy[1]) = (d.Width as f32, d.Height as f32);
        }
        self.last = view;
        if let Some(old) = self.frame.replace(f) {
            _ = old.Close();
        }
        Ok(())
    }

    fn draw(&mut self) {
        if self.scene.target[0] <= 0.0 {
            return;
        }
        let card = self.card.clone();
        let mut c = lock(&card);
        unsafe {
            if self.target.is_none() {
                let Ok(b) = self.swap.GetBuffer::<ID3D11Texture2D>(0) else { return };
                _ = c.device.CreateRenderTargetView(&b, None, Some(&mut self.target));
            }
            let Some(to) = &self.target else { return };
            match &self.last {
                Some(behind) => c.draw(to, &self.scene, self.panes, behind),
                None => c.ctx.ClearRenderTargetView(to, &[0.0; 4]),
            }
            let r = self.swap.Present(0, DXGI_PRESENT(0));
            c.lost |= r == DXGI_ERROR_DEVICE_REMOVED || r == DXGI_ERROR_DEVICE_RESET;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows compiles it when the first bar asks for the effect: a mistake in it would only be seen there.
    #[test]
    fn the_shader_compiles() {
        assert!(!compile(s!("vs"), s!("vs_4_0")).unwrap().is_empty());
        assert!(!compile(s!("ps"), s!("ps_4_0")).unwrap().is_empty());
        assert_eq!(size_of::<Scene>() % 16, 0); // what a constant buffer takes
        assert!(include_str!("lens.hlsl").contains(&format!("panes[{}]", MOST * 2)));
    }
}
