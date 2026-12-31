//! The game's data from the OpenRS2 Archive, a public collection of it, as it was when a recording was made.
//!
//! Only the groups a recording needs are downloaded, only while one is open, and they're kept in
//! the RadPlayer folder. Replies aren't trusted: the archive's own list of tables says
//! what each table's checksum is, and the table each group's.

use super::bytes::{Bad, Bytes, Res, check};
use super::cache::*;
use super::defs;
use super::hands;
use super::json::{Json, array, text, time};
use super::web::Web;
use std::cell::OnceCell;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const SITE: &str = "archive.openrs2.org";
/// How much to keep on disk.
const KEEP: u64 = 2 << 30;
/// How many files one thread reads before it's worth starting another.
const FEW: usize = 16;
/// Definitions at least this large are kept unpacked too, once nothing should be waiting for them any more: every
/// recording needs them first, and unpacking them takes longer than all else before its first picture.
const LARGE: usize = 64 << 10;
const LATER: Duration = Duration::from_secs(3);
/// How long to leave the site alone after it couldn't be reached.
const REST: Duration = Duration::from_secs(20);
/// The archive's list of copies of the game's data, as kept on disk.
const LIST: &str = "copies.json";
/// What nearly every recording needs, asked for together with the list of tables: other tables, and definitions.
const FIRST: [(u8, u32); 21] = [
    (INDEX, CONFIG as u32),
    (INDEX, FRAMES as u32),
    (INDEX, BASES as u32),
    (INDEX, MODELS as u32),
    (INDEX, SPRITES as u32),
    (INDEX, TEXTURES as u32),
    (INDEX, MAPS as u32),
    (INDEX, INTERFACES as u32),
    (INDEX, FONTS as u32),
    (INDEX, SOUNDS as u32),
    (INDEX, CURVES as u32),
    (CONFIG, defs::OBJECT),
    (CONFIG, defs::NPC),
    (CONFIG, defs::ITEM),
    (CONFIG, defs::KIT),
    (CONFIG, defs::SEQUENCE),
    (CONFIG, defs::SPOT),
    (CONFIG, defs::FLOOR),
    (CONFIG, defs::UNDER),
    (CONFIG, defs::SIGN),
    (TEXTURES, 0),
];
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Whether what a recording needs is there, shared with the app.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Supply {
    /// something isn't on this computer
    pub missing: bool,
    /// something couldn't be downloaded
    pub failed: bool,
    /// what's to be shown is still waiting for something
    pub loading: bool,
    /// it has been a while, for a download: how much of it is here is shown, once that's known (0 to 1)
    pub bar: bool,
    pub part: Option<f32>,
    /// what's needed later in the recording is still being downloaded
    pub ahead: bool,
    /// some of it is on this computer
    pub found: bool,
    /// only what's on this computer is used, downloads from before included
    pub offline: bool,
    /// drawing fails
    #[cfg(test)]
    pub broken: bool,
    /// it's for later: few requests at once, and nothing more once the folder is nearly full
    pub quiet: bool,
}

pub type Shared = Arc<Mutex<Supply>>;

/// Downloads each path of the site to a file, counting them as they come. The files say what worked.
type Download = Box<dyn Fn(&[(String, PathBuf)], &Traffic) + Send>;

/// The archive's data for a recording.
pub struct Files {
    online: Online,
    supply: Shared,
}

impl Files {
    /// For a recording of a build of the game, made at a time (in seconds since 1970).
    pub fn new(revision: i32, made: Option<i64>, supply: Shared) -> Self {
        let (offline, quiet) = {
            let s = supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (s.offline, s.quiet)
        };
        let (folder, download) = place(if quiet { 4 } else { 8 });
        #[cfg(test)]
        let download = tests::noted(revision, download);
        Self { online: Online { offline, quiet, ..Online::new(folder, (revision, made), download) }, supply }
    }

    fn supply(&self) -> std::sync::MutexGuard<'_, Supply> {
        self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Where the game's data is kept, and what downloads it, `many` at once.
#[cfg(not(test))]
fn place(many: usize) -> (PathBuf, Download) {
    (crate::settings::dir().join("game"), web(many))
}

/// Downloads from the archive, with one session from the first time on.
fn web(many: usize) -> Download {
    let web = OnceCell::new();
    Box::new(move |all, traffic| {
        if let Some(w) = web.get_or_init(|| Web::new(SITE, 443, true, many)) {
            w.get(all, traffic);
        }
    })
}

/// Tests don't use this PC's files or the network, but those that try a real recording do download.
#[cfg(test)]
fn place(many: usize) -> (PathBuf, Download) {
    if std::env::var_os("RADCLIP_E4D").is_some() {
        return tests::place(many);
    }
    (std::env::temp_dir().join(format!("radplayer-no-game-{}", std::process::id())), Box::new(|_, _| ()))
}

/// How long a recording that had everything counts as having it. Its files count as used again after that,
/// and a better copy of the game's data can have come.
const READY: Duration = Duration::from_hours(7 * 24);

/// Counts up when recordings are found to need more than before: those noted as having it all are gone through again.
const FINDS: u32 = 1;

/// Notes that everything a recording needs is here, so that isn't gone through each time the app starts.
/// Only a number made from its name, size and time is kept.
pub struct Ready(pub(super) Option<PathBuf>);

impl Ready {
    pub fn new(path: &str) -> Self {
        Self::within(&place(1).0, path, FINDS)
    }

