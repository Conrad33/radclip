//! Draws a `Picture` with Direct3D 11 into a texture, which is then a frame like a video's.

use super::assets::{Assets, SIDE};
use super::cache::Got;
use super::scene::{Camera, Eye, Mesh, Picture, Placed, Vertex, painter};
use crate::gpu::{Gpu, shader};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Error, PCSTR, Result, s};

/// How much of what's ahead fits in the picture: at a distance of this, something as high as half of it.
const FOCAL: f32 = 840. / 198.;
const NEAR: f32 = 48.;
/// Textures that fit in the array, by number.
const TEXTURES: u32 = 256;
const MIPS: u32 = 8;
/// Drop meshes from the graphics card once they've gone this many pictures without being drawn.
const FORGET: u64 = 600;
/// A shadow's size east and north in tiles, how dark it is, and how it's kept above bumps in the ground.
const SHADOW: (f32, f32, u8) = (0.48, 0.38, 100);
const SHADOW_LIFT: f32 = 24.;

const HLSL: &[u8] = include_bytes!("scene.hlsl");

#[repr(C)]
struct EyeConstants {
    turn: [f32; 4],
    distance: f32,
    near: f32,
    scale: [f32; 2],
}

/// What's drawn into, for one size of picture.
struct Target {
    size: (u32, u32),
    samples: u32,
    colour: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
}

struct Stored {
    buffer: ID3D11Buffer,
    count: u32,
    used: u64,
}

pub struct Painter {
    gpu: Gpu,
    /// records what to draw, so the window's drawing isn't held up
    ctx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    depth_ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    eye: ID3D11Buffer,
    place: ID3D11Buffer,
    flow: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    /// writes depth, and only tests it
    depth: [ID3D11DepthStencilState; 2],
    blend: ID3D11BlendState,
    /// changes no colours
    blank: ID3D11BlendState,
    textures: ID3D11Texture2D,
    textures_view: ID3D11ShaderResourceView,
    /// which are in the array, with how they move; `None` for ones that don't exist
    loaded: HashMap<u32, Option<[f32; 2]>>,
    target: Option<Target>,
    meshes: HashMap<u64, Stored>,
    /// holds what moves, made again for each picture
    moving: Option<(ID3D11Buffer, usize)>,
    pictures: u64,
}
// SAFETY: D3D11 objects are free-threaded except the context, which only its owner uses.
unsafe impl Send for Painter {}

/// A run of triangles in the moving buffer.
type Run = std::ops::Range<u32>;

fn made<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(Error::empty)
}

fn constants(gpu: &Gpu, size: usize) -> Result<ID3D11Buffer> {
    let d = D3D11_BUFFER_DESC {
        ByteWidth: size as u32,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        ..Default::default()
    };
    let mut b = None;
    // SAFETY: the descriptor and the out pointer are live locals.
    unsafe { gpu.dev.CreateBuffer(&raw const d, None, Some(&raw mut b))? };
    made(b)
}

fn texture(gpu: &Gpu, d: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
    let mut t = None;
    // SAFETY: the descriptor and the out pointer are live.
    unsafe { gpu.dev.CreateTexture2D(&raw const *d, None, Some(&raw mut t))? };
    made(t)
}

