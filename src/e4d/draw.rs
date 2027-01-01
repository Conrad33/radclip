//! Draws a `Picture` with Direct3D 11 into a texture, which is then a frame like a video's.

use super::assets::{Assets, SIDE};
use super::cache::Got;
use super::flat::{Anchor, DOT, Piece, Sign, Sprite};
use super::scene::{Eye, LAYER, Mesh, PASSING, Picture, Placed, UNDER, Vertex, painter};
use super::sky::BRIGHTNESS;
use crate::gpu::{Gpu, shader};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Error, PCSTR, Result, s};

const NEAR: f32 = 48.;
/// Textures that fit in the array, by number.
const TEXTURES: u32 = 256;
const MIPS: u32 = 8;
/// Drop meshes from the graphics card once they've gone this many pictures without being drawn.
const FORGET: u64 = 600;
/// People's change all the time, so there are many more.
const FORGET_BODY: u64 = 150;
/// And the order someone's triangles were drawn in.
const REORDER: u64 = 8;
/// What's drawn, by what the game paints before anyone and anything passing: how it's marked, and how much
/// higher what's passing counts as over it.
const MARKS: [(u32, f32); 2] = [(1, UNDER), (0, LAYER)];
const DEPTH: DXGI_FORMAT = DXGI_FORMAT_D32_FLOAT_S8X24_UINT;
/// The side of the texture with all flat pictures.
const SHEET: u32 = 2048;

/// How RuneLite's Tile Indicators plugin marks the true tile unless it's set otherwise: the border, how wide that
/// is in the game's dots, and what's over the tile.
const TILE_BORDER: [u8; 4] = [0, 255, 255, 255];
const TILE_WIDTH: f32 = 2.;
const TILE_FILL: [u8; 4] = [0, 0, 0, 50];
/// Borders meet in a point unless it would be longer than this many times their width, as Java draws them.
const MITRE: f32 = 10.;

const HLSL: &[u8] = include_bytes!("scene.hlsl");

#[repr(C)]
struct EyeConstants {
    turn: [f32; 4],
    distance: f32,
    near: f32,
    scale: [f32; 2],
    shift: [f32; 2],
    brightness: f32,
    unused: f32,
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

/// A corner of a flat picture: in pixels, and in the sheet's dots.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    at: [f32; 2],
    dot: [f32; 2],
    colour: [u8; 4],
}

/// All flat pictures in use, in one texture, in rows.
struct Sheet {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    places: HashMap<u64, [u32; 2]>,
    /// where the next goes, and the height of its row
    next: [u32; 2],
    row: u32,
}

/// What draws flat pictures.
struct Flat {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    sheet: Sheet,
    corners: Option<(ID3D11Buffer, usize)>,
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
    /// by `Depth`
    depth: [ID3D11DepthStencilState; 4],
    blend: ID3D11BlendState,
    /// changes no colours
    blank: ID3D11BlendState,
    textures: ID3D11Texture2D,
    textures_view: ID3D11ShaderResourceView,
    /// which are in the array, with how they move; `None` for ones that don't exist
    loaded: HashMap<u32, Option<[f32; 2]>>,
    target: Option<Target>,
    meshes: HashMap<u64, Stored>,
    /// everyone's meshes
    bodies: HashMap<u64, Stored>,
    /// the order a mesh's corners are drawn in, seen from a side, and when that was last used
    orders: HashMap<(u64, [u32; 3]), (Vec<u32>, u64)>,
    /// holds the order of everyone's corners, made again for each picture
    order: Option<(ID3D11Buffer, usize)>,
    /// holds what moves, made again for each picture
    moving: Option<(ID3D11Buffer, usize)>,
    flat: Option<Flat>,
    pictures: u64,
    /// how long each part of the last picture took, in the order of `PARTS`
    #[cfg(test)]
    parts: Vec<std::time::Duration>,
}

/// The parts of drawing a picture that are timed, each up to where `Painter::part` is called for it.
#[cfg(test)]
const PARTS: [&str; 9] = [
    "what's seen and textures",
    "what moves",
    "see-through",
    "copying that",
    "people's new meshes",
    "people's order",
    "what stays",
    "people and what passes",
    "signs, and handing it over",
];
// SAFETY: D3D11 objects are free-threaded except the context, which only its owner uses.
unsafe impl Send for Painter {}

