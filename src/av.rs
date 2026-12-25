//! FFmpeg's libraries (radclip-av.dll) behind small safe-to-drop types.

use crate::avsys::*;
use crate::gpu::{Colour, Frame, Gpu, Look, PlaneData, Uploader};
use crate::logic::subs;
use crate::stretch::Sample;
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr::{null, null_mut};
use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, ID3D11VideoDevice};
use windows::core::Interface;

pub const NOPTS: i64 = i64::MIN;
const EAGAIN: c_int = -11;

fn err(code: c_int) -> String {
    let mut b = [0i8; 128];
    // SAFETY: the buffer's own size is given, and FFmpeg ends it with a null.
    unsafe {
        av_strerror(code, b.as_mut_ptr(), b.len() as _);
        CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned()
    }
}

fn q(r: AVRational) -> f64 {
    if r.den == 0 { 0.0 } else { f64::from(r.num) / f64::from(r.den) }
}

macro_rules! owned {
    ($name:ident, $t:ty, $alloc:expr, $free:ident) => {
        pub struct $name(pub *mut $t);
        // SAFETY: FFmpeg objects may move between threads; nothing shares them.
        unsafe impl Send for $name {}
        impl $name {
            pub fn new() -> Self {
                // SAFETY: a plain allocation.
                let p = unsafe { $alloc };
                assert!(!p.is_null(), "out of memory");
                $name(p)
            }
        }
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: the pointer is this struct's own.
                unsafe { $free(&raw mut self.0) }
            }
        }
    };
}
owned!(Packet, AVPacket, av_packet_alloc(), av_packet_free);

/// A planar format the textures and the early picture take as it is: how many luma pixels each
/// chroma sample covers across and down, and the bits in a sample.
fn planar(format: AVPixelFormat) -> Option<(u32, u32, u32)> {
    Some(match format {
        AV_PIX_FMT_YUV420P | AV_PIX_FMT_YUVJ420P => (2, 2, 8),
        AV_PIX_FMT_YUV422P | AV_PIX_FMT_YUVJ422P => (2, 1, 8),
        AV_PIX_FMT_YUV444P | AV_PIX_FMT_YUVJ444P | AV_PIX_FMT_GBRP => (1, 1, 8),
        AV_PIX_FMT_YUV420P10LE => (2, 2, 10),
        AV_PIX_FMT_YUV422P10LE => (2, 1, 10),
        AV_PIX_FMT_YUV444P10LE | AV_PIX_FMT_GBRP10LE => (1, 1, 10),
        AV_PIX_FMT_YUV420P12LE => (2, 2, 12),
        AV_PIX_FMT_YUV422P12LE => (2, 1, 12),
        AV_PIX_FMT_YUV444P12LE | AV_PIX_FMT_GBRP12LE => (1, 1, 12),
        _ => return None,
    })
}
owned!(AvFrame, AVFrame, av_frame_alloc(), av_frame_free);

/// A video or audio file being read.
pub struct Input {
    ctx: *mut AVFormatContext,
    /// the video stream; None in an audio file
    pub video: Option<usize>,
    /// the cover picture's stream (an audio file's album art)
    cover: Option<usize>,
    /// stream numbers of the audio tracks, in order
    pub audio: Vec<usize>,
    /// stream numbers of the text subtitles, in order, and how each is written
    pub subs: Vec<(usize, subs::Kind)>,
    /// seconds; 0 when unknown
    pub duration: f64,
    /// seconds taken off every timestamp
    pub origin: f64,
    /// the file's size in bytes
    size: u64,
    /// packets read while looking for a keyframe after a seek, for `read` to give first
    held: VecDeque<Packet>,
}
// SAFETY: only the thread that owns it uses the context.
unsafe impl Send for Input {}

impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: the context is this struct's own.
        unsafe { avformat_close_input(&raw mut self.ctx) }
    }
}

impl Input {
    pub fn open(path: &str) -> Result<Input, String> {
        // SAFETY: FFmpeg calls on this function's own objects, with strings that outlive them; stream
        // pointers are valid for as long as the context.
        unsafe {
            av_log_set_level(AV_LOG_QUIET as c_int);
            // the file protocol by name, so a path can't be taken for another one
            let url = CString::new(format!("file:{path}")).map_err(|e| e.to_string())?;
            let mut ctx = null_mut();
            let r = avformat_open_input(&raw mut ctx, url.as_ptr(), null(), null_mut());
            if r < 0 {
                return Err(err(r));
            }
            let size = std::fs::metadata(path).map_or(0, |m| m.len());
            let mut me = Input {
                ctx,
                video: None,
                cover: None,
                audio: vec![],
                subs: vec![],
                duration: 0.0,
                origin: 0.0,
                size,
                held: VecDeque::new(),
            };
            // MP4 and MKV headers say everything needed. Reading packets to find out more takes a
            // while, so it's only done when something is missing.
            if me.streams().is_empty() || (*ctx).duration <= 0 || me.streams().iter().any(|s| !complete(*s)) {
                avformat_find_stream_info(ctx, null_mut());
            }
            if (*ctx).start_time != NOPTS && (*ctx).start_time.abs() > 500_000 {
                me.origin = (*ctx).start_time as f64 / 1e6;
            }
            let streams = me.streams();
            let is = |s: &*mut AVStream, t| (*(**s).codecpar).codec_type == t;
            let cover = AV_DISPOSITION_ATTACHED_PIC as c_int;
            let video = streams.iter().position(|s| is(s, AVMEDIA_TYPE_VIDEO) && (**s).disposition & cover == 0);
            let pic = streams.iter().position(|s| (**s).disposition & cover != 0 && (**s).attached_pic.size > 0);
            let audio: Vec<usize> = (0..streams.len()).filter(|i| is(&streams[*i], AVMEDIA_TYPE_AUDIO)).collect();
            if video.is_none() && audio.is_empty() {
                return Err("No video or sound in this file".into());
            }
            let subs: Vec<_> =
                streams.iter().enumerate().filter_map(|(i, s)| Some((i, subtitle_kind((*(**s).codecpar).codec_id)?))).collect();
            for (i, s) in streams.iter().enumerate() {
                if Some(i) != video && !is(s, AVMEDIA_TYPE_AUDIO) && subs.iter().all(|x| x.0 != i) {
                    (**s).discard = AVDISCARD_ALL;
                }
            }
            // times count from the video's start: in an MPEG-TS the sound often starts a little before it
            if me.origin != 0.0
                && let Some(v) = video
                && (*streams[v]).start_time != NOPTS
            {
                me.origin = (*streams[v]).start_time as f64 * me.base(v);
            }
            (me.video, me.cover, me.audio, me.subs) = (video, pic, audio, subs);
            me.duration = if (*ctx).duration > 0 { (*ctx).duration as f64 / 1e6 } else { 0.0 };
            Ok(me)
        }
    }