    fn within(folder: &Path, path: &str, finds: u32) -> Self {
        let of = std::fs::metadata(path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
        let name = of.map(|of| {
            let mut h = std::hash::DefaultHasher::new();
            // another version can need more
            (path, of, env!("CARGO_PKG_VERSION"), finds).hash(&mut h);
            format!("{:016x}", h.finish())
        });
        Self(name.map(|n| folder.join("ready").join(n)))
    }

    pub fn is(&self) -> bool {
        let at = self.0.as_ref().and_then(|p| p.metadata().ok()?.modified().ok());
        at.is_some_and(|t| t.elapsed().is_ok_and(|t| t < READY))
    }

    pub fn note(&self) {
        if let Some((p, folder)) = self.0.as_ref().and_then(|p| Some((p, p.parent()?))) {
            let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(p, ""));
        }
    }
}

impl Groups for Files {
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
        // maps only add what the recording left out: not worth asking for on their own
        let map = |w: &Want| w.archive == MAPS || w.archive == INDEX && w.group == u32::from(MAPS);
        self.supply().missing |= wants.iter().any(|w| !map(w));
        let out = self.online.fetch(wants);
        let mut s = self.supply();
        if self.online.traffic.closed.load(Ordering::Relaxed) {
            // it can be about another recording by now
            return out;
        }
        // what this build of the game never had isn't missing
        let none = |w: &Want| w.archive == INDEX && self.online.lacks(w.group as u8);
        s.failed |= wants.iter().zip(&out).any(|(w, o)| o.is_err() && !none(w));
        // a picture that's kept isn't made from a copy that may be wrong
        s.failed |= s.quiet && self.online.stale;
        s.found |= out.iter().any(Res::is_ok);
        drop(s);
        out
    }

    fn lacks(&self, archive: u8) -> bool {
        self.online.lacks(archive)
    }

    fn traffic(&self) -> Arc<Traffic> {
        self.online.traffic.clone()
    }
}

pub struct Online {
    folder: PathBuf,
    /// the recording's build of the game, and when it was made
    of: (i32, Option<i64>),
    download: Download,
    traffic: Arc<Traffic>,
    /// the archive's number for the game's data as it was for the recording, with each table's check
    game: Option<(u64, Vec<Check>)>,
    /// downloads in a row that got nothing, and when the last was
    failed: (u32, Option<Instant>),
    offline: bool,
    quiet: bool,
    /// the copy used may not be the best there is: a newer list of them couldn't be downloaded
    stale: bool,
    /// how much to keep on disk, and whether that was seen to
    keep: u64,
    tidied: bool,
    /// several can download the same at once, each to files of its own until they're whole
    number: usize,
    /// the time, in seconds since 1970
    now: i64,
}

impl Online {
    fn new(folder: PathBuf, of: (i32, Option<i64>), download: Download) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let (traffic, failed) = (Arc::default(), (0, None));
        Self {
            folder,
            of,
            download,
            traffic,
            game: None,
            failed,
            offline: false,
            quiet: false,
            stale: false,
            keep: KEEP,
            tidied: false,
            number,
            now,
        }
    }

    /// Gets files that are on disk already, or downloads them. `good` says whether one is right.
    fn get(&mut self, all: &[(String, String)], good: impl Fn(usize, Vec<u8>) -> Res<Vec<u8>> + Sync) -> Vec<Res<Vec<u8>>> {
        let folder = self.folder.clone();
        let path = |name: &str| folder.join(name);
        let read = |i: usize, p: &Path| used(p).ok_or(Bad("couldn't be downloaded")).and_then(|d| good(i, d));
        let whole: Vec<usize> = (0..all.len()).collect();
        // a virus scanner looks at each file that's opened, so several at once are much faster
        let mut out = hands::each(&whole, all.len() / FEW, |i| read(*i, &path(&all[*i].1)));
        let rest: Vec<usize> = (0..all.len()).filter(|i| out[*i].is_err()).collect();
        let resting = self.failed.0 > 1 && self.failed.1.is_some_and(|t| t.elapsed() < REST);
        if rest.is_empty() || resting || self.offline || std::fs::create_dir_all(&self.folder).is_err() {
            return out;
        }
        if !std::mem::replace(&mut self.tidied, true) {
            // what's for later doesn't take the place of what's used now
            if self.quiet && size(&self.folder) > self.keep / 10 * 9 {
                self.offline = true;
                return out;
            }
            if !self.quiet {
                tidy(&self.folder, self.keep);
            }
        }
        let number = self.number;
        let part = |i: usize| path(&format!("{}.{}-{number}.part", all[i].1, std::process::id()));
        let list: Vec<_> = rest.iter().map(|i| (all[*i].0.clone(), part(*i))).collect();
        // what's on disk already is here
        self.traffic.done.store(all.len() - rest.len(), Ordering::Relaxed);
        self.traffic.busy.store(true, Ordering::Relaxed);
        (self.download)(&list, &self.traffic);
        self.traffic.busy.store(false, Ordering::Relaxed);
        let keep = |i: usize| {
            let from = part(i);
            let got = read(i, &from);
            let _ = if got.is_ok() { std::fs::rename(&from, path(&all[i].1)) } else { std::fs::remove_file(&from) };
            (i, got)
        };
        // a virus scanner looks at each of these too
        for (i, got) in hands::each(&rest, rest.len(), |i| keep(*i)) {
            out[i] = got;
        }
        let any = rest.iter().any(|i| out[*i].is_ok());
        self.failed = if any { (0, None) } else { (self.failed.0 + 1, Some(Instant::now())) };
        out
    }

    fn one(&mut self, url: String, name: String, good: impl Fn(Vec<u8>) -> Res<Vec<u8>> + Sync) -> Res<Vec<u8>> {
        self.get(&[(url, name)], |_, d| good(d)).pop().unwrap_or(Err(Bad("couldn't be downloaded")))
    }

    /// Finds the game's data as it was for the recording, once.
    fn find(&mut self) -> Res<()> {
        if self.game.is_some() {
            return Ok(());
        }
        let id = self.copy()?;
        let all = self.first(id);
        let raw = self.get(&all, |_, raw| checked(raw, None)).swap_remove(0)?;
        let tables = unpack(&raw)?;
        let mut b = Bytes::new(&tables);
        let entry = |_| Ok(Check { crc: b.i32()? as u32, version: b.i32()? as u32 });
        let tables = (0..tables.len() / 8).map(entry).collect::<Res<_>>()?;
        self.game = Some((id, tables));
        Ok(())
    }
}

