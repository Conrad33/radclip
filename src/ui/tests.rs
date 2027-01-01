//! The interface run without a window: buttons are found by their names and clicked, and what the
//! app does is checked. Only the silent test videos play, with the volume at zero.

use super::{draw, style};
use crate::app::{App, Drag, Open, Page, Req};
use crate::clip::Format;
use crate::engine::Engine;
use crate::gpu::Gpu;
use crate::logic::clip as lc;
use crate::logic::keys::Action;
use crate::logic::range::Edge;
use crate::logic::subs as ls;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn media(name: &str) -> String {
    format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// The interface over a new app with nothing open.
fn stage() -> Harness<'static, App> {
    let engine = Engine::new(|| {});
    engine.set_gpu(Gpu::new().unwrap());
    let mut app = App::new(engine, Arc::new(|| {}));
    app.set_volume(0.0, true);
    let mut h =
        Harness::builder().with_size((1024.0, 576.0)).with_accessibility_check(false).with_context_setup(style::setup).build_ui_state(
            |ui, app: &mut App| {
                app.tick();
                draw(ui, app);
            },
            app,
        );
    h.run_steps(2);
    h
}

/// Runs frames until `done`, as the window would while the engine works.
fn until(h: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !done(h.state()) {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_steps(2);
}

/// A video, open and showing.
fn opened(name: &str) -> Harness<'static, App> {
    let mut h = stage();
    h.state_mut().open_path(&media(name));
    until(&mut h, "the video", |a| a.ready() && a.starting.is_none());
    h
}

#[test]
fn the_empty_window_asks_for_a_file_or_folder() {
    let mut h = stage();
    h.get_by_label("Open file").click();
    h.run_steps(2);
    h.get_by_label("Open folder").click();
    h.run_steps(2);
    let reqs = &h.state().reqs;
    assert!(matches!(reqs[..], [Req::PickFile, Req::PickFolder]), "{reqs:?}");
}

#[test]
fn an_audio_file_plays_with_no_clip_tool() {
    let mut h = opened("formats/mp3.mp3");
    assert!(h.state().audio_only() && h.state().playing);
    // clips are made from videos: there's no Clip button, and its key does nothing
    assert!(h.query_by_label("Clip").is_none());
    h.state_mut().act(Action::Clip, false);
    h.run_steps(2);
    assert_eq!(h.state().open, Open::None);
}

/// Dragging along the seek bar keeps the sound quiet: each seek on the way would start it for a
/// moment (an audio file's are done at once, so every frame). It goes on from where the drag ends.
#[test]
fn dragging_along_the_seek_bar_is_quiet_until_it_ends() {
    for name in ["formats/mp3.mp3", "charlie.mp4"] {
        let mut h = opened(name);
        assert!(h.state().playing, "{name}");
        h.state_mut().win.drag = Some(Drag::Seek);
        for t in [0.3, 0.9, 1.4] {
            h.state_mut().scrub_to(t);
            // what the window does each frame, without drawing: the bar ends a drag with no button down
            let s = Instant::now();
            while s.elapsed() < Duration::from_millis(300) {
                h.state_mut().tick();
                assert!(!h.state().engine.audio().now().1, "{name}: the sound went on at {t}");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!((h.state().shown_t() - t).abs() < 0.05, "{name}: the bar is at {}", h.state().shown_t());
        }
        h.state_mut().win.drag = None;
        until(&mut h, "the sound", |a| a.engine.audio().now().1);
        let t = h.state().engine.audio().now().0;
        assert!((1.3..1.7).contains(&t), "{name}: went on from {t}");
    }
}

#[test]
fn a_video_plays_and_the_button_pauses_it() {
    let mut h = opened("alpha.mp4");
    assert!(h.state().playing);
    h.get_by_label("Pause").click();
    h.run_steps(2);
    assert!(!h.state().playing);
    h.get_by_label("Play").click();
    h.run_steps(2);
    assert!(h.state().playing);
}

#[test]
fn the_clip_panel_opens_and_changes_format() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    assert_eq!(h.state().open, Open::Clip);
    // the panel changes height once it knows whether ffmpeg.exe is there
    until(&mut h, "the encoders", |a| a.enc.is_some());
    h.get_by_label("Export");
    h.get_by_role_and_label(Role::RadioButton, "GIF").click();
    h.run_steps(2);
    assert_eq!(h.state().fmt(), Format::Gif);
    // a second press of the button closes it
    h.get_by_label("Clip").click();
    h.run_steps(2);
    assert_eq!(h.state().open, Open::None);
}

#[test]
fn another_video_closes_the_clip_panel() {
    let mut h = opened("alpha.mp4");
    until(&mut h, "the folder", |a| a.list.files.len() > 1);
    h.get_by_label("Clip").click();
    h.run_steps(2);
    assert_eq!(h.state().open, Open::Clip);
    h.get_by_label("Next video").click();
    until(&mut h, "bravo", |a| a.cur().is_some_and(|f| f.name == "bravo.mp4") && a.ready());
    assert_eq!(h.state().open, Open::None);
}

#[test]
fn new_window_from_the_menu_and_up_next() {
    let mut h = opened("alpha.mp4");
    until(&mut h, "the folder", |a| a.list.files.len() > 1);
    let new_windows = |h: &Harness<'_, App>| {
        h.state().reqs.iter().filter_map(|r| if let Req::NewWindow(p) = r { Some(p.clone()) } else { None }).collect::<Vec<_>>()
    };
    // the video's menu: an empty window
    let mid = egui::pos2(512.0, 250.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: mid,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(egui::Event::PointerMoved(mid));
    h.event(button(true));
    h.event(button(false));
    h.run_steps(2);
    h.get_by_label("New window").click();
    h.run_steps(2);
    assert_eq!(new_windows(&h), [None]);
    // Up next: a middle click, or its menu, opens the video in a window of its own
    h.get_by_label("Up next").click();
    h.run_steps(2);
    let bravo = h.state().list.files.iter().find(|f| f.name == "bravo.mp4").map(|f| f.path.clone());
    h.get_by_label("bravo.mp4").click_button(egui::PointerButton::Middle);
    h.run_steps(2);
    assert_eq!(new_windows(&h), [None, bravo.clone()]);
    h.get_by_label("bravo.mp4").click_secondary();
    h.run_steps(2);
    h.get_by_label("Open in new window").click();
    h.run_steps(2);
    assert_eq!(new_windows(&h), [None, bravo.clone(), bravo]);
    // this window keeps its own video
    assert_eq!(h.state().cur().map(|f| f.name.as_str()), Some("alpha.mp4"));
}

#[test]
fn a_click_outside_the_right_click_menu_only_closes_it() {
    let mut h = opened("alpha.mp4");
    let click = |h: &mut Harness<'_, App>, x, y, button| {
        let pos = egui::pos2(x, y);
        h.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE });
        }
        h.run_steps(2);
    };
    for playing in [true, false] {
        assert_eq!(h.state().playing, playing);
        click(&mut h, 512.0, 250.0, egui::PointerButton::Secondary);
        h.get_by_label("New window");
        click(&mut h, 200.0, 150.0, egui::PointerButton::Primary);
        assert!(h.query_by_label("New window").is_none());
        assert_eq!(h.state().playing, playing);
        // with the menu closed, a click plays or pauses again (elsewhere, so it isn't a double click)
        click(&mut h, 300.0, 200.0, egui::PointerButton::Primary);
        assert_eq!(h.state().playing, !playing);
    }
}

#[test]
fn search_narrows_up_next_and_enter_plays_the_first() {
    let mut h = opened("alpha.mp4");
    until(&mut h, "the folder", |a| a.list.files.len() > 1);
    h.get_by_label("Up next").click();
    h.run_steps(2);
    h.get_by_label("bravo.mp4");
    h.get_by_label("Search").click();
    h.run_steps(2);
    let field = h.get_by_role(Role::TextInput);
    assert!(field.is_focused());
    field.type_text("brav");
    h.run_steps(2);
    assert!(h.query_by_label("alpha.mp4").is_none());
    h.key_press(egui::Key::Enter);
    until(&mut h, "bravo", |a| a.cur().is_some_and(|f| f.name == "bravo.mp4") && a.ready());
}

#[test]
fn on_top_shows_a_pin_that_turns_it_off() {
    let mut h = stage();
    assert!(h.query_by_label("Turn off always on top").is_none());
    h.state_mut().act(Action::OnTop, false); // what T does
    h.run_steps(2);
    assert!(h.state().prefs.on_top);
    h.get_by_label("Turn off always on top").click();
    h.run_steps(2);
    assert!(!h.state().prefs.on_top);
    let reqs: Vec<_> = h.state().reqs.iter().filter(|r| matches!(r, Req::OnTop(_))).collect();
    assert!(matches!(reqs[..], [Req::OnTop(true), Req::OnTop(false)]), "{reqs:?}");
}

