//! A recording's frames as a video ffmpeg can read, for a clip.
//!
//! The bundled ffmpeg is built without raw video, so the frames go to it as H.264 in an FLV file whose
//! blocks are all "PCM" ones, which hold their pixels as they are: nothing is lost or compressed. The
//! colours are BT.709 in the limited range, as in any video.

use std::io::{self, Write};

/// Bits written from the highest down.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.used == 0 {
                self.out.push(0);
            }
            if let Some(b) = self.out.last_mut() {
                *b |= ((value >> i & 1) as u8) << (7 - self.used);
            }
            self.used = (self.used + 1) % 8;
        }
    }

    /// H.264's numbers of no fixed length.
    fn ue(&mut self, v: u32) {
        let n = 32 - (v + 1).leading_zeros();
        self.put(0, n - 1);
        self.put(v + 1, n);
    }

    /// The end of a header: a one, then zeros up to a whole byte.
    fn end(mut self) -> Vec<u8> {
        self.put(1, 1);
        self.out
    }
}

/// Keeps a header from looking like the start of another.
fn escaped(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = vec![];
    for b in data {
        // the first byte says what follows, and isn't zero
        if out.len() > 2 && out.ends_with(&[0, 0]) && *b <= 3 {
            out.push(3);
        }
        out.push(*b);
    }
    out
}

#[derive(Clone, Copy)]
struct Size {
    w: usize,
    h: usize,
}

pub struct Film<W: Write> {
    to: W,
    size: Size,
    fps: f64,
    n: u32,
    /// the frame as it's sent, kept to not make it anew each time
    buf: Vec<u8>,
}

impl<W: Write> Film<W> {
    /// Starts a video. The sides have to be even.
    pub fn new(to: W, (w, h): (u32, u32), fps: f64) -> io::Result<Self> {
        let mut f = Self { to, size: Size { w: w as usize, h: h as usize }, fps, n: 0, buf: vec![] };
        f.to.write_all(b"FLV\x01\x01\0\0\0\x09\0\0\0\0")?;
        let (sps, pps) = (f.sps(), Self::pps());
        let mut head = vec![0x17, 0, 0, 0, 0, 1, 66, 0xc0, 51, 0xff, 0xe1];
        head.extend((sps.len() as u16).to_be_bytes());
        head.extend(sps);
        head.push(1);
        head.extend((pps.len() as u16).to_be_bytes());
        head.extend(pps);
        f.tag(0, &[&head])?;
        Ok(f)
    }

    fn sps(&self) -> Vec<u8> {
        let (Size { w, h }, (mw, mh)) = (self.size, self.size.blocks());
        let mut b = Bits::default();
        b.put(0x67, 8);
        b.put(0x0042_c033, 24); // baseline, level 5.1
        for v in [0, 0, 2, 1] {
            b.ue(v); // its number, frame number bits, order as sent, frames kept
        }
        b.put(0, 1);
        b.ue(mw as u32 - 1);
        b.ue(mh as u32 - 1);
        b.put(0b111, 3); // whole frames, direct 8x8, cropped
        for v in [0, (mw * 16 - w) / 2, 0, (mh * 16 - h) / 2] {
            b.ue(v as u32);
        }
        b.put(1, 1); // about the picture: only its colours
        b.put(0b001, 3);
        b.put(0b1010, 4); // no format, limited range
        b.put(1, 1);
        b.put(0x01_0101, 24); // BT.709
        b.put(0, 6);
        escaped(&b.end())
    }

    fn pps() -> Vec<u8> {
        let mut b = Bits::default();
        b.put(0x68, 8);
        b.ue(0);
        b.ue(0);
        b.put(0, 2);
        for _ in 0..3 {
            b.ue(0);
        }
        b.put(0, 3);
        for _ in 0..3 {
            b.ue(0);
        }
        b.put(0b100, 3); // a frame can turn smoothing off
        escaped(&b.end())
    }

    fn tag(&mut self, ms: u32, parts: &[&[u8]]) -> io::Result<()> {
        let size: usize = parts.iter().map(|p| p.len()).sum();
        let mut head = [0u8; 11];
        head[0] = 9;
        head[1..4].copy_from_slice(&(size as u32).to_be_bytes()[1..]);
        head[4..7].copy_from_slice(&ms.to_be_bytes()[1..]);
        head[7] = ms.to_be_bytes()[0];
        self.to.write_all(&head)?;
        for p in parts {
            self.to.write_all(p)?;
        }
        self.to.write_all(&(size as u32 + 11).to_be_bytes())
    }

    /// Adds a picture, as BGRA.
    pub fn frame(&mut self, bgra: &[u8]) -> io::Result<()> {
        let mut b = Bits::default();
        b.put(0x65, 8);
        b.ue(0);
        b.ue(7);
        b.ue(0);
        b.put(0, 4);
        b.ue(self.n % 2); // two in a row can't have the same
        b.put(0, 2);
        b.ue(0);
        b.ue(1); // no smoothing
        b.ue(25);
        // the first block's pixels start at a whole byte
        let first = b.out;
        let mut buf = std::mem::take(&mut self.buf);
        self.size.pixels(bgra, &first, &mut buf);
        let head = [0x17, 1, 0, 0, 0];
        let ms = (f64::from(self.n) * 1000. / self.fps).round() as u32;
        let done = self.tag(ms, &[&head, &(buf.len() as u32).to_be_bytes(), &buf]);
        self.buf = buf;
        self.n += 1;
        done
    }
}