/// Reads a file, if there is one of a size it can have.
fn used(p: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(p).ok().filter(|m| m.len() <= MAX_GROUP as u64)?;
    let data = std::fs::read(p).ok();
    // what's used is kept longest
    if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|t| t > Duration::from_hours(24)) {
        let _ = std::fs::File::options().write(true).open(p).and_then(|f| f.set_modified(SystemTime::now()));
    }
    data
}

/// Where a group is kept unpacked too.
fn unpacked(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("unpacked-{name}"))
}

/// A group that was kept unpacked, if it's as it was written.
fn opened(p: &Path) -> Option<Vec<u8>> {
    let mut data = used(p)?;
    let crc = data.split_off(data.len().checked_sub(4)?);
    (sum(&data).to_be_bytes()[..] == crc && data.first() == Some(&0)).then_some(data)
}

/// Keeps a group unpacked at `p`, with a checksum of its own.
fn keep_open(p: &Path, raw: &[u8]) -> Res<()> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let data = unpack(raw)?;
    let mut out = [&[0], &(data.len() as u32).to_be_bytes()[..], &data].concat();
    out.extend(sum(&out).to_be_bytes());
    // another RadPlayer can be writing the same
    let part = p.with_extension(format!("{}-{}.part", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let done = std::fs::write(&part, out).and_then(|()| std::fs::rename(&part, p));
    done.map_err(|_| {
        let _ = std::fs::remove_file(&part);
        Bad("couldn't be written")
    })
}

/// Where a group of a copy is in the archive.
fn of_copy(id: u64, archive: u8, group: u32) -> String {
    format!("/caches/runescape/{id}/archives/{archive}/groups/{group}.dat")
}

/// What a group is kept as until it's known which one it should be.
fn early(id: u64, archive: u8, group: u32) -> String {
    format!("{id}-{archive}-{group}.dat")
}

impl Online {
    /// A copy's list of tables, and with it what's needed next if there's none of that here.
    fn first(&self, id: u64) -> Vec<(String, String)> {
        let list = (of_copy(id, INDEX, INDEX.into()), format!("{id}-tables.dat"));
        let mut all = vec![list];
        if !self.folder.join(&all[0].1).exists() {
            let names = std::fs::read_dir(&self.folder).into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok());
            let here: Vec<String> = names.collect();
            let new = FIRST.iter().filter(|(a, g)| !here.iter().any(|n| n.starts_with(&format!("{a}-{g}-"))));
            all.extend(new.map(|(a, g)| (of_copy(id, *a, *g), early(id, *a, *g))));
        }
        all
    }

    /// The archive's number for the copy to use. Its list is kept, as it's long, but the choice isn't: the
    /// copy a recording needs may only be added later.
    fn copy(&mut self) -> Res<u64> {
        let (of, now) = (self.of, self.now);
        let kept = std::fs::read(self.folder.join(LIST)).ok().and_then(|d| List::kept(&d));
        let choice = |l: &List| choose(&l.copies, of.0, of.1).map(|c| (c.id, look_again(c, of, l.looked, now)));
        let known = kept.as_ref().and_then(choice);
        if let Some((id, false)) = known {
            // it was looked at a moment ago, but the recording can be of a build that came after
            self.stale = !self.offline && kept.is_some_and(|l| of.1.is_some_and(|m| l.looked < m.min(now)));
            return Ok(id);
        }
        // without a newer list, the one from before will do
        let list = self.list();
        self.stale = list.is_err() && !self.offline;
        list.ok().as_ref().and_then(choice).or(known).map(|c| c.0).ok_or(Bad("no game data for the recording"))
    }

    /// Downloads the list, and keeps what's used of it.
    fn list(&mut self) -> Res<List> {
        const NAME: &str = "caches.json";
        if self.offline {
            return Err(Bad("couldn't be downloaded"));
        }
        // one left behind by a crash is old
        let _ = std::fs::remove_file(self.folder.join(NAME));
        let raw = self.one("/caches.json".into(), NAME.into(), Ok);
        let _ = std::fs::remove_file(self.folder.join(NAME));
        let all = serde_json::from_slice(&raw?).map_err(|_| Bad("the list of game data"))?;
        let list = List { looked: self.now, copies: copies(&all) };
        check(!list.copies.is_empty(), "the list of game data")?;
        let _ = std::fs::write(self.folder.join(LIST), list.text());
        Ok(list)
    }
}