    fn streams(&self) -> &[*mut AVStream] {
        // SAFETY: the context holds nb_streams pointers.
        unsafe {
            let n = (*self.ctx).nb_streams as usize;
            if n == 0 { &[] } else { std::slice::from_raw_parts((*self.ctx).streams, n) }
        }
    }

    pub fn params(&self, stream: usize) -> *const AVCodecParameters {
        // SAFETY: streams live as long as the context.
        unsafe { (*self.streams()[stream]).codecpar }
    }

    /// Seconds per timestamp unit.
    pub fn base(&self, stream: usize) -> f64 {
        // SAFETY: as above.
        unsafe { q((*self.streams()[stream]).time_base) }
    }

    /// The video's own bitrate (kbps): its stream's, when the file says (FFmpeg works it out for MP4),
    /// else the file's size ÷ its length − its audio. An audio track that doesn't say
    /// counts as 128 kbps, the stereo AAC rate YouTube and Twitch recommend.
    pub fn video_kbps(&self) -> Option<f64> {
        let kbps = |stream: usize| {
            // SAFETY: streams and their parameters live as long as the context.
            let b = unsafe { (*self.params(stream)).bit_rate };
            (b > 0).then_some(b as f64 / 1000.0)
        };
        let v = self.video?;
        if let Some(v) = kbps(v) {
            return Some(v);
        }
        let audio: f64 = self.audio.iter().map(|a| kbps(*a).unwrap_or(128.0)).sum();
        (self.size > 0 && self.duration > 0.0).then_some(self.size as f64 * 8.0 / 1000.0 / self.duration - audio).filter(|v| *v > 0.0)
    }

    /// The video's average frame rate, if the file says; 0 without a video.
    pub fn fps(&self) -> f64 {
        let Some(v) = self.video else { return 0.0 };
        // SAFETY: as above.
        unsafe {
            let s = &*self.streams()[v];
            let f = q(s.avg_frame_rate);
            if f > 0.0 { f } else { q(s.r_frame_rate) }
        }
    }

