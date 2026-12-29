//! The game's data: models, textures, animations and definitions, in numbered groups.
//!
//! `Groups` is where groups come from. Everything else asks `Cache`, whose thread fetches, unpacks and
//! keeps them, so a source can be slow: what isn't here yet is `Got::Later`, and the scene draws without
//! it until it is. The sources are the copy RuneLite keeps (`RuneLite`), and a public archive for what that
//! lacks (`online`).

use super::bytes::{Bad, Bytes, Res, check};
use super::bzip2;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::Read;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// The archives used here.
pub const FRAMES: u8 = 0;
pub const BASES: u8 = 1;
pub const CONFIG: u8 = 2;
pub const SOUNDS: u8 = 4;
pub const MAPS: u8 = 5;
pub const MODELS: u8 = 7;
pub const SPRITES: u8 = 8;
pub const TEXTURES: u8 = 9;
pub const FONTS: u8 = 13;
/// Holds a table for each other archive: which groups it has, and the files in each.
pub const INDEX: u8 = 255;

/// The most a group may unpack to; the largest real one is a few megabytes.
pub const MAX_GROUP: usize = 64 << 20;

/// The version of a group an archive's table lists, and its checksum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Check {
    pub version: u32,
    pub crc: u32,
}

/// A group to get. Tables (in archive `INDEX`) have no check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub archive: u8,
    pub group: u32,
    pub check: Option<Check>,
}

/// Somewhere to get the game's data from.
pub trait Groups: Send {
    /// The bytes of each group as the game stores them (a container, still packed, that matches its
    /// check), or why there are none. May take a while: only `Cache`'s own thread calls it.
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>>;
}

/// The part of `raw` that's a container, without the version the game keeps after it.
fn container(raw: &[u8]) -> Res<&[u8]> {
    let mut b = Bytes::new(raw);
    let head = if b.u8()? == 0 { 5 } else { 9 };
    let size = b.i32()? as usize;
    size.checked_add(head).and_then(|n| raw.get(..n)).ok_or(Bad("a group ends early"))
}

/// Takes a group only if it's the one that was wanted.
pub fn checked(mut raw: Vec<u8>, check: Option<Check>) -> Res<Vec<u8>> {
    let whole = container(&raw)?;
    let mut crc = flate2::Crc::new();
    crc.update(whole);
    let size = whole.len();
    if check.is_some_and(|c| c.crc != crc.sum()) {
        return Err(Bad("a group's checksum"));
    }
    raw.truncate(size);
    Ok(raw)
}

/// The game files RuneLite keeps: all groups in one file of linked sectors, and a file per archive saying
/// where each one starts. Only ever read.
pub struct RuneLite {
    data: File,
    folder: PathBuf,
}

impl RuneLite {
    /// Where RuneLite keeps them.
    pub fn folder() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(r".runelite\jagexcache\oldschool\LIVE"))
    }

    pub fn open(folder: &Path) -> Option<Self> {
        let data = File::open(folder.join("main_file_cache.dat2")).ok()?;
        folder.join("main_file_cache.idx255").is_file().then(|| Self { data, folder: folder.to_path_buf() })
    }
}

impl Groups for RuneLite {
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
        wants.iter().map(|w| self.group(w.archive, w.group).and_then(|raw| checked(raw, w.check))).collect()
    }
}