/// What drawing does with depth, and with the marks.
#[derive(Clone, Copy)]
enum Depth {
    Test,
    /// marking what's drawn
    Write,
    /// only where that mark is
    TestMarked,
    WriteMarked,
}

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
        let depth = |write, marks: Option<(D3D11_COMPARISON_FUNC, D3D11_STENCIL_OP)>| {
            let (func, pass) = marks.unwrap_or((D3D11_COMPARISON_ALWAYS, D3D11_STENCIL_OP_KEEP));
            let face = D3D11_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D11_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
                StencilPassOp: pass,
                StencilFunc: func,
            };
            D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthWriteMask: write,
                DepthFunc: D3D11_COMPARISON_GREATER_EQUAL,
                StencilEnable: marks.is_some().into(),
                StencilReadMask: 0xff,
                StencilWriteMask: 0xff,
                FrontFace: face,
                BackFace: face,
            }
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
        let (all, none) = (D3D11_DEPTH_WRITE_MASK_ALL, D3D11_DEPTH_WRITE_MASK_ZERO);
        let (mark, marked) =
            (Some((D3D11_COMPARISON_ALWAYS, D3D11_STENCIL_OP_REPLACE)), Some((D3D11_COMPARISON_EQUAL, D3D11_STENCIL_OP_KEEP)));
        let descs = [depth(none, None), depth(all, mark), depth(none, marked), depth(all, marked)];
        let mut depth = [const { None }; 4];
        let (mut ctx, mut vs, mut ps, mut depth_ps, mut layout) = (None, None, None, None, None);
        let (mut samp, mut rast, mut mix, mut none, mut view) = (None, None, None, None, None);
        // SAFETY: COM calls on a live device; every descriptor, slice and out pointer outlives its call.
        unsafe {
            gpu.dev.CreateDeferredContext(0, Some(&raw mut ctx))?;
            gpu.dev.CreateVertexShader(&vs_code, None, Some(&raw mut vs))?;
            gpu.dev.CreatePixelShader(&ps_code, None, Some(&raw mut ps))?;
            gpu.dev.CreatePixelShader(&depth_code, None, Some(&raw mut depth_ps))?;
            gpu.dev.CreateInputLayout(&elements, &vs_code, Some(&raw mut layout))?;
            gpu.dev.CreateSamplerState(&raw const sampler, Some(&raw mut samp))?;
            gpu.dev.CreateRasterizerState(&raw const raster, Some(&raw mut rast))?;
            for (desc, state) in descs.iter().zip(&mut depth) {
                gpu.dev.CreateDepthStencilState(&raw const *desc, Some(&raw mut *state))?;
            }
            gpu.dev.CreateBlendState(&raw const blend, Some(&raw mut mix))?;
            gpu.dev.CreateBlendState(&raw const blank, Some(&raw mut none))?;
            gpu.dev.CreateShaderResourceView(&textures, None, Some(&raw mut view))?;
        }
        let [test, write, test_marked, write_marked] = depth;
        Ok(Self {
            ctx: made(ctx)?,
            vs: made(vs)?,
            ps: made(ps)?,
            depth_ps: made(depth_ps)?,
            layout: made(layout)?,
            eye: constants(&gpu, size_of::<EyeConstants>())?,
            place: constants(&gpu, 32)?,
            flow: constants(&gpu, 16 * TEXTURES as usize)?,
            sampler: made(samp)?,
            raster: made(rast)?,
            depth: [made(test)?, made(write)?, made(test_marked)?, made(write_marked)?],
            blend: made(mix)?,
            blank: made(none)?,
            textures,
            textures_view: made(view)?,
            loaded: HashMap::new(),
            target: None,
            meshes: HashMap::new(),
            bodies: HashMap::new(),
            orders: HashMap::new(),
            order: None,
            moving: None,
            flat: None,
            pictures: 0,
            #[cfg(test)]
            parts: vec![],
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
        let samples = if fine(DXGI_FORMAT_B8G8R8A8_UNORM) && fine(DEPTH) { 4 } else { 1 };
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
        let depth = texture(&self.gpu, &desc(DEPTH, D3D11_BIND_DEPTH_STENCIL))?;
        let (mut view, mut depth_view) = (None, None);
        // SAFETY: the textures were made to be drawn into, and the out pointers are live.
        unsafe {
            self.gpu.dev.CreateRenderTargetView(&colour, None, Some(&raw mut view))?;
            self.gpu.dev.CreateDepthStencilView(&depth, None, Some(&raw mut depth_view))?;
        }
        self.target = Some(Target { size, samples, colour, view: made(view)?, depth: made(depth_view)? });
        Ok(())
    }

    /// Draws into `to`, a texture of the same size in BGRA, unless something isn't here yet: then it returns
    /// false.
    pub fn draw(&mut self, p: &Picture, eye: &Eye, assets: &mut Assets, to: &ID3D11Texture2D, size: (u32, u32)) -> Result<bool> {
        #[cfg(test)]
        let (start, mut parts) = (std::time::Instant::now(), vec![]);
        #[cfg(test)]
        let mut part = || parts.push(start.elapsed());
        self.pictures += 1;
        self.resize(size)?;
        let focus = p.focus;
        // what can't be seen isn't worked on
        let wide = size.0 as f32 / size.1 as f32;
        let from = |at: [f64; 3]| std::array::from_fn(|i| (at[i] - focus[i]) as f32);
        let sets: Vec<_> = p.sets.iter().filter(|s| eye.shows(from(s.middle), s.reach, wide)).collect();
        let seen = |p: &&Placed| eye.shows(middle(p, focus), p.mesh.about().reach, wide);
        let [in_people, in_passing] = [&p.people, &p.passing].map(|all| all.iter().filter(seen).collect::<Vec<_>>());
        let under = sets.iter().flat_map(|s| &s.under).chain(&p.under);
        let things = sets.iter().flat_map(|s| &s.things).chain(&p.things);
        let (low, high): (Vec<_>, Vec<_>) = p.floor.iter().chain(under).chain(things).filter(seen).partition(|p| p.low);
        let seen = [&low, &high, &in_people, &in_passing].into_iter().flatten().copied();
        let lacks = self.load_textures(p.textures_of(seen), assets) || p.partial;
        if lacks && !p.anyway {
            return Ok(false);
        }
        #[cfg(test)]
        part();
        let mut moving = vec![];
        let mut run = |add: &mut dyn FnMut(&mut Vec<Vertex>)| {
            let from = moving.len() as u32;
            add(&mut moving);
            from..moving.len() as u32
        };
        let lows = run(&mut |out| moved(out, low.iter().filter(|p| moves(p)), focus, 0));
        let highs = run(&mut |out| moved(out, high.iter().filter(|p| moves(p)), focus, 0));
        let passing = run(&mut |out| moved(out, in_passing.iter(), focus, PASSING));
        #[cfg(test)]
        part();
        let clear = run(&mut |out| see_through(out, low.iter().chain(&high), &in_passing, focus, eye));
        let dome = run(&mut |out| out.extend(p.dome.iter().flat_map(|d| &d.corners)));
        #[cfg(test)]
        part();
        self.fill(&moving)?;
        #[cfg(test)]
        part();
        self.store_bodies(&in_people)?;
        #[cfg(test)]
        part();
        let people = self.painted(&in_people, eye)?;
        #[cfg(test)]
        part();

        let (tex, view, depth, samples) = {
            let t = self.target.as_ref().ok_or_else(Error::empty)?;
            (t.colour.clone(), t.view.clone(), t.depth.clone(), t.samples)
        };
        let (w, h) = (size.0 as f32, size.1 as f32);
        let constants = EyeConstants {
            turn: [eye.sin_yaw, eye.cos_yaw, eye.sin_pitch, eye.cos_pitch],
            distance: eye.distance,
            near: NEAR,
            scale: [eye.focal * h / w, eye.focal],
            shift: [eye.shift[0], eye.shift[1]],
            brightness: p.dome.as_ref().map_or(BRIGHTNESS, |d| d.brightness),
            unused: 0.,
        };
        let mut flow = vec![[0f32; 4]; TEXTURES as usize];
        for (t, by) in self.loaded.iter().filter_map(|(t, f)| Some((*t, (*f)?))) {
            let along = |v: f32| (f64::from(v) * p.tick).rem_euclid(1.) as f32;
            flow[t as usize] = [along(by[0]), along(by[1]), 0., 0.];
        }
        // unlike the game's other colours, this one isn't brightened
        let sky = if p.dome.is_some() { [0.; 3] } else { p.sky.map(|c| f32::from(c) / 255.) };
        let viewport = D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1., ..Default::default() };
        let c = self.ctx.clone();
        // SAFETY: the context is only used here, every object it's given is alive until the commands have
        // been handed over, and the sizes of what's copied are those of the buffers it goes to.
        unsafe {
            c.UpdateSubresource(&self.eye, 0, None, (&raw const constants).cast(), 0, 0);
            c.UpdateSubresource(&self.flow, 0, None, flow.as_ptr().cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(view.clone())]), &depth);
            c.ClearRenderTargetView(&view, &[sky[0], sky[1], sky[2], 1.]);
            c.ClearDepthStencilView(&depth, D3D11_CLEAR_DEPTH.0 | D3D11_CLEAR_STENCIL.0, 0., 0);
            c.RSSetViewports(Some(&[viewport]));
            c.RSSetState(&self.raster);
            c.IASetInputLayout(&self.layout);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.eye.clone()), Some(self.place.clone()), Some(self.flow.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.eye.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(self.textures_view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        }
        // it goes where the camera does, and everything is drawn over it
        self.state(Depth::Test, 0, Some(&self.blend));
        self.run_at(dome, eye.place(), 0.);
        for (list, run, mark) in [(&low, lows, 1), (&high, highs, 0)] {
            self.state(Depth::Write, mark, None);
            self.run_at(run, [0.; 3], 0.);
            self.stored(list, focus)?;
        }
        #[cfg(test)]
        part();
        for (p, r) in in_people.iter().zip(people) {
            for (mark, up) in MARKS {
                self.state(Depth::TestMarked, mark, Some(&self.blend));
                self.body(p, focus, up);
                // SAFETY: the run is within the buffer with the order, and that only has corners of this mesh.
                unsafe { c.DrawIndexed(r.len() as u32, r.start, 0) };
                // it was drawn in its own order: now what's behind it is known
                self.state(Depth::WriteMarked, mark, Some(&self.blank));
                // SAFETY: the shaders are alive, and the run is as above.
                unsafe {
                    c.PSSetShader(&self.depth_ps, None);
                    c.DrawIndexed(r.len() as u32, r.start, 0);
                    c.PSSetShader(&self.ps, None);
                }
            }
        }
        for (mark, up) in MARKS {
            self.state(Depth::WriteMarked, mark, None);
            self.run_at(passing.clone(), [0.; 3], up);
        }
        for (mark, up) in MARKS {
            self.state(Depth::TestMarked, mark, Some(&self.blend));
            self.run_at(clear.clone(), [0.; 3], up);
        }
        #[cfg(test)]
        part();
        self.signs(p, eye, size)?;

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
        self.bodies.retain(|_, m| now - m.used < FORGET_BODY);
        self.orders.retain(|_, o| now - o.1 < REORDER);
        #[cfg(test)]
        {
            part();
            self.parts = parts;
        }
        Ok(!lacks)
    }

    /// Copies what moves to the graphics card.
    fn fill(&mut self, all: &[Vertex]) -> Result<()> {
        copied(&self.gpu, &self.ctx, &mut self.moving, all, D3D11_BIND_VERTEX_BUFFER)
    }

    /// Puts everyone's meshes on the graphics card that aren't there yet.
    fn store_bodies(&mut self, all: &[&Placed]) -> Result<()> {
        for p in all {
            let id = p.mesh.id;
            if !self.bodies.contains_key(&id) && !p.mesh.order.is_empty() {
                let whole = p.mesh.solid.iter().chain(&p.mesh.clear).map(|v| Vertex { texture: v.texture | PASSING, ..*v });
                let whole: Vec<_> = whole.collect();
                self.bodies.insert(id, self.store(&whole)?);
            }
            if let Some(b) = self.bodies.get_mut(&id) {
                b.used = self.pictures;
            }
        }
        Ok(())
    }

    /// Copies the order everyone's triangles are painted in to the graphics card, and gives where each one's is.
    fn painted(&mut self, all: &[&Placed], eye: &Eye) -> Result<Vec<Run>> {
        let (mut order, mut runs) = (vec![], vec![]);
        for p in all {
            let id = p.mesh.id;
            // it only depends on the side they're seen from, not on where they are
            let way = away(p, eye);
            let (own, used) = self.orders.entry((id, way.map(f32::to_bits))).or_insert_with(|| (painted_from(&p.mesh, way), 0));
            *used = self.pictures;
            let from = order.len() as u32;
            order.extend_from_slice(own);
            runs.push(from..order.len() as u32);
        }
        copied(&self.gpu, &self.ctx, &mut self.order, &order, D3D11_BIND_INDEX_BUFFER)?;
        if let Some((b, _)) = &self.order {
            // SAFETY: the buffer is alive and holds numbers of that size.
            unsafe { self.ctx.IASetIndexBuffer(b, DXGI_FORMAT_R32_UINT, 0) };
        }
        Ok(runs)
    }

    /// Makes someone's mesh what's drawn next. Their own order says what's in front, so nothing is lifted.
    fn body(&self, p: &Placed, focus: [f64; 3], up: f32) {
        if let Some(b) = self.bodies.get(&p.mesh.id) {
            let ([x, y, z], (sin, cos)) = (from_focus(p, focus), yaw(p));
            self.vertices(&b.buffer, [x, y, z, 0., sin, cos, 0., up]);
        }
    }

    /// Draws what's flat, over everything.
    fn signs(&mut self, p: &Picture, eye: &Eye, size: (u32, u32)) -> Result<()> {
        // each with where it's from, and how large its dots are
        let mut all: Vec<(&Piece, [f32; 2], f32)> = vec![];
        for (at, sign) in in_order(&p.signs, p.focus, eye, size) {
            all.extend(sign.pieces.iter().map(|p| (p, at, size.1 as f32 * eye.dot)));
        }
        if let Some(s) = &p.screen {
            all.extend(s.pieces().into_iter().map(|p| (p, s.fit.at, s.fit.scale)));
        }
        let tile = p.tile.map_or(vec![], |t| marked(t, p.focus, eye, size));
        if all.is_empty() && tile.is_empty() {
            return Ok(());
        }
        if self.flat.is_none() {
            self.flat = Some(Flat::new(&self.gpu)?);
        }
        let Some(f) = &mut self.flat else { return Ok(()) };
        let mut sprites: Vec<&Sprite> = all.iter().map(|p| &*p.0.sprite).collect();
        if !tile.is_empty() {
            sprites.push(&DOT);
        }
        let placed = f.sheet.fit(&self.gpu.ctx, &sprites);
        let mut corners = vec![];
        // on the world, and under what's over people
        if let Some(dot) = placed(&DOT).filter(|_| !tile.is_empty()) {
            let dot = dot.map(|v| v + 0.5);
            corners.extend(tile.iter().flat_map(|(t, colour)| t.map(|at| Corner { at, dot, colour: *colour })));
        }
        for (p, at, scale) in all {
            if let Some([shown, dots]) = p.shown() {
                let Some(place) = placed(&p.sprite) else { continue };
                let corner = |x: usize, y: usize| Corner {
                    at: [at[0] + shown[x] * scale, at[1] + shown[y] * scale],
                    dot: [place[0] + dots[x], place[1] + dots[y]],
                    colour: p.colour,
                };
                let (a, b, c, d) = (corner(0, 1), corner(0, 3), corner(2, 3), corner(2, 1));
                corners.extend([a, b, c, a, c, d]);
            }
        }
        copied(&self.gpu, &self.ctx, &mut f.corners, &corners, D3D11_BIND_VERTEX_BUFFER)?;
        let to = [2. / size.0 as f32, 2. / size.1 as f32, 1. / SHEET as f32, 0., 0., 0., 0., 0.];
        let (stride, offset, bound) = (size_of::<Corner>() as u32, 0, f.corners.as_ref().map(|c| c.0.clone()));
        self.state(Depth::Test, 0, None);
        let (Some(f), c) = (&self.flat, &self.ctx) else { return Ok(()) };
        // SAFETY: every object is alive until the commands are handed over, `to` is as long as the
        // constants, and the buffer holds `corners`.
        unsafe {
            c.UpdateSubresource(&self.place, 0, None, to.as_ptr().cast(), 0, 0);
            c.OMSetBlendState(&f.blend, None, u32::MAX);
            c.IASetInputLayout(&f.layout);
            c.IASetVertexBuffers(0, 1, Some(&raw const bound), Some(&raw const stride), Some(&raw const offset));
            c.VSSetShader(&f.vs, None);
            c.PSSetShader(&f.ps, None);
            c.PSSetConstantBuffers(1, Some(&[Some(self.place.clone())]));
            c.PSSetShaderResources(1, Some(&[Some(f.sheet.view.clone())]));
            c.PSSetSamplers(1, Some(&[Some(f.sampler.clone())]));
            c.Draw(corners.len() as u32, 0);
        }
        Ok(())
    }

    fn state(&self, depth: Depth, mark: u32, blend: Option<&ID3D11BlendState>) {
        // SAFETY: the states are alive.
        unsafe {
            self.ctx.OMSetDepthStencilState(&self.depth[depth as usize], mark);
            self.ctx.OMSetBlendState(blend, None, u32::MAX);
        }
    }

    fn vertices(&self, buffer: &ID3D11Buffer, at: [f32; 8]) {
        let (stride, offset, bound) = (size_of::<Vertex>() as u32, 0, Some(buffer.clone()));
        // SAFETY: the buffer holds vertices of that size, and `at` is as long as the constants.
        unsafe {
            self.ctx.UpdateSubresource(&self.place, 0, None, at.as_ptr().cast(), 0, 0);
            self.ctx.IASetVertexBuffers(0, 1, Some(&raw const bound), Some(&raw const stride), Some(&raw const offset));
        }
    }

    /// Draws triangles that move. What's passing counts as `up` higher.
    fn run_at(&self, r: Run, at: [f32; 3], up: f32) {
        if let Some((buffer, _)) = self.moving.as_ref().filter(|_| !r.is_empty()) {
            let [x, y, z] = at;
            self.vertices(buffer, [x, y, z, 0., 0., 1., 1., up]);
            // SAFETY: the run is within what `fill` copied.
            unsafe { self.ctx.Draw(r.len() as u32, r.start) };
        }
    }

    /// Draws meshes that don't move, from the graphics card's memory.
    fn stored(&mut self, all: &[&Placed], focus: [f64; 3]) -> Result<()> {
        for p in all.iter().filter(|p| !moves(p) && !p.mesh.solid.is_empty()) {
            if !self.meshes.contains_key(&p.mesh.id) {
                let m = self.store(&p.mesh.solid)?;
                self.meshes.insert(p.mesh.id, m);
            }
            let Some(m) = self.meshes.get_mut(&p.mesh.id) else { continue };
            m.used = self.pictures;
            let (buffer, count) = (m.buffer.clone(), m.count);
            let [x, y, z] = from_focus(p, focus);
            self.vertices(&buffer, [x, y, z, 0., 0., 1., 1., 0.]);
            // SAFETY: the buffer holds that many vertices.
            unsafe { self.ctx.Draw(count, 0) };
        }
        Ok(())
    }

    fn store(&self, all: &[Vertex]) -> Result<Stored> {
        let d = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(all) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: all.as_ptr().cast(), ..Default::default() };
        let mut b = None;
        // SAFETY: the data is as long as the descriptor says.
        unsafe { self.gpu.dev.CreateBuffer(&raw const d, Some(&raw const data), Some(&raw mut b))? };
        Ok(Stored { buffer: made(b)?, count: all.len() as u32, used: self.pictures })
    }
}