/// The CC button turns subtitles on in the language picked last, and the menu picks a track and how
/// they look.
#[test]
fn subtitles_turn_on_from_the_button_and_change_in_the_menu() {
    let mut h = opened("subs/beside.mp4");
    until(&mut h, "the files beside it", |a| a.sub_tracks().len() == 2);
    h.state_mut().set_playing(false);
    h.state_mut().seek_to(1.0);
    until(&mut h, "the seek", |a| !a.engine.seeking() && (a.t - 1.0).abs() < 0.05);
    assert_eq!(h.state().subs.shown, Vec::<String>::new());
    h.get_by_label("Subtitles/closed captions").click();
    h.run_steps(2);
    assert_eq!(h.state().subs.shown, ["First line\nSecond line"]);
    h.get_by_label("Settings").click();
    h.run_steps(2);
    h.get_by_label("Subtitles/CC").click();
    h.run_steps(2);
    h.get_by_label("French").click();
    h.run_steps(2);
    assert_eq!((h.state().page, &h.state().subs.shown[..]), (Page::Main, &["Première ligne".to_string()][..]));
    for name in ["Subtitles/CC", "Options", "Font size", "150%"] {
        h.get_by_label(name).click();
        h.run_steps(2);
    }
    assert_eq!((h.state().page, ls::value(&h.state().prefs.sub_look, ls::SIZE)), (Page::SubLook, 150));
    for name in ["Character edge style", "Outline", "Window opacity", "50%", "Font family", "Proportional Serif"] {
        h.get_by_label(name).click();
        h.run_steps(2);
    }
    let look = h.state().prefs.sub_look;
    assert_eq!([ls::EDGE, ls::WINDOW_OPACITY, ls::FAMILY].map(|i| ls::value(&look, i)), [ls::OUTLINE, 50, ls::SERIF]);
    until(&mut h, "the font", |a| a.subs.fonts.iter().any(|f| f.0 == "times.ttf" && f.1.is_some()));
    h.run_steps(3);
    assert!(h.ctx.fonts(|f| f.definitions().families.contains_key(&egui::FontFamily::Name("times.ttf".into()))));
    h.get_by_label("Reset").click();
    h.run_steps(2);
    assert_eq!(h.state().prefs.sub_look, ls::start_look());
    for page in [Page::Subs, Page::Main] {
        h.get_by_label("Back").click();
        h.run_steps(2);
        assert_eq!(h.state().page, page);
    }
    // C, + and what they say
    h.state_mut().act(Action::SubSize(1), false);
    assert_eq!(h.state().win.osd.as_ref().map(|o| o.0.as_str()), Some("Subtitles 150%"));
    h.state_mut().act(Action::Subs, false);
    h.run_steps(2);
    assert_eq!(h.state().subs.shown, Vec::<String>::new());
    h.state_mut().act(Action::Subs, false);
    h.run_steps(2);
    assert_eq!(h.state().subs.shown, ["Première ligne"]);
    // nothing shows between two of them
    h.state_mut().seek_to(1.8);
    until(&mut h, "the gap", |a| a.subs.shown.is_empty());
}

#[test]
fn subtitles_inside_a_video_show() {
    let mut h = opened("subs/inside.mkv");
    h.state_mut().set_playing(false);
    h.state_mut().seek_to(2.5);
    h.state_mut().set_subs(Some(1));
    until(&mut h, "the subtitle", |a| a.subs.shown == ["Deuxième ligne"]);
}

#[test]
fn a_video_without_subtitles_has_no_button_for_them() {
    let mut h = opened("alpha.mp4");
    assert!(h.query_by_label("Subtitles/closed captions").is_none());
    h.state_mut().act(Action::Subs, false);
    assert_eq!(h.state().win.osd.as_ref().map(|o| o.0.as_str()), Some("No subtitles"));
    assert!(!h.state().prefs.subs);
}

#[test]
fn the_wheel_over_the_volume_control_changes_it() {
    let mut h = opened("alpha.mp4");
    // a clip with no sound, so a volume above zero is still silent
    h.state_mut().set_volume(0.5, false);
    h.run_steps(2);
    let at = h.get_by_label("Mute").rect().center();
    let wheel = |h: &mut Harness<'_, App>, lines: f32| {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(2);
    };
    // one notch up, then two down
    wheel(&mut h, 3.0);
    assert!((h.state().prefs.volume - 0.55).abs() < 1e-9, "{}", h.state().prefs.volume);
    // the slider shows it; no "55%" message
    assert!(h.state().win.osd.is_none());
    wheel(&mut h, -6.0);
    assert!((h.state().prefs.volume - 0.45).abs() < 1e-9, "{}", h.state().prefs.volume);
    // half a notch does nothing until the other half comes
    wheel(&mut h, 1.5);
    assert!((h.state().prefs.volume - 0.45).abs() < 1e-9);
    wheel(&mut h, 1.5);
    assert!((h.state().prefs.volume - 0.5).abs() < 1e-9, "{}", h.state().prefs.volume);
}

#[test]
fn tooltips_show_as_soon_as_the_pointer_is_over_a_button() {
    let mut h = opened("alpha.mp4");
    // the button names itself "Clip"; its tooltip is a second "Clip"
    assert_eq!(h.query_all_by_label("Clip").count(), 1);
    let at = h.get_by_label("Clip").rect().center();
    h.event(egui::Event::PointerMoved(at));
    // the frame that sees the pointer, then the one that draws the tooltip; no wait after that
    h.run_steps(2);
    assert_eq!(h.query_all_by_label("Clip").count(), 2, "the tooltip waited");
}

#[test]
fn the_finished_clip_drags_out_as_its_file() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    // as a finished export leaves it
    let path = media("bravo.mp4");
    {
        let c = &mut h.state_mut().clip;
        (c.done, c.last, c.meta) =
            (true, Some(crate::clip::ClipDone { path: path.clone(), size: 11272 }), Some((180, 30.0, Format::H264, 2.0, 0.0)));
    }
    h.run_steps(2);
    let at = h.get_by_label("Finished clip").rect().center();
    let button =
        |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(at));
    h.event(button(at, true));
    h.run_steps(2);
    h.event(egui::Event::PointerMoved(at + egui::vec2(30.0, 10.0)));
    h.run_steps(2);
    let drags: Vec<_> = h.state().reqs.iter().filter(|r| matches!(r, Req::DragClip(_))).collect();
    assert!(matches!(drags[..], [Req::DragClip(p)] if *p == path), "{drags:?}");
}

#[test]
fn the_clip_panel_picks_a_frame_rate_and_a_resolution() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    // as if ffmpeg.exe were there, which shows the rows that need it
    until(&mut h, "the encoders", |a| a.enc.is_some());
    h.state_mut().enc = Some(crate::encoders::Encoders { ffmpeg: true, ..Default::default() });
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "H.264").click();
    h.run_steps(2);
    // Auto, with the frame rate and resolution rows only under Custom
    assert!(h.query_by_role_and_label(Role::RadioButton, "30 fps").is_none());
    // its tooltip shows over the word Auto, not the rest of the box
    h.state_mut().mb = "10".into();
    h.state_mut().mb_changed();
    h.run_steps(2);
    let tip = "Automatically sets the quality for this clip";
    let r = h.get_by_label("Quality: Auto").rect();
    h.event(egui::Event::PointerMoved(egui::pos2(r.center().x, r.center().y)));
    h.run_steps(2);
    assert!(h.query_by_label_contains(tip).is_none());
    h.event(egui::Event::PointerMoved(egui::pos2(r.min.x + 20.0, r.center().y)));
    h.run_steps(2);
    h.get_by_label_contains(tip);
    h.event(egui::Event::PointerGone);
    h.state_mut().mb.clear();
    h.state_mut().mb_changed();
    h.run_steps(2);
    let auto = h.state().plan();
    h.get_by_label("Quality: Auto").click();
    h.run_steps(2);
    // Custom starts from what Auto picked
    assert_eq!((h.state().clip.res, h.state().clip.fps), (Some(auto.h), Some(auto.f)));
    h.get_by_role_and_label(Role::RadioButton, "30 fps").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "360p").click();
    h.run_steps(2);
    assert_eq!((h.state().clip.res, h.state().clip.fps), (Some(360), Some(30.0)));
    assert_eq!((h.state().plan().h, h.state().plan().f), (360, 30.0));
    // closing it goes back to Auto
    h.get_by_label("Quality: Custom").click();
    h.run_steps(2);
    assert_eq!((h.state().clip.res, h.state().clip.fps), (None, None));
    // a GIF starts on Auto, and its Custom picks only the frame rate: each shows the height it gets,
    // the largest that fits
    h.get_by_label("Quality: Auto").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "GIF").click();
    h.run_steps(2);
    assert_eq!((h.state().clip.fps, h.state().clip.res), (None, None));
    h.state_mut().mb = "0.5".into();
    h.state_mut().mb_changed();
    until(&mut h, "the test GIF", |a| !a.gif_measuring());
    h.get_by_label("Quality: Auto").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::RadioButton, "360p").is_none());
    let ten = lc::plan(&lc::PlanIn { fps: Some(10.0), ..h.state().plan_in() }).h;
    h.get_by_role_and_label(Role::RadioButton, &format!("10 fps {ten}p")).click();
    h.run_steps(2);
    assert_eq!((h.state().clip.fps, h.state().clip.res), (Some(10.0), None));
    assert_eq!((h.state().plan().h, h.state().plan().f), (ten, 10.0));
    assert!(h.state().plan().shrink);
}

