//! What the game draws over people: hits, health bars, icons and what they say, and the health bar of a
//! boss at the top. Sizes and places are from embertide-blender (see THIRD-PARTY-NOTICES.txt).

use super::assets::Assets;
use super::cache::{Got, here};
use super::flat::{Anchor, Font, Piece, Sign};
use super::recording::{Boss, Hit, Sample};
use super::scene::Picture;
use std::sync::Arc;

const SMALL_FONT: i32 = 494;
pub const BOLD_FONT: i32 = 496;
const SKULLS: i32 = 439;
const PRAYERS: i32 = 440;
const SPEECH: i32 = 0xff_ff00;
/// Where hits shown at once are, from someone's middle.
const HIT_PLACES: [(i32, i32); 4] = [(0, 0), (0, 20), (-15, 10), (15, 10)];
/// From the middle of a hit to the bottom of its number.
const HIT_TEXT: i32 = 3;
/// How far over someone's head bars and icons start, in the game's units.
const GAP: f64 = 15.;
/// The height of an icon and the space under it.
const ICON: i32 = 25;
/// The green and red bars, by the steps they have: a recording doesn't say which one someone has, and
/// nearly everyone has one of these.
const BARS: [(i32, i32); 10] = [(40, 2), (50, 16), (60, 17), (70, 12), (80, 18), (90, 66), (100, 19), (120, 20), (140, 21), (160, 22)];
/// The settings a hit's look can depend on.
const TINT: i32 = 10_236;
const MAX_HIT: i32 = 14_196;

/// Someone, as far as what's over them goes.
pub struct Person<'a> {
    pub at: [f64; 3],
    pub sample: Sample,
    pub hits: Vec<&'a Hit>,
    pub says: Option<&'a str>,
    /// sprites and which of their pictures, from the lowest up
    pub icons: &'a [(i32, i32)],
}

/// The icons over someone: a skull, a prayer, and others by sprite.
pub fn icons(skull: i32, prayer: i32, others: &[(i32, i32)]) -> Vec<(i32, i32)> {
    [(SKULLS, skull), (PRAYERS, prayer)].iter().chain(others).copied().filter(|i| i.1 >= 0).collect()
}

fn put(out: &mut Picture, anchor: Anchor, pieces: Got<Vec<Piece>>) {
    match pieces {
        Got::Here(pieces) => out.signs.push(Sign { anchor, pieces }),
        Got::Later => out.partial = true,
        Got::Never => {}
    }
}

pub fn over(assets: &mut Assets, p: &Person, out: &mut Picture) {
    let tall = f64::from(p.sample.height);
    // what's over their head goes up from there
    let mut bottom = -2;
    let over = Anchor::Over(p.at, tall + GAP);
    if let Some((left, whole)) = p.sample.health {
        let bar = health(assets, left, whole).then(|(pieces, high)| {
            let from = bottom;
            bottom -= high + 2;
            Got::Here(pieces.into_iter().map(|p| moved(p, 0, from)).collect())
        });
        put(out, over, bar);
    }
    for (sprite, frame) in p.icons {
        let icon = assets.sprites(*sprite).then(|s| {
            let s = s.get(*frame as usize);
            s.map_or(Got::Never, |s| Got::Here(vec![Piece::new(s, -(s.size.0 / 2), bottom - s.size.1)]))
        });
        put(out, over, icon);
        bottom -= ICON;
    }
    if let Some(text) = p.says {
        let line = assets.font(BOLD_FONT).then(|f| Got::Here(centred(&f, text, 0, 0, SPEECH)));
        put(out, Anchor::Over(p.at, tall), line);
    }
    for h in &p.hits {
        let (x, y) = HIT_PLACES[h.place];
        let hit = hit(assets, h).then(|all| Got::Here(all.into_iter().map(|p| moved(p, x, y)).collect()));
        put(out, Anchor::Over(p.at, tall / 2.), hit);
    }
}

fn moved(mut p: Piece, x: i32, y: i32) -> Piece {
    let (x, y) = (x as f32, y as f32);
    p.at = [p.at[0] + x, p.at[1] + y];
    p.clip = p.clip.map(|c| [c[0] + x, c[1] + y, c[2] + x, c[3] + y]);
    p
}

fn centred(f: &Arc<Font>, text: &str, x: i32, y: i32, colour: i32) -> Vec<Piece> {
    let mut out = vec![];
    f.centred(&mut out, text, x, y, colour);
    out
}

pub fn hit(assets: &mut Assets, h: &Hit) -> Got<Vec<Piece>> {
    // older recordings don't say the kind: blue for nothing, or else red
    let id = if h.kind >= 0 { h.kind } else { [28, 26][usize::from(h.amount == 0)] };
    let mut kind = here!(assets.hitsplat(id));
    if let Some((setting, kinds)) = &kind.varies {
        let value = match *setting {
            TINT => h.no_tint,
            MAX_HIT => h.no_max,
            _ => 0,
        };
        let which = kinds.get(value.max(0) as usize).or(kinds.last()).copied().unwrap_or(-1);
        kind = here!(assets.hitsplat(which));
    }
    let back = here!(assets.sprites(kind.back));
    let Some(back) = back.first() else { return Got::Never };
    let font = here!(assets.font(if kind.font < 0 { SMALL_FONT } else { kind.font }));
    let mut out = vec![Piece::new(back, -(back.size.0 / 2), -(back.size.1 / 2))];
    let text = kind.text.replace("%1", &h.amount.to_string());
    out.extend(centred(&font, &text, 0, HIT_TEXT + kind.lower, kind.colour));
    Got::Here(out)
}