impl Groups for Online {
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
        let (mut checks, mut all, mut known) = (vec![], vec![], vec![]);
        for w in wants {
            let check = match w.check {
                Some(c) => Some(c),
                None => self.find().ok().and_then(|()| self.game.as_ref()?.1.get(w.group as usize).copied()),
            };
            let (a, g) = (w.archive, w.group);
            let url = match (check, &self.game) {
                (Some(_), Some((id, _))) if a == INDEX => of_copy(*id, a, g),
                (Some(c), _) => {
                    // as the archive writes them: signed
                    let (version, crc) = (c.version as i32, c.crc as i32);
                    format!("/caches/runescape/archives/{a}/groups/{g}/versions/{version}/checksums/{crc}.dat")
                }
                (None, _) => {
                    known.push(false);
                    continue;
                }
            };
            known.push(true);
            let c = check.unwrap_or(Check { version: 0, crc: 0 });
            let name = format!("{a}-{g}-{:x}-{:08x}.dat", c.version, c.crc);
            if let Some((id, _)) = self.game.as_ref().filter(|_| FIRST.contains(&(a, g)) && !self.folder.join(&name).exists()) {
                // it's looked at like any other
                let _ = std::fs::rename(self.folder.join(early(*id, a, g)), self.folder.join(&name));
            }
            checks.push(check);
            all.push((url, name));
        }
        let definitions = |name: &str| name.starts_with(&format!("{CONFIG}-"));
        let folder = &self.folder;
        let mut got: Vec<Option<Res<Vec<u8>>>> =
            hands::each(&all, all.iter().filter(|a| definitions(&a.1)).count(), |(_, name): &(String, String)| {
                definitions(name).then(|| opened(&unpacked(folder, name))).flatten().map(Ok)
            });
        let rest: Vec<usize> = (0..all.len()).filter(|i| got[*i].is_none()).collect();
        let names: Vec<_> = rest.iter().map(|i| all[*i].clone()).collect();
        let packed = if rest.is_empty() { vec![] } else { self.get(&names, |i, raw| checked(raw, checks[rest[i]])) };
        let large = |(name, raw): (&str, &Res<Vec<u8>>)| {
            let raw = raw.as_ref().ok().filter(|r| definitions(name) && r.len() >= LARGE && r[0] == 1)?;
            Some((unpacked(&self.folder, name), raw.clone()))
        };
        let large: Vec<_> = names.iter().map(|n| &n.1[..]).zip(&packed).filter_map(large).collect();
        if !large.is_empty() {
            std::thread::spawn(move || {
                std::thread::sleep(LATER);
                // one that can't be kept is unpacked again next time
                for (p, raw) in &large {
                    _ = keep_open(p, raw);
                }
            });
        }
        for (i, raw) in rest.into_iter().zip(packed) {
            got[i] = Some(raw);
        }
        let mut got = got.into_iter().flatten();
        known.into_iter().map(|k| if k { got.next() } else { None }.unwrap_or(Err(Bad("couldn't be downloaded")))).collect()
    }

    fn lacks(&self, archive: u8) -> bool {
        self.game.as_ref().is_some_and(|(_, tables)| tables.get(usize::from(archive)).is_none_or(|c| c.crc == 0 && c.version == 0))
    }
}

/// A copy of the live game's data in the archive.
#[derive(Clone, Debug, PartialEq)]
struct Copy {
    id: u64,
    builds: Vec<i64>,
    /// when it was first there for players, in seconds since 1970
    at: i64,
}

/// The copies there were when the archive was last looked at.
struct List {
    looked: i64,
    copies: Vec<Copy>,
}

impl List {
    fn text(&self) -> String {
        let copies: Vec<_> = self.copies.iter().map(|c| serde_json::json!([c.id, c.at, c.builds])).collect();
        serde_json::json!({"looked": self.looked, "copies": copies}).to_string()
    }

    fn kept(data: &[u8]) -> Option<Self> {
        let all: Json = serde_json::from_slice(data).ok()?;
        let copy = |c: &Json| {
            let builds = c.get(2)?.as_array()?.iter().filter_map(Json::as_i64).collect();
            Some(Copy { id: c.get(0)?.as_u64()?, at: c.get(1)?.as_i64()?, builds })
        };
        Some(Self { looked: all.get("looked")?.as_i64()?, copies: array(&all, "copies").iter().filter_map(copy).collect() })
    }
}

/// The complete copies of the live game in the archive's list whose build and time are known.
fn copies(list: &Json) -> Vec<Copy> {
    let whole = |c: &&Json| {
        let is = |k, v| text(c, k, "") == v;
        let all = |have, of| c.get(have).is_some_and(|n| n.is_u64() && Some(n) == c.get(of));
        is("scope", "runescape")
            && is("game", "oldschool")
            && is("environment", "live")
            && is("language", "en")
            && all("valid_indexes", "indexes")
            && all("valid_groups", "groups")
    };
    let copy = |c: &Json| {
        let builds: Vec<i64> = array(c, "builds").iter().filter_map(|b| b.get("major")?.as_i64()).collect();
        Some(Copy { id: c.get("id")?.as_u64()?, at: time(c, "timestamp")?, builds }).filter(|c| !c.builds.is_empty())
    };
    list.as_array().map_or(&[][..], Vec::as_slice).iter().filter(whole).filter_map(copy).collect()
}

/// The game's data as it was for a recording: of its build, or the nearest there is, the last copy from
/// before it was made, as the data changes within a build, or else the first from after.
fn choose(all: &[Copy], revision: i32, made: Option<i64>) -> Option<&Copy> {
    // without a build, only the time counts
    let far = |c: &Copy| c.builds.iter().map(|b| if revision > 0 { b.abs_diff(i64::from(revision)) } else { 0 }).min();
    let nearest = all.iter().filter_map(far).min()?;
    let near = || all.iter().filter(|c| far(c) == Some(nearest));
    let made = made.unwrap_or(i64::MAX);
    near().filter(|c| c.at <= made).max_by_key(|c| (c.at, c.id)).or_else(|| near().min_by_key(|c| (c.at, c.id)))
}

/// Whether the archive may have a better copy than `c` by now, for a list that's from `looked`. It gets each
/// one soon after the game changes, so a list from a day after the recording has the right one if any will.
/// Until then, and if it doesn't, it's worth looking again, less often the older the recording is.
fn look_again(c: &Copy, (revision, made): (i32, Option<i64>), looked: i64, now: i64) -> bool {
    let build = c.builds.contains(&i64::from(revision));
    if build && made.is_some_and(|m| c.at <= m && looked >= m + DAY) {
        return false;
    }
    let least = if build && made.is_none_or(|m| looked >= m) { DAY } else { HOUR };
    let wait = made.map_or(DAY, |m| (now - m) / 4).clamp(least, 30 * DAY);
    // a list from the future means the clock was wrong
    looked > now || now - looked >= wait
}

/// How much there is in a folder.
fn size(folder: &Path) -> u64 {
    std::fs::read_dir(folder).map_or(0, |d| d.filter_map(|e| Some(e.ok()?.metadata().ok()?.len())).sum())
}