impl RuneLite {
    fn group(&self, archive: u8, group: u32) -> Res<Vec<u8>> {
        let unreadable = |_| Bad("can't read the game files");
        let index = File::open(self.folder.join(format!("main_file_cache.idx{archive}"))).map_err(unreadable)?;
        let mut entry = [0; 6];
        index.seek_read(&mut entry, u64::from(group) * 6).ok().filter(|n| *n == 6).ok_or(Bad("no such group"))?;
        let mut e = Bytes::new(&entry);
        let (size, mut sector) = (e.u24()? as usize, e.u24()?);
        check(size > 0 && size <= MAX_GROUP, "no such group")?;
        let mut out = Vec::with_capacity(size);
        let head = if group > 0xffff { 10 } else { 8 };
        let mut part = 0;
        while out.len() < size {
            check(sector > 0, "a group's sectors end early")?;
            let mut buf = [0; 520];
            let want = head + (520 - head).min(size - out.len());
            let got = self.data.seek_read(&mut buf[..want], sector as u64 * 520).map_err(unreadable)?;
            check(got == want, "a group's sectors end early")?;
            let mut b = Bytes::new(&buf[..want]);
            let owner = if head == 10 { b.i32()? as u32 } else { b.u16()? as u32 };
            let number = b.u16()?;
            sector = b.u24()?;
            check(owner == group && number == part & 0xffff && b.u8()? == i32::from(archive), "a sector of another group")?;
            out.extend_from_slice(b.take(want - head)?);
            part += 1;
        }
        Ok(out)
    }
}

/// Unpacks a group's container.
pub fn unpack(raw: &[u8]) -> Res<Vec<u8>> {
    let mut b = Bytes::new(raw);
    let kind = b.u8()?;
    let size = b.i32()? as usize;
    if kind == 0 {
        return Ok(b.take(size)?.to_vec());
    }
    let length = b.i32()? as usize;
    check(length <= MAX_GROUP, "a group is too large")?;
    let packed = b.take(size)?;
    match kind {
        1 => bzip2::unpack(packed, length),
        2 => {
            let mut out = Vec::with_capacity(length);
            let mut gz = flate2::read::GzDecoder::new(packed).take(length as u64 + 1);
            gz.read_to_end(&mut out).map_err(|_| Bad("damaged gzip"))?;
            check(out.len() == length, "gzip length")?;
            Ok(out)
        }
        _ => Err(Bad("unknown packing")),
    }
}

/// An archive's table: each group's check, and the numbers of the files it holds.
type Table = HashMap<u32, (Check, Arc<[u32]>)>;

fn table(data: &[u8]) -> Res<Table> {
    let mut b = Bytes::new(data);
    let protocol = b.u8()?;
    check((5..=7).contains(&protocol), "unknown table")?;
    if protocol > 5 {
        b.i32()?;
    }
    let flags = b.u8()?;
    let number = |b: &mut Bytes| if protocol == 7 { b.big_smart() } else { b.u16() };
    let count = number(&mut b)? as usize;
    check(count <= b.left(), "table length")?;
    let running = |b: &mut Bytes, n: usize| {
        let mut last = 0u32;
        let next = |_| {
            last = last.wrapping_add(number(b)? as u32);
            Ok(last)
        };
        (0..n).map(next).collect::<Res<Vec<u32>>>()
    };
    let groups = running(&mut b, count)?;
    let numbers = |b: &mut Bytes| (0..count).map(|_| b.i32().map(|n| n as u32)).collect::<Res<Vec<u32>>>();
    b.skip(count * 4 * usize::from(flags & 1 != 0))?; // names
    let crcs = numbers(&mut b)?;
    // other checksums and sizes
    b.skip(count * (4 * usize::from(flags & 8 != 0) + 64 * usize::from(flags & 2 != 0) + 8 * usize::from(flags & 4 != 0)))?;
    let versions = numbers(&mut b)?;
    let counts = (0..count).map(|_| number(&mut b)).collect::<Res<Vec<i32>>>()?;
    let mut out = Table::with_capacity(count);
    for (i, (g, n)) in groups.into_iter().zip(counts).enumerate() {
        check(n as usize <= b.left(), "table length")?;
        out.insert(g, (Check { version: versions[i], crc: crcs[i] }, running(&mut b, n as usize)?.into()));
    }
    Ok(out)
}

/// A group's files.
pub struct Group {
    data: Vec<u8>,
    /// each file's number, and where it is in `data`
    files: HashMap<u32, std::ops::Range<usize>>,
}

