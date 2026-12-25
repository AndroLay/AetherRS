//! Drawing for the live wallpaper: one small program on the graphics card for the scenes, and video frames that go straight
//! from the video chip to the screen. Nothing of either passes through the processor.

use windows::core::{s, Interface, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;

use crate::media::engine::Engine;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Now {
    pub size: [f32; 2],
    pub time: f32,
    pub hour: f32,
    pub scene: f32,
    pub pad: [f32; 3],
}

pub struct Gpu {
    pub dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    now: ID3D11Buffer,
}

fn compiled(entry: PCSTR, kind: PCSTR) -> windows::core::Result<Vec<u8>> {
    const TEXT: &str = include_str!("scenes.hlsl");
    // While drawing them: another file, without building everything again.
    #[cfg(debug_assertions)]
    let read = std::env::var_os("AETHER_SCENES").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| TEXT.into());
    #[cfg(debug_assertions)]
    let text = read.as_str();
    #[cfg(not(debug_assertions))]
    let text = TEXT;
    let (mut code, mut said) = (None::<ID3DBlob>, None::<ID3DBlob>);
    // SAFETY: the text lives for the call; the result is copied before its object goes.
    unsafe {
        let r = D3DCompile(text.as_ptr().cast(), text.len(), s!("scenes"), None, None, entry, kind, 0, 0, &mut code, Some(&mut said));
        if let (Err(_), Some(b)) = (&r, &said) {
            let t = std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize());
            crate::log::log(&format!("live wallpaper: {}", String::from_utf8_lossy(t).lines().next().unwrap_or("")));
        }
        r?;
        let b = code.ok_or_else(windows::core::Error::empty)?;
        Ok(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec())
    }
}

impl Gpu {
    pub fn new() -> windows::core::Result<Self> {
        Self::new_with_latency(1)
    }