/// Removes the files used longest ago until what's left is no more than `most`, and any half-downloaded a day ago.
fn tidy(folder: &Path, most: u64) {
    let Ok(dir) = std::fs::read_dir(folder) else { return };
    let mut all: Vec<_> = dir
        .filter_map(|e| {
            let (e, m) = e.ok().and_then(|e| Some((e.path(), e.metadata().ok()?)))?;
            // the first versions kept their choice of copy, right or wrong
            if e.file_name().is_some_and(|n| n.to_string_lossy().starts_with("build-")) && e.extension().is_some_and(|x| x == "txt") {
                let _ = std::fs::remove_file(&e);
            }
            let ours = e.extension().is_some_and(|x| x == "dat" || x == "part") && m.is_file();
            ours.then(|| (m.modified().ok(), m.len(), e))
        })
        .collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (mut total, mut gone) = (0, false);
    for (at, size, path) in all {
        total += size;
        let old = at.and_then(|t| t.elapsed().ok()).is_some_and(|t| t > Duration::from_hours(24));
        if total > most || old && path.extension().is_some_and(|x| x == "part") {
            gone |= path.extension().is_some_and(|x| x == "dat");
            let _ = std::fs::remove_file(path);
        }
    }
    if gone {
        // a recording could need one of those
        let _ = std::fs::remove_dir_all(folder.join("ready"));
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::cache::tests::{archive, plain};
    use super::super::scene::Stage;
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    /// Where the tests that try real recordings keep what they download.
    pub fn place(many: usize) -> (PathBuf, Download) {
        let folder = std::env::var_os("RADCLIP_GAME").map(PathBuf::from);
        (folder.unwrap_or_else(|| std::env::temp_dir().join("radplayer-test-game")), web(many))
    }

    /// The builds of recordings that something was downloaded for, or would have been outside of tests.
    pub static ASKED: Mutex<Vec<i32>> = Mutex::new(vec![]);

    pub fn noted(revision: i32, download: Download) -> Download {
        Box::new(move |all, traffic| {
            ASKED.lock().unwrap().push(revision);
            download(all, traffic);
        })
    }

    /// The game's real files, for the ignored tests.
    pub fn real(revision: i32, made: Option<i64>) -> Files {
        let supply = Shared::default();
        let (folder, download) = place(8);
        Files { online: Online::new(folder, (revision, made), download), supply }
    }

    /// How many tiles past what's recorded to show: `RADCLIP_PAST`, to compare.
    pub fn past(own: i32) -> i32 {
        std::env::var("RADCLIP_PAST").map_or(own, |v| v.parse().unwrap())
    }

    /// Waits until everything a recording needs is here.
    pub fn all_here(stage: &mut Stage) {
        loop {
            let (mut at, mut later) = (Some(0.), false);
            while let Some(t) = at {
                let l;
                (at, l) = stage.look_ahead(t);
                later |= l || stage.more;
            }
            if !later {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Downloads what a recording needs.
    pub fn download(path: &str) {
        use super::super::{assets::Assets, cache::Cache, read};
        let rec = read::recording(std::fs::File::open(path).unwrap(), || true).unwrap();
        let assets = Assets::new(Cache::new(real(rec.revision, rec.made)));
        all_here(&mut Stage::new(Arc::new(rec), assets));
    }

    /// What recordings take, opened one after another, from the real site into a folder that starts empty.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn a_first_recording() {
        use super::super::{assets::Assets, cache::Cache, read};
        let env = std::env::var("RADCLIP_E4D").unwrap();
        let folder = std::env::temp_dir().join(format!("radplayer-online-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let ever = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
        for (i, path) in env.split(';').enumerate() {
            let rec = read::recording(std::fs::File::open(path).unwrap(), || true).unwrap();
            let ever = ever.clone();
            let count = Arc::new(Mutex::new((0, 0, 0)));
            let tally = count.clone();
            let from = web(8);
            let download = move |all: &[(String, PathBuf)], traffic: &Traffic| {
                let before = traffic.done.load(Ordering::Relaxed);
                let t = Instant::now();
                from(all, traffic);
                let mut kinds: std::collections::BTreeMap<String, (usize, u64)> = std::collections::BTreeMap::new();
                for (url, to) in all {
                    *ever.lock().unwrap().entry(url.clone()).or_default() += 1;
                    let name = to.file_name().unwrap().to_string_lossy();
                    let k = kinds.entry(name.split('-').next().unwrap().into()).or_default();
                    *k = (k.0 + 1, k.1 + std::fs::metadata(to).map_or(0, |m| m.len()));
                }
                println!("  {i}: {} in {:?}: {kinds:?}", all.len(), t.elapsed());
                assert_eq!(traffic.done.load(Ordering::Relaxed) - before, all.len(), "each is counted");
                all.iter().filter(|a| !a.1.exists()).for_each(|a| println!("failed: {}", a.0));
                let mut n = tally.lock().unwrap();
                n.0 += all.len();
                n.1 += 1;
                n.2 += all.iter().filter_map(|a| std::fs::metadata(&a.1).ok()).map(|m| m.len()).sum::<u64>();
            };
            let supply = Shared::default();
            let of = (rec.revision, rec.made);
            let online = Online::new(folder.clone(), of, Box::new(download));
            let t = Instant::now();
            let mut stage = Stage::new(Arc::new(rec), Assets::new(Cache::new(Files { online, supply: supply.clone() })));
            stage.past = past(stage.past);
            let show = |what| {
                let n = *count.lock().unwrap();
                println!("{i} {what}: {:?}, {} requests in {} batches, {} bytes, {:?}", t.elapsed(), n.0, n.1, n.2, supply.lock().unwrap());
            };
            while stage.look_ahead(0.).1 {
                std::thread::sleep(Duration::from_millis(5));
            }
            show("first picture");
            while stage.more {
                stage.look_ahead(0.);
                std::thread::sleep(Duration::from_millis(5));
            }
            show("and what's far");
            all_here(&mut stage);
            show("all of it");
            let list = List::kept(&std::fs::read(folder.join(LIST)).unwrap()).unwrap();
            println!("of {of:?}: {:?}", choose(&list.copies, of.0, of.1));
        }
        let again: Vec<_> = ever.lock().unwrap().iter().filter(|e| *e.1 > 1).map(|e| (e.0.clone(), *e.1)).collect();
        println!("asked for more than once: {again:?}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn listed(id: u64, build: i64, at: &str, whole: bool) -> Json {
        json!({"id": id, "scope": "runescape", "game": "oldschool", "environment": "live", "language": "en",
            "builds": [{"major": build, "minor": null}], "timestamp": format!("{at}T10:30:05.5Z"),
            "valid_indexes": 25, "indexes": 25, "valid_groups": if whole { 9 } else { 8 }, "groups": 9})
    }

    /// Noon of a day.
    fn noon(day: &str) -> i64 {
        time(&json!({"at": format!("{day}T12:00:00Z")}), "at").unwrap()
    }

    #[test]
    fn times_are_read() {
        let of = |s: &str| time(&json!({"at": s}), "at");
        assert_eq!(of("1970-01-02T00:00:01Z"), Some(86401));
        assert_eq!(of("2000-02-29T00:00:00.123Z"), Some(951_782_400));
        assert_eq!(of("2026-12-31T23:59:59Z").map(|t| t + 1), of("2027-01-01T00:00:00Z"));
        for bad in
            ["", "Z", "2026-12-31", "2026-12-31T23:59:59", "2026-13-31T23:59:59Z", "2026-12-31T23:59:59+01:00Z", "2026-1é-31T23:59:9Z"]
        {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn data_from_when_the_recording_was_made_is_chosen() {
        let mut other = listed(9, 243, "2026-12-05", true);
        other["game"] = json!("runescape");
        let mut unknown = listed(8, 243, "2026-12-05", true);
        unknown["timestamp"] = json!(null);
        let all = copies(&json!([
            listed(3, 243, "2026-12-16", true),
            listed(1, 243, "2026-12-01", true),
            listed(2, 243, "2026-12-09", true),
            listed(4, 243, "2026-12-12", false),
            listed(5, 240, "2026-08-05", true),
            listed(6, 240, "2026-09-05", true),
            other,
            unknown,
            {"id": "odd"}
        ]));
        assert_eq!(all.len(), 5);
        let id = |build, day: &str| choose(&all, build, Some(noon(day))).map(|c| c.id);
        // the last before it, within the build, and never one with parts missing
        assert_eq!([id(243, "2026-12-08"), id(243, "2026-12-13"), id(243, "2027-02-01")], [Some(1), Some(2), Some(3)]);
        assert_eq!(id(243, "2026-11-20"), Some(1), "or else the first after it");
        assert_eq!([id(244, "2026-12-10"), id(241, "2026-08-20"), id(239, "2026-07-01")], [Some(2), Some(5), Some(5)]);
        assert_eq!(id(0, "2026-10-01"), Some(6), "only a time");
        assert_eq!([243, 241, 0].map(|b| choose(&all, b, None).map(|c| c.id)), [Some(3), Some(6), Some(3)], "only a build");
        assert_eq!(choose(&copies(&json!([])), 243, None), None);
        assert_eq!(copies(&json!({})), []);
    }

    #[test]
    fn a_choice_is_final_only_once_the_right_copy_would_be_there() {
        let made = noon("2026-12-10");
        let again = |build, at: &str, looked: i64, now: i64| {
            look_again(&Copy { id: 1, builds: vec![build], at: noon(at) }, (243, Some(made)), made + looked, made + now)
        };
        // the right one, in a list from a day later: never again
        assert!(!again(243, "2026-12-09", DAY, 900 * DAY));
        // it could still have changed just before the recording
        assert!(!again(243, "2026-12-09", HOUR, 20 * HOUR) && again(243, "2026-12-09", HOUR, 26 * HOUR));
        assert!(again(243, "2026-12-09", -5 * DAY, HOUR), "the list is older than the recording");
        // another build, or one from later
        assert!(!again(242, "2026-12-09", HOUR, HOUR + 60) && again(242, "2026-12-09", HOUR, 2 * HOUR));
        assert!(!again(242, "2026-12-09", 100 * DAY, 120 * DAY) && again(242, "2026-12-09", 100 * DAY, 130 * DAY));
        assert!(!again(243, "2026-12-11", 8 * DAY, 9 * DAY) && again(243, "2026-12-11", 8 * DAY, 11 * DAY));
        assert!(again(242, "2026-12-09", 5 * DAY, DAY), "the clock was wrong");
    }

    /// A folder for a test, and a site that answers from memory and lists what it's asked for.
    fn site(name: &str, pages: HashMap<String, Vec<u8>>) -> (PathBuf, Arc<Mutex<Vec<String>>>, impl Fn() -> Online) {
        let folder = std::env::temp_dir().join(format!("radplayer-online-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let asked = Arc::new(Mutex::new(vec![]));
        let (dir, log, pages) = (folder.clone(), asked.clone(), Arc::new(pages));
        let make = move || {
            let (log, pages) = (log.clone(), pages.clone());
            let download = move |all: &[(String, PathBuf)], _: &Traffic| {
                for (url, to) in all {
                    log.lock().unwrap().push(url.clone());
                    if let Some(p) = pages.get(url) {
                        std::fs::write(to, p).unwrap();
                    }
                }
            };
            Online::new(dir.clone(), (243, None), Box::new(download))
        };
        (folder, asked, make)
    }

    fn pages() -> (HashMap<String, Vec<u8>>, Check) {
        let (table, groups) = archive(&[(5, &[b"model"])]);
        let sum = |d: &[u8]| {
            let mut c = flate2::Crc::new();
            c.update(d);
            c.sum()
        };
        let tables: Vec<u8> = (0..8).flat_map(|_| [sum(&table).to_be_bytes(), [0, 0, 0, 1]].concat()).collect();
        let check = Check { version: 3, crc: sum(&groups[0].1) };
        let pages = HashMap::from([
            ("/caches.json".into(), json!([listed(77, 243, "2026-12-01", true)]).to_string().into_bytes()),
            ("/caches/runescape/77/archives/255/groups/255.dat".into(), plain(&tables)),
            ("/caches/runescape/77/archives/255/groups/7.dat".into(), table),
            (format!("/caches/runescape/archives/7/groups/5/versions/3/checksums/{}.dat", check.crc as i32), groups[0].1.clone()),
        ]);
        (pages, check)
    }

    #[test]
    fn definitions_are_kept_unpacked() {
        let (folder, asked, make) = site("unpacked", HashMap::new());
        std::fs::create_dir_all(&folder).unwrap();
        let want = Want { archive: CONFIG, group: 6, check: Some(Check { version: 1, crc: 2 }) };
        let p = unpacked(&folder, "2-6-1-00000002.dat");
        let raw = plain(b"definitions");
        keep_open(&p, &raw).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing half-written stays");
        assert_eq!(make().fetch(&[want])[0].as_ref().map(|raw| unpack(raw).unwrap()), Ok(b"definitions".to_vec()));
        assert!(asked.lock().unwrap().is_empty(), "there's nothing to download");
        // a damaged one, one cut short, and none of it count as not being there
        let whole = std::fs::read(&p).unwrap();
        let mut other = whole.clone();
        other[7] ^= 1;
        for bad in [&other[..], &whole[..whole.len() - 1], &[]] {
            std::fs::write(&p, bad).unwrap();
            assert!(make().fetch(&[want])[0].is_err());
        }
        assert_eq!(asked.lock().unwrap().len(), 3);
        std::fs::remove_dir_all(folder).unwrap();
    }

    const TABLE: Want = Want { archive: INDEX, group: 7, check: None };

    #[test]
    fn groups_are_downloaded_once_and_kept() {
        let (pages, check) = pages();
        let model = Want { archive: 7, group: 5, check: Some(check) };
        let (folder, asked, make) = site("kept", pages);
        let mut o = make();
        assert!(o.fetch(&[TABLE])[0].is_ok());
        assert_eq!(o.fetch(&[model])[0], Ok(plain(b"model")));
        let first = std::mem::take(&mut *asked.lock().unwrap());
        // the list of copies, that of tables with what's always needed, and the model
        assert_eq!(first.len(), 2 + FIRST.len() + 1);
        assert_eq!(first.iter().filter(|a| a.ends_with("/255/groups/7.dat")).count(), 1);
        let mut again = make();
        assert!(again.fetch(&[TABLE])[0].is_ok() && again.fetch(&[model])[0].is_ok());
        assert!(asked.lock().unwrap().is_empty(), "the second time it's all on disk");
        std::fs::remove_file(folder.join("77-tables.dat")).unwrap();
        assert!(make().fetch(&[TABLE])[0].is_ok());
        assert!(!asked.lock().unwrap().iter().any(|a| a.ends_with("/255/groups/7.dat")), "there's one already");
        // this one's list of tables ends before the archive for curves
        let supply = Shared::default();
        let mut f = Files { online: make(), supply: supply.clone() };
        let got = f.fetch(&[Want { archive: INDEX, group: CURVES.into(), check: None }, TABLE]);
        assert!(got[0].is_err() && got[1].is_ok() && f.lacks(CURVES) && !f.lacks(7));
        assert!(!supply.lock().unwrap().failed, "that isn't a failed download");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_copy_that_only_did_for_now_is_replaced() {
        // the site before and after it has the recording's build
        let (mut before, _) = pages();
        before.insert("/caches.json".into(), json!([listed(76, 242, "2026-12-01", true)]).to_string().into_bytes());
        let tables = before["/caches/runescape/77/archives/255/groups/255.dat"].clone();
        before.insert("/caches/runescape/76/archives/255/groups/255.dat".into(), tables);
        let (mut after, _) = pages();
        let list = json!([listed(76, 242, "2026-12-01", true), listed(77, 243, "2026-12-09", true)]);
        after.insert("/caches.json".into(), list.to_string().into_bytes());
        let (folder, asked, old) = site("replaced", before);
        // as an earlier version left it
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("build-243.txt"), "76").unwrap();
        let made = noon("2026-12-10");
        let used = |o: Online, now: i64| {
            let mut o = Online { of: (243, Some(made)), now, ..o };
            let id = o.find().ok().and_then(|()| Some(o.game.as_ref()?.0));
            let asked = std::mem::take(&mut *asked.lock().unwrap());
            (id, asked.iter().any(|a| a.ends_with("/caches.json")))
        };
        assert_eq!(used(old(), made + 60), (Some(76), true));
        assert!(!folder.join("build-243.txt").exists());
        // `site` starts with an empty folder: put back what there was
        let kept: Vec<_> =
            std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path()).map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
        let (_, log, new) = site("replaced", after);
        std::fs::create_dir_all(&folder).unwrap();
        for (p, d) in &kept {
            std::fs::write(p, d).unwrap();
        }
        let used_new = |now: i64| {
            let r = used(new(), now);
            (r.0, std::mem::take(&mut *log.lock().unwrap()).iter().any(|a| a.ends_with("/caches.json")))
        };
        assert_eq!(used_new(made + 120), (Some(76), false), "not on every open");
        let away = Online { offline: true, ..new() };
        assert_eq!(used(away, made + 2 * DAY).0, Some(76), "without the site, the one from before");
        assert_eq!(used_new(made + 2 * DAY), (Some(77), true));
        assert_eq!(used_new(made + 900 * DAY), (Some(77), false), "for good");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_wrong_reply_is_not_used_or_kept() {
        let (mut pages, check) = pages();
        pages.values_mut().filter(|v| v.ends_with(b"model")).for_each(|v| *v = plain(b"other"));
        let (folder, asked, make) = site("wrong", pages);
        let mut o = make();
        let model = Want { archive: 7, group: 5, check: Some(check) };
        assert!(o.fetch(&[model])[0].is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        assert!(o.fetch(&[model])[0].is_err() && o.fetch(&[model])[0].is_err());
        assert_eq!(asked.lock().unwrap().len(), 2, "it isn't asked again and again");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn previews_use_only_whats_been_downloaded() {
        let (pages, _) = pages();
        let (folder, asked, make) = site("offline", pages);
        let supply = Arc::new(Mutex::new(Supply { offline: true, ..Supply::default() }));
        let files = || Files { online: Online { offline: true, ..make() }, supply: supply.clone() };
        assert!(files().fetch(&[TABLE])[0].is_err() && !supply.lock().unwrap().found);
        assert!(asked.lock().unwrap().is_empty() && !folder.exists());
        assert!(make().fetch(&[TABLE])[0].is_ok());
        let before = asked.lock().unwrap().len();
        assert!(files().fetch(&[TABLE])[0].is_ok() && supply.lock().unwrap().found);
        assert_eq!(asked.lock().unwrap().len(), before);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn whats_missing_is_downloaded() {
        let (pages, _) = pages();
        let (folder, asked, make) = site("missing", pages);
        let supply = Shared::default();
        let mut f = Files { online: make(), supply: supply.clone() };
        assert!(f.fetch(&[Want { archive: MAPS, group: 1, check: None }])[0].is_err());
        assert!(!supply.lock().unwrap().missing, "a map alone isn't needed");
        *supply.lock().unwrap() = Supply::default();
        assert!(f.fetch(&[TABLE])[0].is_ok() && !asked.lock().unwrap().is_empty());
        assert_eq!(*supply.lock().unwrap(), Supply { missing: true, found: true, ..Supply::default() });
        let none = Want { archive: 7, group: 6, check: Some(Check { version: 1, crc: 1 }) };
        assert!(f.fetch(&[none])[0].is_err() && supply.lock().unwrap().failed);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_picture_waits_for_a_newer_list() {
        let (folder, _, make) = site("stale", pages().0);
        assert!(make().fetch(&[TABLE])[0].is_ok());
        let looked = make().now;
        // for a recording made some time after the list was looked at, and opened later still
        let failed = |quiet, offline, made: i64, now: i64| {
            let supply = Arc::new(Mutex::new(Supply { offline, quiet, ..Supply::default() }));
            let none: Download = Box::new(|_, _| ());
            let of = (243, Some(looked + made));
            let online = Online { offline, quiet, now: looked + now, ..Online::new(folder.clone(), of, none) };
            assert!(Files { online, supply: supply.clone() }.fetch(&[TABLE])[0].is_ok());
            let s = supply.lock().unwrap();
            s.failed
        };
        assert!(failed(true, false, DAY, 2 * DAY), "there's no newer list, so it could be of the wrong copy");
        assert!(failed(true, false, 60, 120), "it isn't asked for again this soon");
        assert!(!failed(true, false, -60, 120), "the list is from after the recording");
        assert!(!failed(false, false, DAY, 2 * DAY) && !failed(true, true, DAY, 2 * DAY), "it plays, and Up next has a picture");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn whats_for_later_leaves_what_is_used_now() {
        let (pages, _) = pages();
        let (folder, asked, make) = site("quiet", pages);
        assert!(make().fetch(&[TABLE])[0].is_ok());
        let table = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path());
        let table = table.into_iter().find(|p| p.file_name().unwrap().to_string_lossy().starts_with("255-7-")).unwrap();
        let old = SystemTime::now() - Duration::from_hours(100);
        let age = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap().elapsed().unwrap();
        std::fs::File::options().write(true).open(&table).unwrap().set_modified(old).unwrap();
        assert!(make().fetch(&[TABLE])[0].is_ok());
        assert!(age(&table) < Duration::from_hours(1), "what's used counts as new");
        // nearly full: what's here is used, and nothing is downloaded or removed for it
        let before = asked.lock().unwrap().len();
        std::fs::remove_file(&table).unwrap();
        std::fs::write(folder.join("9-9-0-0.dat"), [0; 1000]).unwrap();
        assert!(Online { quiet: true, keep: 1000, ..make() }.fetch(&[TABLE])[0].is_err());
        assert!(asked.lock().unwrap().len() == before && folder.join("9-9-0-0.dat").exists());
        assert!(Online { quiet: true, keep: 1 << 20, ..make() }.fetch(&[TABLE])[0].is_ok());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_recording_with_everything_is_noted_until_it_changes() {
        let folder = std::env::temp_dir().join(format!("radplayer-online-ready-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.e4d").to_string_lossy().into_owned();
        assert!(!Ready::within(&folder, &file, FINDS).is(), "there's no such file");
        std::fs::write(&file, "one").unwrap();
        let ready = Ready::within(&folder, &file, FINDS);
        assert!(!ready.is());
        ready.note();
        assert!(Ready::within(&folder, &file, FINDS).is());
        // one from when less was looked for doesn't count, and neither does one from before that was counted
        assert!(!Ready::within(&folder, &file, FINDS + 1).is());
        let of = std::fs::metadata(&file).map(|m| (m.len(), m.modified().unwrap())).unwrap();
        let mut h = std::hash::DefaultHasher::new();
        (file.as_str(), of, env!("CARGO_PKG_VERSION")).hash(&mut h);
        assert!(!folder.join("ready").join(format!("{:016x}", h.finish())).exists());
        std::fs::write(&file, "another").unwrap();
        assert!(!Ready::within(&folder, &file, FINDS).is());
        // and until files are removed
        std::fs::write(folder.join("b.dat"), "long").unwrap();
        tidy(&folder, 10);
        assert!(ready.is());
        tidy(&folder, 1);
        assert!(!ready.is());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_oldest_files_go_first() {
        let folder = std::env::temp_dir().join(format!("radplayer-online-tidy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (i, name) in ["old.dat", "new.dat", LIST].iter().enumerate() {
            let f = std::fs::File::create(folder.join(name)).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(i as u64 * 1000)).unwrap();
        }
        tidy(&folder, 150);
        let left = ["old.dat", "new.dat", LIST].map(|n| folder.join(n).exists());
        assert_eq!(left, [false, true, true]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
