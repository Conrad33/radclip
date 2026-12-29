//! The game's data from the OpenRS2 Archive, a public collection of it, for what RuneLite's files lack or
//! for someone without RuneLite.
//!
//! Only the groups a recording needs are downloaded, only once the person watching has said yes, and
//! they're kept in the RadPlayer folder. Replies aren't trusted: the archive's own list of tables says
//! what each table's checksum is, and the table each group's.

use super::bytes::{Bad, Bytes, Res};
use super::cache::{Check, Groups, INDEX, MAPS, MAX_GROUP, RuneLite, Want, checked, unpack};
use super::json::{Json, array, text};
use crate::{process, update};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SITE: &str = "archive.openrs2.org";
/// How much to keep on disk.
const KEEP: u64 = 256 << 20;
/// How long to leave the site alone after it couldn't be reached.
const REST: Duration = Duration::from_secs(20);

/// Whether what a recording needs is there, shared with the app.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Supply {
    /// the answer to whether it can be downloaded, if there's been one
    pub allowed: Option<bool>,
    /// something isn't on this computer
    pub missing: bool,
    /// something couldn't be downloaded
    pub failed: bool,
    /// what's shown is still waiting for something
    pub loading: bool,
    /// what's needed later in the recording is still being downloaded
    pub ahead: bool,
    /// some of it is on this computer
    pub found: bool,
    /// only what's on this computer is used, downloads from before included
    pub offline: bool,
}

pub type Shared = Arc<Mutex<Supply>>;

/// Downloads each address to a file. The files say what worked.
type Download = Box<dyn Fn(&[(String, PathBuf)]) + Send>;

/// RuneLite's files, and the archive for the rest.
pub struct Files {
    local: Option<RuneLite>,
    online: Online,
    supply: Shared,
}

impl Files {
    pub fn new(revision: i32, supply: Shared) -> Self {
        // for trying it as someone without RuneLite would have it; tests don't use this PC's or the site
        let without = cfg!(test) && std::env::var_os("RADCLIP_E4D").is_none() || std::env::var_os("RADPLAYER_NO_RUNELITE").is_some();
        let local = if without { None } else { RuneLite::folder() };
        let local = local.and_then(|f| RuneLite::open(&f));
        let offline = supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).offline;
        Self {
            local,
            online: Online {
                offline,
                ..Online::new(crate::settings::dir().join("game"), revision, Box::new(if cfg!(test) { |_: &[_]| () } else { curl }))
            },
            supply,
        }
    }

    fn supply(&self) -> std::sync::MutexGuard<'_, Supply> {
        self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Groups for Files {
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
        let mut out = match &mut self.local {
            Some(l) => l.fetch(wants),
            None => wants.iter().map(|_| Err(Bad("not on this computer"))).collect(),
        };
        let rest: Vec<usize> = (0..wants.len()).filter(|i| out[*i].is_err()).collect();
        self.supply().found |= rest.len() < wants.len();
        if rest.is_empty() {
            return out;
        }
        // maps only add what the recording left out: not worth asking for on their own
        let map = |w: &Want| w.archive == MAPS || w.archive == INDEX && w.group == u32::from(MAPS);
        self.supply().missing |= rest.iter().any(|i| !map(&wants[*i]));
        if self.supply().allowed == Some(true) {
            let wants: Vec<Want> = rest.iter().map(|i| wants[*i]).collect();
            for (i, got) in rest.into_iter().zip(self.online.fetch(&wants)) {
                let mut s = self.supply();
                (s.failed, s.found) = (s.failed || got.is_err(), s.found || got.is_ok());
                drop(s);
                out[i] = got;
            }
        }
        out
    }
}

pub struct Online {
    folder: PathBuf,
    revision: i32,
    download: Download,
    /// the archive's number for the game's data as it was for the recording, with each table's check
    game: Option<(u64, Vec<Check>)>,
    /// downloads in a row that got nothing, and when the last was
    failed: (u32, Option<Instant>),
    offline: bool,
}

impl Online {
    fn new(folder: PathBuf, revision: i32, download: Download) -> Self {
        Self { folder, revision, download, game: None, failed: (0, None), offline: false }
    }

