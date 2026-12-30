//! Direct3D: the device, video frames as textures, and drawing a frame into the window.

use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};

#[derive(Clone)]
pub struct Gpu {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
}
// SAFETY: D3D11 devices are free-threaded, and `new` turns on multithread protection for the context.
unsafe impl Send for Gpu {}
// SAFETY: as above.
unsafe impl Sync for Gpu {}

impl Gpu {
    /// The graphics card, or Windows' software renderer when there's none that works.
    pub fn new() -> Result<Gpu> {
        let video = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let tries = [
            (D3D_DRIVER_TYPE_HARDWARE, video),
            (D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
            (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
        ];
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
        let mut last = windows::core::Error::empty();
        for (kind, flags) in tries {
            let (mut dev, mut ctx) = (None, None);
            // SAFETY: every out pointer is a live local.
            let r = unsafe {
                D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&raw mut dev),
                    None,
                    Some(&raw mut ctx),
                )
            };
            match (r, dev, ctx) {
                (Ok(()), Some(dev), Some(ctx)) => {
                    // SAFETY: plain COM calls on the new device.
                    unsafe {
                        if let Ok(m) = ctx.cast::<ID3D11Multithread>() {
                            let _ = m.SetMultithreadProtected(true);
                        }
                        if let Ok(d) = dev.cast::<IDXGIDevice1>() {
                            let _ = d.SetMaximumFrameLatency(1);
                        }
                    }
                    return Ok(Gpu { dev, ctx });
                }
                (Err(e), ..) => last = e,
                _ => {}
            }
        }
        Err(last)
    }

    pub fn lost(&self) -> bool {
        // SAFETY: a plain COM call.
        unsafe { self.dev.GetDeviceRemovedReason().is_err() }
    }

    /// A BGRA texture's pixels.
    pub fn read(&self, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<Vec<u8>> {
        let d = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(0))
        };
        let mut t = None;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        // SAFETY: the staging texture is the size that's read, row by row at its own pitch.
        unsafe {
            self.dev.CreateTexture2D(&raw const d, None, Some(&raw mut t))?;
            let t = t.ok_or_else(windows::core::Error::empty)?;
            self.ctx.CopyResource(&t, tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&raw mut m))?;
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts(m.pData.cast::<u8>().add((y * m.RowPitch) as usize), (w * 4) as usize));
            }
            self.ctx.Unmap(&t, 0);
        }
        Ok(out)
    }
}

/// How a frame's samples become colours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colour {
    pub full_range: bool,
    /// 601, 709 or 2020; 0 for samples that are already RGB-like (GBR)
    pub matrix: u32,
    /// 0 SDR, 1 PQ, 2 HLG
    pub transfer: i32,
    pub wide: bool,
    /// brightest level, in multiples of SDR white (203 nits)
    pub peak: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub w: u32,
    pub h: u32,
    pub format: DXGI_FORMAT,
}

/// A video frame's textures. Interleaved ones go back to a pool for the next frame when dropped.
pub struct Planes {
    tex: Option<ID3D11Texture2D>,
    srv: [Option<ID3D11ShaderResourceView>; 3],
    shape: Shape,
    pool: Option<Pool>,
}
type Pool = Arc<Mutex<Vec<(Shape, ID3D11Texture2D, [Option<ID3D11ShaderResourceView>; 3])>>>;
// SAFETY: D3D11 resources and views are free-threaded.
unsafe impl Send for Planes {}
// SAFETY: as above.
unsafe impl Sync for Planes {}

impl Drop for Planes {
    fn drop(&mut self) {
        if let (Some(pool), Some(tex)) = (self.pool.take(), self.tex.take()) {
            let mut p = pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            p.retain(|x| x.0 == self.shape);
            if p.len() < 8 {
                p.push((self.shape, tex, std::mem::take(&mut self.srv)));
            }
        }
    }
}

pub struct Frame {
    pub pts: f64,
    pub dur: f64,
    planes: Planes,
    /// how many textures it's in: 1 for BGRA, 2 with the colours of YUV together, 3 with them apart
    layout: i32,
    /// the picture inside the texture: left, top, width, height
    pub crop: (u32, u32, u32, u32),
    /// chroma sites need moving a quarter sample (4:2:0 and 4:2:2)
    chroma_w: u32,
    /// scale for samples in fewer bits than 16
    bits: f32,
    pub colour: Colour,
    /// clockwise quarter turns
    pub turns: u32,
    /// shown size, with the pixel shape and rotation applied
    pub shown: (u32, u32),
}