/// Copies a list to a buffer on the graphics card that has room for it, made anew if it hasn't.
fn copied<T: Copy>(
    gpu: &Gpu,
    ctx: &ID3D11DeviceContext,
    to: &mut Option<(ID3D11Buffer, usize)>,
    all: &[T],
    bind: D3D11_BIND_FLAG,
) -> Result<()> {
    if to.as_ref().is_none_or(|m| m.1 < all.len()) {
        let room = all.len().next_power_of_two().max(4096);
        let d = D3D11_BUFFER_DESC {
            ByteWidth: (room * size_of::<T>()) as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut b = None;
        // SAFETY: the descriptor and the out pointer are live locals.
        unsafe { gpu.dev.CreateBuffer(&raw const d, None, Some(&raw mut b))? };
        *to = Some((made(b)?, room));
    }
    let Some((buffer, _)) = to else { return Ok(()) };
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the buffer has room for `all`, and is unmapped before it's used.
    unsafe {
        ctx.Map(&*buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut m))?;
        std::ptr::copy_nonoverlapping(all.as_ptr(), m.pData.cast::<T>(), all.len());
        ctx.Unmap(&*buffer, 0);
    }
    Ok(())
}

impl Flat {
    fn new(gpu: &Gpu) -> Result<Self> {
        let vs_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/flat_vs.cso")), HLSL, "flat_vs", "vs_4_0");
        let ps_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/flat_ps.cso")), HLSL, "flat_ps", "ps_4_0");
        let element = |name: PCSTR, format, at| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: at,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let elements = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8),
            element(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16),
        ];
        let sampler = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        // colours are multiplied by their opacity already
        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let texture = texture(
            gpu,
            &D3D11_TEXTURE2D_DESC {
                Width: SHEET,
                Height: SHEET,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            },
        )?;
        let (mut vs, mut ps, mut layout, mut samp, mut mix, mut view) = (None, None, None, None, None, None);
        // SAFETY: COM calls on a live device; every descriptor, slice and out pointer outlives its call.
        unsafe {
            gpu.dev.CreateVertexShader(&vs_code, None, Some(&raw mut vs))?;
            gpu.dev.CreatePixelShader(&ps_code, None, Some(&raw mut ps))?;
            gpu.dev.CreateInputLayout(&elements, &vs_code, Some(&raw mut layout))?;
            gpu.dev.CreateSamplerState(&raw const sampler, Some(&raw mut samp))?;
            gpu.dev.CreateBlendState(&raw const blend, Some(&raw mut mix))?;
            gpu.dev.CreateShaderResourceView(&texture, None, Some(&raw mut view))?;
        }
        let sheet = Sheet { texture, view: made(view)?, places: HashMap::new(), next: [0; 2], row: 0 };
        Ok(Self { vs: made(vs)?, ps: made(ps)?, layout: made(layout)?, sampler: made(samp)?, blend: made(mix)?, sheet, corners: None })
    }
}

