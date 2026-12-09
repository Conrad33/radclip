//! The interface drawn on the CPU, over the early picture, for the moments before the graphics device
//! is ready. Does what `render.rs` and `ui.hlsl` do: egui's triangles, coloured and textured, blended
//! premultiplied, and the glass panels' blurred video as `gpu.rs` makes it.

use super::widgets::BLUR;
use crate::gpu::BLUR_SCALE;
use egui::epaint::{ImageData, Primitive, TextureId};
use egui::{ClippedPrimitive, TexturesDelta};
use std::collections::HashMap;

/// A texture as premultiplied RGBA from 0 to 1.
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Tex {
    /// Bilinear, clamped at the edges, as the graphics card's sampler.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

#[derive(Default)]
pub struct Soft {
    textures: HashMap<TextureId, Tex>,
}

impl Soft {
    pub fn textures(&mut self, delta: &TexturesDelta) {
        for (id, ds) in &delta.set {
            for d in ds {
                let ImageData::Color(img) = &d.image;
                let [w, h] = img.resolution();
                let px = img.pixels().iter().map(|c| c.to_array().map(|v| f32::from(v) / 255.0)).collect::<Vec<_>>();
                match d.pos {
                    Some([x0, y0]) => {
                        if let Some(t) = self.textures.get_mut(id) {
                            for y in 0..h.min(t.h.saturating_sub(y0)) {
                                for x in 0..w.min(t.w.saturating_sub(x0)) {
                                    t.px[(y0 + y) * t.w + x0 + x] = px[y * w + x];
                                }
                            }
                        }
                    }
                    None => {
                        self.textures.insert(*id, Tex { w, h, px });
                    }
                }
            }
        }
    }

    /// Draws `prims` (in points, `ppp` pixels each) over `bgra`, `size` pixels, as Direct3D would over
    /// the same picture: in bands across the cores, each band taking every triangle in order.
    pub fn draw(&mut self, bgra: &mut [u8], size: (u32, u32), ppp: f32, prims: &[ClippedPrimitive]) {
        let (w, h) = (size.0 as usize, size.1 as usize);
        if w == 0 || h == 0 {
            return;
        }
        self.textures.insert(BLUR, blurred(bgra, w, h));
        let n = cores();
        let band = h.div_ceil(n);
        let textures = &self.textures;
        std::thread::scope(|sc| {
            for (i, rows) in bgra.chunks_mut(band * w * 4).enumerate() {
                sc.spawn(move || {
                    let (top, bottom) = (i * band, (i * band + rows.len() / (w * 4)).min(h));
                    for cp in prims {
                        if let Primitive::Mesh(m) = &cp.primitive {
                            if let Some(tex) = textures.get(&m.texture_id) {
                                mesh(rows, w, (top, bottom), ppp, cp.clip_rect, m, tex);
                            }
                        }
                    }
                });
            }
        });
    }
}

/// Up to 8 threads, as for the early picture.
fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, std::num::NonZero::get).clamp(1, 8)
}

