//! Opens a recording. Reading all of it takes a while, so what its first picture needs is found from its first
//! moments, and fetched and made while the rest is read. Only all of it is ever shown.

use super::assets::Assets;
use super::bytes::Res;
use super::cache::{Cache, Got};
use super::needs::{Going, Needs};
use super::online::{Files, Shared, Supply};
use super::read;
use super::scene::Stage;
use std::fs::File;
use std::panic::resume_unwind;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How much of the start is read to find what the first picture needs, in seconds. Everything that's there when a
/// recording begins is written in its first moments.
const START: f64 = 1.;
/// How long to wait for more to arrive before looking whether to stop.
const LOOK: Duration = Duration::from_millis(2);
/// How long to look for what else is needed at a time, and in all once the recording is read.
const LONG: Duration = Duration::from_millis(5);
const REST: Duration = Duration::from_millis(30);

/// Reads a recording, which is open as `file`. `go_on` is asked now and then, and stops it by saying no.
pub fn open(path: &Path, file: File, supply: &Shared, go_on: impl FnMut() -> bool) -> Res<Stage> {
    let read = AtomicBool::new(false);
    std::thread::scope(|s| {
        let mut first = None;
        let rec = read::recording_of(file, go_on, |revision, made| {
            {
                let mut s = supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *s = Supply { offline: s.offline, quiet: s.quiet, ..Supply::default() };
            }
            // the game's largest files take as long to unpack as the recording does to read
            let cache = Cache::new(Files::new(revision, made, supply.clone()));
            cache.begin();
            first = Some(s.spawn(|| start(path, Assets::new(cache), &read)));
        });
        read.store(true, Relaxed);
        let first = first.map(|f| f.join().unwrap_or_else(|e| resume_unwind(e)));
        let rec = Arc::new(rec?);
        let (stage, done) = first.expect("it starts once the first row is read");
        let mut stage = stage.go_on(rec.clone());
        if !done {
            let end = Instant::now() + REST;
            find(&mut stage, Some(Needs::first(rec)), || Instant::now() < end);
        }
        Ok(stage)
    })
}

/// Makes the first scene, until all of the recording is read. True if all of it was made by then.
fn start(path: &Path, assets: Assets, read: &AtomicBool) -> (Stage, bool) {
    let go_on = || !read.load(Relaxed);
    let rec = File::open(path).ok().and_then(|f| read::opening(f, START, go_on).ok());
    let known = rec.is_some();
    let mut stage = Stage::new(Arc::new(rec.unwrap_or_default()), assets);
    let done = known && find(&mut stage, None, go_on);
    (stage, done)
}

/// Makes the first scene, while `go_on` says to, and gets what else is needed for the first picture. Much of that is
/// only known from other files: one thing leads to the next, and drawing a picture each time would take much longer.
/// True once it's all there.
fn find(stage: &mut Stage, mut needs: Option<Needs>, go_on: impl Fn() -> bool) -> bool {
    let (mut lacks, mut made) = (true, None);
    while go_on() {
        let arrived = stage.assets.cache.arrived();
        (stage.assets.cache.wait, stage.assets.cache.ahead) = (Instant::now(), false);
        let going = needs.as_mut().map_or(Going::Done, |n| n.get(&mut stage.assets, Instant::now() + LONG));
        // there's no more to make of it until more is here
        if lacks && made.replace(arrived) != Some(arrived) {
            let picture = stage.at(0.);
            lacks = picture.partial;
            for t in picture.textures() {
                lacks |= matches!(stage.assets.texture(t as i32 - 1), Got::Later);
            }
        }
        if going == Going::Done {
            if !lacks {
                return true;
            }
            needs = None;
        }
        while going != Going::More && go_on() && !stage.assets.cache.more(arrived, Instant::now() + LOOK) {}
    }
    false
}
