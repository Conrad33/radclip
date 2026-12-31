//! A recording's rows: the file unpacked and split into JSON rows, with the batches of positions that are
//! stored as bytes taken apart. The file isn't trusted, so everything has a limit. One that was cut off has
//! the rows before that; other damage is an error.
//!
//! The format is described in 3D Recorder's docs/recording-format.md. A file is JSON lines, or tagged
//! frames where most rows of positions are only what changed since the last.

use super::bytes::{Bad, Bytes, Res, check};
use super::json::{Json, number, text};
use flate2::read::MultiGzDecoder;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::sync::Arc;

/// The most a file may unpack to, and be before it's unpacked.
pub const MAX_BYTES: u64 = 128 << 20;
const MAX_ROW: usize = 2 << 20;
const MAX_ROWS: usize = 250_000;
const MAX_DEPTH: usize = 32;
const MAX_SAMPLES: usize = 16_384;
const MAX_ACTORS: usize = 65_536;

const MAGIC: &[u8] = b"E4D\x01";

/// Where someone was at a moment, from a batch of positions.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    /// the same number each time in a file, and the name that goes with it
    pub number: usize,
    pub actor: Arc<str>,
    pub x: f64,
    pub y: f64,
    pub plane: i32,
    pub orientation: i32,
    pub animation: i32,
    pub frame: i32,
    pub pose: i32,
}

pub struct Row {
    /// most rows of positions share theirs
    pub json: Arc<Json>,
    /// its time, if that's not the one in the JSON
    pub t: Option<f64>,
    /// the positions that were stored as bytes; those in the JSON are still there
    pub moves: Vec<Move>,
}

/// Takes apart positions stored as bytes: each is what changed since that actor's last.
#[derive(Default)]
struct Moves {
    /// the changes last applied to x and y, then the other five values; and x and y, in thousandths of a tile
    actors: Vec<(Arc<str>, [i32; 7], i32, i32)>,
    names: HashSet<String>,
}

fn leb(b: &mut Bytes) -> Res<i32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let next = b.u8()? as u32;
        check(!(shift == 28 && next > 15 || shift > 0 && next == 0), "a number's length")?;
        value |= (next & 127) << shift;
        if next < 128 {
            break;
        }
    }
    Ok(value as i32)
}

fn length(b: &mut Bytes) -> Res<usize> {
    usize::try_from(leb(b)?).map_err(|_| Bad("a length"))
}

fn unzigzag(v: i32) -> i32 {
    (v as u32 >> 1) as i32 ^ -(v & 1)
}

impl Moves {
    fn read(&mut self, b: &mut Bytes) -> Res<Vec<Move>> {
        let count = length(b)?;
        check(count <= MAX_SAMPLES && count * 2 <= b.left(), "too many positions")?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let i = match length(b)? {
                0 => {
                    let n = length(b)?;
                    check((1..=128).contains(&n) && self.actors.len() < MAX_ACTORS, "an actor's name")?;
                    let name = std::str::from_utf8(b.take(n)?).map_err(|_| Bad("an actor's name"))?;
                    check(self.names.insert(name.into()), "an actor named twice")?;
                    self.actors.push((name.into(), [0; 7], 0, 0));
                    self.actors.len() - 1
                }
                i => i - 1,
            };
            let (name, v, x, y) = self.actors.get_mut(i).ok_or(Bad("an unknown actor"))?;
            let mask = b.u8()?;
            check(mask < 128, "a position's fields")?;
            let add = |a: i32, d: i32| a.checked_add(d).ok_or(Bad("a position"));
            for (_, v) in v.iter_mut().enumerate().filter(|(j, _)| mask >> j & 1 == 1) {
                *v = add(*v, unzigzag(leb(b)?))?;
            }
            // someone who keeps going the same way has nothing changed, and still moves
            (*x, *y) = (add(*x, v[0])?, add(*y, v[1])?);
            let (x, y) = (f64::from(*x) / 1000., f64::from(*y) / 1000.);
            let [_, _, plane, orientation, animation, frame, pose] = *v;
            out.push(Move { number: i, actor: name.clone(), x, y, plane, orientation, animation, frame, pose });
        }
        check(b.left() == 0, "more after the positions")?;
        Ok(out)
    }
}

/// How positions in JSON lines are written, from the file's first row.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Plain,
    /// x and y as thousandths of a tile, from the actor's last
    Steps,
    /// `Moves` as base64, with `Steps` where they don't fit that
    Packed,
}

enum Kind {
    Lines(Style),
    Frames {
        /// the last whole row of positions, that the rows after it change
        template: Arc<Json>,
        /// the time, in ten thousandths of a second
        ticks: i32,
    },
}