impl Group {
    /// Splits an unpacked group into its files, which are stored in turns of a part of each.
    fn split(data: Vec<u8>, numbers: &[u32]) -> Res<Self> {
        if let [one] = numbers {
            let files = HashMap::from([(*one, 0..data.len())]);
            return Ok(Self { data, files });
        }
        let n = numbers.len();
        let turns = usize::from(*data.last().ok_or(Bad("empty group"))?);
        let sizes = (data.len() - 1).checked_sub(turns * n * 4).ok_or(Bad("group length"))?;
        let mut b = Bytes::from(&data, sizes)?;
        let mut parts = vec![vec![]; n];
        let mut from = 0usize;
        for _ in 0..turns {
            let mut size = 0i32;
            for p in &mut parts {
                size = size.wrapping_add(b.i32()?);
                let to = from.checked_add(size as usize).filter(|to| size >= 0 && *to <= sizes).ok_or(Bad("group length"))?;
                p.push(from..to);
                from = to;
            }
        }
        let mut out = Vec::with_capacity(sizes);
        let mut files = HashMap::with_capacity(n);
        for (number, parts) in numbers.iter().zip(parts) {
            let start = out.len();
            for p in parts {
                out.extend_from_slice(&data[p]);
            }
            files.insert(*number, start..out.len());
        }
        Ok(Self { data: out, files })
    }

    pub fn file(&self, file: u32) -> Option<&[u8]> {
        self.files.get(&file).map(|r| &self.data[r.clone()])
    }

    pub fn numbers(&self) -> impl Iterator<Item = u32> {
        self.files.keys().copied()
    }
}

/// What asking for something from the game's data gives.
#[derive(Clone, Debug)]
pub enum Got<T> {
    Here(T),
    /// not fetched yet: ask again once `Cache` says something arrived
    Later,
    /// there's no such thing, or it can't be read
    Never,
}

impl<T> Got<T> {
    pub fn here(self) -> Option<T> {
        match self {
            Self::Here(v) => Some(v),
            _ => None,
        }
    }

    pub fn then<U>(self, f: impl FnOnce(T) -> Got<U>) -> Got<U> {
        match self {
            Self::Here(v) => f(v),
            Self::Later => Got::Later,
            Self::Never => Got::Never,
        }
    }

    pub fn from(r: Res<T>) -> Self {
        r.map_or(Self::Never, Self::Here)
    }
}

/// Unwraps something that's here, or returns the `Later` or `Never` it is.
macro_rules! here {
    ($got:expr) => {
        match $got {
            $crate::e4d::cache::Got::Here(v) => v,
            $crate::e4d::cache::Got::Later => return $crate::e4d::cache::Got::Later,
            $crate::e4d::cache::Got::Never => return $crate::e4d::cache::Got::Never,
        }
    };
}
pub(super) use here;

type Key = (u8, u32);
/// How many groups to ask a source for together.
const AT_ONCE: usize = 64;

#[derive(Default)]
struct State {
    groups: HashMap<Key, Option<Arc<Group>>>,
    queue: VecDeque<Key>,
    asked: HashSet<Key>,
    /// counts what has arrived or failed
    arrived: u64,
    closed: bool,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Fetches what's asked for, first asked first, until the cache is dropped.
    fn fetch(&self, source: &mut dyn Groups) {
        let mut tables: HashMap<u8, Option<Table>> = HashMap::new();
        let mut st = self.lock();
        while !st.closed {
            let many = st.queue.len().min(AT_ONCE);
            let keys: Vec<Key> = st.queue.drain(..many).collect();
            if keys.is_empty() {
                st = self.cv.wait(st).unwrap_or_else(std::sync::PoisonError::into_inner);
                continue;
            }
            drop(st);
            let mut new: Vec<Want> = vec![];
            for (archive, _) in &keys {
                if !tables.contains_key(archive) && !new.iter().any(|w| w.group == u32::from(*archive)) {
                    new.push(Want { archive: INDEX, group: u32::from(*archive), check: None });
                }
            }
            if !new.is_empty() {
                for (w, raw) in new.iter().zip(source.fetch(&new)) {
                    tables.insert(w.group as u8, raw.and_then(|raw| table(&unpack(&raw)?)).ok());
                }
            }
            let entry = |k: &Key| tables.get(&k.0).and_then(|t| t.as_ref()?.get(&k.1));
            let wants: Vec<Want> = keys.iter().filter_map(|k| Some(Want { archive: k.0, group: k.1, check: Some(entry(k)?.0) })).collect();
            let mut got: HashMap<Key, Group> = HashMap::new();
            for (w, raw) in wants.iter().zip(source.fetch(&wants)) {
                let key = (w.archive, w.group);
                let group = raw.and_then(|raw| unpack(&raw)).ok().zip(entry(&key)).and_then(|(data, e)| Group::split(data, &e.1).ok());
                got.extend(group.map(|g| (key, g)));
            }
            st = self.lock();
            for k in keys {
                st.groups.insert(k, got.remove(&k).map(Arc::new));
            }
            st.arrived += 1;
            self.cv.notify_all();
        }
    }
}