    /// Clockwise quarter turns to show the video upright, and its pixel shape.
    pub fn look(&self) -> (u32, f64) {
        let Some(v) = self.video else { return (0, 1.0) };
        // SAFETY: the display matrix side data is nine ints when it's there.
        unsafe {
            let s = self.streams()[v];
            let p = &*(*s).codecpar;
            let sd = av_packet_side_data_get(p.coded_side_data, p.nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
            let turns = if sd.is_null() || (*sd).size < 36 {
                0
            } else {
                let a = av_display_rotation_get((*sd).data.cast());
                if a.is_finite() { ((-a / 90.0).round() as i32).rem_euclid(4) as u32 } else { 0 }
            };
            let sar = q(av_guess_sample_aspect_ratio(self.ctx, s, null_mut()));
            (turns, if sar > 0.0 { sar } else { 1.0 })
        }
    }

    /// The next packet; None at the end (or when the rest can't be read).
    pub fn read(&mut self) -> Option<Packet> {
        if let Some(p) = self.held.pop_front() {
            return Some(p);
        }
        let p = Packet::new();
        for _ in 0..100 {
            // SAFETY: FFmpeg fills the packet it's given.
            match unsafe { av_read_frame(self.ctx, p.0) } {
                0 => return Some(p),
                EAGAIN => {}
                _ => return None,
            }
        }
        None
    }

    /// Moves to the keyframe at or before t; in an audio file, to the packet there.
    pub fn seek(&mut self, t: f64) {
        self.held.clear();
        // without a video, the file's own time (stream -1 counts in microseconds)
        let (stream, base) = self.video.map_or((-1, 1e-6), |v| (v as c_int, self.base(v)));
        let origin = self.origin;
        let at = |t: f64| ((t + origin) / base).floor() as i64;
        let goal = at(t);
        self.seek_ts(stream, goal);
        let Some(v) = self.video else { return };
        // A file with no index of its keyframes (MPEG-TS, MPEG-PS) lands on whatever packet is at
        // that time, and the decoder can't start until the next keyframe, seconds on: look back for
        // the one before.
        if self.next_is_key(v) {
            return;
        }
        let mut back = 1.0;
        loop {
            self.held.clear();
            let from = t - back;
            if from <= 0.0 {
                self.seek_byte(0);
                return;
            }
            self.seek_ts(stream, at(from));
            if let Some(pos) = self.last_key(v, goal) {
                self.held.clear();
                self.seek_byte(pos);
                return;
            }
            back *= 2.0;
        }
    }

    fn seek_ts(&mut self, stream: c_int, ts: i64) {
        // SAFETY: plain FFmpeg calls on this context.
        unsafe {
            if avformat_seek_file(self.ctx, stream, i64::MIN, ts, ts, 0) < 0 {
                avformat_seek_file(self.ctx, stream, i64::MIN, ts, i64::MAX, AVSEEK_FLAG_BACKWARD as c_int);
            }
        }
    }

    fn seek_byte(&mut self, pos: i64) {
        // SAFETY: a plain FFmpeg call on this context.
        unsafe { avformat_seek_file(self.ctx, -1, i64::MIN, pos, i64::MAX, AVSEEK_FLAG_BYTE as c_int) };
    }

    /// Whether the next video packet is a keyframe (or there's none); the packets read to find out
    /// are held for `read`.
    fn next_is_key(&mut self, v: usize) -> bool {
        for _ in 0..4096 {
            let Some(p) = self.read() else { return true };
            let found = (p.stream() == v).then(|| p.key());
            self.held.push_back(p);
            if let Some(key) = found {
                return key;
            }
        }
        true
    }

    /// Reads on to the video packet past ts: where the last keyframe at or before it starts.
    fn last_key(&mut self, v: usize, ts: i64) -> Option<i64> {
        let mut pos = None;
        while let Some(p) = self.read() {
            if p.stream() != v {
                continue;
            }
            let (pts, dts) = p.times();
            if dts.or(pts).is_some_and(|d| d > ts) {
                break;
            }
            if p.key() && pts.or(dts).is_none_or(|t| t <= ts) && p.pos() >= 0 {
                pos = Some(p.pos());
            }
        }
        pos
    }

    /// The text subtitle tracks, in `subs`' order.
    pub fn sub_tracks(&self) -> Vec<subs::Track> {
        let track = |(i, _): &(usize, subs::Kind)| {
            // SAFETY: streams live as long as the context.
            let (tags, flags) = unsafe {
                let s = &*self.streams()[*i];
                (tags(s.metadata), s.disposition as u32)
            };
            let get = |k: &str| tags.iter().find(|t| t.0.eq_ignore_ascii_case(k)).map_or_else(String::new, |t| t.1.trim().to_string());
            subs::Track {
                lang: get("language"),
                name: get("title"),
                default: flags & AV_DISPOSITION_DEFAULT != 0,
                forced: flags & AV_DISPOSITION_FORCED != 0,
            }
        };
        self.subs.iter().map(track).collect()
    }

    /// The cover picture's file (a JPEG or PNG), if the file has one.
    pub fn cover(&self) -> Option<Vec<u8>> {
        // SAFETY: the picture's packet belongs to its stream, which lives as long as the context.
        unsafe {
            let p = &(*self.streams()[self.cover?]).attached_pic;
            (!p.data.is_null() && p.size > 0).then(|| std::slice::from_raw_parts(p.data, p.size as usize).to_vec())
        }
    }
}

/// What a file's header says about it, for the info panel.
pub struct About {
    /// FFmpeg's name for the container: "mov,mp4,m4a,3gp,3g2,mj2", "matroska,webm"…
    pub format: String,
    /// seconds; 0 when unknown
    pub duration: f64,
    pub tags: Vec<(String, String)>,
    pub streams: Vec<StreamAbout>,
}

/// One stream of a file, as its header describes it.
pub struct StreamAbout {
    pub kind: AVMediaType,
    pub codec: AVCodecID,
    /// the decoder's description of the codec; empty when there's no decoder for it
    pub codec_desc: String,
    /// the codec's four letters in the file, when it has them
    pub fourcc: u32,
    pub width: i32,
    pub height: i32,
    /// the average frame rate; 0 when the file doesn't say
    pub fps: f64,
    pub sample_rate: i32,
    pub channels: i32,
    /// the container's "play this by default" flag
    pub default: bool,
    /// a cover picture rather than a video
    pub cover: bool,
    pub tags: Vec<(String, String)>,
}

impl Input {
    pub fn about(&self) -> About {
        // SAFETY: the context, its format and its streams live as long as self; FFmpeg's strings end in a null.
        unsafe {
            let name =
                |p: *const std::ffi::c_char| if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
            let streams = self.streams().iter().map(|s| {
                let s = &**s;
                let p = &*s.codecpar;
                let dec = avcodec_find_decoder(p.codec_id);
                StreamAbout {
                    kind: p.codec_type,
                    codec: p.codec_id,
                    codec_desc: if dec.is_null() { String::new() } else { name((*dec).long_name) },
                    fourcc: p.codec_tag,
                    width: p.width,
                    height: p.height,
                    fps: q(s.avg_frame_rate),
                    sample_rate: p.sample_rate,
                    channels: p.ch_layout.nb_channels,
                    default: s.disposition & AV_DISPOSITION_DEFAULT as c_int != 0,
                    cover: s.disposition & AV_DISPOSITION_ATTACHED_PIC as c_int != 0,
                    tags: tags(s.metadata),
                }
            });
            About {
                format: name((*(*self.ctx).iformat).name),
                duration: self.duration,
                tags: tags((*self.ctx).metadata),
                streams: streams.collect(),
            }
        }
    }