impl Sheet {
    /// Puts all sprites of a picture in the sheet, and gives where each is. Starts over once it's full.
    fn fit(&mut self, ctx: &ID3D11DeviceContext, all: &[&Sprite]) -> impl Fn(&Sprite) -> Option<[f32; 2]> + use<> {
        if !all.iter().all(|s| self.add(ctx, s)) {
            (self.next, self.row) = ([0; 2], 0);
            self.places.clear();
            // one picture never has more than fits: what's left over then isn't shown
            for s in all {
                self.add(ctx, s);
            }
        }
        let places = self.places.clone();
        move |s: &Sprite| places.get(&s.id).map(|p| p.map(|v| v as f32))
    }

    fn add(&mut self, ctx: &ID3D11DeviceContext, s: &Sprite) -> bool {
        let has = self.places.get(&s.id).copied();
        if has.is_some() && !s.changes() || s.dots.is_empty() {
            return true;
        }
        // with its edges repeated around it, so neighbours don't show
        let (w, h) = (s.w as u32 + 2, s.h as u32 + 2);
        if has.is_none() && self.next[0] + w > SHEET {
            self.next = [0, self.next[1] + self.row];
            self.row = 0;
        }
        if has.is_none() && (w > SHEET || self.next[1] + h > SHEET) {
            return false;
        }
        let dot = |i: u32| {
            let within = |v: u32, n: usize| (v as usize).clamp(1, n) - 1;
            let [r, g, b, a] = s.dots[within(i / w, s.h) * s.w + within(i % w, s.w)];
            let by = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
            [by(r), by(g), by(b), a]
        };
        let dots: Vec<[u8; 4]> = (0..w * h).map(dot).collect();
        let [x, y] = has.map_or(self.next, |p| p.map(|v| v - 1));
        let part = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        // SAFETY: the box is inside the texture, and `dots` has its rows of `w` dots.
        unsafe { ctx.UpdateSubresource(&self.texture, 0, Some(&raw const part), dots.as_ptr().cast(), w * 4, 0) };
        if has.is_some() {
            return true;
        }
        self.places.insert(s.id, [x + 1, y + 1]);
        self.next[0] += w;
        self.row = self.row.max(h);
        true
    }
}