    /// Gets files that are on disk already, or downloads them. `good` says whether one is right.
    fn get(&mut self, all: &[(String, String)], good: impl Fn(usize, Vec<u8>) -> Res<Vec<u8>>) -> Vec<Res<Vec<u8>>> {
        let path = |name: &str| self.folder.join(name);
        let read = |i: usize, p: &Path| {
            let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_GROUP as u64);
            let data = if small { std::fs::read(p).ok() } else { None };
            data.ok_or(Bad("couldn't be downloaded")).and_then(|d| good(i, d))
        };
        let mut out: Vec<Res<Vec<u8>>> = all.iter().enumerate().map(|(i, (_, name))| read(i, &path(name))).collect();
        let rest: Vec<usize> = (0..all.len()).filter(|i| out[*i].is_err()).collect();
        let resting = self.failed.0 > 1 && self.failed.1.is_some_and(|t| t.elapsed() < REST);
        if rest.is_empty() || resting || self.offline || std::fs::create_dir_all(&self.folder).is_err() {
            return out;
        }
        if self.game.is_none() {
            tidy(&self.folder, KEEP);
        }
        let part = |i: usize| path(&format!("{}.{}.part", all[i].1, std::process::id()));
        (self.download)(&rest.iter().map(|i| (format!("https://{SITE}{}", all[*i].0), part(*i))).collect::<Vec<_>>());
        let mut any = false;
        for i in rest {
            let from = part(i);
            out[i] = read(i, &from);
            if out[i].is_ok() {
                any = true;
                let _ = std::fs::rename(&from, path(&all[i].1));
            } else {
                let _ = std::fs::remove_file(&from);
            }
        }
        self.failed = if any { (0, None) } else { (self.failed.0 + 1, Some(Instant::now())) };
        out
    }

    fn one(&mut self, url: String, name: String, good: impl Fn(Vec<u8>) -> Res<Vec<u8>>) -> Res<Vec<u8>> {
        self.get(&[(url, name)], |_, d| good(d)).pop().unwrap_or(Err(Bad("couldn't be downloaded")))
    }

    /// Finds the game's data as it was for the recording, once.
    fn find(&mut self) -> Res<()> {
        if self.game.is_some() {
            return Ok(());
        }
        // the choice is kept, as the list is long
        let kept = format!("build-{}.txt", self.revision);
        let number = |d: &[u8]| std::str::from_utf8(d).ok().and_then(|t| t.trim().parse::<u64>().ok());
        let known = std::fs::read(self.folder.join(&kept)).ok().and_then(|d| number(&d));
        let id = if let Some(id) = known {
            id
        } else {
            let list = self.one("/caches.json".into(), "caches.json".into(), Ok)?;
            let _ = std::fs::remove_file(self.folder.join("caches.json"));
            let list = serde_json::from_slice(&list).map_err(|_| Bad("the list of game data"))?;
            let id = choose(&list, self.revision).ok_or(Bad("no game data for the recording"))?;
            let _ = std::fs::write(self.folder.join(&kept), id.to_string());
            id
        };
        let url = format!("/caches/runescape/{id}/archives/255/groups/255.dat");
        let raw = self.one(url, format!("{id}-tables.dat"), |raw| checked(raw, None))?;
        let tables = unpack(&raw)?;
        let mut b = Bytes::new(&tables);
        let entry = |_| Ok(Check { crc: b.i32()? as u32, version: b.i32()? as u32 });
        let tables = (0..tables.len() / 8).map(entry).collect::<Res<_>>()?;
        self.game = Some((id, tables));
        Ok(())
    }
}

impl Groups for Online {
    fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
        let mut checks = vec![];
        let mut all = vec![];
        for w in wants {
            let check = match w.check {
                Some(c) => Some(c),
                None => self.find().ok().and_then(|()| self.game.as_ref()?.1.get(w.group as usize).copied()),
            };
            let (a, g) = (w.archive, w.group);
            let url = match (check, &self.game) {
                (Some(_), Some((id, _))) if a == INDEX => format!("/caches/runescape/{id}/archives/255/groups/{g}.dat"),
                (Some(c), _) => {
                    // as the archive writes them: signed
                    let (version, crc) = (c.version as i32, c.crc as i32);
                    format!("/caches/runescape/archives/{a}/groups/{g}/versions/{version}/checksums/{crc}.dat")
                }
                (None, _) => return wants.iter().map(|_| Err(Bad("couldn't be downloaded"))).collect(),
            };
            let c = check.unwrap_or(Check { version: 0, crc: 0 });
            checks.push(check);
            all.push((url, format!("{a}-{g}-{:x}-{:08x}.dat", c.version, c.crc)));
        }
        self.get(&all, |i, raw| checked(raw, checks[i]))
    }
}