pub struct Cache {
    shared: Arc<Shared>,
    /// until when to wait for something that isn't here yet
    pub wait: Instant,
}

impl Cache {
    pub fn new(mut source: impl Groups + 'static) -> Self {
        let shared = Arc::new(Shared { st: Mutex::default(), cv: Condvar::new() });
        let sh = shared.clone();
        std::thread::spawn(move || sh.fetch(&mut source));
        Self { shared, wait: Instant::now() }
    }

    pub fn group(&self, archive: u8, group: u32) -> Got<Arc<Group>> {
        let key = (archive, group);
        let mut st = self.shared.lock();
        loop {
            if let Some(g) = st.groups.get(&key) {
                return g.clone().map_or(Got::Never, Got::Here);
            }
            if st.asked.insert(key) {
                st.queue.push_back(key);
                self.shared.cv.notify_all();
            }
            let left = self.wait.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Got::Later;
            }
            st = self.shared.cv.wait_timeout(st, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }

    /// Reads one file with `f`.
    pub fn file<T>(&self, archive: u8, group: u32, file: u32, f: impl FnOnce(&[u8]) -> Res<T>) -> Got<T> {
        self.group(archive, group).then(|g| g.file(file).map_or(Got::Never, |data| Got::from(f(data))))
    }

    /// How much has arrived so far: something asked for earlier may be here once this changes.
    pub fn arrived(&self) -> u64 {
        self.shared.lock().arrived
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.cv.notify_all();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Long enough for anything a test waits for.
    pub fn later() -> Instant {
        Instant::now() + std::time::Duration::from_secs(60)
    }

    fn crc(data: &[u8]) -> u32 {
        let mut c = flate2::Crc::new();
        c.update(data);
        c.sum()
    }

    /// Data in a container that isn't packed.
    pub fn plain(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0];
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        out
    }

    /// The containers of an archive's table and groups, each with files numbered from 0.
    pub fn archive(groups: &[(u16, &[&[u8]])]) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
        let packed: Vec<Vec<u8>> = groups
            .iter()
            .map(|(_, files)| {
                let mut d = files.concat();
                if files.len() > 1 {
                    let mut last = 0;
                    for f in *files {
                        d.extend((f.len() as i32 - last).to_be_bytes());
                        last = f.len() as i32;
                    }
                    d.push(1);
                }
                plain(&d)
            })
            .collect();
        let mut t = vec![5, 0];
        t.extend((groups.len() as u16).to_be_bytes());
        let mut last = 0;
        for (g, _) in groups {
            t.extend((g - last).to_be_bytes());
            last = *g;
        }
        t.extend(packed.iter().flat_map(|p| crc(p).to_be_bytes()));
        t.extend(groups.iter().flat_map(|_| 3u32.to_be_bytes()));
        t.extend(groups.iter().flat_map(|(_, f)| (f.len() as u16).to_be_bytes()));
        for (_, f) in groups {
            t.extend((0..f.len()).flat_map(|i| u16::from(i > 0).to_be_bytes()));
        }
        (plain(&t), groups.iter().map(|g| u32::from(g.0)).zip(packed).collect())
    }

    /// Groups from memory, for tests.
    #[derive(Default, Clone)]
    pub struct Fake(pub HashMap<(u8, u32), Vec<u8>>);