    /// The presentation time of every video packet, in the order they're stored, read without decoding.
    /// None when `stop` says to give up partway.
    /// An audio file has none.
    pub fn video_times(&mut self, stop: impl Fn() -> bool) -> Option<(Vec<i64>, f64)> {
        let Some(video) = self.video else { return Some((vec![], 1.0)) };
        for (i, s) in self.streams().iter().enumerate() {
            if i != video {
                // SAFETY: the stream lives as long as the context.
                unsafe { (**s).discard = AVDISCARD_ALL };
            }
        }
        // (pts, dts) of each packet
        let mut times = Vec::new();
        let mut n = 0u32;
        while let Some(p) = self.read() {
            if p.stream() == video {
                times.push(p.times());
            }
            n = n.wrapping_add(1);
            if n.is_multiple_of(1024) && stop() {
                return None;
            }
        }
        // MPEG program streams give only some packets a pts. Mixed with the dts of the others,
        // which run a frame or more behind, frames would land on each other's times; the dts alone
        // are one per frame, the same times in decode order.
        let all_pts = times.iter().all(|(pts, _)| pts.is_some());
        let times = times.into_iter().filter_map(|(pts, dts)| if all_pts { pts } else { dts.or(pts) }).collect();
        Some((times, self.base(video)))
    }
}

/// An FFmpeg dictionary as libavutil lays it out. radclip-av.dll doesn't export av_dict_get, so the
/// entries are read directly; the layout hasn't changed since dictionaries began.
#[repr(C)]
struct Dict {
    count: c_int,
    elems: *const DictEntry,
}
#[repr(C)]
struct DictEntry {
    key: *const std::ffi::c_char,
    value: *const std::ffi::c_char,
}

/// A dictionary's (key, value) pairs; FFmpeg keeps stream and file tags in them.
fn tags(d: *const AVDictionary) -> Vec<(String, String)> {
    if d.is_null() {
        return vec![];
    }
    // SAFETY: a non-null dictionary is a Dict holding `count` entries of two null-terminated strings.
    unsafe {
        let d = &*d.cast::<Dict>();
        if d.elems.is_null() || d.count <= 0 {
            return vec![];
        }
        let s = |p: *const std::ffi::c_char| if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
        std::slice::from_raw_parts(d.elems, d.count as usize).iter().map(|e| (s(e.key), s(e.value))).collect()
    }
}

/// How a subtitle codec's text is written; None for the ones that are pictures.
fn subtitle_kind(id: AVCodecID) -> Option<subs::Kind> {
    match id {
        AV_CODEC_ID_SUBRIP | AV_CODEC_ID_WEBVTT | AV_CODEC_ID_TEXT => Some(subs::Kind::Plain),
        AV_CODEC_ID_ASS | AV_CODEC_ID_SSA => Some(subs::Kind::Ass),
        AV_CODEC_ID_MOV_TEXT => Some(subs::Kind::Mov),
        _ => None,
    }
}

/// Whether a stream's header is enough to decode it.
/// # Safety
/// `s` must be a live stream of an open format context.
unsafe fn complete(s: *mut AVStream) -> bool {
    // SAFETY: s is a live stream, as the caller guarantees, and its codecpar is always set.
    unsafe {
        let p = &*(*s).codecpar;
        match p.codec_type {
            AVMEDIA_TYPE_VIDEO => {
                p.codec_id != AV_CODEC_ID_NONE
                    && p.width > 0
                    && p.height > 0
                    && (p.extradata_size > 0 || !matches!(p.codec_id, AV_CODEC_ID_H264 | AV_CODEC_ID_HEVC))
            }
            AVMEDIA_TYPE_AUDIO => p.codec_id != AV_CODEC_ID_NONE && p.sample_rate > 0 && p.ch_layout.nb_channels > 0,
            _ => true,
        }
    }
}

impl Packet {
    pub fn stream(&self) -> usize {
        // SAFETY: the packet is valid.
        unsafe { (*self.0).stream_index as usize }
    }
    pub fn size(&self) -> usize {
        // SAFETY: as above.
        unsafe { (*self.0).size as usize }
    }
    pub fn data(&self) -> &[u8] {
        // SAFETY: the packet's data is `size` bytes, and lives as long as it does.
        unsafe {
            let p = &*self.0;
            if p.data.is_null() || p.size <= 0 { &[] } else { std::slice::from_raw_parts(p.data, p.size as usize) }
        }
    }
    /// how long it shows, in its stream's units; 0 when unknown
    pub fn duration(&self) -> i64 {
        // SAFETY: the packet is valid.
        unsafe { (*self.0).duration }
    }
    pub fn key(&self) -> bool {
        // SAFETY: as above.
        unsafe { (*self.0).flags & AV_PKT_FLAG_KEY as c_int != 0 }
    }
    /// where in the file the packet starts; -1 when unknown
    pub fn pos(&self) -> i64 {
        // SAFETY: the packet is valid.
        unsafe { (*self.0).pos }
    }
    /// pts and dts, when the packet has them
    pub fn times(&self) -> (Option<i64>, Option<i64>) {
        // SAFETY: as above.
        let (pts, dts) = unsafe { ((*self.0).pts, (*self.0).dts) };
        let some = |t| (t != NOPTS).then_some(t);
        (some(pts), some(dts))
    }