/// A health bar whose bottom is at 0, and its height.
pub fn health(assets: &mut Assets, left: i32, whole: i32) -> Got<(Vec<Piece>, i32)> {
    let id = BARS.iter().find(|b| b.0 == whole).map_or(0, |b| b.1);
    let bar = here!(assets.bar(id));
    let (front, back) = (here!(assets.sprites(bar.front)), here!(assets.sprites(bar.back)));
    let (Some(front), Some(back)) = (front.first(), back.first()) else { return Got::Never };
    let (w, h) = back.size;
    let filled = if left > 0 { (w * left.min(whole) / whole).max(1) } else { 0 };
    let x = -(w / 2);
    let clip = [x as f32, -h as f32, (x + filled) as f32, 0.];
    Got::Here((vec![Piece::new(back, x, -h), Piece::new(front, x, -h).clipped(clip)], h))
}

/// A boss's name and health at the top of the picture, laid out much like the game's.
pub fn boss(assets: &mut Assets, b: &Boss, out: &mut Picture) {
    const TOP: i32 = 26;
    const SIZE: (i32, i32) = (220, 18);
    let (w, h) = SIZE;
    let name = match assets.npc(b.npc) {
        Got::Here(d) => d.name.clone(),
        Got::Later => {
            out.partial = true;
            return;
        }
        Got::Never => String::new(),
    };
    let sign = assets.font(BOLD_FONT).then(|f| {
        let left = -w / 2;
        let filled = (f64::from(w) * f64::from(b.hp.clamp(0, b.max)) / f64::from(b.max)).round() as i32;
        let mut all = vec![
            Piece::area(left - 2, TOP - 2, w + 4, h + 4, 0x1a_1712),
            Piece::area(left, TOP, w, h, 0x66_0f10),
            Piece::area(left, TOP, filled, h, 0x00_9236),
        ];
        if name != "null" {
            f.centred(&mut all, &name, 0, TOP - 6, 0xff_981f);
        }
        f.centred(&mut all, &format!("{} / {}", b.hp, b.max), 0, TOP + 14, 0xff_ffff);
        Got::Here(all)
    });
    put(out, Anchor::Top, sign);
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::{Fake, later};
    use super::super::cache::{CONFIG, Cache, FONTS, SPRITES};
    use super::super::flat::tests::file;
    use super::super::read;
    use super::super::scene::Stage;
    use super::*;
    use serde_json::json;

    #[test]
    fn hits_bars_icons_and_words_go_over_people() {
        let mut fake = Fake::default();
        let (bold, small) = (BOLD_FONT as u16, SMALL_FONT as u16);
        let letters = file(256, 2, 2, [255; 3]);
        let sizes = [vec![4; 256], vec![9]].concat();
        fake.add(FONTS, &[(small, &[&sizes]), (bold, &[&sizes])]);
        let (back, red, green) = (file(1, 24, 22, [9; 3]), file(1, 30, 5, [255, 0, 0]), file(1, 30, 5, [0, 255, 0]));
        fake.add(
            SPRITES,
            &[(1, &[&back]), (2, &[&red]), (3, &[&green]), (440, &[&file(3, 20, 20, [1; 3])]), (small, &[&letters]), (bold, &[&letters])],
        );
        // the first looks like the second when tinting is off
        let (varies, hit) = ([17, 0x27, 0xfc, 0, 0, 1, 0xff, 0xff, 0, 1, 0], [5, 0, 1, 8, 0, b'%', b'1', 0, 0]);
        fake.add(CONFIG, &[(32, &[&varies, &hit]), (33, &[&[7, 0, 3, 8, 0, 2, 0]])]);
        let mut cache = Cache::new(fake);
        cache.wait = later();
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0.5, "payload": p});
        let pose = json!(["npc", 3201, 3200, 0, 0, 0, -1, -1, -1, null, -1, 0, 1, 180, 10, 30]);
        let rows = [
            row("osrs.poses", json!({"poses": [pose]})),
            row("osrs.hit", json!({"target": "npc", "amount": 12, "hitsplat_type": 0, "hitsplat_tint_disabled": 1})),
            row("osrs.head_icons", json!({"icons": [["npc", 2, -1]]})),
            row("osrs.boss_hp", json!({"shown": true, "npc_id": -1, "hp": 1, "max": 2})),
            json!({"type": "chat.message", "user_id": "npc", "elapsed_s": 0.5, "payload": {"text": "hi"}}),
        ];
        let rec = read::recording(&read::tests::file(2, &rows)[..], || true).unwrap();
        let mut stage = Stage::new(Arc::new(rec), Assets::new(cache));
        let p = stage.at(0.6);
        assert!(!p.partial);
        let seen: Vec<_> = p
            .signs
            .iter()
            .map(|s| {
                let up = if let Anchor::Over(_, up) = s.anchor { up } else { -1. };
                let last = s.pieces.last().unwrap();
                (up, s.pieces.len(), last.at, last.clip)
            })
            .collect();
        assert_eq!(
            seen,
            [
                // the bar with a third left, the prayer over it, what they say, and "12" over the hit
                (195., 2, [-15., -7.], Some([-15., -7., -5., -2.])),
                (195., 1, [-10., -29.], None),
                (180., 4, [0., -9.], None),
                (90., 5, [0., -6.], None),
                (-1., 13, [6., 31.], None),
            ]
        );
        assert!(stage.at(1.95).signs.len() < 5, "the hit has gone");
    }
}