    pub fn new_with_latency(max_latency: u32) -> windows::core::Result<Self> {
        let mut last = windows::core::Error::empty();
        for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            // Without the video part on drivers that don't have it.
            for flags in [D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_CREATE_DEVICE_BGRA_SUPPORT] {
                let (mut dev, mut ctx) = (None, None);
                // SAFETY: both results are locals.
                match unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)) } {
                    Ok(()) => {
                        if let (Some(dev), Some(ctx)) = (dev, ctx) {
                            return Self::with(dev, ctx, max_latency.clamp(1, 3));
                        }
                    }
                    Err(e) => last = e,
                }
            }
        }
        Err(last)
    }

    fn with(dev: ID3D11Device, ctx: ID3D11DeviceContext, max_latency: u32) -> windows::core::Result<Self> {
        // SAFETY: objects of one device, used on this thread; the video engine gets its own protected access.
        unsafe {
            if let Ok(m) = dev.cast::<ID3D11Multithread>() {
                let _ = m.SetMultithreadProtected(true);
            }
            if let Ok(d) = dev.cast::<IDXGIDevice1>() {
                let _ = d.SetGPUThreadPriority(-7); // everything else on the card goes first
                let _ = d.SetMaximumFrameLatency(max_latency);
            }
            let (v, p) = (compiled(s!("vs"), s!("vs_4_0"))?, compiled(s!("ps"), s!("ps_4_0"))?);
            let (mut vs, mut ps, mut now) = (None, None, None);
            dev.CreateVertexShader(&v, None, Some(&mut vs))?;
            dev.CreatePixelShader(&p, None, Some(&mut ps))?;
            let d = D3D11_BUFFER_DESC {
                ByteWidth: std::mem::size_of::<Now>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            dev.CreateBuffer(&d, None, Some(&mut now))?;
            let none = windows::core::Error::empty;
            Ok(Self { vs: vs.ok_or_else(none)?, ps: ps.ok_or_else(none)?, now: now.ok_or_else(none)?, dev, ctx })
        }
    }

    /// Draw a scene into a picture of this size.
    fn scene(&self, to: &ID3D11RenderTargetView, w: u32, h: u32, now: Now) {
        let now = Now { size: [w as f32, h as f32], ..now };
        // SAFETY: the structure has the size of the buffer; everything belongs to this device.
        unsafe {
            let c = &self.ctx;
            c.UpdateSubresource(&self.now, 0, None, (&raw const now).cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.now.clone())]));
            c.Draw(3, 0);
            c.OMSetRenderTargets(None, None);
        }
    }

    /// Standing still: drop bound pipeline references, flush deferred frees, and ask DXGI to trim caches.
    pub fn slim(&self) {
        // SAFETY: plain calls on our own device.
        unsafe {
            self.ctx.OMSetRenderTargets(None, None);
            self.ctx.ClearState();
            self.ctx.Flush();
            if let Ok(d) = self.dev.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    /// Return freed pages to Windows after releasing the video decoder or tearing down surfaces.
    pub fn trim_working_set() {
        use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: trimming our own process working set is always safe.
        unsafe {
            let _ = K32EmptyWorkingSet(GetCurrentProcess());
        }
    }

    pub fn lost(&self) -> bool {
        // SAFETY: plain question.
        unsafe { self.dev.GetDeviceRemovedReason() }.is_err()
    }

    /// A scene as pixels (blue, green, red, nothing), for looking at it without a desktop.
    pub fn picture(&self, w: u32, h: u32, now: Now) -> windows::core::Result<Vec<u8>> {
        self.pixels(w, h, |_, view| {
            self.scene(view, w, h, now);
            Ok(())
        })
    }

    /// The same of the video's current frame.
    pub fn video_picture(&self, e: &Engine, w: u32, h: u32) -> windows::core::Result<Vec<u8>> {
        let part = e.video_size().map_or((0.0, 0.0, 1.0, 1.0), |(vw, vh)| super::rest::fill(vw, vh, w, h));
        self.pixels(w, h, |tex, _| {
            let ok = e.transfer_part(tex, part, RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 });
            if ok { Ok(()) } else { Err(windows::core::Error::empty()) }
        })
    }

    fn pixels(&self, w: u32, h: u32, draw: impl FnOnce(&ID3D11Texture2D, &ID3D11RenderTargetView) -> windows::core::Result<()>) -> windows::core::Result<Vec<u8>> {
        let mut d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let none = windows::core::Error::empty;
        // SAFETY: the copy is read row by row within what was mapped.
        unsafe {
            let (mut tex, mut copy, mut view) = (None, None, None);
            self.dev.CreateTexture2D(&d, None, Some(&mut tex))?;
            (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            self.dev.CreateTexture2D(&d, None, Some(&mut copy))?;
            let (tex, copy): (ID3D11Texture2D, ID3D11Texture2D) = (tex.ok_or_else(none)?, copy.ok_or_else(none)?);
            self.dev.CreateRenderTargetView(&tex, None, Some(&mut view))?;
            draw(&tex, &view.ok_or_else(none)?)?;
            self.ctx.CopyResource(&copy, &tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row_bytes = w as usize * 4;
            let mut out = Vec::with_capacity(row_bytes * h as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize), row_bytes));
            }
            self.ctx.Unmap(&copy, 0);
            Ok(out)
        }
    }
}

/// One screen's picture.
pub struct Surface {
    chain: IDXGISwapChain1,
    back: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    w: u32,
    h: u32,
}

impl Surface {
    /// `w` x `h` is the size of the picture; the desktop stretches it over the window.
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32) -> windows::core::Result<Self> {
        let (w, h) = (w.max(8), h.max(8));
        let d = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        // SAFETY: the window belongs to this thread and lives longer than its surface.
        unsafe {
            let f: IDXGIFactory2 = gpu.dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain = f.CreateSwapChainForHwnd(&gpu.dev, hwnd, &d, None, None)?;
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            gpu.dev.CreateRenderTargetView(&back, None, Some(&mut view))?;
            Ok(Self { chain, back, view: view.ok_or_else(windows::core::Error::empty)?, w, h })
        }
    }

    pub fn scene(&self, gpu: &Gpu, now: Now) -> bool {
        gpu.scene(&self.view, self.w, self.h, now);
        self.show()
    }

    /// The video's current frame, cut so that it fills the screen.
    pub fn video(&self, e: &Engine) -> bool {
        let part = e.video_size().map_or((0.0, 0.0, 1.0, 1.0), |(w, h)| super::rest::fill(w, h, self.w, self.h));
        e.transfer_part(&self.back, part, RECT { left: 0, top: 0, right: self.w as i32, bottom: self.h as i32 }) && self.show()
    }

    fn show(&self) -> bool {
        // SAFETY: our own chain. It does not wait for the screen; the caller keeps the pace.
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)) }.is_ok()
    }
}