/// The test GIF is made once a video, as soon as the clip panel is open, whatever the format, so GIF
/// Auto rarely waits for it; Export pressed before it's done waits for it, and can be cancelled.
#[test]
fn the_test_gif_is_made_once_ahead_and_export_waits_for_it() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    until(&mut h, "the encoders", |a| a.enc.is_some());
    h.state_mut().enc = Some(crate::encoders::Encoders { ffmpeg: true, ..Default::default() });
    h.state_mut().set_format(Format::Gif);
    h.state_mut().mb = "1".into();
    h.state_mut().mb_changed();
    // before a frame starts the test GIF: Export waits for it
    assert!(h.state().gif_measuring() && h.state().can_export());
    h.state_mut().export();
    assert!(h.state().clip.busy && h.state().clip.waiting);
    h.state_mut().cancel_export();
    assert!(!h.state().clip.busy && !h.state().clip.waiting);
    // done, whether or not this PC's ffmpeg.exe could make it: a failed one leaves Auto guessing
    until(&mut h, "the test GIF", |a| !a.gif_measuring() && !a.clip.gif_testing);
    assert!(!h.state().clip.busy);
    // another range uses the same measure
    h.state_mut().clip.e -= 0.5;
    h.run_steps(2);
    assert!(!h.state().gif_measuring() && !h.state().clip.gif_testing);
}

/// A max size too small for the clip shows a warning that says what size would be enough.
#[test]
fn a_max_size_too_small_says_what_would_be_enough() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    until(&mut h, "the encoders", |a| a.enc.is_some());
    h.state_mut().enc = Some(crate::encoders::Encoders { ffmpeg: true, ..Default::default() });
    h.get_by_role_and_label(Role::RadioButton, "H.264").click();
    h.run_steps(2);
    assert!(h.query_by_label("Low quality").is_none());
    h.state_mut().mb = "0.01".into();
    h.state_mut().mb_changed();
    h.run_steps(2);
    let p = h.state().plan();
    let want = crate::logic::clip::low_text(p.low.expect("low quality"), p.h);
    let at = h.get_by_label("Low quality").rect().center();
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(2);
    h.get_by_label(&want);
}

#[test]
fn the_speaker_in_the_clip_panel_picks_the_audio_tracks() {
    let mut h = opened("charlie.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    until(&mut h, "the encoders", |a| a.enc.is_some());
    h.state_mut().enc = Some(crate::encoders::Encoders { ffmpeg: true, ..Default::default() });
    h.get_by_role_and_label(Role::RadioButton, "H.264").click();
    h.run_steps(2);
    let had = h.state().clip_tracks();
    h.get_by_label_contains("Audio:").click();
    h.run_steps(2);
    let track2 =
        |n: &egui_kittest::kittest::AccessKitNode<'_>| n.role() == Role::CheckBox && n.label().is_some_and(|l| l.starts_with("Track 2"));
    h.get_by(track2).click();
    h.run_steps(2);
    // the menu stays open, so a second track can be ticked too
    assert_ne!(h.state().clip_tracks(), had);
    h.get_by(track2);
    assert_eq!(h.state().heard_tracks(), h.state().clip_tracks());
    // a GIF has no sound, so there's nothing to pick, but the video doesn't go quiet
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "GIF").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("Audio:").is_none() && h.query_by_label("No sound").is_none());
    assert_eq!(h.state().heard_tracks(), h.state().play_tracks());
    assert_ne!(h.state().heard_tracks(), Vec::<usize>::new());
}

/// Save as copies the finished clip off the main thread, so a big clip on a slow drive doesn't stop
/// the window; the button says so meanwhile.
#[test]
fn a_finished_clip_saves_in_the_background() {
    let mut h = opened("alpha.mp4");
    h.get_by_label("Clip").click();
    h.run_steps(2);
    let dir = crate::clip::clip_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let from = dir.join(format!("radplayer-save-test-{}.mp4", std::process::id())).to_string_lossy().into_owned();
    std::fs::copy(media("bravo.mp4"), &from).unwrap();
    let to = std::env::temp_dir().join(format!("radplayer-saved-test-{}.mp4", std::process::id())).to_string_lossy().into_owned();
    {
        let c = &mut h.state_mut().clip;
        (c.done, c.last, c.meta) =
            (true, Some(crate::clip::ClipDone { path: from.clone(), size: 11272 }), Some((180, 30.0, Format::H264, 2.0, 0.0)));
    }
    h.run_steps(2);
    h.get_by_label("Save as…").click();
    h.run_steps(2);
    assert!(h.state().reqs.iter().any(|r| matches!(r, Req::SaveClip { from: f, .. } if *f == from)));
    // the save dialog's answer
    h.state_mut().clip_saved(from.clone(), to.clone());
    h.run_steps(1);
    assert!(h.state().clip.saving);
    until(&mut h, "the save", |a| !a.clip.saving);
    let copied = std::fs::metadata(&to).map(|m| m.len());
    let _ = std::fs::remove_file(&from);
    let _ = std::fs::remove_file(&to);
    assert_eq!(copied.unwrap(), 11272);
    assert_eq!(h.state().clip.saved.as_deref(), Some(to.as_str()));
    h.get_by_label("Show in folder");
}

#[test]
fn diagnostics_opens_from_about_and_copies_its_details() {
    let mut h = opened("alpha.mp4");
    h.state_mut().about.open = true; // as About RadPlayer does, without reading the crash report setting
    h.state_mut().dirty = true;
    h.run_steps(2);
    h.get_by_label("Diagnostics").click();
    h.run_steps(2);
    assert!(h.state().about.diag);
    // the panel's height changes when these arrive, moving its buttons
    until(&mut h, "the encoders and the cache", |a| a.enc.is_some() && a.about.cache.is_some());
    h.get_by_label("Copy details").click();
    h.run_steps(2);
    let copied: Vec<_> = h.state().reqs.iter().filter_map(|r| if let Req::CopyText(t, _) = r { Some(t.clone()) } else { None }).collect();
    assert!(matches!(&copied[..], [t] if t.starts_with("RadPlayer ") && t.contains("\r\nDecoding: ")), "{copied:?}");
    h.get_by_label("Back").click();
    h.run_steps(2);
    assert!(!h.state().about.diag && h.state().about.open);
}

/// A recording of a game with the player by a tree, open. Tests have none of the game's files.
fn recording(name: &str) -> (Harness<'static, App>, std::path::PathBuf) {
    recording_of(name, &[crate::e4d::read::tests::object()])
}

fn recording_of(name: &str, rows: &[serde_json::Value]) -> (Harness<'static, App>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("one.e4d");
    std::fs::write(&file, crate::e4d::read::tests::file(4, rows)).unwrap();
    let mut h = stage();
    h.state_mut().open_path(&file.to_string_lossy());
    until(&mut h, "the recording", |a| a.ready() && a.starting.is_none());
    (h, dir)
}