/// One mesh's triangles over `rows`, which are the picture's rows `top` to `bottom`.
fn mesh(rows: &mut [u8], w: usize, (top, bottom): (usize, usize), ppp: f32, clip: egui::Rect, m: &egui::Mesh, tex: &Tex) {
    let px = |v: f32, max: usize| ((v * ppp).round().max(0.0) as usize).min(max);
    let (cx0, cx1) = (px(clip.min.x, w), px(clip.max.x, w));
    let (cy0, cy1) = (px(clip.min.y, bottom).max(top), px(clip.max.y, bottom));
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let edge = |a: (f32, f32), b: (f32, f32), x: f32, y: f32| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
    for t in m.indices.as_chunks::<3>().0 {
        let v = t.map(|i| &m.vertices[i as usize]);
        let p = v.map(|v| (v.pos.x * ppp, v.pos.y * ppp));
        let (lx, hx) = (p[0].0.min(p[1].0).min(p[2].0), p[0].0.max(p[1].0).max(p[2].0));
        let (ly, hy) = (p[0].1.min(p[1].1).min(p[2].1), p[0].1.max(p[1].1).max(p[2].1));
        let (x0, x1) = ((lx.floor().max(0.0) as usize).max(cx0), (hx.ceil().max(0.0) as usize).min(cx1));
        let (y0, y1) = ((ly.floor().max(0.0) as usize).max(cy0), (hy.ceil().max(0.0) as usize).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let area = edge(p[0], p[1], p[2].0, p[2].1);
        if area.abs() < 1e-6 {
            continue;
        }
        let col = v.map(|v| v.color.to_array().map(|c| f32::from(c) / 255.0));
        // one colour and no texture to speak of (egui's white pixel): skip the sampling
        let flat = col[0] == col[1] && col[1] == col[2] && m.texture_id != BLUR && v[0].uv == v[1].uv && v[1].uv == v[2].uv;
        let flat_tex = flat.then(|| tex.sample(v[0].uv.x, v[0].uv.y));
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = &mut rows[(y - top) * w * 4..(y - top + 1) * w * 4];
            for x in x0..x1 {
                let pxc = x as f32 + 0.5;
                let b0 = edge(p[1], p[2], pxc, py) / area;
                let b1 = edge(p[2], p[0], pxc, py) / area;
                let b2 = 1.0 - b0 - b1;
                if b0 < 0.0 || b1 < 0.0 || b2 < -1e-6 {
                    continue;
                }
                let s = match flat_tex {
                    Some(s) => s,
                    None => tex.sample(b0 * v[0].uv.x + b1 * v[1].uv.x + b2 * v[2].uv.x, b0 * v[0].uv.y + b1 * v[1].uv.y + b2 * v[2].uv.y),
                };
                let src: [f32; 4] = std::array::from_fn(|i| (b0 * col[0][i] + b1 * col[1][i] + b2 * col[2][i]) * s[i]);
                if src[3] <= 0.0 && src[0] + src[1] + src[2] <= 0.0 {
                    continue;
                }
                let d = &mut row[x * 4..x * 4 + 3];
                // BGRA bytes; src is RGBA
                for (k, c) in [(0, 2), (1, 1), (2, 0)] {
                    let v = src[c] * 255.0 + f32::from(d[k]) * (1.0 - src[3]);
                    d[k] = (v.clamp(0.0, 255.0) + 0.5) as u8;
                }
            }
        }
    }
}

/// The picture an eighth the size, then blurred across and down with `ps_blur`'s weights, each step
/// in bands across the cores.
fn blurred(bgra: &[u8], w: usize, h: usize) -> Tex {
    let k = BLUR_SCALE as usize;
    let (bw, bh) = (w.div_ceil(k).max(1), h.div_ceil(k).max(1));
    let rows = |f: &(dyn Fn(usize, usize) -> [f32; 4] + Sync)| -> Vec<[f32; 4]> {
        // small enough that threads cost more than they save
        (0..bw * bh).map(|i| f(i % bw, i / bw)).collect::<Vec<_>>()
    };
    // 4 by 4 samples in each block, as the graphics card's first pass
    let small = rows(&|bx, by| {
        let mut c = [0.0f32; 4];
        for sy in 0..4 {
            for sx in 0..4 {
                let x = (bx * k + sx * k / 4 + k / 8).min(w - 1);
                let y = (by * k + sy * k / 4 + k / 8).min(h - 1);
                let i = (y * w + x) * 4;
                for (o, b) in [(0, 2), (1, 1), (2, 0)] {
                    c[o] += f32::from(bgra[i + b]) / 255.0 / 16.0;
                }
            }
        }
        c[3] = 1.0;
        c
    });
    const WT: [f32; 5] = [0.1974, 0.1747, 0.1210, 0.0656, 0.0400];
    let pass = |src: &[[f32; 4]], dx: isize, dy: isize| {
        rows(&|x, y| {
            let at = |s: isize| {
                let sx = (x as isize + dx * s).clamp(0, bw as isize - 1) as usize;
                let sy = (y as isize + dy * s).clamp(0, bh as isize - 1) as usize;
                src[sy * bw + sx]
            };
            let mut c = at(0).map(|v| v * WT[0]);
            for (j, wt) in WT.iter().enumerate().skip(1) {
                let (a, b) = (at(j as isize), at(-(j as isize)));
                for i in 0..3 {
                    c[i] += (a[i] + b[i]) * wt;
                }
            }
            c[3] = 1.0;
            c
        })
    };
    let across = pass(&small, 1, 0);
    let px = pass(&across, 0, 1);
    Tex { w: bw, h: bh, px }
}