impl Painter {
    pub fn new(gpu: Gpu) -> Result<Self> {
        let vs_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/scene_vs.cso")), HLSL, "scene_vs", "vs_4_0");
        let ps_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/scene_ps.cso")), HLSL, "scene_ps", "ps_4_0");
        let depth_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/scene_depth.cso")), HLSL, "scene_depth", "ps_4_0");
        let element = |name: PCSTR, index, format, at| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: index,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: at,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let elements = [
            element(s!("POSITION"), 0, DXGI_FORMAT_R32G32B32_FLOAT, 0),
            element(s!("COLOR"), 0, DXGI_FORMAT_R8G8B8A8_UNORM, 12),
            element(s!("TEXCOORD"), 0, DXGI_FORMAT_R32G32_FLOAT, 16),
            element(s!("TEXCOORD"), 1, DXGI_FORMAT_R32_UINT, 24),
            element(s!("TEXCOORD"), 2, DXGI_FORMAT_R32_FLOAT, 28),
        ];
        let sampler = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_ANISOTROPIC,
            AddressU: D3D11_TEXTURE_ADDRESS_WRAP,
            AddressV: D3D11_TEXTURE_ADDRESS_WRAP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MaxAnisotropy: 8,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let raster = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_BACK,
            FrontCounterClockwise: true.into(),
            DepthClipEnable: true.into(),
            MultisampleEnable: true.into(),
            ..Default::default()
        };
        let depth = |write| D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: write,
            DepthFunc: D3D11_COMPARISON_GREATER_EQUAL,
            ..Default::default()
        };
        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let blank = D3D11_BLEND_DESC::default();
        let textures = texture(
            &gpu,
            &D3D11_TEXTURE2D_DESC {
                Width: SIDE as u32,
                Height: SIDE as u32,
                MipLevels: MIPS,
                ArraySize: TEXTURES,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            },
        )?;
        let depth = [depth(D3D11_DEPTH_WRITE_MASK_ALL), depth(D3D11_DEPTH_WRITE_MASK_ZERO)];
        let (mut ctx, mut vs, mut ps, mut depth_ps, mut layout) = (None, None, None, None, None);
        let (mut samp, mut rast, mut write, mut test, mut mix, mut none, mut view) = (None, None, None, None, None, None, None);
        // SAFETY: COM calls on a live device; every descriptor, slice and out pointer outlives its call.
        unsafe {
            gpu.dev.CreateDeferredContext(0, Some(&raw mut ctx))?;
            gpu.dev.CreateVertexShader(&vs_code, None, Some(&raw mut vs))?;
            gpu.dev.CreatePixelShader(&ps_code, None, Some(&raw mut ps))?;
            gpu.dev.CreatePixelShader(&depth_code, None, Some(&raw mut depth_ps))?;
            gpu.dev.CreateInputLayout(&elements, &vs_code, Some(&raw mut layout))?;
            gpu.dev.CreateSamplerState(&raw const sampler, Some(&raw mut samp))?;
            gpu.dev.CreateRasterizerState(&raw const raster, Some(&raw mut rast))?;
            gpu.dev.CreateDepthStencilState(&raw const depth[0], Some(&raw mut write))?;
            gpu.dev.CreateDepthStencilState(&raw const depth[1], Some(&raw mut test))?;
            gpu.dev.CreateBlendState(&raw const blend, Some(&raw mut mix))?;
            gpu.dev.CreateBlendState(&raw const blank, Some(&raw mut none))?;
            gpu.dev.CreateShaderResourceView(&textures, None, Some(&raw mut view))?;
        }
        Ok(Self {
            ctx: made(ctx)?,
            vs: made(vs)?,
            ps: made(ps)?,
            depth_ps: made(depth_ps)?,
            layout: made(layout)?,
            eye: constants(&gpu, size_of::<EyeConstants>())?,
            place: constants(&gpu, 16)?,
            flow: constants(&gpu, 16 * TEXTURES as usize)?,
            sampler: made(samp)?,
            raster: made(rast)?,
            depth: [made(write)?, made(test)?],
            blend: made(mix)?,
            blank: made(none)?,
            textures,
            textures_view: made(view)?,
            loaded: HashMap::new(),
            target: None,
            meshes: HashMap::new(),
            moving: None,
            pictures: 0,
            gpu,
        })
    }

    pub fn is_on(&self, gpu: &Gpu) -> bool {
        self.gpu.dev == gpu.dev
    }

    /// Puts the textures a picture needs in the array. Returns whether some aren't here yet.
    fn load_textures(&mut self, need: HashSet<u32>, assets: &mut Assets) -> bool {
        let mut later = false;
        for t in need.into_iter().map(|t| t - 1).filter(|t| *t < TEXTURES) {
            if self.loaded.contains_key(&t) {
                continue;
            }
            let flow = match assets.texture(t as i32) {
                Got::Here(tex) => {
                    for (mip, pixels) in smaller(&tex.pixels).iter().enumerate() {
                        let row = (SIDE >> mip) * 4;
                        // SAFETY: the pixels are as many as the mip has, in rows of that many bytes.
                        unsafe {
                            let at = mip as u32 + t * MIPS;
                            self.ctx.UpdateSubresource(&self.textures, at, None, pixels.as_ptr().cast(), row as u32, 0);
                        }
                    }
                    Some(tex.flow)
                }
                Got::Later => {
                    later = true;
                    continue;
                }
                Got::Never => None,
            };
            self.loaded.insert(t, flow);
        }
        later
    }

    fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return Ok(());
        }
        self.target = None;
        // SAFETY: a COM call that only fills in a local.
        let fine = |f| unsafe { self.gpu.dev.CheckMultisampleQualityLevels(f, 4) }.is_ok_and(|q| q > 0);
        let samples = if fine(DXGI_FORMAT_B8G8R8A8_UNORM) && fine(DXGI_FORMAT_D32_FLOAT) { 4 } else { 1 };
        let desc = |format, bind: D3D11_BIND_FLAG| D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: samples, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind.0 as u32,
            ..Default::default()
        };
        let colour = texture(&self.gpu, &desc(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET))?;
        let depth = texture(&self.gpu, &desc(DXGI_FORMAT_D32_FLOAT, D3D11_BIND_DEPTH_STENCIL))?;
        let (mut view, mut depth_view) = (None, None);
        // SAFETY: the textures were made to be drawn into, and the out pointers are live.
        unsafe {
            self.gpu.dev.CreateRenderTargetView(&colour, None, Some(&raw mut view))?;
            self.gpu.dev.CreateDepthStencilView(&depth, None, Some(&raw mut depth_view))?;
        }
        self.target = Some(Target { size, samples, colour, view: made(view)?, depth: made(depth_view)? });
        Ok(())
    }

    /// Draws into `to`, a texture of the same size in BGRA. Returns whether something isn't here yet.
    pub fn draw(&mut self, p: &Picture, camera: &Camera, assets: &mut Assets, to: &ID3D11Texture2D, size: (u32, u32)) -> Result<bool> {
        self.pictures += 1;
        self.resize(size)?;
        let later = self.load_textures(p.textures(), assets) || p.partial;
        let eye = Eye::new(camera);

        let mut moving = vec![];
        let mut run = |add: &mut dyn FnMut(&mut Vec<Vertex>)| {
            let from = moving.len() as u32;
            add(&mut moving);
            from..moving.len() as u32
        };
        let focus = p.focus;
        let floor = run(&mut |out| moved(out, &p.floor, focus));
        let under = run(&mut |out| moved(out, &p.under, focus));
        let things = run(&mut |out| moved(out, &p.things, focus));
        let shadows = run(&mut |out| p.people.iter().for_each(|p| shadow(out, from_focus(p, focus))));
        let people: Vec<Run> = p.people.iter().map(|p| run(&mut |out| person(out, p, focus, &eye))).collect();
        let clear = run(&mut |out| see_through(out, p, &eye));
        self.fill(&moving)?;

        let (tex, view, depth, samples) = {
            let t = self.target.as_ref().ok_or_else(Error::empty)?;
            (t.colour.clone(), t.view.clone(), t.depth.clone(), t.samples)
        };
        let (w, h) = (size.0 as f32, size.1 as f32);
        let constants = EyeConstants {
            turn: [eye.sin_yaw, eye.cos_yaw, eye.sin_pitch, eye.cos_pitch],
            distance: eye.distance,
            near: NEAR,
            scale: [FOCAL * h / w, FOCAL],
        };
        let mut flow = vec![[0f32; 4]; TEXTURES as usize];
        for (t, by) in self.loaded.iter().filter_map(|(t, f)| Some((*t, (*f)?))) {
            let along = |v: f32| (f64::from(v) * p.tick).rem_euclid(1.) as f32;
            flow[t as usize] = [along(by[0]), along(by[1]), 0., 0.];
        }
        // the game's colours are brightened when they're drawn, the sky with them
        let sky = p.sky.map(|c| (f32::from(c) / 255.).powf(0.8));
        let viewport = D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1., ..Default::default() };
        let c = self.ctx.clone();
        // SAFETY: the context is only used here, every object it's given is alive until the commands have
        // been handed over, and the sizes of what's copied are those of the buffers it goes to.
        unsafe {
            c.UpdateSubresource(&self.eye, 0, None, (&raw const constants).cast(), 0, 0);
            c.UpdateSubresource(&self.flow, 0, None, flow.as_ptr().cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(view.clone())]), &depth);
            c.ClearRenderTargetView(&view, &[sky[0], sky[1], sky[2], 1.]);
            c.ClearDepthStencilView(&depth, D3D11_CLEAR_DEPTH.0, 0., 0);
            c.RSSetViewports(Some(&[viewport]));
            c.RSSetState(&self.raster);
            c.IASetInputLayout(&self.layout);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.eye.clone()), Some(self.place.clone()), Some(self.flow.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(self.textures_view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        }
        self.state(true, None);
        for (list, run) in [(&p.floor, floor), (&p.under, under), (&p.things, things)] {
            self.run(run);
            self.stored(list, focus)?;
        }
        self.state(false, Some(&self.blend));
        self.run(shadows);
        for r in people {
            self.state(false, Some(&self.blend));
            self.run(r.clone());
            // it was drawn in its own order: now what's behind it is known
            self.state(true, Some(&self.blank));
            // SAFETY: the shader is alive.
            unsafe { self.ctx.PSSetShader(&self.depth_ps, None) };
            self.run(r);
            // SAFETY: as above.
            unsafe { self.ctx.PSSetShader(&self.ps, None) };
        }
        self.state(false, Some(&self.blend));
        self.run(clear);

        let mut list = None;
        // SAFETY: `to` is the caller's, of the same size and format; the list is played once, on the
        // device's own context, which is protected for use from several threads.
        unsafe {
            if samples > 1 {
                c.ResolveSubresource(to, 0, &tex, 0, DXGI_FORMAT_B8G8R8A8_UNORM);
            } else {
                c.CopyResource(to, &tex);
            }
            c.FinishCommandList(false, Some(&raw mut list))?;
            self.gpu.ctx.ExecuteCommandList(&made(list)?, true);
        }
        let now = self.pictures;
        self.meshes.retain(|_, m| now - m.used < FORGET);
        Ok(later)
    }

    /// Copies what moves to the graphics card.
    fn fill(&mut self, all: &[Vertex]) -> Result<()> {
        if self.moving.as_ref().is_none_or(|m| m.1 < all.len()) {
            let room = all.len().next_power_of_two().max(4096);
            let d = D3D11_BUFFER_DESC {
                ByteWidth: (room * size_of::<Vertex>()) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut b = None;
            // SAFETY: the descriptor and the out pointer are live locals.
            unsafe { self.gpu.dev.CreateBuffer(&raw const d, None, Some(&raw mut b))? };
            self.moving = Some((made(b)?, room));
        }
        let Some((buffer, _)) = &self.moving else { return Ok(()) };
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the buffer has room for `all`, and is unmapped before it's used.
        unsafe {
            self.ctx.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut m))?;
            std::ptr::copy_nonoverlapping(all.as_ptr(), m.pData.cast::<Vertex>(), all.len());
            self.ctx.Unmap(buffer, 0);
        }
        Ok(())
    }

    fn state(&self, write: bool, blend: Option<&ID3D11BlendState>) {
        // SAFETY: the states are alive.
        unsafe {
            self.ctx.OMSetDepthStencilState(&self.depth[usize::from(!write)], 0);
            self.ctx.OMSetBlendState(blend, None, u32::MAX);
        }
    }

    fn vertices(&self, buffer: &ID3D11Buffer, at: [f32; 4]) {
        let (stride, offset, bound) = (size_of::<Vertex>() as u32, 0, Some(buffer.clone()));
        // SAFETY: the buffer holds vertices of that size, and `at` is as long as the constants.
        unsafe {
            self.ctx.UpdateSubresource(&self.place, 0, None, at.as_ptr().cast(), 0, 0);
            self.ctx.IASetVertexBuffers(0, 1, Some(&raw const bound), Some(&raw const stride), Some(&raw const offset));
        }
    }

    /// Draws triangles that move.
    fn run(&self, r: Run) {
        if let Some((buffer, _)) = self.moving.as_ref().filter(|_| !r.is_empty()) {
            self.vertices(buffer, [0.; 4]);
            // SAFETY: the run is within what `fill` copied.
            unsafe { self.ctx.Draw(r.len() as u32, r.start) };
        }
    }

    /// Draws meshes that don't move, from the graphics card's memory.
    fn stored(&mut self, all: &[Placed], focus: [f64; 3]) -> Result<()> {
        for p in all.iter().filter(|p| !moves(p) && !p.mesh.solid.is_empty()) {
            if !self.meshes.contains_key(&p.mesh.id) {
                let m = self.store(&p.mesh)?;
                self.meshes.insert(p.mesh.id, m);
            }
            let Some(m) = self.meshes.get_mut(&p.mesh.id) else { continue };
            m.used = self.pictures;
            let (buffer, count) = (m.buffer.clone(), m.count);
            let [x, y, z] = from_focus(p, focus);
            self.vertices(&buffer, [x, y, z, 0.]);
            // SAFETY: the buffer holds that many vertices.
            unsafe { self.ctx.Draw(count, 0) };
        }
        Ok(())
    }

    fn store(&self, mesh: &Mesh) -> Result<Stored> {
        let d = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(&mesh.solid[..]) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: mesh.solid.as_ptr().cast(), ..Default::default() };
        let mut b = None;
        // SAFETY: the data is as long as the descriptor says.
        unsafe { self.gpu.dev.CreateBuffer(&raw const d, Some(&raw const data), Some(&raw mut b))? };
        Ok(Stored { buffer: made(b)?, count: mesh.solid.len() as u32, used: self.pictures })
    }
}