#[test]
fn recordings_nearby_are_got_ready() {
    use crate::e4d::read::tests::{file, object};
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-nearby-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["1", "2", "3", "4", "5"] {
        // the open one needs none of the game's files
        let rows = if n == "3" { vec![] } else { vec![object()] };
        std::fs::write(dir.join(format!("{n}.e4d")), file(4, &rows)).unwrap();
    }
    std::fs::copy(media("alpha.mp4"), dir.join("6.mp4")).unwrap();
    let mut h = stage();
    // not yet
    h.state_mut().list.rest = Some(Instant::now() + Duration::from_hours(1));
    h.state_mut().open_path(&dir.join("3.e4d").to_string_lossy());
    until(&mut h, "the list", |a| a.ready() && a.starting.is_none() && a.list.files.len() == 6 && a.list.idx.is_some());
    h.state_mut().set_playing(false);
    let app = h.state_mut();
    app.run_ahead();
    assert!(app.list.getting.is_none(), "it's left alone for now");
    let at = |app: &App, by: isize| app.list.files[app.list.idx.unwrap().checked_add_signed(by).unwrap()].path.clone();
    let (after, before) = (at(app, 1), at(app, -1));
    let far = app.list.files.iter().map(|f| &f.path).filter(|p| **p != after && **p != before && !p.ends_with("3.e4d"));
    let mut far: Vec<String> = far.cloned().collect();
    assert_eq!(app.get_next().as_ref(), Some(&after));
    app.list.got.insert(after);
    assert_eq!(app.get_next().as_ref(), Some(&before));
    app.list.got.insert(before);
    app.list.visible.clear();
    assert_eq!(app.get_next(), None, "the rest only once they're on screen");
    app.list.visible.clone_from(&far);
    far.retain(|p| crate::e4d::is_recording(p));
    assert!(app.get_next().is_some_and(|p| far[0] == p));
    // the site can't be reached: it's left alone for a while
    app.list.got.clear();
    app.list.rest = None;
    until(&mut h, "the failure", |a| {
        // the open one only lacks a map, which it can do without
        a.engine.set_supply(|s| s.failed = false);
        a.list.rest.is_some()
    });
    until(&mut h, "it to stop", |a| a.list.getting.is_none() && a.list.thumb_jobs == 0);
    h.run_steps(5);
    assert!(h.state().list.getting.is_none() && h.state().list.got.is_empty());
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Opens a real recording with no game files here, and then the others, as downloaded ahead of time.
#[test]
#[ignore = "needs recordings, and downloads from the archive"]
fn real_recordings_nearby_open_at_once() {
    let path = std::env::var("RADCLIP_E4D").unwrap();
    assert!(std::env::var_os("RADCLIP_GAME").is_some(), "an empty folder for the game's files");
    let mut h = stage();
    let long = |h: &mut Harness<'_, App>, done: &dyn Fn(&App) -> bool| {
        let t = Instant::now();
        while !done(h.state()) {
            assert!(t.elapsed() < Duration::from_mins(4));
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        t.elapsed()
    };
    let shown = |a: &App| a.ready() && a.starting.is_none() && a.engine.supply().found && !a.engine.supply().loading;
    h.state_mut().open_path(&path);
    println!("the first picture: {:?}", long(&mut h, &shown));
    h.state_mut().set_playing(false);
    h.state_mut().show(Open::Side);
    println!("the others: {:?}", long(&mut h, &|a| a.get_next().is_none() && a.list.getting.is_none() && a.list.thumb_jobs == 0));
    let a = h.state();
    println!(
        "of {} on screen, {} have a whole picture",
        a.list.visible.len(),
        a.list.thumbs.values().filter(|t| t.known && !t.lacks).count()
    );
    for p in h.state().list.got.clone() {
        h.state_mut().open_path(&p);
        println!("the next recording: {:?}", long(&mut h, &|a| shown(a) && a.cur().is_some_and(|f| f.path == p)));
        h.state_mut().set_playing(false);
    }
}

/// Clicks a row of the settings menu, which stays open.
fn setting(h: &mut Harness<'_, App>, name: &str) {
    h.state_mut().show(Open::Settings);
    h.run_steps(2);
    h.get_by_label(name).click();
    h.run_steps(2);
}

fn wheel_at(h: &mut Harness<'_, App>, at: egui::Pos2, lines: f32) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(2);
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(2);
}

#[test]
fn a_recording_plays_seeks_and_steps() {
    // rows as uneven as real ones, each with the player a little farther on
    let cycles = [2.0, 2.0142, 2.0403, 2.0415, 2.0722, 2.0906];
    let mut rows = vec![crate::e4d::read::tests::object()];
    rows.extend(cycles.iter().enumerate().map(|(i, t)| {
        let at = serde_json::json!(["player", 3200.5 + i as f64 * 0.05, 3200.5, 0, 0, -1, -1, 808]);
        serde_json::json!({"type": "osrs.motion", "elapsed_s": t, "payload": {"samples": [at]}})
    }));
    let (mut h, dir) = recording_of("plays", &rows);
    assert!(h.state().playing && (h.state().dur() - 4.0).abs() < 0.01, "{}", h.state().dur());
    until(&mut h, "playback", |a| a.shown_t() > 0.3);
    h.state_mut().set_playing(false);
    let seek = |h: &mut Harness<'_, App>, t: f64| {
        h.state_mut().seek_to(t);
        until(h, "the seek", |a| !a.engine.seeking());
        assert!((h.state().shown_t() - t).abs() < 1e-9, "{} for {t}", h.state().shown_t());
    };
    let go = |h: &mut Harness<'_, App>, by, to: f64| {
        h.state_mut().step(by);
        until(h, "a step", |a| !a.engine.seeking() && (a.engine.now().t - to).abs() < 1e-9);
        assert!(!h.state().playing && (h.state().shown_t() - to).abs() < 1e-9);
    };
    let x = |h: &Harness<'_, App>| h.state().engine.who().0.iter().find(|w| w.0 == "player").unwrap().1.x;
    seek(&mut h, 2.0);
    for (i, t) in cycles.iter().enumerate().skip(1) {
        go(&mut h, 1, *t);
        assert!((x(&h) - 3200.5 - i as f64 * 0.05).abs() < 1e-9, "{}", x(&h));
    }
    // nothing was recorded after that
    go(&mut h, 1, 2.1106);
    for t in cycles.iter().rev() {
        go(&mut h, -1, *t);
    }
    // from between two, to the one on that side
    for (from, by, to) in [(2.03, 1, 2.0403), (2.03, -1, 2.0142), (2.0409, 1, 2.0415), (2.0409, -1, 2.0403)] {
        seek(&mut h, from);
        go(&mut h, by, to);
    }
    go(&mut h, 3, 2.0906);
    // looked at from another side, it's the same moment
    h.state().engine.look(|v| v.camera.yaw += 100.0);
    h.run_steps(20);
    assert!((h.state().engine.now().t - 2.0906).abs() < 1e-9);
    // playing goes on from there, without going there again; the clock is corrected a little now and then
    h.state_mut().set_playing(true);
    let mut last = 2.0906;
    while last < 2.2 {
        let n = h.state().engine.now();
        let shown = n.frame.unwrap().pts;
        assert!(!h.state().engine.seeking() && n.t >= last - 0.01 && shown >= 2.0906 - 1e-9, "{} and {shown} after {last}", n.t);
        assert!(n.t < 4.0);
        last = n.t;
        std::thread::sleep(Duration::from_millis(1));
    }
    h.state_mut().set_playing(false);
    // the start and the end
    seek(&mut h, 0.03);
    go(&mut h, -1, 0.02);
    go(&mut h, -1, 0.0);
    go(&mut h, -1, 0.0);
    seek(&mut h, 3.99);
    go(&mut h, 1, 4.0);
    go(&mut h, 1, 4.0);
    until(&mut h, "the end", |a| a.engine.at_last());
    // as with a video, playing from the end starts over
    h.state_mut().set_playing(true);
    until(&mut h, "the start", |a| !a.engine.seeking() && a.engine.now().t < 1.0);
    h.state_mut().seek_to(4.0);
    until(&mut h, "the end", |a| !a.playing);
    // a clip starts and ends where a step went, and steps stay in it
    seek(&mut h, 2.0142);
    go(&mut h, 1, 2.0403);
    h.state_mut().clip_set(Edge::Start);
    go(&mut h, 2, 2.0722);
    h.state_mut().clip_set(Edge::End);
    assert_eq!(h.state().clip_range(), Some((2.0403, 2.0722)));
    go(&mut h, 1, 2.0722);
    go(&mut h, -2, 2.0403);
    go(&mut h, -1, 2.0403);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recordings_step_buttons_have_a_videos_names() {
    let (mut h, dir) = recording_of("step-buttons", &[]);
    h.state_mut().set_playing(false);
    h.state_mut().seek_to(1.0);
    until(&mut h, "the seek", |a| !a.engine.seeking());
    // in a small window they're always there
    h.set_size(egui::vec2(680.0, 400.0));
    h.run_steps(20);
    for (name, to) in [("Next frame", 1.02), ("Previous frame", 1.0)] {
        h.get_by_label(name).click();
        until(&mut h, name, |a| !a.engine.seeking() && (a.engine.now().t - to).abs() < 1e-9);
    }
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The game's ticks are every half second in these recordings.
#[test]
fn a_recording_steps_by_ticks_and_shows_whats_between() {
    let (mut h, dir) = recording_of("ticks", &[]);
    h.state_mut().set_playing(false);
    let seek = |h: &mut Harness<'_, App>, t: f64| {
        h.state_mut().seek_to(t);
        until(h, "the seek", |a| !a.engine.seeking() && (a.engine.now().t - t).abs() < 1e-9);
    };
    // the times that are shown until it's at `to`, where it stays
    let goes = |h: &mut Harness<'_, App>, to: f64| {
        let seen = std::cell::RefCell::new(vec![]);
        until(h, "a tick", |a| {
            let t = a.engine.now().t;
            seen.borrow_mut().push(t);
            !a.engine.seeking() && (t - to).abs() < 1e-9
        });
        for _ in 0..10 {
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!h.state().playing && (h.state().shown_t() - to).abs() < 1e-9, "{} for {to}", h.state().shown_t());
        seen.into_inner()
    };
    let between = |seen: &[f64], from: f64, to: f64| {
        let inside = seen.iter().filter(|t| **t > from.min(to) + 0.001 && **t < from.max(to) - 0.001).count();
        let way = (to - from).signum();
        assert!(inside >= 3 && seen.windows(2).all(|w| (w[1] - w[0]) * way >= -1e-9), "{from} to {to}: {seen:?}");
    };
    seek(&mut h, 1.2);
    for (by, from, to) in [(1, 1.2, 1.5), (1, 1.5, 2.0), (-1, 2.0, 1.5), (-1, 1.5, 1.0)] {
        h.state_mut().step_tick(by);
        between(&goes(&mut h, to), from, to);
    }
    // another on the way goes on from where the first goes, and one back goes to where it came from
    h.state_mut().step_tick(1);
    h.state_mut().step_tick(1);
    goes(&mut h, 2.0);
    h.state_mut().step_tick(1);
    until(&mut h, "the way there", |a| a.engine.now().t > 2.05);
    h.state_mut().step_tick(-1);
    goes(&mut h, 2.0);
    // held, it goes on to the next, and always stops at one
    h.state_mut().act(Action::Tick(1), false);
    until(&mut h, "the tick after", |a| a.engine.now().t > 2.55);
    h.state_mut().hold_end();
    goes(&mut h, 3.0);
    // a seek or an ordinary step ends it
    h.state_mut().step_tick(-1);
    seek(&mut h, 1.1);
    goes(&mut h, 1.1);
    h.state_mut().step_tick(1);
    h.state_mut().step(1);
    goes(&mut h, 1.12);
    // the start and the end
    seek(&mut h, 0.2);
    h.state_mut().step_tick(-1);
    goes(&mut h, 0.0);
    h.state_mut().step_tick(-1);
    goes(&mut h, 0.0);
    seek(&mut h, 3.8);
    h.state_mut().step_tick(1);
    goes(&mut h, 4.0);
    h.state_mut().step_tick(1);
    goes(&mut h, 4.0);
    // it stays in the clip
    seek(&mut h, 1.0);
    h.state_mut().clip_set(Edge::Start);
    seek(&mut h, 2.2);
    h.state_mut().clip_set(Edge::End);
    seek(&mut h, 2.0);
    h.state_mut().step_tick(1);
    goes(&mut h, 2.0);
    h.state_mut().step_tick(-1);
    goes(&mut h, 1.5);
    h.state_mut().show(Open::None);
    // the buttons are there with the pointer on the time
    h.event(egui::Event::PointerMoved(egui::pos2(260.0, 540.0)));
    h.run_steps(20);
    for (name, to) in [("Next tick", 2.0), ("Previous tick", 1.5)] {
        h.get_by_label(name).click();
        goes(&mut h, to);
    }
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
    // a video has neither
    let mut h = opened("steps.mp4");
    h.state_mut().set_playing(false);
    h.event(egui::Event::PointerMoved(egui::pos2(260.0, 540.0)));
    h.run_steps(20);
    h.get_by_label("Next frame");
    assert!(h.query_by_label("Next tick").is_none());
    let t = h.state().shown_t();
    h.state_mut().act(Action::Tick(1), false);
    h.run_steps(5);
    assert_eq!(h.state().shown_t(), t);
}

