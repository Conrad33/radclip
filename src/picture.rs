//! Pictures read from files (thumbnails, the seek bar's previews) and frames saved as PNG, with
//! Windows' imaging component. They're made off the main thread and drawn by the interface.

use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Interface, Result};

/// Decoded pixels (premultiplied BGRA), made off the main thread.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

fn wic() -> Result<IWICImagingFactory> {
    // SAFETY: COM is running on every thread that draws or decodes images.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Reads an image file. COM must be running on this thread.
pub fn load_image(path: &str) -> Result<Pixels> {
    let f = wic()?;
    // SAFETY: a COM call with a path that outlives it.
    let d = unsafe {
        f.CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
    };
    pixels(&f, &d, u32::MAX)
}

/// Reads an image file's bytes (a JPEG or PNG), made at most `most` pixels across and down. COM must
/// be running on this thread.
pub fn decode(bytes: &[u8], most: u32) -> Result<Pixels> {
    let f = wic()?;
    // SAFETY: the stream reads `bytes`, which outlive the decoder: it's done with them once the
    // pixels are copied out below.
    unsafe {
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        pixels(&f, &d, most)
    }
}

/// The decoder's first frame as premultiplied BGRA, scaled down to fit in `most` pixels.
fn pixels(f: &IWICImagingFactory, d: &IWICBitmapDecoder, most: u32) -> Result<Pixels> {
    // SAFETY: the buffer is the size CopyPixels is told.
    unsafe {
        let frame = d.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&raw mut w, &raw mut h)?;
        let src: IWICBitmapSource = if w.max(h) > most {
            let k = f64::from(most) / f64::from(w.max(h));
            (w, h) = (((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1));
            let sc = f.CreateBitmapScaler()?;
            sc.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            sc.cast()?
        } else {
            frame.cast()?
        };
        let c = f.CreateFormatConverter()?;
        c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        c.GetSize(&raw mut w, &raw mut h)?;
        let mut data = vec![0; (w * h * 4) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

/// The picture as a PNG file's bytes.
pub fn png(p: &Pixels) -> Result<Vec<u8>> {
    encode(p, &GUID_ContainerFormatPng)
}

/// The picture as a JPEG file's bytes.
pub fn jpeg(p: &Pixels) -> Result<Vec<u8>> {
    encode(p, &GUID_ContainerFormatJpeg)
}

fn encode(p: &Pixels, container: &windows::core::GUID) -> Result<Vec<u8>> {
    use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal};
    // opaque 24-bit pixels
    let rgb: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|x| [x[0], x[1], x[2]]).collect();
    // SAFETY: COM calls on objects made here; the stream is read back at its own length.
    unsafe {
        let f = wic()?;
        let s = CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true)?;
        let e = f.CreateEncoder(container, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&raw mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or_else(windows::core::Error::empty)?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        fr.SetPixelFormat(&raw mut format)?;
        fr.WritePixels(p.h, p.w * 3, &rgb)?;
        fr.Commit()?;
        e.Commit()?;
        let mut st = STATSTG::default();
        s.Stat(&raw mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; st.cbSize as usize];
        let mut got = 0;
        s.Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&raw mut got)).ok()?;
        out.truncate(got as usize);
        Ok(out)
    }
}