fn moves(p: &Placed) -> bool {
    !p.mesh.still || p.yaw != 0 || p.pitch != 0
}

fn from_focus(p: &Placed, focus: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (p.at[i] - focus[i]) as f32)
}

/// Puts a mesh's vertices where it is, turned.
fn placed(p: &Placed, focus: [f64; 3]) -> impl Fn(&Vertex) -> Vertex + use<> {
    let at = from_focus(p, focus);
    let turn = |a: i32| (f64::from(a) * PI / 1024.).sin_cos();
    let ((sy, cy), (sp, cp)) = (turn(p.yaw), turn(p.pitch));
    let (sy, cy, sp, cp) = (sy as f32, cy as f32, sp as f32, cp as f32);
    move |v| {
        let [x, y, z] = v.at;
        let (y, z) = (y * cp + z * sp, z * cp - y * sp);
        Vertex { at: [at[0] + x * cy + y * sy, at[1] + y * cy - x * sy, at[2] + z], ..*v }
    }
}

fn moved(out: &mut Vec<Vertex>, all: &[Placed], focus: [f64; 3]) {
    for p in all.iter().filter(|p| moves(p)) {
        out.extend(p.mesh.solid.iter().map(placed(p, focus)));
    }
}

fn distance(eye: &Eye, t: &[Vertex]) -> f32 {
    t.iter().map(|v| eye.see(v.at)[2]).sum::<f32>() / 3.
}

