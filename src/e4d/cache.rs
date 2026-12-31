//! The game's data: models, textures, animations and definitions, in numbered groups.
//!
//! `Groups` is where groups come from. Everything else asks `Cache`, whose thread fetches, unpacks and
//! keeps them, so a source can be slow: what isn't here yet is `Got::Later`, and the scene draws without
//! it until it is. They come from a public archive (`online`).

use super::bytes::{Bad, Bytes, Res, check};
use super::bzip2;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// The archives used here.
pub const FRAMES: u8 = 0;
pub const BASES: u8 = 1;
pub const CONFIG: u8 = 2;
pub const INTERFACES: u8 = 3;
pub const SOUNDS: u8 = 4;
pub const MAPS: u8 = 5;
pub const MODELS: u8 = 7;
pub const SPRITES: u8 = 8;
pub const TEXTURES: u8 = 9;
pub const FONTS: u8 = 13;
/// Animations made of curves. Builds of the game before 229 have them among `FRAMES`, which `Cache` sees to.
pub const CURVES: u8 = 22;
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

    /// Whether this build of the game has no such archive, once a table was fetched.
    fn lacks(&self, _archive: u8) -> bool {
        false
    }

    /// Counts what's downloaded, if anything is.
    fn traffic(&self) -> Arc<Traffic> {
        Arc::default()
    }
}

/// What's being downloaded.
#[derive(Debug, Default)]
pub struct Traffic {
    /// whether anything is
    pub busy: AtomicBool,
    /// how many of the groups being fetched have come
    pub done: AtomicUsize,
    /// nothing is needed any more: what's on its way is stopped
    pub closed: AtomicBool,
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
/// How many groups to ask a source for together: many if they're needed now, as nothing is on its way while
/// each lot is looked at, and fewer ahead of time, so that what's needed next doesn't wait long.
const AT_ONCE: usize = 1024;
const AHEAD_AT_ONCE: usize = 64;
/// The archives whose tables are always needed, after `CONFIG`'s.
const ALWAYS: [u8; 6] = [FRAMES, BASES, MODELS, SPRITES, TEXTURES, CURVES];

#[derive(Default)]
struct State {
    groups: HashMap<Key, Option<Arc<Group>>>,
    queue: VecDeque<Key>,
    /// asked for ahead of time: only fetched once there's nothing in `queue`
    ahead: VecDeque<Key>,
    asked: HashSet<Key>,
    /// needed now, since that last started over, and whether that's what is being fetched
    needed: HashSet<Key>,
    urgent: bool,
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
            st.urgent = !st.queue.is_empty();
            let st_now = &mut *st;
            let (from, most) = if st_now.urgent { (&mut st_now.queue, AT_ONCE) } else { (&mut st_now.ahead, AHEAD_AT_ONCE) };
            // the definitions say what else is needed, so nothing else is waited for with them
            let (first, rest): (VecDeque<Key>, VecDeque<Key>) = from.iter().copied().partition(|k| k.0 == CONFIG);
            let keys: Vec<Key> = if first.is_empty() {
                from.drain(..from.len().min(most)).collect()
            } else {
                *from = rest;
                first.into()
            };
            if keys.is_empty() {
                st = self.cv.wait(st).unwrap_or_else(std::sync::PoisonError::into_inner);
                continue;
            }
            drop(st);
            let mut new: Vec<Want> = vec![];
            let first = if keys.iter().any(|k| k.0 == CONFIG) { &ALWAYS[..] } else { &[] };
            let both = keys.iter().any(|k| k.0 == CURVES).then_some(&FRAMES);
            for archive in keys.iter().map(|k| &k.0).chain(both).chain(first) {
                if !tables.contains_key(archive) && !new.iter().any(|w| w.group == u32::from(*archive)) {
                    new.push(Want { archive: INDEX, group: u32::from(*archive), check: None });
                }
            }
            if !new.is_empty() {
                for (w, raw) in new.iter().zip(source.fetch(&new)) {
                    tables.insert(w.group as u8, raw.and_then(|raw| table(&unpack(&raw)?)).ok());
                }
            }
            let old = source.lacks(CURVES);
            let place = |k: &Key| if old && k.0 == CURVES { (FRAMES, k.1) } else { *k };
            let entry = |k: &Key| tables.get(&k.0).and_then(|t| t.as_ref()?.get(&k.1));
            let (mut wants, mut wanted) = (vec![], HashSet::new());
            for k in keys.iter().map(place).filter(|k| wanted.insert(*k)) {
                wants.extend(entry(&k).map(|e| Want { archive: k.0, group: k.1, check: Some(e.0) }));
            }
            let mut got: HashMap<Key, Arc<Group>> = HashMap::new();
            for (w, raw) in wants.iter().zip(source.fetch(&wants)) {
                let key = (w.archive, w.group);
                let group = raw.and_then(|raw| unpack(&raw)).ok().zip(entry(&key)).and_then(|(data, e)| Group::split(data, &e.1).ok());
                got.extend(group.map(|g| (key, Arc::new(g))));
            }
            st = self.lock();
            for k in keys {
                st.groups.insert(k, got.get(&place(&k)).cloned());
            }
            (st.arrived, st.urgent) = (st.arrived + 1, false);
            self.cv.notify_all();
        }
    }
}

