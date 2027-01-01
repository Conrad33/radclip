//! What the buttons, menus and keys do, and the pictures made in the background for the list and
//! the seek bar.

use crate::app::*;
use crate::clip::Format;
use crate::logic::keys::Action;
use crate::logic::{audio as la, clip as lc, format as lf, player as lp, playlist as pl, range as lr, subs as ls};
use crate::picture::load_image;
use crate::{e4d, recover, report, shell, thumbs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

impl App {
    /// Drags one end of the clip to `t` seconds.
    pub fn drag_edge(&mut self, w: Edge, t: f64) {
        (self.clip.s, self.clip.e) = lr::drag_edge((self.clip.s, self.clip.e), w, t, self.dur(), self.fd());
        self.back_to_form();
        self.scrub_to(if w == Edge::Start { self.clip.s } else { self.clip.e });
    }

    // ---------- settings ----------

    /// Picks an audio track in the settings menu.
    pub fn pick_track(&mut self, i: usize) {
        self.a_sel = Some(la::pick_track(&self.play_tracks(), i));
        self.a_n = self.n_tracks();
        self.clip.tracks = None;
        self.audio_apply();
    }

    pub fn set_reports(&mut self, on: bool) {
        let r = report::set_consent(on, recover::state().restarted());
        self.consent = report::consent();
        self.fail(r);
    }

    // ---------- the clip panel ----------

    pub fn mb_changed(&mut self) {
        let n = lc::parse_mb(&self.mb);
        self.keep("clipMb", n);
        self.clip.err.clear();
        self.drop_unfit_size();
    }

    pub fn set_format(&mut self, now: Format) {
        let was = self.fmt();
        self.keep("clipFormat", now);
        if (was == Format::Gif) != (now == Format::Gif) {
            // GIF and video sizes and frame rates differ, so they go back to their defaults
            (self.clip.res, self.clip.fps) = (None, None);
        }
        self.clip.err.clear();
        self.audio_apply();
    }

    /// Opens Custom, starting from what Auto picked, or closes it back to Auto. A GIF's Custom picks only
    /// the frame rate: its height is the largest that fits.
    pub fn set_custom(&mut self, on: bool) {
        if on && self.fmt() == Format::Gif {
            self.clip.fps = Some(self.plan().f);
        } else if on {
            let p = self.plan();
            let i = self.plan_in();
            let hs = lc::res_options(i.src.h, i.fmt);
            let h = hs.iter().copied().find(|h| *h <= p.h).unwrap_or(hs[hs.len() - 1]);
            (self.clip.res, self.clip.fps) = (Some(h), Some(p.f));
            self.drop_unfit_size();
        } else {
            (self.clip.res, self.clip.fps) = (None, None);
        }
        self.back_to_form();
    }

    /// Picks a frame rate under Custom.
    pub fn set_clip_fps(&mut self, f: f64) {
        self.clip.fps = Some(f);
        self.drop_unfit_size();
        self.back_to_form();
    }

    /// Picks a resolution under Custom.
    pub fn set_clip_res(&mut self, h: u32) {
        self.clip.res = Some(h);
        self.back_to_form();
    }

    /// A GIF size picked under Custom that no longer fits the max size goes down to the largest that does.
    pub(crate) fn drop_unfit_size(&mut self) {
        let i = self.plan_in();
        let (Some(h), Some(f)) = (self.clip.res, self.clip.fps) else { return };
        if i.fmt == Format::Gif && !lc::gif_fits(&i, h, f) {
            let hs = lc::res_options(i.src.h, i.fmt);
            self.clip.res = Some(hs.iter().copied().find(|h| lc::gif_fits(&i, *h, f)).unwrap_or(hs[hs.len() - 1]));
        }
    }

    pub fn toggle_clip_track(&mut self, i: usize) {
        let now = self.clip_tracks();
        self.clip.tracks = Some(la::toggle_track(&now, i, !now.contains(&i)));
        self.audio_apply();
    }

    pub fn copy_clip(&mut self) {
        if let Some(c) = &self.clip.last {
            self.reqs.push(Req::CopyFile(c.path.clone()));
        }
    }

    /// Starts dragging the finished clip out of the window, to drop a copy in a folder or another app.
    pub fn drag_clip(&mut self) {
        if let Some(c) = &self.clip.last {
            self.reqs.push(Req::DragClip(c.path.clone()));
        }
    }

    /// Save as… for the finished clip, next to the video it came from (which may no longer be in the
    /// list).
    pub fn save_clip(&mut self) {
        let Some(c) = &self.clip.last else { return };
        let gif = c.path.to_lowercase().ends_with(".gif");
        let to = lc::save_path(&self.clip.file, lf::base_of(&self.clip.file), if gif { "_clip.gif" } else { "_clip.mp4" });
        self.reqs.push(Req::SaveClip { from: c.path.clone(), to, gif });
    }

    pub fn show_clip(&mut self) {
        let r = self.clip.saved.as_deref().map_or(Ok(()), shell::show_in_folder);
        self.fail(r);
    }

    pub fn new_clip(&mut self) {
        if self.cur().is_some_and(|f| f.path == self.clip.file) {
            self.back_to_form();
        } else {
            self.show(Open::None);
            self.show(Open::Clip);
        }
    }

    pub fn save_frame(&mut self) {
        if let Some(f) = self.cur() {
            let to = lc::save_path(&f.path, &f.name, &format!("_{}.png", lf::stamp(self.t)));
            self.reqs.push(Req::SaveFrame { to });
        }
    }

    // ---------- Up next ----------

    pub fn show_search(&mut self, on: bool) {
        self.list.search_on = on;
        self.list.focus_search = on;
        if !on && !self.list.search.is_empty() {
            self.list.search.clear();
            self.relist();
        }
    }

    pub fn set_sort(&mut self, s: pl::Sort) {
        self.list.sort = s;
        self.keep("sort", s.key());
        self.sort_files();
    }

    // ---------- About ----------

    pub fn show_diag(&mut self, on: bool) {
        self.about.diag = on;
        if on {
            self.load_encoders();
            self.spawn(|| Msg::Cache(thumbs::cache_info()));
        }
    }

    pub fn copy_diag(&mut self) {
        self.reqs.push(Req::CopyText(self.diag_text(), false));
    }

    pub fn open_cache_folder(&mut self) {
        let d = thumbs::list_dir();
        let r = std::fs::create_dir_all(&d).map_err(|e| e.to_string()).and_then(|()| shell::open(d.as_os_str()));
        self.fail(r);
    }

    /// A button on the snackbar.
    pub fn snack_do(&mut self, i: usize) {
        let Some((_, d)) = self.win.snack.take().and_then(|s| s.buttons.get(i).copied()) else { return };
        match d {
            SnackDo::Send => self.set_reports(true),
            SnackDo::DontSend => self.set_reports(false),
            SnackDo::Logs => self.fail(recover::open_folder()),
        }
    }

    // ---------- the keyboard ----------

    pub fn act(&mut self, a: Action, repeat: bool) {
        self.dirty = true;
        match a {
            Action::Toggle if repeat => {}
            Action::Toggle => self.toggle(),
            Action::SeekBy(s) if self.ready() => {
                self.seek_to(self.shown_t() + s);
                self.say(lp::seek_text(s));
            }
            Action::Volume(d) => {
                self.set_volume(self.prefs.volume + d, self.prefs.muted && d < 0.0);
                self.say(format!("{:.0}%", self.prefs.volume * 100.0));
            }
            Action::Step(d) => {
                if !repeat {
                    self.hold_start(d, false);
                }
            }
            Action::Tick(d) => {
                if !repeat {
                    self.hold_start(d, true);
                }
            }
            Action::Rate(d) => self.set_rate(lp::step_rate(self.prefs.rate, d)),
            Action::Go(d) => self.go(d),
            Action::Fullscreen if !repeat => self.fullscreen(!self.win.full),
            Action::OnTop if !repeat => self.set_on_top(!self.prefs.on_top),
            Action::Mute if !repeat => self.mute(),
            Action::SeekFrac(f) => self.seek_to(self.dur() * f),
            Action::Info if !repeat => self.flip(Open::Info),
            Action::Clip if !repeat => self.flip(Open::Clip),
            Action::Subs if !repeat => {
                let names = ls::labels(&self.sub_tracks());
                if names.is_empty() {
                    return self.say("No subtitles");
                }
                self.flip_subs();
                self.say(self.sub_on().map_or_else(|| "Subtitles off".into(), |i| format!("Subtitles: {}", names[i])));
            }
            Action::SubSize(d) if self.sub_on().is_some() => {
                let mut l = self.prefs.sub_look;
                let sizes = ls::STYLES[ls::SIZE].choices;
                l[ls::SIZE] = l[ls::SIZE].saturating_add_signed(d as isize).min(sizes.len() - 1);
                self.set_sub_look(l);
                self.say(format!("Subtitles {}", sizes[l[ls::SIZE]].0));
            }
            Action::ClipSet(w) => self.clip_set(w),
            Action::Escape => self.escape(),
            _ => {}
        }
        self.idle_kick();
    }

    /// Escape closes the topmost open thing.
    fn escape(&mut self) {
        if self.about.open {
            self.show_about(false);
        } else if self.open != Open::None {
            self.show(Open::None);
        } else if self.win.full {
            self.fullscreen(false);
        }
    }

    // ---------- pictures made in the background ----------

    pub fn load_sheet(&mut self) {
        let supply = self.engine.supply();
        if self.recording() && (supply.loading || supply.ahead) {
            // once what it needs is here
            self.sheet_at = Some(Instant::now() + Duration::from_secs(1));
            return;
        }
        // an audio file's still is the same all the way through
        let (Some(f), Some(m)) = (self.cur(), self.media.as_ref().filter(|m| m.video)) else { return };
        let (p, d, (w, h)) = (f.path.clone(), m.duration, m.size);
        let open = self.sheet_for.clone();
        self.spawn(move || {
            let sheet = thumbs::timeline(&p, d, w, h, &|| open.load(Ordering::Relaxed))
                .ok()
                .and_then(|t| load_image(&t.sheet).ok().map(|i| (t, i)));
            Msg::Sheet(p, sheet)
        });
    }

    /// Starts thumbnails: rows on screen first, else the video nearest the open one, one at a time.
    pub fn run_thumbs(&mut self) {
        // an export gets the CPU to itself, and so does opening a video
        if self.clip.busy || self.list.files.is_empty() || !self.ready() {
            return;
        }
        let side = self.open == Open::Side;
        let most = if side { std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 6)) } else { 1 };
        while self.list.thumb_jobs < most {
            let t = &self.list.thumbs;
            let no_picture =
                |p: &&String| t.get(*p).is_none_or(|x| !x.loading && !x.bad && x.img.is_none() && (!x.known || x.path.is_some()));
            // one from before the game's files came is made again with them
            let game = self.may_get();
            let lacking = |p: &&String| game && t.get(*p).is_some_and(|x| x.lacks && !x.loading && x.tries < 3);
            // a recording is read whole for its picture, so one at a time
            let busy = t.iter().any(|(p, x)| x.loading && e4d::is_recording(p));
            let picked = self
                .list
                .visible
                .iter()
                .filter(|p| !(busy && e4d::is_recording(p)))
                .find(|p| no_picture(p) || lacking(p))
                .cloned()
                .map(|p| (p, true))
                .or_else(|| {
                    let near = pl::nearest_first(self.list.idx.unwrap_or(0), self.list.files.len().min(4000));
                    near.filter_map(|i| self.list.files.get(i))
                        .filter(|f| !(busy && e4d::is_recording(&f.path)))
                        .find(|f| t.get(&f.path).is_none_or(|x| !x.known && !x.loading))
                        .map(|f| (f.path.clone(), false))
                });
            let Some((p, picture)) = picked else { return };
            let x = self.list.thumbs.entry(p.clone()).or_default();
            let download = picture && game && e4d::is_recording(&p);
            (x.loading, x.wanted, x.bad) = (true, picture, false);
            x.tries += u8::from(download);
            self.list.thumb_jobs += 1;
            self.spawn(move || {
                let t = thumbs::list_thumb(&p, download).unwrap_or(thumbs::ListThumb { thumb: None, dur: None, lacks: false });
                let px = t.thumb.as_deref().filter(|_| picture).and_then(|j| load_image(j).ok());
                Msg::Thumb(p, t, px)
            });
        }
    }

    /// Whether the game's files for other recordings can be downloaded now: only while one is open that
    /// has all it needs itself.
    fn may_get(&self) -> bool {
        let s = self.engine.supply();
        let idle = self.ready() && self.starting.is_none() && !self.clip.busy && !s.loading && !s.ahead && !s.failed;
        self.recording() && idle && self.list.rest.is_none_or(|t| t <= Instant::now())
    }

    /// The recording to get the game's files for: the next one, the one before, then others on screen.
    pub fn get_next(&self) -> Option<String> {
        let near = |by: isize| self.list.files.get(self.list.idx?.checked_add_signed(by)?).map(|f| &f.path);
        let open = self.cur().map(|f| &f.path);
        let mut all = [near(1), near(-1)].into_iter().flatten().chain(&self.list.visible);
        all.find(|p| Some(*p) != open && e4d::is_recording(p) && !self.list.got.contains(*p)).cloned()
    }

    /// Downloads what other recordings near the open one need, one at a time, so they start at once.
    pub fn run_ahead(&mut self) {
        let may = self.may_get();
        if self.list.rest.is_some_and(|t| t <= Instant::now()) {
            self.list.rest = None;
        }
        if let Some((_, go)) = &self.list.getting {
            if !may {
                go.store(false, Ordering::Relaxed);
            }
            return;
        }
        // pictures first
        if !may || self.list.thumbs.iter().any(|(p, x)| x.loading && e4d::is_recording(p)) {
            return;
        }
        let Some(p) = self.get_next() else { return };
        let go = Arc::new(AtomicBool::new(true));
        self.list.getting = Some((p.clone(), go.clone()));
        self.spawn(move || {
            let r = e4d::fetch(&p, &|| go.load(Ordering::Relaxed));
            Msg::Fetched(p, r)
        });
    }

    /// Lets go of list pictures that haven't been on screen for a while.
    pub fn prune_pictures(&mut self) {
        let tick = self.list.thumb_tick;
        if self.list.thumbs.values().filter(|t| t.img.is_some()).count() > 250 {
            for t in self.list.thumbs.values_mut() {
                if tick.saturating_sub(t.used) > 2 {
                    t.img = None;
                }
            }
        }
    }
}

/// How long a "Copied" label stays.
pub fn copied_until() -> Instant {
    Instant::now() + Duration::from_secs(2)
}
