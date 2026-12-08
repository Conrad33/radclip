//! Draws egui's output with Direct3D 11, over the video in the window's back buffer.

use crate::gpu::shader;
use egui::epaint::{ImageDelta, Primitive, TextureId, Vertex};
use egui::{ClippedPrimitive, ImageData, TextureFilter, TexturesDelta};
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SRC: &[u8] = include_bytes!("ui.hlsl");

struct Texture {
    tex: Option<ID3D11Texture2D>,
    srv: ID3D11ShaderResourceView,
    nearest: bool,
}

/// A growable buffer the CPU writes each frame.
struct Buffer {
    buf: Option<ID3D11Buffer>,
    cap: usize,
    bind: D3D11_BIND_FLAG,
}

impl Buffer {
    fn new(bind: D3D11_BIND_FLAG) -> Self {
        Self { buf: None, cap: 0, bind }
    }

    /// Copies `data` in, growing the buffer when it's too small.
    fn fill<T>(&mut self, dev: &ID3D11Device, x: &ID3D11DeviceContext, data: &[T]) -> Result<()> {
        let bytes = std::mem::size_of_val(data);
        if self.buf.is_none() || bytes > self.cap {
            self.cap = bytes.next_power_of_two().max(64 * 1024);
            let d = D3D11_BUFFER_DESC {
                ByteWidth: self.cap as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: self.bind.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            self.buf = None;
            // SAFETY: the descriptor outlives the call.
            unsafe { dev.CreateBuffer(&raw const d, None, Some(&raw mut self.buf))? };
        }
        let Some(b) = &self.buf else { return Ok(()) };
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the mapping is at least `cap` bytes, which is at least `bytes`; it's unmapped before use.
        unsafe {
            x.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut m))?;
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), m.pData.cast::<u8>(), bytes);
            x.Unmap(b, 0);
        }
        Ok(())
    }
}

pub struct Renderer {
    dev: ID3D11Device,
    layout: ID3D11InputLayout,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    linear: ID3D11SamplerState,
    nearest: ID3D11SamplerState,
    vertices: Buffer,
    indices: Buffer,
    textures: HashMap<TextureId, Texture>,
}

