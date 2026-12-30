//! The interface run without a window: buttons are found by their names and clicked, and what the
//! app does is checked. Only the silent test videos play, with the volume at zero.

use super::{draw, style};
use crate::app::{App, Drag, Open, Page, Req};
use crate::clip::Format;
use crate::engine::Engine;
use crate::gpu::Gpu;
use crate::logic::clip as lc;
use crate::logic::keys::Action;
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
    let (mut h, dir) = recording("plays");
    assert!(h.state().playing && (h.state().dur() - 4.0).abs() < 0.01, "{}", h.state().dur());
    until(&mut h, "playback", |a| a.shown_t() > 0.3);
    h.state_mut().set_playing(false);
    h.state_mut().seek_to(2.0);
    until(&mut h, "the seek", |a| !a.engine.seeking());
    assert!((h.state().shown_t() - 2.0).abs() < 0.02, "{}", h.state().shown_t());
    let t = h.state().shown_t();
    // steps go to the game's ticks, which are half a second apart in it
    let mut go = |by, to: f64| {
        h.state_mut().step(by);
        until(&mut h, "a step", |a| !a.engine.seeking() && (a.engine.now().t - to).abs() < 0.002);
        assert!(!h.state().playing && (h.state().shown_t() - to).abs() < 0.002);
    };
    go(1, t + 0.5);
    go(-1, t);
    go(-1, t - 0.5);
    go(-3, 0.0);
    go(-1, 0.0);
    h.state_mut().seek_to(1.7);
    until(&mut h, "a time between ticks", |a| !a.engine.seeking());
    h.state_mut().step(-1);
    // partway through the tick at 1.5
    until(&mut h, "the tick before", |a| !a.engine.seeking() && (a.engine.now().t - 1.0).abs() < 0.002);
    h.state_mut().seek_to(0.2);
    until(&mut h, "the first tick", |a| !a.engine.seeking());
    h.state_mut().step(-1);
    until(&mut h, "its start", |a| !a.engine.seeking() && a.engine.now().t < 0.002);
    h.state_mut().seek_to(3.9);
    until(&mut h, "the end", |a| !a.engine.seeking());
    h.state_mut().step(1);
    h.run_steps(3);
    assert!((h.state().shown_t() - 3.9).abs() < 0.02, "there's no tick after it");
    // a clip's steps stay in it
    h.state_mut().show(Open::Clip);
    h.state_mut().clip.s = 1.2;
    h.state_mut().seek_to(1.5);
    until(&mut h, "the clip", |a| !a.engine.seeking());
    h.state_mut().step(-1);
    h.run_steps(3);
    assert!((h.state().shown_t() - 1.5).abs() < 0.002);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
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
    // that turned the switch on
    setting(&mut h, "Free camera");
    assert_eq!(h.state().free_camera(), Some(false));
    setting(&mut h, "Free camera");
    assert_eq!(h.state().free_camera(), Some(true));
    // from where the recorded one is again
    let v = h.state().engine.view();
    assert!(v.camera.yaw < 1e-6 && (v.camera.pitch - 200.0).abs() < 1e-6 && (v.camera.zoom - 610.0).abs() < 1.0, "{:?}", v.camera);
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
    setting(&mut h, "Free camera");
    assert_eq!((h.state().free_camera(), h.state().engine.view().loose), (Some(false), None));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// One of the game's ticks as the file has it, read apart from the app's own code: when, and everyone's
/// tile, plane, orientation and animation.
struct RawTick {
    t: f64,
    all: std::collections::HashMap<String, [i64; 5]>,
}

fn raw_ticks(path: &str) -> Vec<RawTick> {
    use std::io::BufRead;
    let file = std::io::BufReader::new(flate2::read::MultiGzDecoder::new(std::fs::File::open(path).unwrap()));
    let mut out: Vec<RawTick> = vec![];
    // a recording that was cut off ends in the middle
    for line in file.split(b'\n').map_while(Result::ok) {
        let Ok(r) = serde_json::from_slice::<serde_json::Value>(&line) else { continue };
        let (Some(kind), Some(t)) = (r["type"].as_str(), r["elapsed_s"].as_f64()) else { continue };
        if !["player.position", "osrs.poses"].contains(&kind) {
            continue;
        }
        if out.last().is_none_or(|o| (o.t - t).abs() > 1e-9) {
            out.push(RawTick { t, all: std::collections::HashMap::new() });
        }
        let all = &mut out.last_mut().unwrap().all;
        let p = &r["payload"];
        if kind == "player.position" {
            let o = &p["osrs"];
            let n = [&o["world_x"], &o["world_y"], &p["plane"], &o["orientation"], &o["animation"]];
            all.insert("player".into(), n.map(|v| v.as_i64().unwrap()));
        } else {
            for e in p["poses"].as_array().unwrap() {
                all.insert(e[0].as_str().unwrap().into(), [1, 2, 3, 5, 6].map(|i| e[i].as_i64().unwrap()));
            }
        }
    }
    out
}