#[test]
fn dragging_and_the_wheel_move_a_recordings_camera() {
    let (mut h, dir) = recording("camera");
    h.state_mut().set_playing(false);
    let start = h.state().engine.view().camera;
    let at = egui::pos2(300.0, 400.0);
    let button = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(at));
    let drag = |h: &mut Harness<'_, App>, with| {
        let to = at + egui::vec2(60.0, 10.0);
        h.event(egui::Event::PointerMoved(at));
        h.event(button(at, with, true));
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(2);
        h.run_steps(6);
        h.event(button(to, with, false));
        h.run_steps(2);
        assert!(!h.state().playing, "a drag isn't a click");
        h.state().engine.view().camera
    };
    // as in an ordinary video, the left button does nothing here
    assert_eq!(drag(&mut h, egui::PointerButton::Primary), start);
    // what's seen follows the pointer to the right, and the camera rises as it goes down
    let turned = drag(&mut h, egui::PointerButton::Middle);
    let to = ((start.yaw - 120.0).rem_euclid(2048.0), start.pitch + 21.0);
    assert!((turned.yaw - to.0).abs() < 1e-6 && (turned.pitch - to.1).abs() < 1e-6, "{turned:?}");
    // without moving it does nothing
    h.event(button(at, egui::PointerButton::Middle, true));
    h.event(button(at, egui::PointerButton::Middle, false));
    h.run_steps(2);
    assert!(h.state().engine.view().camera == turned && !h.state().playing);
    wheel_at(&mut h, at, 3.0);
    assert_eq!(h.state().engine.view().camera.zoom, start.zoom + 25.0);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recording_starts_from_the_games_own_camera() {
    let camera = serde_json::json!({"camera": [3200.5, 3192.5, 600, 0, 200, 1026, 765, 513]});
    let (mut h, dir) = recording_of("own-camera", &[serde_json::json!({"type": "osrs.camera", "elapsed_s": 0.1, "payload": camera})]);
    h.state_mut().set_playing(false);
    until(&mut h, "a frame", |a| a.free_camera() == Some(false));
    // the wheel moves on from where it was
    wheel_at(&mut h, egui::pos2(300.0, 400.0), 3.0);
    let v = h.state().engine.view();
    assert!(!v.recorded && v.camera.yaw < 1e-6 && (v.camera.pitch - 200.0).abs() < 1e-6);
    // 1026 of 513 is 2, which the game has at a zoom of 610
    assert!((v.camera.zoom - 635.0).abs() < 1.0, "{}", v.camera.zoom);
    // back, and from where the recorded one is again
    exit_free_camera(&mut h);
    assert_eq!(h.state().free_camera(), Some(false));
    h.state_mut().see_as_recorded(false);
    assert_eq!(h.state().free_camera(), Some(true));
    let v = h.state().engine.view();
    assert!(v.camera.yaw < 1e-6 && (v.camera.pitch - 200.0).abs() < 1e-6 && (v.camera.zoom - 610.0).abs() < 1.0, "{:?}", v.camera);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

fn exit_free_camera(h: &mut Harness<'_, App>) {
    h.get_by_label("Exit free camera").click();
    h.run_steps(2);
}

/// What the message at the top says, which is then taken away.
fn said(h: &mut Harness<'_, App>) -> Option<String> {
    h.state_mut().win.osd.take().map(|o| o.0)
}

/// A recording with the game's own camera, open and paused, seen from that.
fn recording_with_camera(name: &str) -> (Harness<'static, App>, std::path::PathBuf) {
    let camera = serde_json::json!({"camera": [3200.5, 3192.5, 900, 0, 200, 1026, 765, 513]});
    let (mut h, dir) = recording_of(name, &[serde_json::json!({"type": "osrs.camera", "elapsed_s": 0.1, "payload": camera})]);
    h.state_mut().set_playing(false);
    until(&mut h, "a frame", |a| a.free_camera() == Some(false) && a.engine.pose().is_some());
    (h, dir)
}

#[test]
fn leaving_the_recorded_camera_says_so_once() {
    let (mut h, dir) = recording_with_camera("leaving");
    let at = egui::pos2(300.0, 300.0);
    let on = Some("Free camera enabled".to_string());
    assert_eq!(said(&mut h), None);
    // the wheel, and not again on the next notch
    wheel_at(&mut h, at, 3.0);
    assert_eq!(said(&mut h), on);
    wheel_at(&mut h, at, 3.0);
    assert_eq!(said(&mut h), None);
    // going back says nothing
    exit_free_camera(&mut h);
    assert_eq!((said(&mut h), h.state().free_camera()), (None, Some(false)));
    // a key, held and then another
    h.event(egui::Event::PointerMoved(at));
    h.key_down(egui::Key::W);
    h.run_steps(3);
    assert_eq!(said(&mut h), on);
    h.run_steps(5);
    h.key_up(egui::Key::W);
    h.key_down(egui::Key::D);
    h.run_steps(5);
    h.key_up(egui::Key::D);
    h.run_steps(2);
    assert_eq!(said(&mut h), None);
    h.state_mut().see_as_recorded(true);
    // the middle button
    let button =
        |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE };
    let to = at + egui::vec2(60.0, 10.0);
    h.event(button(at, true));
    h.run_steps(1);
    h.event(egui::Event::PointerMoved(to));
    h.run_steps(8);
    assert_eq!(said(&mut h), on);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(8);
    h.event(button(at, false));
    h.run_steps(2);
    assert_eq!(said(&mut h), None);
    // opening another starts from its own camera, and says nothing
    let (from, other) = (dir.join("one.e4d"), dir.join("two.e4d"));
    std::fs::copy(from, &other).unwrap();
    h.state_mut().open_path(&other.to_string_lossy());
    until(&mut h, "the other recording", |a| a.ready() && a.starting.is_none() && a.free_camera() == Some(false));
    assert_eq!(said(&mut h), None);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Presses W, which only moves what the camera looks at.
fn leaves_without_turning(h: &mut Harness<'_, App>) {
    let was = h.state().engine.view().camera;
    assert!(!h.state().away() && !h.state().turn.active());
    h.key_down(egui::Key::W);
    h.run_steps(3);
    h.key_up(egui::Key::W);
    assert_eq!((h.state().engine.view().camera, h.state().away()), (was, true));
}

#[test]
fn the_arrow_keys_turn_a_recordings_camera() {
    use egui::Key;
    let (mut h, dir) = recording_with_camera("arrows");
    let start = h.state().engine.pose().unwrap().camera;
    let view = |h: &Harness<'_, App>| h.state().engine.view().camera;
    // how far some keys held together turn it, until it stops; a step is a quarter of a second here, and more
    // than a few would go past half a turn
    let turned = |h: &mut Harness<'_, App>, keys: &[Key]| {
        let was = view(h);
        for k in keys {
            h.key_down(*k);
        }
        h.run_steps(4);
        for k in keys {
            h.key_up(*k);
        }
        h.run_steps(1);
        while h.state().turn.active() || h.state().roam.active() {
            h.run_steps(1);
        }
        let now = view(h);
        [(now.yaw - was.yaw + 1024.0).rem_euclid(2048.0) - 1024.0, now.pitch - was.pitch]
    };
    // on the recorded camera the first press leaves it, from exactly where it was
    h.key_down(Key::ArrowRight);
    h.run_steps(3);
    h.key_up(Key::ArrowRight);
    while h.state().turn.active() {
        h.run_steps(1);
    }
    let v = h.state().engine.view();
    assert!(!v.recorded && v.loose.is_none());
    assert!((v.camera.pitch - start.pitch).abs() < 1e-6 && (v.camera.zoom - start.zoom).abs() < 1e-6, "{v:?} {start:?}");
    let by = (v.camera.yaw - start.yaw).rem_euclid(2048.0);
    // 11 in each of the game's 50 cycles a second, for three steps at most
    assert!(by > 1.0 && by < 11.0 * 50.0 * 0.25 * 3.0, "{by}");
    assert_eq!(said(&mut h).as_deref(), Some("Free camera enabled"));
    // each its own way, and the first of two opposite ones
    let [x, y] = turned(&mut h, &[Key::ArrowRight]);
    assert!(x > 10.0 && y == 0.0, "{x} {y}");
    let [x, y] = turned(&mut h, &[Key::ArrowLeft]);
    assert!(x < -10.0 && y == 0.0, "{x} {y}");
    let [x, y] = turned(&mut h, &[Key::ArrowUp]);
    assert!(x == 0.0 && y > 5.0, "{x} {y}");
    let [x, y] = turned(&mut h, &[Key::ArrowDown]);
    assert!(x == 0.0 && y < -5.0, "{x} {y}");
    let [x, y] = turned(&mut h, &[Key::ArrowRight, Key::ArrowLeft, Key::ArrowDown, Key::ArrowUp]);
    assert!(x < -10.0 && y > 5.0, "{x} {y}");
    assert_eq!(said(&mut h), None);
    // along with the keys that move it
    assert!(turned(&mut h, &[Key::ArrowRight, Key::W])[0] > 10.0 && h.state().away());
    // leaving the player doesn't turn it back to how it was in the last picture
    h.state().engine.look(|v| v.loose = None);
    turned(&mut h, &[Key::ArrowLeft]);
    leaves_without_turning(&mut h);
    // held to the end of how far it goes
    h.key_down(Key::ArrowUp);
    h.run_steps(300);
    assert!((view(&h).pitch - 383.0).abs() < 1e-6, "{}", view(&h).pitch);
    // it stops when another window is used
    h.key_down(Key::ArrowLeft);
    h.run_steps(5);
    h.event(egui::Event::WindowFocused(false));
    h.run_steps(60);
    assert!(!h.state().turn.active());
    h.event(egui::Event::WindowFocused(true));
    h.run_steps(2);
    // not with About open, or while something has the keyboard
    h.state_mut().about.open = true;
    h.run_steps(2);
    assert_eq!(turned(&mut h, &[Key::ArrowRight]), [0.0; 2]);
    h.state_mut().about.open = false;
    h.run_steps(2);
    h.get_by_label("Settings").focus();
    h.run_steps(2);
    assert_eq!(turned(&mut h, &[Key::ArrowRight]), [0.0; 2]);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
    // with no camera of the game's they turn around the player, as a drag does, and say nothing
    let (mut h, dir) = recording("arrows-around-player");
    h.state_mut().set_playing(false);
    until(&mut h, "a frame", |a| a.engine.pose().is_some());
    let was = view(&h);
    h.key_down(Key::ArrowLeft);
    h.run_steps(10);
    h.key_up(Key::ArrowLeft);
    h.run_steps(30);
    assert!(view(&h).yaw != was.yaw && !h.state().away() && said(&mut h).is_none());
    assert!(h.query_by_label("Exit free camera").is_none());
    h.key_down(Key::ArrowUp);
    h.run_steps(3);
    h.key_up(Key::ArrowUp);
    h.run_steps(2);
    leaves_without_turning(&mut h);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_button_goes_back_to_the_recorded_camera() {
    let name = "Exit free camera";
    let (mut h, dir) = recording_with_camera("back");
    h.run_steps(2);
    assert!(h.query_by_label(name).is_none());
    // wide enough for its name, for its icon, and for neither beside the others
    for (w, named) in [(1024.0, true), (860.0, false), (720.0, false), (640.0, false), (480.0, false)] {
        h.set_size(egui::vec2(w, 400.0));
        h.state_mut().see_as_recorded(false);
        h.run_steps(3);
        // the volume slider and the frame buttons open where the pointer goes (tests have no sound)
        for over in ["Unmute", "Next video"] {
            let at = h.get_by_label(over).rect().center();
            h.event(egui::Event::PointerMoved(at));
            h.run_steps(30);
            // along the slider, and on to the time
            for x in [80.0, 180.0] {
                h.event(egui::Event::PointerMoved(at + egui::vec2(x, 0.0)));
                h.run_steps(30);
            }
            assert!(h.query_by_label("Next frame").is_some() || w < 700.0, "{w}: the frame buttons are closed");
            let r = h.get_by_label(name).rect();
            assert_eq!(r.width() > 48.5, named, "{w}: {r:?}");
            assert!(r.min.x >= 0.0 && r.max.x <= w && r.min.y >= 0.0, "{w}: {r:?}");
            for other in
                ["Pause", "Play", "Mute", "Unmute", "Previous video", "Next video", "Previous frame", "Next frame", "Volume", "Seek"]
                    .into_iter()
                    .chain(["Autoplay", "Settings", "Clip", "Video info", "Up next", "Full screen"])
            {
                for o in h.query_all_by_label(other) {
                    assert!(!o.rect().shrink(0.5).intersects(r), "{w}: {other} {:?} {r:?}", o.rect());
                }
            }
        }
        h.get_by_label(name).click();
        h.run_steps(2);
        assert_eq!(h.state().free_camera(), Some(false));
        assert!(h.query_by_label(name).is_none());
    }
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
    // with no camera of the game's, it's there once the camera has left the player, and goes back to them
    let (mut h, dir) = recording("back-to-player");
    h.state_mut().set_playing(false);
    until(&mut h, "a frame", |a| a.engine.pose().is_some());
    wheel_at(&mut h, egui::pos2(300.0, 300.0), 3.0);
    assert!(h.query_by_label(name).is_none() && said(&mut h).is_none());
    h.key_down(egui::Key::W);
    h.run_steps(5);
    h.key_up(egui::Key::W);
    h.run_steps(2);
    assert_eq!(said(&mut h).as_deref(), Some("Free camera enabled"));
    assert!(h.state().away());
    exit_free_camera(&mut h);
    assert!(!h.state().away() && h.query_by_label(name).is_none() && said(&mut h).is_none());
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keys_move_a_recordings_camera_away_from_the_player() {
    use egui::Key;
    let camera = serde_json::json!({"camera": [3200.5, 3192.5, 900, 0, 200, 1026, 765, 513]});
    let (mut h, dir) = recording_of("free-camera", &[serde_json::json!({"type": "osrs.camera", "elapsed_s": 0.1, "payload": camera})]);
    h.state_mut().set_playing(false);
    until(&mut h, "a frame", |a| a.free_camera() == Some(false) && a.engine.pose().is_some());
    h.event(egui::Event::PointerMoved(egui::pos2(300.0, 400.0)));
    // up, down and faster do nothing yet
    for key in [Key::R, Key::F, Key::PageUp] {
        h.key_down(key);
        h.run_steps(3);
        h.key_up(key);
        h.run_steps(1);
    }
    assert_eq!((h.state().free_camera(), h.state().engine.view().loose), (Some(false), None));
    let start = h.state().engine.pose().unwrap();
    let at = |h: &Harness<'_, App>| h.state().engine.view().loose.unwrap();
    let hold = |h: &mut Harness<'_, App>, key| {
        h.key_down(key);
        h.run_steps(10);
        h.key_up(key);
        let mut last = [0.0; 3];
        while h.state().roam.active() || at(h) != last {
            last = at(h);
            h.run_steps(1);
        }
        last
    };
    // forward is north, as it looks that way, along the ground
    let north = hold(&mut h, Key::W);
    assert!(north[1] > start.at[1] + 100.0 && (north[0] - start.at[0]).abs() < 1e-6 && (north[2] - start.at[2]).abs() < 1e-6, "{north:?}");
    let v = h.state().engine.view();
    assert!(!v.recorded && v.camera == start.camera && h.state().free_camera() == Some(true));
    let east = hold(&mut h, Key::D);
    assert!(east[0] > north[0] + 100.0 && (east[1] - north[1]).abs() < 1e-6);
    let up = hold(&mut h, Key::R);
    assert!(up[2] > east[2] + 100.0 && up[..2] == east[..2]);
    assert!(hold(&mut h, Key::F)[2] < up[2] - 100.0);
    // turning and zooming leave it where it is, and so does another time
    let there = at(&h);
    wheel_at(&mut h, egui::pos2(300.0, 400.0), 2.0);
    h.state_mut().seek_to(2.0);
    until(&mut h, "the seek", |a| !a.engine.seeking());
    h.state_mut().act(Action::Step(1), false);
    until(&mut h, "the step", |a| !a.engine.seeking());
    assert_eq!(at(&h), there);
    // a clip is made from there too
    let shot = h.state().shot().unwrap();
    assert_eq!((shot.loose, shot.recorded, shot.camera), (Some(there), false, h.state().engine.view().camera));
    // it stops when another window is used
    h.key_down(Key::S);
    h.run_steps(5);
    h.event(egui::Event::WindowFocused(false));
    h.run_steps(60);
    assert!(!h.state().roam.active() && at(&h)[1] < there[1]);
    // back to what was recorded, and from there again
    exit_free_camera(&mut h);
    assert_eq!((h.state().free_camera(), h.state().engine.view().loose), (Some(false), None));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// When the game's cycles were, from the rows of positions and of the camera, read apart from the app's
/// own code.
fn raw_cycles(path: &str) -> Vec<f64> {
    use std::io::BufRead;
    let file = std::io::BufReader::new(flate2::read::MultiGzDecoder::new(std::fs::File::open(path).unwrap()));
    // a recording that was cut off ends in the middle
    let rows = file.split(b'\n').map_while(Result::ok).filter_map(|l| serde_json::from_slice::<serde_json::Value>(&l).ok());
    let own = rows.filter(|r| ["osrs.motion", "osrs.camera"].contains(&r["type"].as_str().unwrap_or("")));
    own.filter_map(|r| r["elapsed_s"].as_f64()).collect()
}

/// Steps through stretches of real recordings and back, the start and the end among them, by the app's own
/// buttons' code. `RADCLIP_E4D` has them, with `;` between, and `RADCLIP_STEPS` how many steps a stretch has.
#[test]
#[ignore = "needs recordings, and downloads from the archive"]
fn real_recordings_step_there_and_back() {
    let most = std::env::var("RADCLIP_STEPS").map_or(30, |n| n.parse().unwrap());
    let mut wrong = 0;
    for (n, path) in std::env::var("RADCLIP_E4D").unwrap().split(';').enumerate() {
        let mut h = stage();
        h.state_mut().open_path(path);
        until(&mut h, "the recording", |a| a.ready() && a.starting.is_none() && !a.engine.supply().loading);
        h.state_mut().set_playing(false);
        let settle = |h: &mut Harness<'_, App>| {
            let t = Instant::now();
            while h.state().engine.seeking() || h.state().engine.supply().loading {
                assert!(t.elapsed() < Duration::from_mins(2), "a step: {:?}", h.state().engine.supply());
                std::thread::sleep(Duration::from_micros(200));
            }
            let took = t.elapsed();
            h.state_mut().tick();
            took
        };
        let now = |h: &Harness<'_, App>| h.state().engine.now().t;
        let picture = |h: &Harness<'_, App>| {
            // some of its dots are enough
            h.state().engine.pixels().as_chunks::<4>().0.iter().step_by(61).copied().collect::<Vec<[u8; 4]>>()
        };
        // a card's smoothing of edges isn't the same every time, given the same scene
        let other =
            |a: &[[u8; 4]], b: &[[u8; 4]]| a.iter().zip(b).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24)).count();
        let places = |h: &Harness<'_, App>| {
            let (who, eye) = h.state().engine.who();
            (who.into_iter().map(|(name, s)| (name, s.x, s.y, s.orientation)).collect::<Vec<_>>(), eye)
        };
        let (cycles, dur) = (raw_cycles(path), h.state().dur());
        let (mut took, mut stops, mut exact, mut missed, mut moved, mut same) = (vec![], 0, 0, 0, 0, 0);
        let (mut times, mut pictures, mut beside, mut jumps, mut done) = (0, 0, 0, 0, -1.0);
        for part in 0..6 {
            // the last goes up to the end
            let from = if part == 5 { (dur - most as f64 * 0.018).max(0.0) } else { dur * f64::from(part) / 5.0 };
            if from <= done {
                continue;
            }
            // what's far away fills in a little at a time, for a while in a debug build
            for t in [from + most as f64 * 0.02, from] {
                h.state_mut().seek_to(t);
                settle(&mut h);
                let (since, mut last, mut changed) = (Instant::now(), picture(&h), Instant::now());
                while changed.elapsed() < Duration::from_secs(if part == 0 { 5 } else { 1 }) {
                    assert!(since.elapsed() < Duration::from_mins(1), "what's far away");
                    std::thread::sleep(Duration::from_millis(100));
                    h.state_mut().tick();
                    let now = picture(&h);
                    if other(&now, &last) > 0 {
                        (last, changed) = (now, Instant::now());
                    }
                }
            }
            if part > 0 {
                h.state_mut().step(1);
                settle(&mut h);
            }
            let mut there = vec![(now(&h), picture(&h), places(&h))];
            while there.len() <= most || part == 5 {
                h.state_mut().step(1);
                took.push(settle(&mut h));
                if now(&h) <= there.last().unwrap().0 {
                    break;
                }
                there.push((now(&h), picture(&h), places(&h)));
            }
            done = there.last().unwrap().0;
            times += usize::from(part == 5 && done != dur);
            for (i, was) in there.iter().enumerate().rev().skip(1) {
                h.state_mut().step(-1);
                took.push(settle(&mut h));
                let (t, dots) = (now(&h), other(&picture(&h), &was.1));
                if t != was.0 || dots > 4 || places(&h) != was.2 {
                    println!(
                        "  {n}, stretch {part}, stop {i}: {t} for {}, {dots} other dots, other places: {}",
                        was.0,
                        places(&h) != was.2
                    );
                }
                times += usize::from(t != was.0);
                pictures += usize::from(dots > 4 || places(&h) != was.2);
            }
            if part == 0 {
                h.state_mut().step(-1);
                settle(&mut h);
                times += usize::from(now(&h) != 0.0);
            }
            // every cycle has a stop; a burst of them right after each other has one
            let first = there[0].0;
            missed += cycles
                .iter()
                .filter(|c| (first..=done).contains(*c) && !there.iter().any(|s| (-0.001..0.005).contains(&(s.0 - **c))))
                .count();
            exact += there.iter().filter(|s| cycles.contains(&s.0)).count();
            stops += there.len();
            for w in there.windows(2).filter(|w| w[0].2 != w[1].2) {
                moved += 1;
                same += usize::from(w[0].1 == w[1].1);
            }
            // from wherever playing stopped, to the one on that side, and on from there
            for by in [1, -1] {
                let Some(start) = there.get(there.len() / 3).filter(|_| there.len() > 20 && part < 5) else { continue };
                h.state_mut().seek_to(start.0);
                settle(&mut h);
                h.state_mut().set_playing(true);
                std::thread::sleep(Duration::from_millis(70));
                h.state_mut().tick();
                h.state_mut().set_playing(false);
                let from = now(&h);
                h.state_mut().step(by);
                settle(&mut h);
                let far = |s: &&(f64, _, _)| (s.0 - from) * f64::from(by) > 0.0005;
                let to = if by > 0 { there.iter().find(far) } else { there.iter().rfind(far) }.map_or(from, |s| s.0);
                beside += usize::from(now(&h) != to);
                h.state_mut().set_playing(true);
                let mut last = to;
                for _ in 0..30 {
                    let n = h.state().engine.now();
                    jumps += usize::from(n.t < last - 0.01 || n.frame.is_none_or(|f| f.pts < to) || h.state().engine.seeking());
                    last = n.t;
                    std::thread::sleep(Duration::from_millis(1));
                }
                h.state_mut().set_playing(false);
            }
        }
        took.sort_unstable();
        println!(
            "{n}: {stops} stops, {exact} of them at a row's own time, {missed} rows without one; back: {times} other times, \
             {pictures} other pictures; something moves in {moved} steps, {same} of them with the same dots; {beside} wrong after playing, \
             {jumps} jumps playing on; a step takes {:?}, 1 in 100 over {:?}, at most {:?}",
            took[took.len() / 2],
            took[took.len() * 99 / 100],
            took[took.len() - 1],
        );
        wrong += times + pictures + missed + beside + jumps;
    }
    assert_eq!(wrong, 0);
}

