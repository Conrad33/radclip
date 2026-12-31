//! Opens a recording. Reading all of it takes a while, so what its first picture needs is found from its first
//! moments, and fetched and made while the rest is read. Only all of it is ever shown.

use super::assets::Assets;
use super::bytes::Res;
use super::cache::{Cache, Got};
use super::camera::Camera;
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
        let (stage, needs) = first.expect("it starts once the first row is read");
        let mut stage = stage.go_on(rec.clone());
        // one that's shorter than that was all read before it was looked at
        let needs = needs.unwrap_or_else(|| Needs::first(rec));
        // the first picture makes the rest of the scene itself, so that's not done twice
        let end = Instant::now() + REST;
        find(&mut stage, needs, false, || Instant::now() < end);
        Ok(stage)
    })
}

/// Makes what's in the first picture, until all of the recording is read. Gives back what it was still looking for
/// too, if it knew what the recording begins with by then.
fn start(path: &Path, assets: Assets, read: &AtomicBool) -> (Stage, Option<Needs>) {
    let go_on = || !read.load(Relaxed);
    let rec = File::open(path).ok().and_then(|f| read::opening(f, START, go_on).ok()).map(Arc::new);
    let needs = rec.clone().map(Needs::first);
    let mut stage = Stage::new(rec.unwrap_or_default(), assets);
    let needs = needs.map(|needs| find(&mut stage, needs, true, go_on));
    (stage, needs)
}

/// Finds what's in the first picture, and makes its scene too if it `lacks` that, while `go_on` says to. Much of it is only known from other files: one
/// thing leads to the next, and drawing a picture each time would take much longer.
fn find(stage: &mut Stage, mut needs: Needs, mut lacks: bool, go_on: impl Fn() -> bool) -> Needs {
    let (mut going, mut made) = (Going::More, None);
    while go_on() && (lacks || going != Going::Done) {
        let arrived = stage.assets.cache.arrived();
        (stage.assets.cache.wait, stage.assets.cache.ahead) = (Instant::now(), false);
        if going != Going::Done {
            going = needs.get(&mut stage.assets, Instant::now() + LONG);
        }
        // there's no more to make of it until more is here
        if lacks && made.replace(arrived) != Some(arrived) {
            let mut picture = stage.at(0.);
            if !picture.partial {
                // the interface is laid out last
                stage.eye(&mut picture, 0., &Camera::default(), true);
            }
            lacks = picture.partial;
            for t in picture.textures() {
                lacks |= matches!(stage.assets.texture(t as i32 - 1), Got::Later);
            }
        }
        let waits = going == Going::Waits || lacks && going == Going::Done;
        while waits && go_on() && !stage.assets.cache.more(arrived, Instant::now() + LOOK) {}
    }
    needs
}