pub struct Rows<R> {
    input: BufReader<std::io::Take<R>>,
    kind: Kind,
    moves: Moves,
    /// x and y of actors in `Style::Steps`
    steps: HashMap<String, (f64, f64)>,
    count: usize,
}

/// The rows of a file, unpacked first if it's gzip.
pub fn open<'a>(file: impl Read + 'a) -> Res<Rows<Box<dyn Read + 'a>>> {
    let mut file = BufReader::new(file);
    let packed = file.fill_buf().map_err(unreadable)?.starts_with(&[31, 139]);
    Rows::new(if packed { Box::new(MultiGzDecoder::new(file)) } else { Box::new(file) })
}

fn unreadable(_: std::io::Error) -> Bad {
    Bad("can't read the file")
}

/// Whether something was read whole. If the file ends first, it was cut off there.
fn whole(read: std::io::Result<()>) -> Res<bool> {
    match read {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(unreadable(e)),
    }
}

fn json(data: &[u8]) -> Res<Json> {
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for c in data {
        match c {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'{' | b'[' if !quoted => {
                depth += 1;
                check(depth <= MAX_DEPTH, "a row nested too deep")?;
            }
            b'}' | b']' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let v: Json = serde_json::from_slice(data).map_err(|_| Bad("a row isn't JSON"))?;
    check(v.is_object() || v.is_array(), "a row isn't an object")?;
    Ok(v)
}

impl<R: Read> Rows<R> {
    fn new(input: R) -> Res<Self> {
        // one byte more than allowed, to tell a file that's too large from one that ends there
        let mut input = BufReader::with_capacity(1 << 16, input.take(MAX_BYTES + 1));
        let kind = if input.fill_buf().map_err(unreadable)?.first() == Some(&MAGIC[0]) {
            let mut magic = [0; 4];
            input.read_exact(&mut magic).map_err(unreadable)?;
            check(magic == MAGIC, "an unknown version")?;
            Kind::Frames { template: Arc::new(Json::Null), ticks: 0 }
        } else {
            Kind::Lines(Style::Plain)
        };
        Ok(Self { input, kind, moves: Moves::default(), steps: HashMap::new(), count: 0 })
    }

    fn within_limits(&mut self) -> Res<()> {
        self.count += 1;
        check(self.count <= MAX_ROWS, "too many rows")
    }

    pub fn next(&mut self) -> Res<Option<Row>> {
        let row = if matches!(self.kind, Kind::Frames { .. }) { self.frame() } else { self.line() }?;
        check(self.input.get_ref().limit() > 0, "a file that's too large")?;
        Ok(row)
    }

    fn line(&mut self) -> Res<Option<Row>> {
        let mut line = vec![];
        loop {
            line.clear();
            whole((&mut self.input).take(MAX_ROW as u64 + 1).read_until(b'\n', &mut line).map(|_| ()))?;
            if line.is_empty() {
                return Ok(None);
            }
            self.within_limits()?;
            check(line.len() <= MAX_ROW, "a row that's too long")?;
            if !line.trim_ascii().is_empty() {
                break;
            }
        }
        if !line.ends_with(b"\n") && serde_json::from_slice::<Json>(&line).is_err_and(|e| e.is_eof()) {
            // cut off in this row
            return Ok(None);
        }
        let mut json = json(&line)?;
        let mut moves = vec![];
        if self.count == 1 {
            self.kind = Kind::Lines(match json.pointer("/osrs/motion_xy").and_then(Json::as_str) {
                None | Some("") => Style::Plain,
                Some("delta-milli") => Style::Steps,
                Some("binary-v1") => Style::Packed,
                Some(_) => return Err(Bad("an unknown way of writing positions")),
            });
        }
        if let Kind::Lines(style) = self.kind
            && style != Style::Plain
            && text(&json, "type", "") == "osrs.motion"
        {
            match json.pointer_mut("/payload/samples") {
                Some(Json::String(s)) if style == Style::Packed => moves = self.moves.read(&mut Bytes::new(&base64(s)?))?,
                Some(Json::Array(samples)) => samples.iter_mut().try_for_each(|s| self.step(s))?,
                _ => {}
            }
        }
        Ok(Some(Row { json: Arc::new(json), t: None, moves }))
    }

    /// Makes a sample's x and y the place itself.
    fn step(&mut self, sample: &mut Json) -> Res<()> {
        let s = sample.as_array_mut().filter(|s| s.len() >= 8).ok_or(Bad("a short position"))?;
        let id = s[0].as_str().filter(|id| id.len() <= 256).ok_or(Bad("an actor's name"))?;
        let (dx, dy) = (number(&s[1])?, number(&s[2])?);
        let fine = |d: f64| d == d.round() && d.abs() <= 200_000_000.;
        check(fine(dx) && fine(dy), "a position")?;
        check(self.steps.len() < MAX_ACTORS || self.steps.contains_key(id), "too many actors")?;
        let at = self.steps.entry(id.into()).or_default();
        *at = (at.0 + dx, at.1 + dy);
        (s[1], s[2]) = ((at.0 / 1000.).into(), (at.1 / 1000.).into());
        Ok(())
    }

    fn frame(&mut self) -> Res<Option<Row>> {
        let mut tag = [0];
        if !whole(self.input.read_exact(&mut tag))? {
            check(self.count > 0, "an empty recording")?;
            return Ok(None);
        }
        let [tag] = tag;
        self.within_limits()?;
        let mut head = [0; 5];
        let mut n = 0;
        while n < 5 && (n == 0 || head[n - 1] >= 128) {
            if !whole(self.input.read_exact(&mut head[n..=n]))? {
                return Ok(None);
            }
            n += 1;
        }
        let size = length(&mut Bytes::new(&head[..n]))?;
        check(size > 0 && size <= MAX_ROW, "a row's length")?;
        let mut body = vec![0; size];
        if !whole(self.input.read_exact(&mut body))? {
            return Ok(None);
        }
        let mut b = Bytes::new(&body);
        let Kind::Frames { template, ticks } = &mut self.kind else { return Err(Bad("a row's kind")) };
        let (first, boats) = (self.count == 1, tag & 4 != 0);
        match tag {
            0 => {
                let json = json(&body)?;
                let header = text(&json, "type", "") == "mccr.header";
                check(first == header && !(first && json.pointer("/osrs/motion_xy").is_some()), "a recording's first row")?;
                return Ok(Some(Row { json: Arc::new(json), t: None, moves: vec![] }));
            }
            1 | 5 if !first => {
                let n = length(&mut b)?;
                *template = Arc::new(json(b.take(n)?)?);
                let t = number(template.get("elapsed_s").ok_or(Bad("a row's time"))?)?;
                check(text(template, "type", "") == "osrs.motion" && (0. ..=10_800.).contains(&t), "a row of positions")?;
                check(template.get("payload").is_some_and(Json::is_object), "a row of positions")?;
                *ticks = (t * 10_000.).round() as i32;
            }
            2 | 6 if !first && !template.is_null() => {
                let (serial, step) = (leb(&mut b)?, leb(&mut b)?);
                leb(&mut b)?; // how the clock and the time differ
                check(serial > 0 && step >= 0, "a row's time")?;
                *ticks = ticks.checked_add(step).filter(|t| *t <= 108_000_000).ok_or(Bad("a row's time"))?;
            }
            _ => return Err(Bad("a row's kind")),
        }
        let t = Some(f64::from(*ticks) / 10_000.);
        let mut row = template.clone();
        if boats {
            let n = length(&mut b)?;
            Arc::make_mut(&mut row)["payload"]["boats"] = json(b.take(n)?)?;
        }
        Ok(Some(Row { json: row, t, moves: self.moves.read(&mut b)? }))
    }
}

/// Base64 without padding.
pub fn base64(s: &str) -> Res<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut held, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(Bad("base64")),
        };
        held = held << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    check(bits < 6 && held == 0, "base64")?;
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn put_leb(out: &mut Vec<u8>, mut v: u32) {
        while v > 127 {
            out.push(v as u8 | 128);
            v >>= 7;
        }
        out.push(v as u8);
    }

    pub fn frame(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
        out.push(tag);
        put_leb(out, body.len() as u32);
        out.extend(body);
    }

    /// A file of frames: the header, then `rest`.
    pub fn framed(rest: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let header = json!({"type": "mccr.header", "game": "osrs", "format": "mccr/0.1", "osrs": {}});
        frame(&mut out, 0, header.to_string().as_bytes());
        rest(&mut out);
        out
    }

    fn all(data: &[u8]) -> Res<Vec<Row>> {
        let mut rows = open(data)?;
        std::iter::from_fn(|| rows.next().transpose()).collect()
    }

    fn anchor(t: f64, samples: &[u8]) -> Vec<u8> {
        let template = json!({"type": "osrs.motion", "id": "x:r1", "elapsed_s": t, "payload": {"samples": []}}).to_string();
        let mut body = vec![];
        put_leb(&mut body, template.len() as u32);
        body.extend(template.as_bytes());
        body.extend(samples);
        body
    }

    #[test]
    fn frames_keep_moving_with_nothing_changed() {
        // one new actor "a" at 1.5, 2 facing 512; then the same again with no fields: another 1.5, 2
        let mut first = vec![1, 0, 1, b'a', 0b1011];
        for v in [1500, 2000, 512] {
            put_leb(&mut first, v * 2);
        }
        let file = framed(|out| {
            frame(out, 1, &anchor(1., &first));
            frame(out, 2, &[1, 100, 0, 1, 1, 0]);
        });
        let rows = all(&file).unwrap();
        assert_eq!(rows.len(), 3);
        let m = &rows[1].moves[0];
        assert_eq!((&*m.actor, m.x, m.y, m.orientation, m.plane), ("a", 1.5, 2., 512, 0));
        let m = &rows[2].moves[0];
        assert_eq!((m.x, m.y, m.orientation), (3., 4., 512));
        assert_eq!(rows[2].t, Some(1.01));
    }

    #[test]
    fn frames_that_are_damaged_fail() {
        let whole = framed(|out| frame(out, 1, &anchor(1., &[1, 0, 1, b'a', 0])));
        assert!(all(&whole).is_ok());
        assert!(all(b"E4D\x02").is_err());
        assert!(all(&framed(|out| frame(out, 2, &[1, 1, 0, 0]))).is_err(), "a change to no row");
        assert!(all(&framed(|out| frame(out, 9, &[1]))).is_err());
        assert!(all(&framed(|out| frame(out, 1, &anchor(1., &[1, 5, 0])))).is_err(), "an unknown actor");
        assert!(all(&framed(|out| frame(out, 1, &anchor(1., &[0, 0])))).is_err(), "bytes left over");
        for i in 0..whole.len() {
            let mut bad = whole.clone();
            bad[i] ^= 0xff;
            let _ = all(&bad); // may read, must not panic
        }
    }

    #[test]
    fn a_file_thats_cut_off_has_the_rows_before_that() {
        use std::io::Write;
        let pack = |data: &[u8]| {
            let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
            gz.write_all(data).unwrap();
            gz.finish().unwrap()
        };
        let frames = framed(|out| {
            frame(out, 1, &anchor(1., &[1, 0, 1, b'a', 0]));
            frame(out, 2, &[1, 100, 0, 1, 1, 0]);
        });
        let head = json!({"type": "mccr.header", "osrs": {}});
        let lines = format!("{head}\n{{\"a\": \"é\", \"b\": [true, 1.5]}}\n{{\"a\": null}}");
        for file in [&frames[..], lines.as_bytes()] {
            assert_eq!(all(file).unwrap().len(), 3);
            assert_eq!(all(&file[..file.len() - 1]).unwrap().len(), 2);
            // cut anywhere, it has no more than what's before that, packed or not
            let mut most = 0;
            for i in 4..file.len() {
                let n = all(&file[..i]).map_or(0, |r| r.len());
                assert!((most..3).contains(&n), "{i}");
                most = n;
            }
            assert_eq!(most, 2);
            let gz = pack(file);
            for i in 0..gz.len() {
                assert!(all(&gz[..i]).map_or(0, |r| r.len()) <= 3, "{i}");
            }
            // without the end of the packed data, everything is still there
            assert_eq!(all(&gz[..gz.len() - 8]).unwrap().len(), 3);
            // which doesn't excuse other damage
            let mut bad = gz.clone();
            let crc = gz.len() - 8;
            bad[crc] ^= 1;
            assert!(all(&bad).is_err());
        }
        assert!(all(format!("{head}\n{{\"a\": \n{head}\n").as_bytes()).is_err(), "a row in the middle");
        assert!(all(format!("{head}\n{{\"a\": x").as_bytes()).is_err(), "not JSON up to there");
    }

    #[test]
    fn lines_give_positions_as_steps_or_bytes() {
        let lines = |style: &str, samples: Json| {
            let head = json!({"type": "mccr.header", "osrs": {"motion_xy": style}});
            let row = json!({"type": "osrs.motion", "payload": {"samples": samples}});
            format!("{head}\n\n{row}\n{row}\n")
        };
        let rows = all(lines("delta-milli", json!([["a", 1500, -500, 0, 0, -1, -1, -1]])).as_bytes()).unwrap();
        assert_eq!(rows[2].json["payload"]["samples"][0][1], json!(3.));
        assert_eq!(rows[2].json["payload"]["samples"][0][2], json!(-1.));
        // count 0
        let rows = all(lines("binary-v1", json!("AA")).as_bytes()).unwrap();
        assert_eq!(rows[1].moves.len(), 0);
        assert!(all(lines("binary-v1", json!("A")).as_bytes()).is_err());
        assert!(all(lines("something", json!([])).as_bytes()).is_err());
    }

    #[test]
    fn rows_have_limits() {
        let deep = format!("{}{}", "[".repeat(33), "]".repeat(33));
        assert!(json(deep.as_bytes()).is_err());
        assert!(json(br#"{"a": "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[["}"#).is_ok());
        let long = format!("{{\"a\": \"{}\"}}", "a".repeat(MAX_ROW));
        assert!(all(long.as_bytes()).is_err());
    }
}