pub struct Look {
    pub crop: (u32, u32, u32, u32),
    pub colour: Colour,
    pub turns: u32,
    pub shown: (u32, u32),
}

/// One plane of a frame in memory.
pub struct PlaneData {
    pub ptr: *const u8,
    pub stride: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone)]
pub struct Uploader {
    pub gpu: Gpu,
    pool: Pool,
}
// SAFETY: the pool only holds free-threaded D3D11 objects.
unsafe impl Send for Uploader {}

fn desc(w: u32, h: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

impl Uploader {
    pub fn new(gpu: Gpu) -> Self {
        Uploader { gpu, pool: Pool::default() }
    }

    /// A frame the graphics card decoded, copied out of the decoder's texture array.
    pub fn decoded(&self, src: &ID3D11Texture2D, index: u32, pts: f64, dur: f64, look: Look) -> Result<Frame> {
        // SAFETY: COM calls on live objects; the descriptors describe the textures they're used with.
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&raw mut d);
            let deep = d.Format != DXGI_FORMAT_NV12;
            let shape = Shape { w: d.Width, h: d.Height, format: d.Format };
            let spare = {
                let mut p = self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                p.iter().position(|x| x.0 == shape).map(|i| p.swap_remove(i))
            };
            let (tex, srv) = if let Some((_, t, s)) = spare {
                (t, s)
            } else {
                let mut t = None;
                self.gpu.dev.CreateTexture2D(&desc(d.Width, d.Height, d.Format, D3D11_BIND_SHADER_RESOURCE), None, Some(&raw mut t))?;
                let t = t.ok_or_else(windows::core::Error::empty)?;
                let (y, uv) =
                    if deep { (DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM) } else { (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM) };
                let s = [Some(self.view(&t, y)?), Some(self.view(&t, uv)?), None];
                (t, s)
            };
            self.gpu.ctx.CopySubresourceRegion(&tex, 0, 0, 0, 0, src, index, None);
            let planes = Planes { tex: Some(tex), srv, shape, pool: Some(self.pool.clone()) };
            Ok(Self::frame(planes, 2, d.Width / 2, if deep { 65535.0 / 65472.0 } else { 1.0 }, pts, dur, look))
        }
    }

    /// A frame decoded on the CPU: three planes of 8-bit samples, or `depth`-bit ones in 16.
    pub fn planar(&self, data: [PlaneData; 3], depth: u32, pts: f64, dur: f64, look: Look) -> Result<Frame> {
        let mut srv = [None, None, None];
        let deep = depth > 8;
        let format = if deep { DXGI_FORMAT_R16_UNORM } else { DXGI_FORMAT_R8_UNORM };
        for (i, p) in data.iter().enumerate() {
            let mut t = None;
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: p.ptr.cast(), SysMemPitch: p.stride, SysMemSlicePitch: 0 };
            let d = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_IMMUTABLE, ..desc(p.w, p.h, format, D3D11_BIND_SHADER_RESOURCE) };
            // SAFETY: the caller's planes hold h rows of `stride` bytes.
            unsafe { self.gpu.dev.CreateTexture2D(&raw const d, Some(&raw const init), Some(&raw mut t))? };
            srv[i] = Some(self.view(&t.ok_or_else(windows::core::Error::empty)?, format)?);
        }
        let shape = Shape { w: data[0].w, h: data[0].h, format };
        let chroma_w = if data[1].w < data[0].w { data[1].w } else { 0 };
        let bits = if deep { 65535.0 / ((1u32 << depth) - 1) as f32 } else { 1.0 };
        Ok(Self::frame(Planes { tex: None, srv, shape, pool: None }, 3, chroma_w, bits, pts, dur, look))
    }

    /// A frame that `draw` fills in, given a BGRA texture of the size.
    pub fn drawn(&self, size: (u32, u32), pts: f64, dur: f64, draw: impl FnOnce(&ID3D11Texture2D) -> Result<()>) -> Result<Frame> {
        let shape = Shape { w: size.0, h: size.1, format: DXGI_FORMAT_B8G8R8A8_UNORM };
        let spare = {
            let mut p = self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            p.iter().position(|x| x.0 == shape).map(|i| p.swap_remove(i))
        };
        let (tex, srv) = if let Some((_, t, s)) = spare {
            (t, s)
        } else {
            let mut t = None;
            let d = desc(size.0, size.1, shape.format, D3D11_BIND_SHADER_RESOURCE);
            // SAFETY: the descriptor and the out pointer are live locals.
            unsafe { self.gpu.dev.CreateTexture2D(&raw const d, None, Some(&raw mut t))? };
            let t = t.ok_or_else(windows::core::Error::empty)?;
            let s = [Some(self.view(&t, shape.format)?), None, None];
            (t, s)
        };
        draw(&tex)?;
        let planes = Planes { tex: Some(tex), srv, shape, pool: Some(self.pool.clone()) };
        let colour = Colour { full_range: true, matrix: 709, transfer: 0, wide: false, peak: 1. };
        Ok(Self::frame(planes, 1, 0, 1., pts, dur, Look { crop: (0, 0, size.0, size.1), colour, turns: 0, shown: size }))
    }

    fn frame(planes: Planes, layout: i32, chroma_w: u32, bits: f32, pts: f64, dur: f64, l: Look) -> Frame {
        Frame { pts, dur, planes, layout, crop: l.crop, chroma_w, bits, colour: l.colour, turns: l.turns, shown: l.shown }
    }

    fn view(&self, t: &ID3D11Texture2D, format: DXGI_FORMAT) -> Result<ID3D11ShaderResourceView> {
        let d = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } },
        };
        let mut v = None;
        // SAFETY: the descriptor matches a one-level 2D texture.
        unsafe { self.gpu.dev.CreateShaderResourceView(t, Some(&raw const d), Some(&raw mut v))? };
        v.ok_or_else(windows::core::Error::empty)
    }
}