pub struct Cache {
    shared: Arc<Shared>,
    /// until when to wait for something that isn't here yet
    pub wait: Instant,
    /// what's asked for isn't needed yet
    pub ahead: bool,
    traffic: Arc<Traffic>,
}

impl Cache {
    pub fn new(mut source: impl Groups + 'static) -> Self {
        let traffic = source.traffic();
        let shared = Arc::new(Shared { st: Mutex::default(), cv: Condvar::new() });
        let sh = shared.clone();
        std::thread::spawn(move || sh.fetch(&mut source));
        Self { shared, wait: Instant::now(), ahead: false, traffic }
    }

    pub fn group(&self, archive: u8, group: u32) -> Got<Arc<Group>> {
        let key = (archive, group);
        let mut st = self.shared.lock();
        loop {
            if let Some(g) = st.groups.get(&key) {
                return g.clone().map_or(Got::Never, Got::Here);
            }
            let new = st.asked.insert(key);
            if self.ahead {
                if new {
                    st.ahead.push_back(key);
                    self.shared.cv.notify_all();
                }
            } else if st.needed.insert(key) {
                let waiting = st.ahead.iter().position(|k| *k == key);
                if let Some(i) = waiting {
                    st.ahead.remove(i);
                }
                if new || waiting.is_some() {
                    st.queue.push_back(key);
                    self.shared.cv.notify_all();
                }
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

    /// What was ever asked for.
    #[cfg(test)]
    pub fn asked(&self) -> HashSet<Key> {
        self.shared.lock().asked.clone()
    }

    pub fn downloading(&self) -> bool {
        self.traffic.busy.load(Ordering::Relaxed)
    }

    /// Everything needed is here: what's needed from now on is counted on its own.
    pub fn settled(&self) {
        self.shared.lock().needed.clear();
    }

    /// How many of the groups needed are here, and how many there are. `left` is how many more things are
    /// known to be needed, each of which counts as a group until its own are known. Without that it's None
    /// until models are asked for: before then it's only lists of what else there is.
    pub fn progress(&self, left: Option<usize>) -> Option<(usize, usize)> {
        let st = self.shared.lock();
        let here = st.needed.iter().filter(|k| st.groups.contains_key(k)).count();
        let coming = if st.urgent { self.traffic.done.load(Ordering::Relaxed) } else { 0 };
        let all = st.needed.len().max(here + left.unwrap_or(0));
        let known = left.is_some() && all > 0 || st.needed.iter().any(|k| k.0 == MODELS);
        known.then(|| ((here + coming).min(all), all))
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.traffic.closed.store(true, Ordering::Relaxed);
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

    /// They were moved to an archive of their own, with the same numbers.
    #[test]
    fn curves_of_older_builds_are_among_the_frames() {
        struct Old(Fake);
        impl Groups for Old {
            fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
                self.0.fetch(wants)
            }
            fn lacks(&self, archive: u8) -> bool {
                archive == CURVES
            }
        }
        let mut fake = Fake::default();
        fake.add(FRAMES, &[(4, &[b"frames"]), (5, &[b"old curves"])]);
        let read = |mut cache: Cache| {
            cache.wait = later();
            [(CURVES, 5), (FRAMES, 5), (CURVES, 6)].map(|(a, g)| cache.file(a, g, 0, |d| Ok(d.to_vec())).here())
        };
        let old = Some(b"old curves".to_vec());
        assert_eq!(read(Cache::new(Old(fake.clone()))), [old.clone(), old.clone(), None]);
        // a newer build's frames are never taken for curves
        assert_eq!(read(Cache::new(fake.clone())), [None, old.clone(), None]);
        fake.add(CURVES, &[(5, &[b"curves"])]);
        assert_eq!(read(Cache::new(fake)), [Some(b"curves".to_vec()), old, None]);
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
    fn whats_needed_now_comes_first_and_is_counted() {
        struct Told(std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<Vec<u32>>);
        impl Groups for Told {
            fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
                if wants.first().is_some_and(|w| w.archive == INDEX) {
                    let one: &[&[u8]] = &[b"m"];
                    let all: Vec<_> = (0..200).map(|g| (g, one)).collect();
                    return wants.iter().map(|_| Ok(archive(&all).0)).collect();
                }
                let _ = self.1.send(wants.iter().map(|w| w.group).collect());
                let _ = self.0.recv();
                wants.iter().map(|_| Ok(plain(b"m"))).collect()
            }
        }
        let (go, wait) = std::sync::mpsc::channel();
        let (tell, told) = std::sync::mpsc::channel();
        let mut cache = Cache::new(Told(wait, tell));
        cache.ahead = true;
        cache.group(MODELS, 0);
        let first = told.recv().unwrap();
        assert_eq!((first, cache.progress(None)), (vec![0], None));
        for g in 1..100 {
            cache.group(MODELS, g);
        }
        cache.ahead = false;
        // one that wasn't asked for yet, one that was, and the one that's on its way
        for g in [150, 90, 0, 90] {
            cache.group(MODELS, g);
        }
        assert_eq!(cache.progress(None), Some((0, 3)));
        assert_eq!((cache.progress(Some(2)), cache.progress(Some(9))), (Some((0, 3)), Some((0, 9))));
        go.send(()).unwrap();
        assert_eq!(told.recv().unwrap(), [150, 90]);
        assert_eq!(cache.progress(None), Some((1, 3)));
        assert_eq!(cache.progress(Some(9)), Some((1, 10)));
        go.send(()).unwrap();
        assert_eq!(told.recv().unwrap(), (1..=64).collect::<Vec<_>>());
        assert_eq!(cache.progress(None), Some((3, 3)));
        cache.settled();
        assert_eq!(cache.progress(None), None);
        drop(go);
    }

    #[test]
    fn definitions_dont_wait_for_anything_else() {
        struct Told(Fake, std::sync::mpsc::Sender<Vec<Key>>, std::sync::mpsc::Receiver<()>);
        impl Groups for Told {
            fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
                if wants.iter().all(|w| w.archive != INDEX) {
                    let _ = self.1.send(wants.iter().map(|w| (w.archive, w.group)).collect());
                    let _ = self.2.recv();
                }
                self.0.fetch(wants)
            }
        }
        let mut fake = Fake::default();
        fake.add(CONFIG, &[(6, &[b"a"]), (9, &[b"b"])]);
        fake.add(SOUNDS, &[(0, &[b"c"]), (1, &[b"d"]), (2, &[b"e"])]);
        let (tell, told) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel();
        let cache = Cache::new(Told(fake, tell, wait));
        cache.group(SOUNDS, 0);
        assert_eq!(told.recv().unwrap(), [(SOUNDS, 0)]);
        for (archive, group) in [(SOUNDS, 1), (CONFIG, 6), (SOUNDS, 2), (CONFIG, 9)] {
            cache.group(archive, group);
        }
        go.send(()).unwrap();
        assert_eq!(told.recv().unwrap(), [(CONFIG, 6), (CONFIG, 9)]);
        go.send(()).unwrap();
        assert_eq!(told.recv().unwrap(), [(SOUNDS, 1), (SOUNDS, 2)]);
        drop(go);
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