/// Someone's triangles, in the order they're painted.
fn person(out: &mut Vec<Vertex>, p: &Placed, focus: [f64; 3], eye: &Eye) {
    let all: Vec<Vertex> = p.mesh.solid.iter().chain(&p.mesh.clear).map(placed(p, focus)).collect();
    let far: Vec<f32> = all.as_chunks::<3>().0.iter().map(|t| distance(eye, t)).collect();
    for i in painter(&p.mesh.order, &far) {
        // their own order says what's in front, so nothing is lifted
        out.extend(all[i as usize * 3..][..3].iter().map(|v| Vertex { lift: 0., ..*v }));
    }
}

/// See-through triangles of everything but people, farthest first.
fn see_through(out: &mut Vec<Vertex>, p: &Picture, eye: &Eye) {
    let mut all = vec![];
    for m in [&p.floor, &p.under, &p.things].into_iter().flatten().filter(|m| !m.mesh.clear.is_empty()) {
        all.extend(m.mesh.clear.iter().map(placed(m, p.focus)));
    }
    let mut order: Vec<(f32, &[Vertex; 3])> = all.as_chunks::<3>().0.iter().map(|t| (distance(eye, t), t)).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.extend(order.iter().flat_map(|(_, t)| *t));
}

/// A soft dark spot under someone's feet.
fn shadow(out: &mut Vec<Vertex>, at: [f32; 3]) {
    const PARTS: u16 = 16;
    let (east, north, dark) = SHADOW;
    let spot = |colour, x: f32, y: f32| Vertex {
        at: [at[0] + (x * east + 0.12) * 128., at[1] + (y * north + 0.1) * 128., at[2]],
        colour,
        lift: SHADOW_LIFT,
        ..Vertex::default()
    };
    let rim = |i: u16| {
        let (y, x) = (f32::from(i) * std::f32::consts::TAU / f32::from(PARTS)).sin_cos();
        spot([0; 4], x, y)
    };
    for i in 0..PARTS {
        out.extend([spot([0, 0, 0, dark], 0., 0.), rim(i), rim(i + 1)]);
    }
}