impl Size {
    fn blocks(self) -> (usize, usize) {
        (self.w.div_ceil(16), self.h.div_ceil(16))
    }

    /// Every block's pixels, on a few threads. No value is under 16, so nothing needs escaping.
    fn pixels(self, bgra: &[u8], first: &[u8], out: &mut Vec<u8>) {
        const BLOCK: usize = 2 + 384;
        let (mw, mh) = self.blocks();
        out.clear();
        out.extend(first);
        out.resize(first.len() + 384 + (mw * mh - 1) * BLOCK + 1, 0);
        if let Some(end) = out.last_mut() {
            *end = 0x80;
        }
        // the first block's own start is the header's end, two bytes longer or shorter than others'
        let (a, rest) = out.split_at_mut(first.len() + 384);
        self.block(bgra, 0, 0, &mut a[first.len()..]);
        let end = rest.len() - 1;
        let rest = &mut rest[..end];
        let share = (mw * mh - 1).div_ceil(4).max(1);
        std::thread::scope(|s| {
            for (k, part) in rest.chunks_mut(share * BLOCK).enumerate() {
                s.spawn(move || {
                    for (j, b) in part.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
                        let i = 1 + k * share + j;
                        // a PCM block's number, then zeros up to a whole byte
                        (b[0], b[1]) = (0x0d, 0);
                        self.block(bgra, i % mw, i / mw, &mut b[2..]);
                    }
                });
            }
        });
    }

    fn block(self, bgra: &[u8], mx: usize, my: usize, out: &mut [u8]) {
        let at = |x: usize, y: usize| {
            let i = (y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 4;
            [bgra[i + 2], bgra[i + 1], bgra[i]].map(i32::from)
        };
        let (x0, y0) = (mx * 16, my * 16);
        for y in 0..16 {
            for x in 0..16 {
                let [r, g, b] = at(x0 + x, y0 + y);
                out[y * 16 + x] = (16 + ((11966 * r + 40254 * g + 4064 * b + 32768) >> 16)) as u8;
            }
        }
        for y in 0..8 {
            for x in 0..8 {
                let mut sum = [0; 3];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let c = at(x0 + x * 2 + dx, y0 + y * 2 + dy);
                    (0..3).for_each(|i| sum[i] += c[i]);
                }
                let [r, g, b] = sum;
                let half = 1 << 17;
                out[256 + y * 8 + x] = (128 + ((-6596 * r - 22189 * g + 28785 * b + half) >> 18)).clamp(16, 240) as u8;
                out[320 + y * 8 + x] = (128 + ((28785 * r - 26145 * g - 2640 * b + half) >> 18)).clamp(16, 240) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_headers_are_packed_as_the_format_says() {
        let mut b = Bits::default();
        for v in [0, 1, 2, 3, 7, 25] {
            b.ue(v);
        }
        // 1, 010, 011, 00100, 0001000, 000011010
        assert_eq!(b.end(), [0b1010_0110, 0b0100_0001, 0b0000_0001, 0b1010_1000]);
        assert_eq!(escaped(&[9, 0, 0, 1, 0, 0, 0, 4]), [9, 0, 0, 3, 1, 0, 0, 3, 0, 4]);
    }

    #[test]
    fn a_frame_holds_its_pixels() {
        let mut out = vec![];
        let mut f = Film::new(&mut out, (18, 16), 10.).unwrap();
        let start = 13;
        f.frame(&[255; 18 * 16 * 4]).unwrap();
        f.frame(&[0; 18 * 16 * 4]).unwrap();
        // each tag ends with its size
        let (mut at, mut tags) = (start, vec![]);
        while at < out.len() {
            let n = u32::from_be_bytes([0, out[at + 1], out[at + 2], out[at + 3]]) as usize;
            let ms = u32::from_be_bytes([out[at + 7], out[at + 4], out[at + 5], out[at + 6]]);
            tags.push((ms, out[at + 11..at + 11 + n].to_vec()));
            at += 11 + n;
            assert_eq!(out[at..at + 4], (n as u32 + 11).to_be_bytes());
            at += 4;
        }
        assert_eq!(tags.iter().map(|t| t.0).collect::<Vec<_>>(), [0, 0, 100]);
        let count = |t: &[u8], v: u8| t[9..].iter().map(|b| usize::from(*b == v)).sum::<usize>();
        assert_eq!((count(&tags[1].1, 235), count(&tags[1].1, 128)), (512, 256 + 1), "white, and the end's 0x80");
        assert_eq!(count(&tags[2].1, 16), 512, "black");
    }
}