    /// The timestamp (pts, else dts).
    pub fn ts(&self) -> Option<i64> {
        // SAFETY: as above.
        unsafe { [(*self.0).pts, (*self.0).dts].into_iter().find(|t| *t != NOPTS) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// on the graphics card
    Card,
    /// on the CPU, all threads
    Cpu,
    /// on the CPU, for a single frame with no delay
    One,
}

pub struct Decoder {
    ctx: *mut AVCodecContext,
    pub mode: Mode,
}
// SAFETY: only the thread that owns it uses the context.
unsafe impl Send for Decoder {}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the context is this struct's own.
        unsafe { avcodec_free_context(&raw mut self.ctx) }
    }
}

/// Picks the graphics card's format when it's offered, else the first one in memory. Only 4:2:0 in 8
/// or 10 bits stays on the card: `Uploader::decoded` reads NV12 and P010, and nothing else.
unsafe extern "C" fn pick_card(c: *mut AVCodecContext, mut f: *const AVPixelFormat) -> AVPixelFormat {
    // SAFETY: FFmpeg passes its own live context and a list of formats that ends with AV_PIX_FMT_NONE.
    unsafe {
        let fits = matches!((*c).sw_pix_fmt, AV_PIX_FMT_YUV420P | AV_PIX_FMT_YUVJ420P | AV_PIX_FMT_YUV420P10LE);
        let mut memory = AV_PIX_FMT_NONE;
        while *f != AV_PIX_FMT_NONE {
            match *f {
                AV_PIX_FMT_D3D11 if fits => return AV_PIX_FMT_D3D11,
                AV_PIX_FMT_D3D11
                | AV_PIX_FMT_D3D11VA_VLD
                | AV_PIX_FMT_DXVA2_VLD
                | AV_PIX_FMT_D3D12
                | AV_PIX_FMT_VULKAN
                | AV_PIX_FMT_CUDA => {}
                x if memory == AV_PIX_FMT_NONE => memory = x,
                _ => {}
            }
            f = f.add(1);
        }
        memory
    }
}

/// The start of FFmpeg's `AVD3D11VADeviceContext`.
#[repr(C)]
struct D3d11Context {
    device: *mut c_void,
}

impl Decoder {
    pub fn open(par: *const AVCodecParameters, base: f64, mode: Mode, gpu: Option<&Gpu>) -> Result<Decoder, String> {
        // SAFETY: FFmpeg calls on this function's own objects; the device reference given to FFmpeg is
        // its own (into_raw), released when its context goes.
        unsafe {
            let id = (*par).codec_id;
            // dav1d decodes AV1 on the CPU; FFmpeg's own AV1 decoder only drives graphics cards
            let mut codec = null();
            if mode == Mode::Card && id == AV_CODEC_ID_AV1 {
                codec = avcodec_find_decoder_by_name(c"av1".as_ptr());
            }
            if codec.is_null() {
                codec = avcodec_find_decoder(id);
            }
            if codec.is_null() {
                return Err("This format isn't supported".into());
            }
            let me = Decoder { ctx: avcodec_alloc_context3(codec), mode };
            let c = &mut *me.ctx;
            avcodec_parameters_to_context(c, par);
            c.pkt_timebase = AVRational { num: 1, den: (1.0 / base).round().max(1.0) as c_int };
            match mode {
                Mode::Card => {
                    let gpu = gpu.ok_or("No graphics card")?;
                    gpu.dev.cast::<ID3D11VideoDevice>().map_err(|e| e.message())?;
                    let offered = (0..64)
                        .map(|i| avcodec_get_hw_config(codec, i))
                        .take_while(|h| !h.is_null())
                        .any(|h| (*h).device_type == AV_HWDEVICE_TYPE_D3D11VA);
                    if !offered {
                        return Err("Not decoded by graphics cards".into());
                    }
                    let mut hw = av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_D3D11VA);
                    if hw.is_null() {
                        return Err("out of memory".into());
                    }
                    let d = (*(*hw).data.cast::<AVHWDeviceContext>()).hwctx.cast::<D3d11Context>();
                    (*d).device = gpu.dev.clone().into_raw();
                    let r = av_hwdevice_ctx_init(hw);
                    if r < 0 {
                        av_buffer_unref(&raw mut hw);
                        return Err(err(r));
                    }
                    c.hw_device_ctx = hw;
                    c.get_format = Some(pick_card);
                    c.extra_hw_frames = 4;
                    c.thread_count = 1;
                }
                Mode::Cpu => c.thread_count = 0,
                Mode::One => {
                    c.thread_count = std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as c_int;
                    c.thread_type = FF_THREAD_SLICE as c_int;
                }
            }
            let r = avcodec_open2(c, codec, null_mut());
            if r < 0 {
                return Err(err(r));
            }
            Ok(me)
        }
    }

    /// Gives the decoder a packet, or None to get its last frames out.
    pub fn send(&mut self, p: Option<&Packet>) -> bool {
        // SAFETY: the packet, when given, is valid for the call.
        unsafe { avcodec_send_packet(self.ctx, p.map_or(null(), |p| p.0.cast_const())) >= 0 }
    }

    pub fn receive(&mut self) -> Option<AvFrame> {
        let f = AvFrame::new();
        // SAFETY: FFmpeg fills the frame it's given.
        (unsafe { avcodec_receive_frame(self.ctx, f.0) } >= 0).then_some(f)
    }

    pub fn flush(&mut self) {
        // SAFETY: a plain call on this context.
        unsafe { avcodec_flush_buffers(self.ctx) }
    }

    /// Skips frames no other frame needs, to reach a seek's target sooner.
    pub fn skip_nonref(&mut self, on: bool) {
        // SAFETY: the field may be changed between packets.
        unsafe { (*self.ctx).skip_frame = if on { AVDISCARD_NONREF } else { AVDISCARD_DEFAULT } }
    }
}

impl AvFrame {
    /// A picture (premultiplied BGRA) as a frame, for an audio file's cover. It's shown as if over
    /// black, so its premultiplied colours are what shows.
    pub fn from_pixels(p: &crate::picture::Pixels) -> Result<AvFrame, String> {
        let frame = AvFrame::new();
        // SAFETY: the frame is new; each row copied fits the buffer FFmpeg allocated for this size.
        unsafe {
            let f = &mut *frame.0;
            (f.width, f.height, f.format) = (p.w as c_int, p.h as c_int, AV_PIX_FMT_BGRA);
            // the scaler turns it into limited-range BT.601, as it does any RGB frame
            f.colorspace = AVCOL_SPC_RGB;
            let r = av_frame_get_buffer(frame.0, 0);
            if r < 0 {
                return Err(err(r));
            }
            let row = p.w as usize * 4;
            for (y, src) in p.data.chunks_exact(row).take(p.h as usize).enumerate() {
                std::ptr::copy_nonoverlapping(src.as_ptr(), f.data[0].add(y * f.linesize[0] as usize), row);
            }
        }
        Ok(frame)
    }