#[test]
fn whats_shown_of_a_recording_is_in_the_settings() {
    let click = serde_json::json!({"action": "walk", "at": [100, 100], "canvas": [765, 503]});
    let upstairs = serde_json::json!({"x": 3202, "y": 3202, "plane": 1, "id": 10, "type": 10, "orientation": 0});
    let rows = [
        serde_json::json!({"type": "osrs.click", "elapsed_s": 0.1, "payload": click}),
        serde_json::json!({"type": "osrs.chatbox", "elapsed_s": 0.1, "payload": {"kind": "game", "text": "Hello"}}),
        serde_json::json!({"type": "osrs.object", "elapsed_s": 0.1, "payload": {"scope": "baseline", "objects": [upstairs]}}),
    ];
    let (mut h, dir) = recording_of("interface", &rows);
    h.state_mut().set_playing(false);
    let show = |h: &Harness<'_, App>| {
        let s = h.state().engine.view().show;
        [s.screen, s.clicks, s.roofs]
    };
    assert_eq!(show(&h), [true; 3]);
    setting(&mut h, "Game interface");
    assert_eq!(show(&h), [false, true, true]);
    setting(&mut h, "Mouse clicks");
    assert_eq!(show(&h), [false, false, true]);
    setting(&mut h, "Roofs");
    assert_eq!(show(&h), [false; 3]);
    for key in ["gameInterface", "gameClicks", "gameRoofs"] {
        assert!(!h.state().set.get(key, true));
    }
    // this one is off at first
    assert!(!h.state().engine.view().show.tile);
    setting(&mut h, "True tile");
    assert!(h.state().engine.view().show.tile && h.state().set.get("gameTile", false));
    assert!(h.state().shot().unwrap().show.tile, "clips have it too");
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
    // without any of it, or with an ordinary video, there's nothing to switch
    let (mut h, dir) = recording("no-interface");
    h.state_mut().show(Open::Settings);
    h.run_steps(2);
    h.get_by_label("Always on top");
    for name in ["Game interface", "Mouse clicks", "Roofs"] {
        assert!(h.query_by_label(name).is_none(), "{name}");
    }
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recordings_microphone_can_be_left_out_of_a_clip() {
    let voice = crate::e4d::voice(0.1, 1000, 1600);
    let (mut h, dir) = recording_of("microphone", &[serde_json::json!({"type": "osrs.microphone", "elapsed_s": 0.3, "payload": voice})]);
    assert_eq!(h.state().track_names(), ["Game sounds", "Microphone"]);
    assert_eq!(h.state().heard_tracks(), [0, 1]);
    h.state_mut().show(Open::Clip);
    h.run_steps(3);
    assert_eq!(h.state().clip_tracks(), [0, 1]);
    h.get_by_label_contains("Audio:").click();
    h.run_steps(2);
    h.get_by_label("Track 2 · Microphone").click();
    h.run_steps(2);
    assert_eq!(h.state().clip_tracks(), [0]);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_video_has_no_camera() {
    let mut h = opened("alpha.mp4");
    let before = h.state().engine.view();
    wheel_at(&mut h, egui::pos2(300.0, 300.0), 3.0);
    h.key_down(egui::Key::W);
    h.run_steps(5);
    h.key_up(egui::Key::W);
    assert_eq!(h.state().engine.view(), before);
    assert!(h.query_by_label("Try again").is_none());
}

/// A recording that needs the game's files, of a build of the game that no other test has.
fn needing(revision: i32) -> Vec<u8> {
    let rows = crate::e4d::read::tests::file(4, &[crate::e4d::read::tests::object()]);
    let text = String::from_utf8(rows).unwrap();
    let of = format!("\"osrs\":{{\"cache_revision\":{revision}}}");
    assert!(text.contains("\"osrs\":{}"));
    text.replacen("\"osrs\":{}", &of, 1).into_bytes()
}

/// Whether anything was downloaded for recordings of a build.
fn asked(revision: i32) -> bool {
    crate::e4d::online::tests::ASKED.lock().unwrap().contains(&revision)
}

#[test]
fn a_recording_downloads_the_games_files_by_itself() {
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-itself-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.e4d"), needing(9001)).unwrap();
    let mut h = stage();
    h.state_mut().open_path(&dir.join("one.e4d").to_string_lossy());
    // downloads fail in tests
    until(&mut h, "the failure", |a| a.ready() && a.engine.supply().failed);
    assert!(asked(9001));
    // it plays with what there is
    until(&mut h, "playback", |a| a.engine.now().t > 0.1);
    h.run_steps(2);
    crate::e4d::online::tests::ASKED.lock().unwrap().retain(|r| *r != 9001);
    h.get_by_label("Try again").click();
    h.run_steps(2);
    until(&mut h, "the second failure", |a| a.ready() && a.engine.supply().failed && asked(9001));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_video_next_to_recordings_downloads_nothing() {
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(media("alpha.mp4"), dir.join("1.mp4")).unwrap();
    for n in ["2", "3"] {
        std::fs::write(dir.join(format!("{n}.e4d")), needing(9002)).unwrap();
    }
    let mut h = stage();
    // or Autoplay goes on to the recordings
    h.state_mut().prefs.auto = false;
    h.state_mut().open_path(&dir.join("1.mp4").to_string_lossy());
    until(&mut h, "the list", |a| a.ready() && a.starting.is_none() && a.list.files.len() == 3);
    h.state_mut().show(Open::Side);
    let read = |a: &App| a.list.files.iter().all(|f| a.list.thumbs.get(&f.path).is_some_and(|t| t.known && !t.loading));
    until(&mut h, "the thumbnails", |a| read(a) && a.list.visible.len() == 3 && a.list.thumb_jobs == 0);
    h.run_steps(5);
    assert!(h.state().list.getting.is_none() && !asked(9002));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_long_download_shows_how_far_it_is() {
    let (mut h, dir) = recording("downloading");
    until(&mut h, "the failure", |a| a.ready() && !a.engine.seeking() && a.engine.supply().failed && !a.engine.supply().loading);
    h.state_mut().set_playing(false);
    h.state().engine.set_supply(|s| s.bar = true);
    h.run_steps(2);
    h.get_by_label("Downloading game files");
    assert!(h.query_by_label("Try again").is_none());
    h.state().engine.set_supply(|s| s.part = Some(0.4));
    h.run_steps(2);
    h.get_by_label("Downloading game files");
    h.state().engine.set_supply(|s| s.bar = false);
    h.run_steps(2);
    assert!(h.query_by_label("Downloading game files").is_none());
    h.get_by_label("Try again");
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_clip_of_a_recording_is_not_made_without_the_games_files() {
    let (mut h, dir) = recording("clip");
    h.get_by_label("Clip").click();
    until(&mut h, "the encoders", |a| a.enc.is_some());
    if !h.state().no_ffmpeg() {
        h.get_by_label("Export").click();
        until(&mut h, "the export", |a| !a.clip.busy && !a.clip.err.is_empty());
        assert_eq!(h.state().clip.err, "Download failed");
        h.run_steps(2);
        // that's the export's button: there's only one
        h.get_by_label("Try again");
    }
    // the clip stays as it was when the recording's own files are tried again
    h.state_mut().clip.s = 0.5;
    h.state_mut().game_files_again();
    until(&mut h, "the failure", |a| a.ready() && a.engine.supply().failed);
    assert!((h.state().clip.s - 0.5).abs() < 1e-6 && h.state().open == Open::Clip);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recording_that_cant_be_drawn_any_more_says_so() {
    let (mut h, dir) = recording("broken");
    until(&mut h, "playback", |a| a.shown_t() > 0.3);
    h.state().engine.set_supply(|s| s.broken = true);
    until(&mut h, "the error", |a| a.error);
    assert_eq!(h.state().engine.error().as_deref(), Some("broken"));
    assert!(!h.state().playing && !h.state().ready());
    // nothing waits for it
    h.state().engine.seek(1.0);
    until(&mut h, "the seek", |a| !a.engine.seeking());
    h.state_mut().load(0, false);
    until(&mut h, "the recording again", |a| a.ready() && !a.error);
    // the same when it's paused, and drawn from another side
    h.state().engine.set_supply(|s| s.broken = true);
    h.state().engine.look(|v| v.camera.yaw += 100.0);
    until(&mut h, "the error again", |a| a.error);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recording_thats_cut_off_plays_up_to_there() {
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-cut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("cut.e4d");
    let whole = crate::e4d::read::tests::file(4, &[]);
    std::fs::write(&file, &whole[..whole.len() - 10]).unwrap();
    let mut h = stage();
    h.state_mut().open_path(&file.to_string_lossy());
    until(&mut h, "the recording", |a| a.ready() && a.starting.is_none());
    assert!((h.state().dur() - 3.5).abs() < 0.01, "{}", h.state().dur());
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_damaged_recording_says_so() {
    let dir = std::env::temp_dir().join(format!("radplayer-e4d-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad.e4d");
    std::fs::write(&file, [0x1f, 0x8b, 8, 0, 1, 2, 3]).unwrap();
    let mut h = stage();
    h.state_mut().open_path(&file.to_string_lossy());
    until(&mut h, "the error", |a| a.error);
    assert!(h.state().engine.error().is_some_and(|e| e.starts_with("The recording can't be read")));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}