/// The shader's constants, laid out as in video.hlsl.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    rows: [[f32; 4]; 3],
    crop: [f32; 4],
    rot: [f32; 4],
    chroma: [f32; 2],
    bits: f32,
    planes: i32,
    transfer: i32,
    wide: i32,
    peak: f32,
    pad: i32,
    target: [f32; 4],
}

/// The YUV to RGB matrix rows, offset last. The early first frame uses them too.
pub fn yuv_rows(c: &Colour) -> [[f32; 4]; 3] {
    let (ys, cs, yo) = if c.full_range { (1.0, 1.0, 0.0) } else { (255.0 / 219.0, 255.0 / 224.0, 16.0 / 255.0) };
    // planes in G, B, R order
    if c.matrix == 0 {
        let o = -yo * ys;
        return [[0.0, 0.0, ys, o], [ys, 0.0, 0.0, o], [0.0, ys, 0.0, o]];
    }
    let (kr, kb) = match c.matrix {
        601 => (0.299, 0.114),
        2020 => (0.2627, 0.0593),
        _ => (0.2126, 0.0722),
    };
    let kg = 1.0 - kr - kb;
    let (rv, bu) = (2.0 * (1.0 - kr) * cs, 2.0 * (1.0 - kb) * cs);
    let (gu, gv) = (-bu * kb / kg, -rv * kr / kg);
    let half = 128.0 / 255.0;
    let row = |u: f32, v: f32| [ys, u, v, -yo * ys - (u + v) * half];
    [row(0.0, rv), row(gu, gv), row(bu, 0.0)]
}

impl Frame {
    /// The BGRA texture of a frame made by `drawn`.
    pub fn texture(&self) -> Option<&ID3D11Texture2D> {
        self.planes.tex.as_ref().filter(|_| self.layout == 1)
    }

    fn constants(&self) -> Constants {
        let (tw, th) = (self.planes.shape.w as f32, self.planes.shape.h as f32);
        let (x, y, w, h) = self.crop;
        let rot = [[1., 0., 0., 1.], [0., 1., -1., 0.], [-1., 0., 0., -1.], [0., -1., 1., 0.]][self.turns as usize % 4];
        Constants {
            rows: yuv_rows(&self.colour),
            crop: [w as f32 / tw, h as f32 / th, x as f32 / tw, y as f32 / th],
            rot,
            chroma: [if self.chroma_w > 0 { 0.25 / self.chroma_w as f32 } else { 0.0 }, 0.0],
            bits: self.bits,
            planes: self.layout,
            transfer: self.colour.transfer,
            wide: i32::from(self.colour.wide),
            peak: self.colour.peak,
            pad: 0,
            target: [0.0; 4],
        }
    }
}