    pub fn pts(&self) -> Option<i64> {
        // SAFETY: the frame is valid.
        unsafe { [(*self.0).best_effort_timestamp, (*self.0).pts].into_iter().find(|t| *t != NOPTS) }
    }
    pub fn duration(&self) -> i64 {
        // SAFETY: as above.
        unsafe { (*self.0).duration.max(0) }
    }
    pub fn on_card(&self) -> bool {
        // SAFETY: as above.
        unsafe { (*self.0).format == AV_PIX_FMT_D3D11 }
    }
    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        // SAFETY: as above.
        unsafe { ((*self.0).width as u32, (*self.0).height as u32) }
    }

    fn colour(&self) -> Colour {
        // SAFETY: the frame is valid; the mastering data is FFmpeg's own struct.
        unsafe {
            let f = &*self.0;
            let hd = f.height >= 720 || f.width >= 1280;
            let matrix = match f.colorspace {
                AVCOL_SPC_RGB => 0,
                AVCOL_SPC_BT709 => 709,
                AVCOL_SPC_BT2020_NCL | AVCOL_SPC_BT2020_CL => 2020,
                AVCOL_SPC_UNSPECIFIED | AVCOL_SPC_RESERVED if hd => 709,
                _ => 601,
            };
            let transfer = match f.color_trc {
                AVCOL_TRC_SMPTE2084 => 1,
                AVCOL_TRC_ARIB_STD_B67 => 2,
                _ => 0,
            };
            let jpeg = matches!(f.format, AV_PIX_FMT_YUVJ420P | AV_PIX_FMT_YUVJ422P | AV_PIX_FMT_YUVJ444P);
            Colour {
                full_range: f.color_range == AVCOL_RANGE_JPEG || jpeg || matrix == 0,
                matrix,
                transfer,
                wide: f.color_primaries == AVCOL_PRI_BT2020,
                peak: 1000.0 / 203.0,
            }
        }
    }

    /// Puts the frame in textures. `turns` and `sar` are the file's rotation and pixel shape.
    /// `scaler` converts formats the shader doesn't read; one per video, so it's made once.
    pub fn upload(&self, up: &Uploader, scaler: &mut Scaler, pts: f64, dur: f64, turns: u32, sar: f64) -> Result<Frame, String> {
        // SAFETY: the frame is valid; its planes are as big as its format says, and a D3D11 frame's
        // first two pointers are its texture and the index in it.
        unsafe {
            let f = &*self.0;
            let (cl, ct) = (f.crop_left as u32, f.crop_top as u32);
            let (w, h) = (f.width as u32 - cl - f.crop_right as u32, f.height as u32 - ct - f.crop_bottom as u32);
            let wide = (f64::from(w) * sar).round() as u32;
            let shown = if turns % 2 == 1 { (h, wide) } else { (wide, h) };
            let look = |crop| Look { crop, colour: self.colour(), turns, shown };
            if self.on_card() {
                let p = f.data[0].cast::<c_void>();
                let tex = ID3D11Texture2D::from_raw_borrowed(&p).ok_or("no texture")?;
                return up.decoded(tex, f.data[1] as usize as u32, pts, dur, look((cl, ct, w, h))).map_err(|e| e.message());
            }
            // rows stored bottom up (some raw video) go through the scaler, which reads them either way
            let planar = planar(f.format).filter(|_| f.linesize[..3].iter().all(|l| *l >= 0));
            let Some((cw, ch, depth)) = planar else { return scaler.convert(self)?.upload(up, scaler, pts, dur, turns, sar) };
            let (fw, fh) = (f.width as u32, f.height as u32);
            let plane = |i: usize, w, h| PlaneData { ptr: f.data[i], stride: f.linesize[i] as u32, w, h };
            let (uw, uh) = (fw.div_ceil(cw), fh.div_ceil(ch));
            up.planar([plane(0, fw, fh), plane(1, uw, uh), plane(2, uw, uh)], depth, pts, dur, look((cl, ct, w, h)))
                .map_err(|e| e.message())
        }
    }

    /// The frame as BGRA, to paint before the graphics card is ready, and the size it shows at.
    /// `turns` and `sar` are the file's rotation and pixel shape. The colours are worked out as the
    /// shader does, with its matrix and its way of reading chroma between samples, so the picture
    /// doesn't change when the card takes over. Not HDR or wide colour, which the shader tone maps.
    /// Videos wider than 1920 skip pixels: it's on screen for a tenth of a second.
    pub fn early_picture(&self, turns: u32, sar: f64) -> Option<crate::engine::Early> {
        let c = self.colour();
        if self.on_card() || c.transfer != 0 || c.wide {
            return None;
        }
        // SAFETY: the frame is valid and its planes are as big as its format and size say.
        unsafe {
            let f = &*self.0;
            if f.linesize[..3].iter().any(|l| *l <= 0) {
                return None;
            }
            let (cw, ch, depth) = planar(f.format)?;
            let (cw, ch) = (cw as usize, ch as usize);
            let rows = crate::gpu::yuv_rows(&c);
            let k = 1.0 / ((1u32 << depth) - 1) as f32;
            // a sample, 0 to 1 as the shader reads it
            let read = |line: *const u8, x: usize| {
                let v = if depth == 8 { u32::from(*line.add(x)) } else { u32::from(line.cast::<u16>().add(x).read_unaligned()) };
                v as f32 * k
            };
            // the planes' addresses and strides, which the threads below read; the frame outlives them
            let planes: [(usize, usize); 3] = std::array::from_fn(|i| (f.data[i] as usize, f.linesize[i] as usize));
            let line = |i: usize, y: usize| (planes[i].0 + y * planes[i].1) as *const u8;
            let (fw, fh) = (f.width as usize, f.height as usize);
            let (uw, uh) = (fw.div_ceil(cw), fh.div_ceil(ch));
            let (cl, ct) = (f.crop_left, f.crop_top);
            let (w, h) = (fw - cl - f.crop_right, fh - ct - f.crop_bottom);
            let step = w.max(h).div_ceil(1920).max(1);
            let (gw, gh) = (w / step, h / step);
            // chroma is read between its samples as the sampler does: sited on the left luma column
            // of each pair, and between rows. Where each column and row reads, worked out once.
            let near = |c: f32, n: usize| {
                let c = c.clamp(0.0, (n - 1) as f32);
                let a = c.floor() as usize;
                (a, (a + 1).min(n - 1), c - a as f32)
            };
            let cols: Vec<_> =
                (0..gw).map(|x| cl + x * step).map(|sx| (sx, near(if cw == 2 { sx as f32 / 2.0 } else { sx as f32 }, uw))).collect();
            let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            let mut grid = vec![[0u8; 4]; gw * gh];
            let one_row = |gy: usize, out: &mut [[u8; 4]]| {
                let sy = ct + gy * step;
                let (y0, y1, fy) = near(if ch == 2 { sy as f32 / 2.0 - 0.25 } else { sy as f32 }, uh);
                let (yl, u0, u1, v0, v1) = (line(0, sy), line(1, y0), line(1, y1), line(2, y0), line(2, y1));
                let between = |a: *const u8, b: *const u8, (x0, x1, fx): (usize, usize, f32)| {
                    let top = read(a, x0) * (1.0 - fx) + read(a, x1) * fx;
                    top * (1.0 - fy) + (read(b, x0) * (1.0 - fx) + read(b, x1) * fx) * fy
                };
                for (px, &(sx, cx)) in out.iter_mut().zip(&cols) {
                    let yuv = [read(yl, sx), between(u0, u1, cx), between(v0, v1, cx), 1.0];
                    let [r, g, b] = rows.map(|m| to(m[0] * yuv[0] + m[1] * yuv[1] + m[2] * yuv[2] + m[3]));
                    *px = [b, g, r, 255];
                }
            };
            // the rows are shared out between the cores
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
            let per = gh.div_ceil(threads).max(1);
            std::thread::scope(|sc| {
                for (n, part) in grid.chunks_mut(per * gw).enumerate() {
                    let one_row = &one_row;
                    sc.spawn(move || {
                        for (i, out) in part.chunks_exact_mut(gw).enumerate() {
                            one_row(n * per + i, out);
                        }
                    });
                }
            });
            // then turned the way the shader turns it
            let (ow, oh) = if turns % 2 == 1 { (gh, gw) } else { (gw, gh) };
            let picture: Vec<[u8; 4]> = match turns % 4 {
                0 => grid,
                t => (0..ow * oh)
                    .map(|o| {
                        let (ox, oy) = (o % ow, o / ow);
                        let (gx, gy) = match t {
                            1 => (oy, gh - 1 - ox),
                            2 => (gw - 1 - ox, gh - 1 - oy),
                            _ => (gw - 1 - oy, ox),
                        };
                        grid[gy * gw + gx]
                    })
                    .collect(),
            };
            let data = picture.into_flattened();
            let wide = (w as f64 * sar).round() as u32;
            let shown = if turns % 2 == 1 { (h as u32, wide) } else { (wide, h as u32) };
            Some((crate::picture::Pixels { w: ow as u32, h: oh as u32, data }, shown))
        }
    }
}