/// A texture and its smaller copies, each half the size of the one before, with colours multiplied by
/// their opacity.
fn smaller(pixels: &[[u8; 4]]) -> Vec<Vec<[u8; 4]>> {
    let first = pixels.iter().map(|p| if p[3] == 0 { [0; 4] } else { *p }).collect();
    let mut all: Vec<Vec<[u8; 4]>> = vec![first];
    let mut side = SIDE;
    while side > 1 {
        let from = &all[all.len() - 1];
        side /= 2;
        let next = (0..side * side).map(|i| {
            let (x, y) = (i % side * 2, i / side * 2);
            let dots = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| from[(y + dy) * side * 2 + x + dx]);
            std::array::from_fn(|c| (dots.iter().map(|d| u32::from(d[c])).sum::<u32>() / 4) as u8)
        });
        let next = next.collect();
        all.push(next);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::super::cache::{Cache, RuneLite};
    use super::super::read::recording;
    use super::super::scene::Stage;
    use super::*;
    use crate::gpu::Uploader;
    use crate::picture::{Pixels, png};
    use std::sync::Arc;

    #[test]
    fn smaller_copies_reach_one_dot() {
        let all = smaller(&vec![[10, 20, 30, 255]; SIDE * SIDE]);
        assert_eq!((all.len(), all[7].clone()), (MIPS as usize, vec![[10, 20, 30, 255]]));
    }

    /// Draws `RADCLIP_E4D`'s first recording at each of `RADCLIP_AT`'s times (as time, yaw, pitch and
    /// distance, separated by ;) into `RADCLIP_SHOTS`.
    #[test]
    #[ignore = "needs a recording and RuneLite's game files"]
    fn pictures_of_a_recording() {
        // SAFETY: COM is only started, for this thread's image writing.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let var = |k: &str| std::env::var(k).expect(k);
        let paths = var("RADCLIP_E4D");
        let file = std::fs::File::open(paths.split(';').next().unwrap()).unwrap();
        let mut cache = Cache::new(RuneLite::open(&RuneLite::folder().unwrap()).unwrap());
        cache.wait = super::super::cache::tests::later();
        let mut stage = Stage::new(Arc::new(recording(file, || true).unwrap()), Assets::new(cache));
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let size = (1280, 720);
        for (n, at) in var("RADCLIP_AT").split(';').enumerate() {
            let v: Vec<f64> = at.split(',').map(|v| v.parse().unwrap()).collect();
            let camera = Camera { yaw: v[1], pitch: v[2], distance: v[3] };
            for _ in 0..3 {
                let start = std::time::Instant::now();
                let p = stage.at(v[0]);
                let staged = start.elapsed();
                let mut pixels = vec![];
                Uploader::new(gpu.clone())
                    .drawn(size, 0., 0., |to| {
                        painter.draw(&p, &camera, &mut stage.assets, to, size)?;
                        println!("staged in {staged:?}, drawn in {:?}", start.elapsed().saturating_sub(staged));
                        pixels = gpu.read(to, size.0, size.1)?;
                        Ok(())
                    })
                    .unwrap();
                let name = format!(r"{}\{n}.png", var("RADCLIP_SHOTS"));
                std::fs::write(name, png(&Pixels { w: size.0, h: size.1, data: pixels }).unwrap()).unwrap();
            }
        }
    }
}