/// Where a point, from the focus, is on the picture, in pixels. None if it's behind the camera or too near.
fn on_picture(at: [f32; 3], eye: &Eye, (w, h): (u32, u32)) -> Option<[f32; 2]> {
    let (w, h) = (w as f32, h as f32);
    let mid = [w / 2. * (1. + eye.shift[0]), h / 2. * (1. - eye.shift[1])];
    let [x, y, far] = eye.see(at);
    let to = eye.focal * h / 2. / far;
    (far > NEAR).then(|| [mid[0] + x * to, mid[1] - y * to])
}

/// The triangles that mark a tile, in pixels, each with its colour. There are none if a corner can't be seen from there.
fn marked(tile: [[f64; 3]; 4], focus: [f64; 3], eye: &Eye, size: (u32, u32)) -> Vec<([[f32; 2]; 3], [u8; 4])> {
    let corners = tile.map(|at| on_picture(std::array::from_fn(|i| (at[i] - focus[i]) as f32), eye, size));
    let [Some(a), Some(b), Some(c), Some(d)] = corners else { return vec![] };
    let border = border([a, b, c, d], TILE_WIDTH * size.1 as f32 * eye.dot).into_iter().map(|t| (t, TILE_BORDER));
    // cut where both halves are inside it
    let halves = if (cross(a, c, b) < 0.) == (cross(a, c, d) < 0.) { [[b, c, d], [b, d, a]] } else { [[a, b, c], [a, c, d]] };
    border.chain(halves.map(|t| (t, TILE_FILL))).map(|(t, colour)| (facing(t), colour)).collect()
}

/// Twice the area of a triangle, below 0 if it goes around the way that's drawn.
fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn facing([a, b, c]: [[f32; 2]; 3]) -> [[f32; 2]; 3] {
    if cross(a, b, c) > 0. { [a, c, b] } else { [a, b, c] }
}

/// A line along the sides of a shape, half of it on each side of them, with pointed corners.
fn border(shape: [[f32; 2]; 4], width: f32) -> Vec<[[f32; 2]; 3]> {
    let half = width / 2.;
    // to the side of each side
    let out: [Option<[f32; 2]>; 4] = std::array::from_fn(|i| {
        let (a, b) = (shape[i], shape[(i + 1) % 4]);
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        (long > 1e-3).then(|| [(b[1] - a[1]) / long * half, (a[0] - b[0]) / long * half])
    });
    let by = |p: [f32; 2], n: [f32; 2], k: f32| [p[0] + n[0] * k, p[1] + n[1] * k];
    let mut all = vec![];
    for i in 0..4 {
        let (before, a, b) = (shape[(i + 3) % 4], shape[i], shape[(i + 1) % 4]);
        let Some(n) = out[i] else { continue };
        let side = [by(a, n, 1.), by(a, n, -1.), by(b, n, -1.), by(b, n, 1.)];
        all.extend([[side[0], side[1], side[2]], [side[0], side[2], side[3]]]);
        let Some(m) = out[(i + 3) % 4] else { continue };
        // the corner's outside is where it doesn't turn to
        let way = if cross(before, a, b) > 0. { 1. } else { -1. };
        let (from, to) = (by(a, m, way), by(a, n, way));
        all.push([a, from, to]);
        // how much longer than half the width the point is, squared, is 2 / (1 + cos)
        let cos = (m[0] * n[0] + m[1] * n[1]) / (half * half);
        if 2. <= MITRE * MITRE * (1. + cos) {
            all.push([from, by(a, [m[0] + n[0], m[1] + n[1]], way / (1. + cos)), to]);
        }
    }
    all
}