    impl Fake {
        pub fn add(&mut self, number: u8, groups: &[(u16, &[&[u8]])]) {
            let (table, packed) = archive(groups);
            self.0.insert((INDEX, u32::from(number)), table);
            self.0.extend(packed.into_iter().map(|(g, p)| ((number, g), p)));
        }
    }

    impl Groups for Fake {
        fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
            let get = |w: &Want| self.0.get(&(w.archive, w.group)).cloned().ok_or(Bad("none")).and_then(|raw| checked(raw, w.check));
            wants.iter().map(get).collect()
        }
    }

    #[test]
    fn files_come_from_their_group() {
        let mut fake = Fake::default();
        fake.add(2, &[(6, &[b"one", b"three"]), (9, &[b"alone"])]);
        fake.0.get_mut(&(2, 9)).unwrap()[6] ^= 1;
        let mut cache = Cache::new(fake);
        cache.wait = later();
        let file = |g, f| cache.file(2, g, f, |d| Ok(d.to_vec())).here();
        assert_eq!((file(6, 0), file(6, 1), file(6, 2)), (Some(b"one".to_vec()), Some(b"three".to_vec()), None));
        assert_eq!(file(9, 0), None, "its checksum is wrong");
        assert_eq!((file(7, 0), cache.group(3, 0).here().is_none()), (None, true));
    }

    #[test]
    fn a_slow_source_is_not_waited_for() {
        struct Slow(std::sync::mpsc::Receiver<()>, Fake);
        impl Groups for Slow {
            fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
                let _ = self.0.recv();
                self.1.fetch(wants)
            }
        }
        let mut fake = Fake::default();
        fake.add(7, &[(1, &[b"model"])]);
        let (go, wait) = std::sync::mpsc::channel();
        let mut cache = Cache::new(Slow(wait, fake));
        assert!(matches!(cache.group(7, 1), Got::Later));
        drop(go);
        cache.wait = later();
        assert!(cache.group(7, 1).here().is_some());
        assert_eq!(cache.arrived(), 1);
    }

    #[test]
    fn groups_come_out_of_linked_sectors() {
        let dir = std::env::temp_dir().join(format!("radplayer-cache-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let raw = plain(&vec![7; 600]);
        let sector = |part: u16, next: u8, data: &[u8]| {
            let mut s = vec![0, 4];
            s.extend(part.to_be_bytes());
            s.extend([0, 0, next, 7]);
            s.extend(data);
            s.resize(520, 0);
            s
        };
        let data = [vec![0; 520], sector(0, 2, &raw[..512]), sector(1, 0, &raw[512..])].concat();
        std::fs::write(dir.join("main_file_cache.dat2"), &data).unwrap();
        let mut index = vec![0; 24];
        index.extend([0, (raw.len() >> 8) as u8, raw.len() as u8, 0, 0, 1]);
        std::fs::write(dir.join("main_file_cache.idx7"), index).unwrap();
        assert!(RuneLite::open(&dir).is_none(), "there has to be a list of tables");
        std::fs::write(dir.join("main_file_cache.idx255"), []).unwrap();
        let r = RuneLite::open(&dir).unwrap();
        assert_eq!(r.group(7, 4).unwrap(), raw);
        assert!(r.group(7, 3).is_err() && r.group(7, 5).is_err() && r.group(8, 4).is_err());
        drop(r);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn packed_groups_have_to_match_their_length() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        gz.write_all(b"some data").unwrap();
        let gz = gz.finish().unwrap();
        let packed = |length: u32| {
            let mut d = vec![2];
            d.extend((gz.len() as u32).to_be_bytes());
            d.extend(length.to_be_bytes());
            d.extend(&gz);
            d
        };
        assert_eq!(unpack(&packed(9)).unwrap(), b"some data");
        assert!(unpack(&packed(8)).is_err() && unpack(&packed(10)).is_err() && unpack(&packed(u32::MAX)).is_err());
        assert!(table(&[5, 0, 0xff, 0xff]).is_err() && table(&[4]).is_err());
    }
}