/// Turns frames into 4:4:4, for formats the shader doesn't read. FFmpeg's scaler is made for the
/// first frame and kept while the size and format stay the same.
pub struct Scaler {
    sws: *mut SwsContext,
    from: (c_int, c_int, c_int),
}
// SAFETY: only the thread that owns it uses the context.
unsafe impl Send for Scaler {}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: the context is this struct's own; FFmpeg ignores a null one.
        unsafe { sws_freeContext(self.sws) }
    }
}

impl Scaler {
    pub fn new() -> Self {
        Scaler { sws: null_mut(), from: (0, 0, 0) }
    }

    fn convert(&mut self, frame: &AvFrame) -> Result<AvFrame, String> {
        // SAFETY: the context was made for this frame's size and format; the new frame's planes are
        // allocated here to the size the scaler writes, and kept alive by FFmpeg's buffer reference.
        unsafe {
            let f = &*frame.0;
            let from = (f.width, f.height, f.format);
            if from != self.from || self.sws.is_null() {
                sws_freeContext(self.sws);
                self.sws = sws_getContext(
                    f.width,
                    f.height,
                    f.format,
                    f.width,
                    f.height,
                    AV_PIX_FMT_YUV444P,
                    SWS_POINT as c_int,
                    null_mut(),
                    null_mut(),
                    null(),
                );
                if self.sws.is_null() {
                    return Err("This format isn't supported".into());
                }
                self.from = from;
            }
            let out = AvFrame::new();
            let o = &mut *out.0;
            (o.width, o.height, o.format) = (f.width, f.height, AV_PIX_FMT_YUV444P);
            (o.color_range, o.color_trc, o.color_primaries) = (f.color_range, f.color_trc, f.color_primaries);
            o.colorspace = if f.colorspace == AVCOL_SPC_RGB { AVCOL_SPC_SMPTE170M } else { f.colorspace };
            let r = av_frame_get_buffer(out.0, 0);
            if r < 0 {
                return Err(err(r));
            }
            sws_scale(self.sws, f.data.as_ptr().cast(), f.linesize.as_ptr(), 0, f.height, o.data.as_ptr(), o.linesize.as_ptr());
            Ok(out)
        }
    }
}

/// Turns an audio track's frames into 48 kHz stereo.
pub struct Resampler {
    swr: *mut SwrContext,
    from: (c_int, c_int, c_int),
}
// SAFETY: only the thread that owns it uses the context.
unsafe impl Send for Resampler {}

impl Drop for Resampler {
    fn drop(&mut self) {
        // SAFETY: the context is this struct's own.
        unsafe { swr_free(&raw mut self.swr) }
    }
}

impl Resampler {
    pub fn new() -> Self {
        Resampler { swr: null_mut(), from: (0, 0, 0) }
    }