/// Where on the picture each sign goes, in pixels, those farthest away first.
fn in_order<'a>(signs: &'a [Sign], focus: [f64; 3], eye: &Eye, size: (u32, u32)) -> Vec<([f32; 2], &'a Sign)> {
    let mut all = vec![];
    for s in signs {
        match s.anchor {
            Anchor::Over(at, up) => {
                let foot: [f32; 3] = std::array::from_fn(|i| (at[i] - focus[i]) as f32);
                if let Some(at) = on_picture([foot[0], foot[1], foot[2] + up as f32], eye, size) {
                    all.push((eye.see(foot)[2], at.map(f32::round), s));
                }
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|(_, at, s)| (at, s)).collect()
}

fn moves(p: &Placed) -> bool {
    !p.mesh.still || p.yaw != 0 || p.pitch != 0
}

fn from_focus(p: &Placed, focus: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (p.at[i] - focus[i]) as f32)
}

/// Where the middle of a mesh is.
fn middle(p: &Placed, focus: [f64; 3]) -> [f32; 3] {
    let v = Vertex { at: p.mesh.about().middle, colour: [0; 4], uv: [0.; 2], texture: 0, lift: 0. };
    placed(p, focus)(&v).at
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

fn moved<'a>(out: &mut Vec<Vertex>, all: impl Iterator<Item = &'a &'a Placed>, focus: [f64; 3], mark: u32) {
    for p in all {
        out.extend(p.mesh.solid.iter().map(placed(p, focus)).map(|v| Vertex { texture: v.texture | mark, ..v }));
    }
}

fn distance(eye: &Eye, t: &[Vertex]) -> f32 {
    t.iter().map(|v| eye.see(v.at)[2]).sum::<f32>() / 3.
}

/// The sine and cosine of how far someone is turned.
fn yaw(p: &Placed) -> (f32, f32) {
    let (sin, cos) = (f64::from(p.yaw) * PI / 1024.).sin_cos();
    (sin as f32, cos as f32)
}

/// How much farther away from the camera something gets by going along each axis of a mesh.
fn away(p: &Placed, eye: &Eye) -> [f32; 3] {
    let (sin, cos) = yaw(p);
    let far = |at: [f32; 3]| eye.see(at)[2] - eye.distance;
    [far([cos, -sin, 0.]), far([sin, cos, 0.]), far([0., 0., 1.])]
}

/// The corners of someone's triangles in the order they're painted, seen along `way`.
fn painted_from(m: &Mesh, way: [f32; 3]) -> Vec<u32> {
    let all = || m.solid.as_chunks::<3>().0.iter().chain(m.clear.as_chunks::<3>().0);
    let far = |v: &Vertex| v.at[0] * way[0] + v.at[1] * way[1] + v.at[2] * way[2];
    let far: Vec<f32> = all().map(|t| t.iter().map(far).sum::<f32>() / 3.).collect();
    painter(&m.order, &far).into_iter().flat_map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect()
}

/// See-through triangles of everything but people, farthest first.
fn see_through<'a>(
    out: &mut Vec<Vertex>,
    stay: impl Iterator<Item = &'a &'a Placed>,
    passing: &'a [&'a Placed],
    focus: [f64; 3],
    eye: &Eye,
) {
    let mut all = vec![];
    for (m, mark) in stay.map(|m| (m, 0)).chain(passing.iter().map(|m| (m, PASSING))).filter(|m| !m.0.mesh.clear.is_empty()) {
        all.extend(m.mesh.clear.iter().map(placed(m, focus)).map(|v| Vertex { texture: v.texture | mark, ..v }));
    }
    let mut order: Vec<(f32, &[Vertex; 3])> = all.as_chunks::<3>().0.iter().map(|t| (distance(eye, t), t)).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.extend(order.iter().flat_map(|(_, t)| *t));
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
    use super::super::cache::Cache;
    use super::super::camera::Camera;
    use super::super::online::tests::{all_here, real};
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

    #[test]
    fn flat_pictures_go_where_they_belong() {
        use super::super::cache::tests::Fake;
        use super::super::flat::Piece;
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let mut assets = Assets::new(Cache::new(Fake::default()));
        let size = (64, 1080);
        let over = Anchor::Over([0., 100., 0.], 0.);
        let signs = vec![
            Sign { anchor: over, pieces: vec![Piece::area(-2, -269, 4, 2, 0xff_8000)] },
            Sign { anchor: over, pieces: vec![Piece::area(-2, 0, 4, 2, 0x00_00ff)] },
        ];
        let p = Picture { focus: [0., 100., 0.], sky: [0; 3], signs, ..Picture::default() };
        let mut dots = vec![];
        Uploader::new(gpu.clone())
            .drawn(size, 0., 0., |to| {
                painter.draw(&p, &Eye::new(0., 290., 2000., 1.), &mut assets, to, size)?;
                dots = gpu.read(to, size.0, size.1)?;
                Ok(())
            })
            .unwrap();
        let at = |x: usize, y: usize| <[u8; 3]>::try_from(&dots[(y * 64 + x) * 4..][..3]).unwrap();
        // twice as large as the game's own
        let (black, orange, blue) = ([0; 3], [0, 0x80, 0xff], [0xff, 0, 0]);
        assert_eq!([at(32, 1), at(28, 2), at(35, 5), at(36, 5), at(32, 6)], [black, orange, orange, black, black]);
        assert_eq!([at(32, 539), at(28, 540), at(35, 543), at(32, 544)], [black, blue, blue, black]);
    }

    #[test]
    fn a_tile_is_marked_as_runelite_does() {
        use super::super::cache::tests::Fake;
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let mut assets = Assets::new(Cache::new(Fake::default()));
        let size = (1080, 1080);
        let tile = [[0., 0., 0.], [128., 0., 0.], [128., 128., 0.], [0., 128., 0.]];
        let p = Picture { focus: [64., 64., 0.], sky: [100; 3], tile: Some(tile), ..Picture::default() };
        // straight down, with a dot for each of the game's units
        let eye = Eye::new(0., 512., 1080., 1.);
        let mut dots = vec![];
        Uploader::new(gpu.clone())
            .drawn(size, 0., 0., |to| {
                painter.draw(&p, &eye, &mut assets, to, size)?;
                dots = gpu.read(to, size.0, size.1)?;
                Ok(())
            })
            .unwrap();
        let check = |x: usize, y: usize, right: [u8; 3]| {
            let got = &dots[(y * 1080 + x) * 4..][..3];
            assert!(got.iter().zip(right).all(|(a, b)| a.abs_diff(b) <= 1), "{got:?} at {x}, {y}");
        };
        // the border is four wide at twice the game's size, half of it under what's over the tile
        for (x, y) in [(540, 475), (540, 604), (475, 540), (604, 540), (475, 475), (604, 604)] {
            check(x, y, [255, 255, 0]);
        }
        for (x, y) in [(540, 477), (540, 602), (477, 540), (602, 540)] {
            check(x, y, [205, 205, 0]);
        }
        check(540, 540, [80; 3]);
        check(540, 472, [100; 3]);
        check(472, 472, [100; 3]);
        // not with a corner behind the camera, and nothing odd from the side
        assert_eq!(marked(tile, p.focus, &Eye::new(0., 0., 10., 1.), size).len(), 0);
        for shape in [[[5., 5.]; 4], [[0., 0.], [9., 0.], [5., 0.], [2., 0.]], [[0., 0.], [900., 0.01], [1800., 0.], [900., -0.01]]] {
            let all = border(shape, 4.);
            assert!(all.iter().flatten().flatten().all(|v| v.is_finite() && v.abs() < 1900.), "{all:?}");
        }
    }

    #[test]
    fn whats_flat_on_something_else_shows_whole() {
        use super::super::cache::tests::Fake;
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let mut assets = Assets::new(Cache::new(Fake::default()));
        // a wall facing south and a smaller face on it, each of two triangles, but cut differently
        let face = |colour: [u8; 4], lift: f32, half: f32, order: [usize; 6]| {
            let corners = [[-half, 0., 0.], [half, 0., 0.], [half, 0., 200.], [-half, 0., 200.]];
            order.map(|i| Vertex { at: corners[i], colour, uv: [0.; 2], texture: 0, lift })
        };
        let (wall, on) = (face([0, 0, 255, 255], 0., 300., [0, 1, 2, 0, 2, 3]), face([255, 0, 0, 255], 0.6, 97., [0, 1, 3, 1, 2, 3]));
        let mut shown = |first: &[Vertex], second: &[Vertex], yaw: f64, pitch: f64, distance: f64| {
            let place = |solid: &[Vertex]| Placed {
                mesh: Arc::new(super::super::scene::tests::mesh(solid)),
                at: [0.; 3],
                yaw: 0,
                pitch: 0,
                low: false,
            };
            let p = Picture { focus: [0., 0., 100.], things: vec![place(first), place(second)], ..Picture::default() };
            let mut dots = vec![];
            Uploader::new(gpu.clone())
                .drawn((256, 256), 0., 0., |to| {
                    painter.draw(&p, &Eye::new(yaw, pitch, distance, 1.), &mut assets, to, (256, 256))?;
                    dots = gpu.read(to, 256, 256)?;
                    Ok(())
                })
                .unwrap();
            dots.as_chunks::<4>().0.iter().filter(|d| d[2] > 128).count()
        };
        for distance in [300., 1000., 2500., 4000.] {
            for (yaw, pitch) in [(0., 128.), (0., 383.), (200., 200.), (440., 150.), (1700., 300.)] {
                let alone = shown(&on, &[], yaw, pitch, distance);
                assert!(alone > 0, "{yaw} {pitch} {distance}");
                // whichever is drawn first
                let both = [shown(&wall, &on, yaw, pitch, distance), shown(&on, &wall, yaw, pitch, distance)];
                assert_eq!(both, [alone; 2], "{yaw} {pitch} {distance}");
            }
        }
    }

    /// Of each pair that can be in the same place, the one the game paints last shows, and what's really in
    /// front hides both.
    #[test]
    fn whats_passing_goes_over_whats_under_it_and_behind_whats_in_front() {
        use super::super::cache::tests::Fake;
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let mut assets = Assets::new(Cache::new(Fake::default()));
        // flat, facing up, and a wall facing south at `y`
        let flat = |half: f32, z: f32, colour: [u8; 4]| {
            let c = [[-half, -half, z], [half, -half, z], [half, half, z], [-half, half, z]];
            [0, 1, 2, 0, 2, 3].map(|i| Vertex { at: c[i], colour, ..Vertex::default() })
        };
        let wall = |half: f32, y: f32, high: f32, colour: [u8; 4]| {
            let c = [[-half, y, 0.], [half, y, 0.], [half, y, high], [-half, y, high]];
            [0, 1, 2, 0, 2, 3].map(|i| Vertex { at: c[i], colour, ..Vertex::default() })
        };
        let (blue, red, faint) = ([0, 0, 255, 255], [255, 0, 0, 255], [255, 0, 0, 200]);
        let place = |all: &[Vertex], low: bool| {
            let mut mesh = super::super::scene::tests::mesh(all);
            if all[0].colour[3] < 255 {
                std::mem::swap(&mut mesh.solid, &mut mesh.clear);
            }
            Placed { mesh: Arc::new(mesh), at: [0.; 3], yaw: 0, pitch: 0, low }
        };
        let mut red_dots = |p: &Picture, (yaw, pitch): (f64, f64), distance: f64| {
            let mut dots = vec![];
            Uploader::new(gpu.clone())
                .drawn((256, 256), 0., 0., |to| {
                    painter.draw(p, &Eye::new(yaw, pitch, distance, 1.), &mut assets, to, (256, 256))?;
                    dots = gpu.read(to, 256, 256)?;
                    Ok(())
                })
                .unwrap();
            dots.as_chunks::<4>().0.iter().filter(|d| d[2] > 100).count()
        };
        let ways = [(0., 383.), (0., 128.), (300., 200.), (1000., 128.), (1500., 300.)];
        for distance in [400., 1000., 2500.] {
            for way in ways {
                let mut check = |name: &str, scenery: Vec<Placed>, effect: &[Vertex], shows: bool| {
                    let picture = |things: Vec<Placed>, person: bool| {
                        let one = vec![place(effect, false)];
                        let (people, passing) = if person { (one, vec![]) } else { (vec![], one) };
                        Picture { things, people, passing, ..Picture::default() }
                    };
                    for person in [false, true] {
                        let alone = red_dots(&picture(vec![], person), way, distance);
                        let with = red_dots(&picture(scenery.clone(), person), way, distance);
                        assert!(alone > 0);
                        let right = if shows { with.abs_diff(alone) <= alone / 50 } else { with == 0 };
                        assert!(right, "{name}, {person}: {with} of {alone} from {way:?} at {distance}");
                    }
                };
                for colour in [red, faint] {
                    // the ground, what's on it, or the floor below's: 5 above to 1 below, all under it
                    for above in [-3., 0., 1., 6.] {
                        check("on the ground", vec![place(&flat(300., above, blue), true)], &flat(40., 0., colour), true);
                    }
                    // a table hides what's under it
                    check("under a table", vec![place(&flat(300., 60., blue), false)], &flat(30., 0., colour), false);
                    check("under a low roof", vec![place(&flat(300., 60., blue), true)], &flat(30., 0., colour), false);
                }
            }
            for colour in [red, faint] {
                // from the south, over and behind a wall that stands on the ground
                let both = |y: f32| vec![place(&flat(600., 5., blue), true), place(&wall(600., y, 400., blue), false)];
                for (y, shows) in [(-60., false), (60., true)] {
                    for person in [false, true] {
                        let one = vec![place(&flat(40., 0., colour), false)];
                        let (people, passing) = if person { (one, vec![]) } else { (vec![], one) };
                        let p = Picture { things: both(y), people, passing, ..Picture::default() };
                        let n = red_dots(&p, (0., 128.), distance);
                        assert_eq!(n > 0, shows, "{n} with a wall at {y}, {person}, {distance}");
                    }
                }
            }
            // a person hides what's behind them, and what's before them shows over them
            for (y, shows) in [(-20., true), (20., false)] {
                let person = place(&wall(60., 0., 200., blue), false);
                let effect = place(&wall(30., y, 60., red), false);
                let p = Picture {
                    things: vec![place(&flat(600., 5., blue), true)],
                    people: vec![person],
                    passing: vec![effect],
                    ..Picture::default()
                };
                assert_eq!(red_dots(&p, (0., 128.), distance) > 0, shows, "{y} {distance}");
            }
        }
    }

    #[test]
    fn a_sky_is_behind_everything_as_bright_as_the_game_was() {
        use super::super::cache::tests::Fake;
        use super::super::model::rgb;
        use super::super::sky::{read, tests::sheet};
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let mut assets = Assets::new(Cache::new(Fake::default()));
        let colour = 0xa2bc;
        let mut shown = |brightness: f64, focus: [f64; 3], distance: f64, yaw: f64| {
            let dome = read(&sheet(colour, brightness)).unwrap();
            let p = Picture { focus, sky: [1, 2, 3], dome, ..Picture::default() };
            let mut dots = vec![];
            Uploader::new(gpu.clone())
                .drawn((64, 64), 0., 0., |to| {
                    painter.draw(&p, &Eye::new(yaw, 128., distance, 1.), &mut assets, to, (64, 64))?;
                    dots = gpu.read(to, 64, 64)?;
                    Ok(())
                })
                .unwrap();
            <[u8; 3]>::try_from(&dots[(32 * 64 + 32) * 4..][..3]).unwrap()
        };
        for bright in [0.8, 0.5, 1.5] {
            let [r, g, b] = rgb(colour as u16).map(|c| ((f64::from(c) / 255.).powf(bright) * 255.).round() as i32);
            // it's as far away wherever the camera is
            for (focus, distance) in [([0.; 3], 1000.), ([4e5, 4e5, -500.], 60_000.)] {
                let got = shown(bright, focus, distance, 0.);
                assert!(got.iter().zip([b, g, r]).all(|(a, b)| (i32::from(*a) - b).abs() <= 1), "{got:?} for {:?}", [b, g, r]);
            }
        }
        assert_eq!(shown(0.8, [0.; 3], 1000., 1024.), [0; 3], "and only in its own direction");
    }

    /// How long each part of a picture takes while `RADCLIP_E4D`'s first recording plays, with the camera left
    /// alone, turned and flown, and while it's paused and the camera flies, in the sizes `RADCLIP_SHAPE` gives.
    /// It has as many pictures a second as `RADCLIP_RATE` says, or 240.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn a_flight_is_measured() {
        let paths = std::env::var("RADCLIP_E4D").unwrap();
        let rec = recording(std::fs::File::open(paths.split(';').next().unwrap()).unwrap(), || true).unwrap();
        let cache = Cache::new(real(rec.revision, rec.made));
        let mut stage = Stage::new(Arc::new(rec), Assets::new(cache));
        stage.past = super::super::online::tests::past(stage.past);
        all_here(&mut stage);
        stage.assets.cache.wait = super::super::cache::tests::later();
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let up = Uploader::new(gpu.clone());
        let query = |kind| {
            let (d, mut q) = (D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, None);
            // SAFETY: the descriptor and the out pointer are live locals.
            unsafe { gpu.dev.CreateQuery(&raw const d, Some(&raw mut q)) }.unwrap();
            q.unwrap()
        };
        let (whole, from, to) = (query(D3D11_QUERY_TIMESTAMP_DISJOINT), query(D3D11_QUERY_TIMESTAMP), query(D3D11_QUERY_TIMESTAMP));
        let rate: f64 = std::env::var("RADCLIP_RATE").map_or(240., |r| r.parse().unwrap());
        let shapes = std::env::var("RADCLIP_SHAPE").unwrap_or("1600x1000;2560x1440".into());
        for shape in shapes.split(';') {
            let (w, h) = shape.split_once('x').unwrap();
            let size = (w.parse().unwrap(), h.parse().unwrap());
            stage.size = size;
            for (way, playing, turning, flying) in [
                ("playing", true, false, false),
                ("turning", true, true, false),
                ("flying", true, true, true),
                ("paused", false, true, true),
            ] {
                let mut took: [Vec<f64>; 4] = Default::default();
                let (mut parts, mut corners) = ([0.; PARTS.len()], [0; 3]);
                for i in 0..700 {
                    let t = 3. + if playing { f64::from(i) / rate } else { 0. };
                    let turn = f64::from(i) / 700. * std::f64::consts::TAU;
                    let c = stage.rec.scenes[0].centre(t).unwrap();
                    stage.loose = flying.then(|| [(c.x + 15. * turn.sin()) * 128., (c.y + 15. * turn.cos()) * 128., 200.]);
                    let yaw = if turning { f64::from(i) * 9. } else { 0. };
                    let start = std::time::Instant::now();
                    let mut p = stage.at(t);
                    let eye = stage.eye(&mut p, t, &Camera { yaw, pitch: 200., zoom: 512. }, false);
                    let staged = start.elapsed();
                    // SAFETY: the queries are alive, and read into locals of their sizes once they're done.
                    let shown = unsafe {
                        gpu.ctx.Begin(&whole);
                        gpu.ctx.End(&from);
                        let start = std::time::Instant::now();
                        up.drawn(size, 0., 0., |to| painter.draw(&p, &eye, &mut stage.assets, to, size).map(|_| ())).unwrap();
                        let drawn = start.elapsed();
                        gpu.ctx.End(&to);
                        gpu.ctx.End(&whole);
                        let (mut d, mut a, mut b) = (D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default(), 0u64, 0u64);
                        while gpu.ctx.GetData(&whole, Some((&raw mut d).cast()), size_of_val(&d) as u32, 0).is_err() || d.Frequency == 0 {}
                        while gpu.ctx.GetData(&from, Some((&raw mut a).cast()), 8, 0).is_err() || a == 0 {}
                        while gpu.ctx.GetData(&to, Some((&raw mut b).cast()), 8, 0).is_err() || b == 0 {}
                        [staged.as_secs_f64(), drawn.as_secs_f64(), (b - a) as f64 / d.Frequency as f64]
                    };
                    // the first ones load things
                    if i >= 100 {
                        let all = [shown[0], shown[1], shown[2], shown[0] + shown[1]];
                        took.iter_mut().zip(all).for_each(|(t, v)| t.push(v * 1000.));
                        let mut last = std::time::Duration::ZERO;
                        for (sum, at) in parts.iter_mut().zip(&painter.parts) {
                            *sum += at.saturating_sub(last).as_secs_f64() * 1000. / 600.;
                            last = *at;
                        }
                        let bodies = p.people.iter().map(|p| p.mesh.order.len() * 3).sum();
                        let clear = p.scenery().into_iter().flatten().chain(&p.passing).map(|p| p.mesh.clear.len()).sum();
                        let passing =
                            p.things.iter().chain(&p.under).filter(|p| moves(p)).chain(&p.passing).map(|p| p.mesh.solid.len()).sum();
                        corners.iter_mut().zip([bodies, clear, passing]).for_each(|(sum, n): (_, usize)| *sum += n / 600);
                    }
                }
                for (name, t) in ["what's in view", "drawing", "graphics card", "both on the processor"].iter().zip(&mut took) {
                    t.sort_by(f64::total_cmp);
                    let average = t.iter().sum::<f64>() / t.len() as f64;
                    let (most, worst) = (t[t.len() * 99 / 100], t[t.len() - 1]);
                    println!("{shape} {way}, {name}: average {average:.2} ms, 99% {most:.2}, worst {worst:.2}");
                }
                let parts: Vec<_> = PARTS.iter().zip(parts).map(|(name, t)| format!("{name} {t:.3}")).collect();
                println!("{shape} {way}, parts of drawing in ms: {}", parts.join(", "));
                println!("{shape} {way}, corners in all: people {}, see-through {}, what moves {}", corners[0], corners[1], corners[2]);
            }
        }
    }

    /// Draws `RADCLIP_E4D`'s first recording at each of `RADCLIP_AT`'s times (as time, yaw, pitch and
    /// zoom, separated by ;, and a tile for the camera to look at instead of the player) into `RADCLIP_SHOTS`, as large as `RADCLIP_SHAPE` says (1280x720),
    /// without roofs if `RADCLIP_NO_ROOFS` is set.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn pictures_of_a_recording() {
        // SAFETY: COM is only started, for this thread's image writing.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let var = |k: &str| std::env::var(k).expect(k);
        let paths = var("RADCLIP_E4D");
        let file = std::fs::File::open(paths.split(';').next().unwrap()).unwrap();
        let rec = recording(file, || true).unwrap();
        let cache = Cache::new(real(rec.revision, rec.made));
        let mut stage = Stage::new(Arc::new(rec), Assets::new(cache));
        all_here(&mut stage);
        stage.assets.cache.wait = super::super::cache::tests::later();
        let gpu = Gpu::new().unwrap();
        let mut painter = Painter::new(gpu.clone()).unwrap();
        let shape = std::env::var("RADCLIP_SHAPE").unwrap_or("1280x720".into());
        let size = shape.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())).unwrap();
        stage.size = size;
        stage.show.roofs = std::env::var_os("RADCLIP_NO_ROOFS").is_none();
        for (n, at) in var("RADCLIP_AT").split(';').enumerate() {
            let v: Vec<f64> = at.split(',').map(|v| v.parse().unwrap()).collect();
            let camera = Camera { yaw: v[1], pitch: v[2], zoom: v[3] };
            stage.loose = (v.len() > 5).then(|| {
                let up = stage.rec.scenes[0].terrain.height(v[4], v[5], 0).unwrap_or(0.);
                [v[4] * 128., v[5] * 128., f64::from(up)]
            });
            // no zoom is the recorded camera
            for _ in 0..3 {
                println!("from maps: {:?}", {
                    let m = stage.added();
                    (m.0.len(), m.1.len())
                });
                let start = std::time::Instant::now();
                let mut p = stage.at(v[0]);
                let eye = stage.eye(&mut p, v[0], &camera, v[3] == 0.);
                let staged = start.elapsed();
                let mut pixels = vec![];
                Uploader::new(gpu.clone())
                    .drawn(size, 0., 0., |to| {
                        painter.draw(&p, &eye, &mut stage.assets, to, size)?;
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