/// A drawing target the shaders can also read.
struct Surface {
    tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    size: (u32, u32),
}

/// How much smaller than the window the blurred copy is.
pub const BLUR_SCALE: u32 = 8;

pub struct Renderer {
    pub gpu: Gpu,
    pub swap: IDXGISwapChain1,
    /// signalled when the screen is ready for another frame; not every system has it
    pub wait: Option<HANDLE>,
    vs: ID3D11VertexShader,
    ps: [ID3D11PixelShader; 3],
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    rtv: Option<ID3D11RenderTargetView>,
    blur: Option<[Surface; 2]>,
    pub size: (u32, u32),
}

const VIDEO: &[u8] = include_bytes!("video.hlsl");

const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// A compiled shader: the one build.rs made, or compiled now from `src` by a build made on Linux.
pub fn shader(cso: &[u8], src: &[u8], entry: &str, target: &str) -> Vec<u8> {
    if !cso.is_empty() {
        return cso.to_vec();
    }
    let (e, t) = (format!("{entry}\0"), format!("{target}\0"));
    let (mut code, mut err) = (None, None);
    // SAFETY: the source and names outlive the call, and the blobs are read within their own size.
    unsafe {
        let pc = windows::core::PCSTR;
        let _ = D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            pc(std::ptr::null()),
            None,
            None,
            pc(e.as_ptr()),
            pc(t.as_ptr()),
            0,
            0,
            &raw mut code,
            Some(&raw mut err),
        );
        let bytes = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec();
        match code {
            Some(c) => bytes(&c),
            None => panic!("{entry}: {}", err.map_or_else(String::new, |b| String::from_utf8_lossy(&bytes(&b)).into_owned())),
        }
    }
}

impl Renderer {
    pub fn new(gpu: Gpu, hwnd: HWND, size: (u32, u32)) -> Result<Renderer> {
        // SAFETY: COM calls on live objects with descriptors that outlive them.
        unsafe {
            let factory: IDXGIFactory2 = gpu.dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0.max(1),
                Height: size.1.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: SWAP_FLAGS.0 as u32,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForHwnd(&gpu.dev, hwnd, &raw const d, None, None)?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            let wait = swap.cast::<IDXGISwapChain2>().ok().and_then(|s| {
                s.SetMaximumFrameLatency(1).ok()?;
                Some(s.GetFrameLatencyWaitableObject()).filter(|h| !h.is_invalid())
            });
            let mut vs = None;
            gpu.dev.CreateVertexShader(
                &shader(include_bytes!(concat!(env!("OUT_DIR"), "/vs.cso")), VIDEO, "vs", "vs_4_0"),
                None,
                Some(&raw mut vs),
            )?;
            let pixel = |cso: &[u8], entry| {
                let mut ps = None;
                gpu.dev.CreatePixelShader(&shader(cso, VIDEO, entry, "ps_4_0"), None, Some(&raw mut ps))?;
                ps.ok_or_else(windows::core::Error::empty)
            };
            let ps = [
                pixel(include_bytes!(concat!(env!("OUT_DIR"), "/ps.cso")), "ps")?,
                pixel(include_bytes!(concat!(env!("OUT_DIR"), "/ps_small.cso")), "ps_small")?,
                pixel(include_bytes!(concat!(env!("OUT_DIR"), "/ps_blur.cso")), "ps_blur")?,
            ];
            let mut cb = None;
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Constants>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            gpu.dev.CreateBuffer(&raw const bd, None, Some(&raw mut cb))?;
            let mut sampler = None;
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            gpu.dev.CreateSamplerState(&raw const sd, Some(&raw mut sampler))?;
            let none = windows::core::Error::empty;
            Ok(Renderer {
                swap,
                wait,
                vs: vs.ok_or_else(none)?,
                ps,
                cb: cb.ok_or_else(none)?,
                sampler: sampler.ok_or_else(none)?,
                rtv: None,
                blur: None,
                size,
                gpu,
            })
        }
    }