    pub fn convert(&mut self, f: &AvFrame, out: &mut Vec<Sample>) {
        // SAFETY: the output has room for what swr_convert is told it may write.
        unsafe {
            let f = &*f.0;
            let from = (f.format, f.sample_rate, f.ch_layout.nb_channels);
            if from != self.from || self.swr.is_null() {
                swr_free(&raw mut self.swr);
                let mut stereo: AVChannelLayout = std::mem::zeroed();
                av_channel_layout_default(&raw mut stereo, 2);
                let mut src = f.ch_layout;
                if src.order == AV_CHANNEL_ORDER_UNSPEC {
                    av_channel_layout_default(&raw mut src, f.ch_layout.nb_channels);
                }
                let rate = crate::audio::RATE as c_int;
                swr_alloc_set_opts2(
                    &raw mut self.swr,
                    &raw const stereo,
                    AV_SAMPLE_FMT_FLT,
                    rate,
                    &raw const src,
                    f.format,
                    f.sample_rate,
                    0,
                    null_mut(),
                );
                if self.swr.is_null() || swr_init(self.swr) < 0 {
                    return;
                }
                self.from = from;
            }
            let room = (i64::from(f.nb_samples) * i64::from(crate::audio::RATE) / i64::from(f.sample_rate.max(1)) + 256) as usize;
            let start = out.len();
            out.resize(start + room, [0.0; 2]);
            let p = out[start..].as_mut_ptr().cast::<u8>();
            let n = swr_convert(self.swr, &raw const p, room as c_int, f.extended_data.cast(), f.nb_samples);
            out.truncate(start + n.max(0) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every sound track in the format clips decodes: without its decoder a track plays as silence.
    #[test]
    fn every_sound_track_decodes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test/media/formats");
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path().to_string_lossy().into_owned();
            let mut input = Input::open(&p).unwrap_or_else(|e| panic!("{p}: {e}"));
            let tracks = input.audio.clone();
            assert!(!tracks.is_empty(), "{p}: no sound track");
            let open = |s: usize| Decoder::open(input.params(s), input.base(s), Mode::One, None).unwrap_or_else(|e| panic!("{p}: {e}"));
            let mut decs: Vec<Decoder> = tracks.iter().map(|s| open(*s)).collect();
            let mut heard = vec![false; tracks.len()];
            while let Some(pk) = input.read() {
                if let Some(i) = tracks.iter().position(|s| *s == pk.stream()) {
                    decs[i].send(Some(&pk));
                    heard[i] |= decs[i].receive().is_some();
                }
                if heard.iter().all(|h| *h) {
                    break;
                }
            }
            assert!(heard.iter().all(|h| *h), "{p}: tracks decoded {heard:?}");
        }
    }

    #[test]
    fn the_videos_own_bitrate() {
        let kbps = |name: &str| Input::open(&format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap().video_kbps();
        // MP4: the video stream's own, below the file's 218 kbps with its audio
        let mp4 = kbps("steps.mp4").unwrap();
        assert!((150.0..170.0).contains(&mp4), "{mp4}");
        // WebM says nothing per stream, and this one has no audio: the whole file's
        let webm = kbps("steps.webm").unwrap();
        assert!((140.0..160.0).contains(&webm), "{webm}");
    }

    /// Decodes every frame of a clip as playback does on a graphics card, and counts those that stayed
    /// on the card.
    fn on_card(name: &str, gpu: &Gpu) -> (usize, usize) {
        let mut input = Input::open(&format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let v = input.video.unwrap();
        let mut dec = Decoder::open(input.params(v), input.base(v), Mode::Card, Some(gpu)).unwrap();
        let (mut all, mut card) = (0, 0);
        let mut count = |dec: &mut Decoder| {
            while let Some(f) = dec.receive() {
                all += 1;
                card += usize::from(f.on_card());
            }
        };
        while let Some(p) = input.read() {
            if p.stream() == v {
                dec.send(Some(&p));
                count(&mut dec);
            }
        }
        dec.send(None);
        count(&mut dec);
        (all, card)
    }

    /// A grey RGB frame, a format the shader doesn't read.
    fn grey(w: c_int, h: c_int) -> AvFrame {
        let frame = AvFrame::new();
        // SAFETY: the frame is new; its buffer is filled to the size FFmpeg allocated.
        unsafe {
            let f = &mut *frame.0;
            (f.width, f.height, f.format) = (w, h, AV_PIX_FMT_RGB24);
            assert!(av_frame_get_buffer(frame.0, 0) >= 0);
            for y in 0..h as usize {
                std::ptr::write_bytes(f.data[0].add(y * f.linesize[0] as usize), 128, w as usize * 3);
            }
        }
        frame
    }

    #[test]
    fn the_scaler_is_made_once_per_size_and_format() {
        let mut s = Scaler::new();
        let out = s.convert(&grey(64, 36)).unwrap();
        let made = s.sws;
        // SAFETY: the converted frame is valid and 4:4:4, so every plane is full size.
        unsafe {
            let o = &*out.0;
            assert_eq!((o.width, o.height, o.format), (64, 36, AV_PIX_FMT_YUV444P));
            let mid = |i: usize| *o.data[i].add(18 * o.linesize[i] as usize + 32);
            assert!(mid(0).abs_diff(126) <= 2 && mid(1).abs_diff(128) <= 1 && mid(2).abs_diff(128) <= 1);
        }
        s.convert(&grey(64, 36)).unwrap();
        assert_eq!(s.sws, made, "the same size and format keep the scaler");
        let out = s.convert(&grey(32, 18)).unwrap();
        // SAFETY: as above.
        assert_eq!(unsafe { ((*out.0).width, (*out.0).height) }, (32, 18), "a new size gets a new scaler");
    }

    /// CI has no graphics card, so run this by hand after an FFmpeg update:
    /// `cargo test -- --ignored card_`. The clips are 320x180, as small as cards decode.
    #[test]
    #[ignore = "needs a graphics card"]
    fn card_decodes_every_codec_it_takes() {
        let gpu = Gpu::new().unwrap();
        for (name, frames) in
            [("steps.mp4", 120), ("steps-hevc.mp4", 120), ("steps-10bit.mp4", 15), ("steps.webm", 120), ("steps-av1.mp4", 120)]
        {
            assert_eq!(on_card(name, &gpu), (frames, frames), "{name}: frames decoded, and on the card");
        }
    }
}