impl Renderer {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        let vs_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/ui_vs.cso")), SRC, "ui_vs", "vs_4_0");
        let ps_code = shader(include_bytes!(concat!(env!("OUT_DIR"), "/ui_ps.cso")), SRC, "ui_ps", "ps_4_0");
        let none = windows::core::Error::empty;
        let element = |name: &'static [u8], format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: windows::core::PCSTR(name.as_ptr()),
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        // egui's Vertex: position, uv, then the colour as four bytes
        let elements = [
            element(b"POSITION\0", DXGI_FORMAT_R32G32_FLOAT, 0),
            element(b"TEXCOORD\0", DXGI_FORMAT_R32G32_FLOAT, 8),
            element(b"COLOR\0", DXGI_FORMAT_R8G8B8A8_UNORM, 16),
        ];
        let (mut layout, mut vs, mut ps, mut cb, mut blend, mut raster) = (None, None, None, None, None, None);
        let sampler = |filter| -> Result<ID3D11SamplerState> {
            let d = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut s = None;
            // SAFETY: the descriptor outlives the call.
            unsafe { dev.CreateSamplerState(&raw const d, Some(&raw mut s))? };
            s.ok_or_else(none)
        };
        // SAFETY: COM calls on a live device with descriptors and code that outlive them.
        unsafe {
            dev.CreateInputLayout(&elements, &vs_code, Some(&raw mut layout))?;
            dev.CreateVertexShader(&vs_code, None, Some(&raw mut vs))?;
            dev.CreatePixelShader(&ps_code, None, Some(&raw mut ps))?;
            let d = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            dev.CreateBuffer(&raw const d, None, Some(&raw mut cb))?;
            // colours are premultiplied
            let mut b = D3D11_BLEND_DESC::default();
            b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            dev.CreateBlendState(&raw const b, Some(&raw mut blend))?;
            let r = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: true.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            dev.CreateRasterizerState(&raw const r, Some(&raw mut raster))?;
        }
        Ok(Self {
            dev: dev.clone(),
            layout: layout.ok_or_else(none)?,
            vs: vs.ok_or_else(none)?,
            ps: ps.ok_or_else(none)?,
            cb: cb.ok_or_else(none)?,
            blend: blend.ok_or_else(none)?,
            raster: raster.ok_or_else(none)?,
            linear: sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?,
            nearest: sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?,
            vertices: Buffer::new(D3D11_BIND_VERTEX_BUFFER),
            indices: Buffer::new(D3D11_BIND_INDEX_BUFFER),
            textures: HashMap::new(),
        })
    }

    /// Lets egui paint with a texture of ours, such as the blurred video.
    pub fn set_user_texture(&mut self, id: u64, srv: ID3D11ShaderResourceView) {
        self.textures.insert(TextureId::User(id), Texture { tex: None, srv, nearest: false });
    }

    fn set_texture(&mut self, x: &ID3D11DeviceContext, id: TextureId, d: &ImageDelta) -> Result<()> {
        let ImageData::Color(img) = &d.image;
        let [w, h] = img.resolution();
        let nearest = d.options.magnification == TextureFilter::Nearest;
        let rgba: &[u8] = img.as_raw();
        if let Some(pos) = d.pos {
            // a patch of a texture that's already there
            let Some(t) = self.textures.get(&id) else { return Ok(()) };
            let Some(tex) = &t.tex else { return Ok(()) };
            let b = D3D11_BOX {
                left: pos[0] as u32,
                top: pos[1] as u32,
                front: 0,
                right: (pos[0] + w) as u32,
                bottom: (pos[1] + h) as u32,
                back: 1,
            };
            // SAFETY: the box lies inside the texture egui made, and the pixels are w×h×4 bytes.
            unsafe { x.UpdateSubresource(tex, 0, Some(&raw const b), rgba.as_ptr().cast(), (w * 4) as u32, 0) };
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1) as u32,
            Height: h.max(1) as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: rgba.as_ptr().cast(), SysMemPitch: (w * 4) as u32, SysMemSlicePitch: 0 };
        let (mut tex, mut srv) = (None, None);
        let sd = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } },
        };
        // SAFETY: the pixels are w×h×4 bytes and outlive the call; the descriptors outlive theirs.
        unsafe {
            self.dev.CreateTexture2D(&raw const desc, (w * h > 0).then_some(&raw const data), Some(&raw mut tex))?;
            let tex: ID3D11Texture2D = tex.ok_or_else(windows::core::Error::empty)?;
            self.dev.CreateShaderResourceView(&tex, Some(&raw const sd), Some(&raw mut srv))?;
            let srv = srv.ok_or_else(windows::core::Error::empty)?;
            self.textures.insert(id, Texture { tex: Some(tex), srv, nearest });
        }
        Ok(())
    }

    /// Draws one frame of egui into `rtv`, which is `size` pixels; `ppp` is pixels per point.
    pub fn render(
        &mut self,
        x: &ID3D11DeviceContext,
        rtv: &ID3D11RenderTargetView,
        size: (u32, u32),
        ppp: f32,
        prims: &[ClippedPrimitive],
        delta: &TexturesDelta,
    ) -> Result<()> {
        for (id, ds) in &delta.set {
            for d in ds {
                self.set_texture(x, *id, d)?;
            }
        }
        let mut vtx: Vec<Vertex> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();
        // (texture, first index, index count, scissor)
        let mut draws: Vec<(TextureId, u32, u32, RECT)> = Vec::new();
        for p in prims {
            let Primitive::Mesh(m) = &p.primitive else { continue };
            if m.indices.is_empty() {
                continue;
            }
            let c = p.clip_rect;
            let clip = RECT {
                left: (c.min.x * ppp).round().clamp(0.0, size.0 as f32) as i32,
                top: (c.min.y * ppp).round().clamp(0.0, size.1 as f32) as i32,
                right: (c.max.x * ppp).round().clamp(0.0, size.0 as f32) as i32,
                bottom: (c.max.y * ppp).round().clamp(0.0, size.1 as f32) as i32,
            };
            if clip.right <= clip.left || clip.bottom <= clip.top {
                continue;
            }
            let base = vtx.len() as u32;
            draws.push((m.texture_id, idx.len() as u32, m.indices.len() as u32, clip));
            vtx.extend_from_slice(&m.vertices);
            idx.extend(m.indices.iter().map(|i| i + base));
        }
        if !draws.is_empty() {
            self.vertices.fill(&self.dev, x, &vtx)?;
            self.indices.fill(&self.dev, x, &idx)?;
            let screen = [size.0 as f32 / ppp, size.1 as f32 / ppp, 0.0, 0.0];
            let vp =
                D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            // SAFETY: COM calls on live objects; the buffers hold every vertex and index drawn.
            unsafe {
                x.UpdateSubresource(&self.cb, 0, None, screen.as_ptr().cast(), 0, 0);
                x.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                x.OMSetBlendState(&self.blend, None, u32::MAX);
                x.OMSetDepthStencilState(None, 0);
                x.RSSetViewports(Some(&[vp]));
                x.RSSetState(&self.raster);
                x.IASetInputLayout(&self.layout);
                x.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                let stride = size_of::<Vertex>() as u32;
                x.IASetVertexBuffers(0, 1, Some(&raw const self.vertices.buf), Some(&raw const stride), Some(&0));
                x.IASetIndexBuffer(self.indices.buf.as_ref(), DXGI_FORMAT_R32_UINT, 0);
                x.VSSetShader(&self.vs, None);
                x.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
                x.GSSetShader(None, None);
                x.PSSetShader(&self.ps, None);
                for (tid, first, count, clip) in draws {
                    let Some(t) = self.textures.get(&tid) else { continue };
                    x.PSSetShaderResources(0, Some(&[Some(t.srv.clone())]));
                    x.PSSetSamplers(0, Some(&[Some(if t.nearest { self.nearest.clone() } else { self.linear.clone() })]));
                    x.RSSetScissorRects(Some(&[clip]));
                    x.DrawIndexed(count, first, 0);
                }
                x.PSSetShaderResources(0, Some(&[None]));
                x.RSSetState(None);
                x.OMSetBlendState(None, None, u32::MAX);
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
        Ok(())
    }
}