    /// Resizes the window's buffers. Anything else holding them must have let go first.
    pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        self.rtv = None;
        self.blur = None;
        self.size = size;
        // SAFETY: this renderer's view of the buffers was just dropped.
        unsafe {
            self.gpu.ctx.ClearState();
            self.gpu.ctx.Flush();
            self.swap.ResizeBuffers(0, size.0.max(1), size.1.max(1), DXGI_FORMAT_UNKNOWN, SWAP_FLAGS)
        }
    }

    fn surface(&self, w: u32, h: u32) -> Result<Surface> {
        let (mut t, mut r, mut s) = (None, None, None);
        // SAFETY: COM calls on live objects.
        unsafe {
            let bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
            self.gpu.dev.CreateTexture2D(&desc(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, bind), None, Some(&raw mut t))?;
            let tex: ID3D11Texture2D = t.ok_or_else(windows::core::Error::empty)?;
            self.gpu.dev.CreateRenderTargetView(&tex, None, Some(&raw mut r))?;
            self.gpu.dev.CreateShaderResourceView(&tex, None, Some(&raw mut s))?;
            let none = windows::core::Error::empty;
            Ok(Surface { tex, rtv: r.ok_or_else(none)?, srv: s.ok_or_else(none)?, size: (w, h) })
        }
    }

    /// Runs one full-viewport pass. `at` is the viewport in pixels.
    fn pass(
        &self,
        rtv: &ID3D11RenderTargetView,
        clear: bool,
        at: (f32, f32, f32, f32),
        ps: usize,
        c: &Constants,
        srv: &[Option<ID3D11ShaderResourceView>; 3],
    ) {
        let x = &self.gpu.ctx;
        // SAFETY: COM calls on live objects; the constants are the size of the buffer.
        unsafe {
            x.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            if clear {
                x.ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 1.0]);
            }
            let vp = D3D11_VIEWPORT { TopLeftX: at.0, TopLeftY: at.1, Width: at.2, Height: at.3, MinDepth: 0.0, MaxDepth: 1.0 };
            x.RSSetViewports(Some(&[vp]));
            x.RSSetState(None);
            x.OMSetBlendState(None, None, u32::MAX);
            x.OMSetDepthStencilState(None, 0);
            x.UpdateSubresource(&self.cb, 0, None, std::ptr::from_ref(c).cast(), 0, 0);
            x.IASetInputLayout(None);
            x.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            x.VSSetShader(&self.vs, None);
            x.GSSetShader(None, None);
            x.PSSetShader(&self.ps[ps], None);
            x.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            x.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            x.PSSetShaderResources(0, Some(srv));
            x.Draw(3, 0);
            x.PSSetShaderResources(0, Some(&[None, None, None]));
        }
    }

    /// Clears the window and draws the frame in its box (pixels).
    pub fn draw(&mut self, frame: Option<&Frame>, at: (i32, i32, u32, u32)) -> Result<()> {
        if self.rtv.is_none() {
            // SAFETY: COM calls on live objects.
            unsafe {
                let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.gpu.dev.CreateRenderTargetView(&back, None, Some(&raw mut self.rtv))?;
            }
        }
        let rtv = self.rtv.as_ref().ok_or_else(windows::core::Error::empty)?;
        if let Some(f) = frame {
            self.pass(rtv, true, (at.0 as f32, at.1 as f32, at.2 as f32, at.3 as f32), 0, &f.constants(), &f.planes.srv);
        } else {
            // SAFETY: COM calls on live objects.
            unsafe {
                self.gpu.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                self.gpu.ctx.ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 1.0]);
            }
        }
        Ok(())
    }

    /// The window's back buffer, once `draw` has run.
    pub fn target(&self) -> Option<&ID3D11RenderTargetView> {
        self.rtv.as_ref()
    }

    /// The small blurred copy, once `blurred` has run.
    pub fn blur_view(&self) -> Option<ID3D11ShaderResourceView> {
        self.blur.as_ref().map(|b| b[0].srv.clone())
    }

    /// Makes the small blurred copy of the picture. Returns its texture.
    pub fn blurred(&mut self, frame: Option<&Frame>, at: (i32, i32, u32, u32)) -> Result<ID3D11Texture2D> {
        let size = (self.size.0.div_ceil(BLUR_SCALE).max(1), self.size.1.div_ceil(BLUR_SCALE).max(1));
        if self.blur.as_ref().is_none_or(|b| b[0].size != size) {
            self.blur = Some([self.surface(size.0, size.1)?, self.surface(size.0, size.1)?]);
        }
        let b = self.blur.as_ref().ok_or_else(windows::core::Error::empty)?;
        let k = BLUR_SCALE as f32;
        let Some(f) = frame else {
            // SAFETY: a plain COM call.
            unsafe { self.gpu.ctx.ClearRenderTargetView(&b[0].rtv, &[0.0, 0.0, 0.0, 1.0]) };
            return Ok(b[0].tex.clone());
        };
        let mut c = f.constants();
        c.target = [k / at.2 as f32, k / at.3 as f32, 0.0, 0.0];
        self.pass(&b[0].rtv, true, (at.0 as f32 / k, at.1 as f32 / k, at.2 as f32 / k, at.3 as f32 / k), 1, &c, &f.planes.srv);
        let full = (0.0, 0.0, size.0 as f32, size.1 as f32);
        c.target = [0.0, 0.0, 1.0 / size.0 as f32, 0.0];
        self.pass(&b[1].rtv, false, full, 2, &c, &[Some(b[0].srv.clone()), None, None]);
        c.target = [0.0, 0.0, 0.0, 1.0 / size.1 as f32];
        self.pass(&b[0].rtv, false, full, 2, &c, &[Some(b[1].srv.clone()), None, None]);
        Ok(b[0].tex.clone())
    }

    /// The frame as BGRA pixels, `w`×`h`.
    pub fn capture(&self, f: &Frame, w: u32, h: u32) -> Result<Vec<u8>> {
        let s = self.surface(w, h)?;
        let mut c = f.constants();
        c.target = [f.shown.0 as f32 / w as f32 / f.shown.0 as f32, f.shown.1 as f32 / h as f32 / f.shown.1 as f32, 0.0, 0.0];
        let ps = usize::from(w < f.shown.0);
        self.pass(&s.rtv, true, (0.0, 0.0, w as f32, h as f32), ps, &c, &f.planes.srv);
        self.gpu.read(&s.tex, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: Colour, y: f32, u: f32, v: f32) -> [i32; 3] {
        yuv_rows(&c).map(|r| ((r[0] * y / 255.0 + r[1] * u / 255.0 + r[2] * v / 255.0 + r[3]) * 255.0).round() as i32)
    }

    #[test]
    fn a_video_and_a_recording_of_one_size_have_their_own_textures() {
        let up = Uploader::new(Gpu::new().unwrap());
        let size = (64, 32);
        let mut card = None;
        // SAFETY: the descriptor and the out pointer are live locals.
        unsafe {
            up.gpu.dev.CreateTexture2D(&desc(64, 32, DXGI_FORMAT_NV12, D3D11_BIND_SHADER_RESOURCE), None, Some(&raw mut card)).unwrap()
        };
        let card = card.unwrap();
        let colour = Colour { full_range: false, matrix: 709, transfer: 0, wide: false, peak: 1.0 };
        let video = || up.decoded(&card, 0, 0., 0., Look { crop: (0, 0, 64, 32), colour, turns: 0, shown: size }).unwrap();
        let recording = || up.drawn(size, 0., 0., |_| Ok(())).unwrap();
        let format = |f: &Frame| {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: a live texture and a live local.
            unsafe { f.planes.tex.as_ref().unwrap().GetDesc(&raw mut d) };
            d.Format
        };
        // each goes back to the pool before the next
        assert_eq!(format(&recording()), DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(format(&video()), DXGI_FORMAT_NV12);
        assert_eq!(format(&recording()), DXGI_FORMAT_B8G8R8A8_UNORM);
    }

    #[test]
    fn video_levels_reach_black_and_white() {
        let c = Colour { full_range: false, matrix: 709, transfer: 0, wide: false, peak: 1.0 };
        assert_eq!(rgb(c, 16., 128., 128.), [0, 0, 0]);
        assert_eq!(rgb(c, 235., 128., 128.), [255, 255, 255]);
        // BT.709 red is Y 63, U 102, V 240
        let r = rgb(c, 63., 102., 240.);
        assert!((r[0] - 255).abs() <= 2 && r[1].abs() <= 2 && r[2].abs() <= 2, "{r:?}");
        assert_eq!(rgb(Colour { full_range: true, ..c }, 255., 128., 128.), [255, 255, 255]);
    }
}