/// Steps through real recordings by the app's own buttons' code, there and back, and compares each stop
/// with the file. `RADCLIP_E4D` has them, with `;` between.
#[test]
#[ignore = "needs recordings, and downloads from the archive"]
fn real_recordings_step_tick_by_tick() {
    let mut wrong = 0;
    for (n, path) in std::env::var("RADCLIP_E4D").unwrap().split(';').enumerate() {
        let raw = raw_ticks(path);
        let mut h = stage();
        h.state_mut().open_path(path);
        until(&mut h, "the recording", |a| a.ready() && a.starting.is_none() && !a.engine.supply().loading);
        h.state_mut().set_playing(false);
        h.state_mut().seek_to(0.0);
        until(&mut h, "the start", |a| !a.engine.seeking() && !a.engine.supply().loading);
        let last = h.state().dur() - 1.0 / crate::e4d::FPS;
        let stops = raw.iter().filter(|r| r.t <= last).count();
        let step = |h: &mut Harness<'_, App>, by: i32| {
            let from = h.state().engine.now().t;
            h.state_mut().step(by);
            let t = Instant::now();
            while h.state().engine.seeking() || h.state().engine.supply().loading {
                assert!(t.elapsed() < Duration::from_secs(20), "a step");
                std::thread::sleep(Duration::from_millis(1));
            }
            h.step();
            h.state().engine.now().t - from
        };
        // which tick is shown: the one that starts at it or up to a frame before
        let at = |t: f64| raw.iter().rposition(|r| r.t <= t + 1e-4).unwrap_or(0);
        let picture = |h: &Harness<'_, App>| {
            // some of its dots are enough
            h.state().engine.pixels().as_chunks::<4>().0.iter().step_by(7).copied().collect::<Vec<[u8; 4]>>()
        };
        // a card's smoothing of edges isn't the same every time, given the same scene
        let same = |a: &[[u8; 4]], b: &[[u8; 4]]| {
            let far = |(a, b): &(&[u8; 4], &[u8; 4])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24);
            a.len() == b.len() && a.iter().zip(b).filter(far).count() <= 8
        };
        let (mut people, mut off_tile, mut turned, mut other, mut gone) = (0, 0, 0, 0, 0);
        let mut check = |h: &Harness<'_, App>, k: usize| {
            let (who, _) = h.state().engine.who();
            let me = raw[k].all["player"];
            let near = |a: &[i64; 5]| (a[0] - me[0]).abs() <= 32 && (a[1] - me[1]).abs() <= 32 && a[2] == me[2];
            for (name, a) in raw[k].all.iter().filter(|(_, a)| near(a)) {
                people += 1;
                let Some((_, s)) = who.iter().find(|w| w.0 == *name) else {
                    gone += 1;
                    continue;
                };
                off_tile += usize::from((s.x - 0.5, s.y - 0.5) != (a[0] as f64, a[1] as f64));
                turned += usize::from(i64::from(s.orientation) != a[3]);
                other += usize::from(i64::from(s.animation) != a[4]);
            }
        };
        let mut there = vec![];
        let mut doubled = 0;
        h.state_mut().step(-1);
        h.run_steps(2);
        h.state_mut().step(1);
        until(&mut h, "the first step", |a| !a.engine.seeking());
        step(&mut h, -1);
        loop {
            let t = h.state().engine.now().t;
            let k = at(t);
            doubled += usize::from(there.last().is_some_and(|l: &(usize, Vec<[u8; 4]>)| l.0 == k));
            check(&h, k);
            there.push((k, picture(&h)));
            if step(&mut h, 1) <= 0.0 {
                break;
            }
        }
        let skipped = (0..stops).filter(|k| !there.iter().any(|t| t.0 == *k)).count();
        // the last press found nowhere to go
        let mut back = vec![there.last().unwrap().clone()];
        while step(&mut h, -1) < 0.0 {
            let k = at(h.state().engine.now().t);
            check(&h, k);
            back.push((k, picture(&h)));
        }
        back.reverse();
        let differ = there.iter().zip(&back).filter(|(a, b)| a.0 != b.0 || !same(&a.1, &b.1)).count() + there.len().abs_diff(back.len());

        // from between ticks, after a seek and after playing
        let (mut from_seek, mut from_play, mut tried) = (0, 0, 0);
        let every = (stops / 12).max(1);
        for k in (1..stops.saturating_sub(2)).step_by(every) {
            for by in [1, -1] {
                let to = (k as i32 + by) as usize;
                for part in [0.0, 0.1, 0.5, 0.9] {
                    tried += 1;
                    h.state_mut().seek_to(raw[k].t + 0.017 + (raw[k + 1].t - raw[k].t - 0.034) * part);
                    until(&mut h, "a seek", |a| !a.engine.seeking() && !a.engine.supply().loading);
                    step(&mut h, by);
                    from_seek += usize::from(at(h.state().engine.now().t) != to);
                }
                h.state_mut().seek_to(raw[k].t + 0.1);
                until(&mut h, "a seek", |a| !a.engine.seeking() && !a.engine.supply().loading);
                h.state_mut().set_playing(true);
                std::thread::sleep(Duration::from_millis(150));
                h.step();
                h.state_mut().set_playing(false);
                std::thread::sleep(Duration::from_millis(50));
                h.step();
                let was = at(h.state().engine.now().t);
                step(&mut h, by);
                let now = at(h.state().engine.now().t);
                from_play += usize::from(now as i64 - was as i64 != i64::from(by));
            }
        }
        // the camera is as far from where the player stands as it was from where they were drawn
        let (mut slid, mut unshifted) = (0f64, 0f64);
        for k in (1..stops.saturating_sub(1)).step_by((stops / 40).max(1)) {
            h.state_mut().seek_to(raw[k].t - 0.1);
            until(&mut h, "a seek", |a| !a.engine.seeking() && !a.engine.supply().loading);
            step(&mut h, 1);
            let stop = h.state().engine.now().t;
            let still = h.state().engine.who();
            h.state_mut().seek_to(stop);
            until(&mut h, "a seek", |a| !a.engine.seeking() && !a.engine.supply().loading);
            assert!((h.state().engine.now().t - stop).abs() < 1e-6);
            let moving = h.state().engine.who();
            let me = |w: &crate::e4d::Who| w.0.iter().find(|p| p.0 == "player").map(|p| [p.1.x, p.1.y]);
            if let (Some(a), Some(b), Some(p), Some(q)) = (still.1, moving.1, me(&still), me(&moving)) {
                for i in 0..2 {
                    slid = slid.max(((a[i] - p[i]) - (b[i] - q[i])).abs());
                    unshifted = unshifted.max((p[i] - q[i]).abs());
                }
            }
        }
        println!("{n}: the camera slides {slid:.4} tiles against the player, who is drawn up to {unshifted:.2} tiles from their tile");
        println!(
            "{n}: {} ticks in the file, {stops} before the last frame; {} stops there, {} back, {skipped} skipped, {doubled} doubled; \
             {people} people: {gone} missing, {off_tile} off their tile, {turned} turned otherwise, {other} with another animation; \
             {differ} pictures differ on the way back; between ticks {from_seek} of {tried} wrong, after playing {from_play} of {}",
            raw.len(),
            there.len(),
            back.len(),
            tried / 4,
        );
        wrong += usize::from(slid > 0.01) + skipped + doubled + gone + off_tile + turned + other + differ + from_seek + from_play;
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
    // it has no camera of the game's
    assert!(h.query_by_label("Free camera").is_none());
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
    // without any of it, or with an ordinary video, there's nothing to switch
    let (mut h, dir) = recording("no-interface");
    h.state_mut().show(Open::Settings);
    h.run_steps(2);
    h.get_by_label("Always on top");
    for name in ["Free camera", "Game interface", "Mouse clicks", "Roofs"] {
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
    h.state().engine.seek_tick(1.0);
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