/// The archive's number for the live game's data for a build: its last, as it changes within one, or else
/// that of the nearest build.
fn choose(list: &Json, revision: i32) -> Option<u64> {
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
    let far = |c: &Json| {
        let major = |b: &Json| b.get("major").and_then(Json::as_i64);
        array(c, "builds").iter().filter_map(major).map(|b| b.abs_diff(i64::from(revision))).min()
    };
    let all = list.as_array()?.iter().filter(whole).filter_map(|c| Some((far(c)?, text(c, "timestamp", ""), c.get("id")?.as_u64()?)));
    all.min_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(a.1)).then(b.2.cmp(&a.2))).map(|c| c.2)
}

/// Removes the oldest files until what's left is no more than `most`, and any half-downloaded a day ago.
fn tidy(folder: &Path, most: u64) {
    let Ok(dir) = std::fs::read_dir(folder) else { return };
    let mut all: Vec<_> = dir
        .filter_map(|e| {
            let (e, m) = e.ok().and_then(|e| Some((e.path(), e.metadata().ok()?)))?;
            let ours = e.extension().is_some_and(|x| x == "dat" || x == "part") && m.is_file();
            ours.then(|| (m.modified().ok(), m.len(), e))
        })
        .collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0;
    for (at, size, path) in all {
        total += size;
        let old = at.and_then(|t| t.elapsed().ok()).is_some_and(|t| t > Duration::from_hours(24));
        if total > most || old && path.extension().is_some_and(|x| x == "part") {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Downloads with Windows' curl, a few at once, trying again after a while if the site is busy.
fn curl(all: &[(String, PathBuf)]) {
    let mut c = update::curl();
    c.args(["--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "10", "--max-time", "60"]);
    c.args(["--max-filesize", &MAX_GROUP.to_string(), "--parallel", "--parallel-max", "8", "--compressed", "--config", "-"]);
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = c.spawn() else { return };
    process::track(&child);
    if let Some(mut input) = child.stdin.take() {
        for (url, to) in all {
            let _ = writeln!(input, "url = \"{url}\"\noutput = \"{}\"", to.to_string_lossy().replace('\\', "/"));
        }
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::{archive, plain};
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    /// What a recording takes for someone without RuneLite, from the real site into an empty folder.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn a_recording_without_runelite() {
        use super::super::{assets::Assets, cache::Cache, read, scene::Stage};
        let env = std::env::var("RADCLIP_E4D").unwrap();
        for path in env.split(';') {
            let rec = read::recording(std::fs::File::open(path).unwrap(), || true).unwrap();
            let folder = std::env::temp_dir().join(format!("radplayer-online-real-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            let count = Arc::new(Mutex::new((0, 0, 0)));
            let tally = count.clone();
            let download = move |all: &[(String, PathBuf)]| {
                curl(all);
                all.iter().filter(|a| !a.1.exists()).for_each(|a| println!("failed: {}", a.0));
                let mut n = tally.lock().unwrap();
                n.0 += all.len();
                n.1 += 1;
                n.2 += all.iter().filter_map(|a| std::fs::metadata(&a.1).ok()).map(|m| m.len()).sum::<u64>();
            };
            let supply = Shared::default();
            supply.lock().unwrap().allowed = Some(true);
            let online = Online::new(folder.clone(), rec.revision, Box::new(download));
            let t = Instant::now();
            let assets = Assets::new(Cache::new(Files { local: None, online, supply: supply.clone() }));
            let mut stage = Stage::new(Arc::new(rec), assets);
            let show = |what| {
                let n = *count.lock().unwrap();
                println!("{what}: {:?}, {} requests in {} batches, {} bytes, {:?}", t.elapsed(), n.0, n.1, n.2, supply.lock().unwrap());
            };
            while stage.look_ahead(0.).1 {
                std::thread::sleep(Duration::from_millis(5));
            }
            show("first picture");
            loop {
                let (mut at, mut later) = (Some(0.), false);
                while let Some(t) = at {
                    let l;
                    (at, l) = stage.look_ahead(t);
                    later |= l;
                }
                if !later {
                    break;
                }
            }
            show("all of it");
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    fn listed(id: u64, build: i64, at: &str, whole: bool) -> Json {
        json!({"id": id, "scope": "runescape", "game": "oldschool", "environment": "live", "language": "en",
            "builds": [{"major": build, "minor": null}], "timestamp": at,
            "valid_indexes": 25, "indexes": 25, "valid_groups": if whole { 9 } else { 8 }, "groups": 9})
    }

    #[test]
    fn the_last_data_of_the_nearest_build_is_chosen() {
        let mut other = listed(9, 243, "2027", true);
        other["game"] = json!("runescape");
        let list = json!([
            listed(1, 243, "2026-11", true),
            listed(2, 243, "2026-12", true),
            listed(3, 243, "2026-13", false),
            listed(4, 240, "2026-10", true),
            other,
            {"id": "odd"}
        ]);
        assert_eq!([243, 250, 241, 1].map(|r| choose(&list, r)), [Some(2), Some(2), Some(4), Some(4)]);
        assert_eq!(choose(&json!([]), 243), None);
        assert_eq!(choose(&json!({}), 243), None);
    }

    /// A folder for a test, and a site that answers from memory and lists what it's asked for.
    fn site(name: &str, pages: HashMap<String, Vec<u8>>) -> (PathBuf, Arc<Mutex<Vec<String>>>, impl Fn() -> Online) {
        let folder = std::env::temp_dir().join(format!("radplayer-online-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let asked = Arc::new(Mutex::new(vec![]));
        let (dir, log, pages) = (folder.clone(), asked.clone(), Arc::new(pages));
        let make = move || {
            let (log, pages) = (log.clone(), pages.clone());
            let download = move |all: &[(String, PathBuf)]| {
                for (url, to) in all {
                    log.lock().unwrap().push(url.clone());
                    if let Some(p) = pages.get(url.trim_start_matches("https://archive.openrs2.org")) {
                        std::fs::write(to, p).unwrap();
                    }
                }
            };
            Online::new(dir.clone(), 243, Box::new(download))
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
            ("/caches.json".into(), json!([listed(77, 243, "2026", true)]).to_string().into_bytes()),
            ("/caches/runescape/77/archives/255/groups/255.dat".into(), plain(&tables)),
            ("/caches/runescape/77/archives/255/groups/7.dat".into(), table),
            (format!("/caches/runescape/archives/7/groups/5/versions/3/checksums/{}.dat", check.crc as i32), groups[0].1.clone()),
        ]);
        (pages, check)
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
        assert_eq!(asked.lock().unwrap().len(), 4);
        let mut again = make();
        assert!(again.fetch(&[TABLE])[0].is_ok() && again.fetch(&[model])[0].is_ok());
        assert_eq!(asked.lock().unwrap().len(), 4, "the second time it's all on disk");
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
        let supply = Arc::new(Mutex::new(Supply { allowed: Some(true), offline: true, ..Supply::default() }));
        let files = || Files { local: None, online: Online { offline: true, ..make() }, supply: supply.clone() };
        assert!(files().fetch(&[TABLE])[0].is_err() && !supply.lock().unwrap().found);
        assert!(asked.lock().unwrap().is_empty() && !folder.exists());
        assert!(make().fetch(&[TABLE])[0].is_ok());
        let before = asked.lock().unwrap().len();
        assert!(files().fetch(&[TABLE])[0].is_ok() && supply.lock().unwrap().found);
        assert_eq!(asked.lock().unwrap().len(), before);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_downloaded_without_a_yes() {
        let (pages, _) = pages();
        let (folder, asked, make) = site("asks", pages);
        let supply = Shared::default();
        let mut f = Files { local: None, online: make(), supply: supply.clone() };
        assert!(f.fetch(&[Want { archive: MAPS, group: 1, check: None }])[0].is_err());
        assert!(!supply.lock().unwrap().missing, "a map alone isn't asked about");
        for allowed in [None, Some(false)] {
            supply.lock().unwrap().allowed = allowed;
            assert!(f.fetch(&[TABLE])[0].is_err());
            assert_eq!(*supply.lock().unwrap(), Supply { allowed, missing: true, ..Supply::default() });
        }
        assert!(asked.lock().unwrap().is_empty() && !folder.exists());
        supply.lock().unwrap().allowed = Some(true);
        assert!(f.fetch(&[TABLE])[0].is_ok());
        let none = Want { archive: 7, group: 6, check: Some(Check { version: 1, crc: 1 }) };
        assert!(f.fetch(&[none])[0].is_err() && supply.lock().unwrap().failed);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_oldest_files_go_first() {
        let folder = std::env::temp_dir().join(format!("radplayer-online-tidy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (i, name) in ["old.dat", "new.dat", "build-243.txt"].iter().enumerate() {
            let f = std::fs::File::create(folder.join(name)).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(i as u64 * 1000)).unwrap();
        }
        tidy(&folder, 150);
        let left = ["old.dat", "new.dat", "build-243.txt"].map(|n| folder.join(n).exists());
        assert_eq!(left, [false, true, true]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
