//! What the game's configuration says things look like: scenery, creatures, items, parts of a player and
//! effects.
//!
//! The numbers that say which field comes next follow RuneLite's cache loaders and 3D Recorder's
//! Definitions.java (see THIRD-PARTY-NOTICES.txt). One that isn't known fails the definition: what comes
//! after it can't be told apart.

use super::bytes::{Bad, Bytes, Res, check};

/// The groups of the configuration archive, each with a file per thing.
pub const UNDER: u32 = 1;
pub const KIT: u32 = 3;
pub const FLOOR: u32 = 4;
pub const OBJECT: u32 = 6;
pub const NPC: u32 = 9;
pub const ITEM: u32 = 10;
pub const SEQUENCE: u32 = 12;
pub const SPOT: u32 = 13;
pub const HITSPLAT: u32 = 32;
pub const BAR: u32 = 33;
pub const SIGN: u32 = 35;

/// Colours and textures changed on a model.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Paint {
    pub colours: Vec<(u16, u16)>,
    pub textures: Vec<(u16, u16)>,
    /// one colour for all of it
    pub all: Option<u16>,
}

/// How thick a wall is that doesn't say.
pub const THICK: i32 = 16;

#[derive(Clone, Default, Debug)]
pub struct ObjectDef {
    pub paint: Paint,
    pub models: Vec<u32>,
    /// the kind of scenery each model is for, or empty if they're all for things on the ground
    pub kinds: Vec<i32>,
    /// looks like another, by something only the game knows: the recording gives that one instead
    pub varies: bool,
    pub mirrored: bool,
    pub contoured: bool,
    /// makes no shade
    pub bright: bool,
    pub size: (i32, i32),
    pub animation: i32,
    /// what stands for it on the minimap: a picture on the ground and a sign over it, or -1
    pub scene: i32,
    pub sign: i32,
    /// it can be used, which the minimap has walls in red for
    pub used: bool,
    pub ambient: i32,
    pub contrast: i32,
    pub scale: [i32; 3],
    pub offset: [i32; 3],
    /// how thick it is as a wall, which moves what hangs on it
    pub thick: i32,
    /// what's dropped on it lies on top
    pub table: bool,
}

/// A creature or an effect.
#[derive(Clone, Default, Debug)]
pub struct FigureDef {
    pub name: String,
    pub paint: Paint,
    pub models: Vec<u32>,
    pub ambient: i32,
    pub contrast: i32,
    /// out of 128
    pub width: i32,
    pub height: i32,
    /// tiles a creature takes along a side
    pub size: i32,
    /// a creature drawn instead of other players on its tile
    pub first: bool,
    /// a creature that isn't on the minimap
    pub unlisted: bool,
    /// an effect's own animation, and how it's turned in degrees
    pub animation: i32,
    pub turned: i32,
}

#[derive(Clone, Default, Debug)]
pub struct ItemDef {
    pub paint: Paint,
    pub model: i32,
    /// what's worn, and how much lower than it's made
    pub male: [i32; 3],
    pub female: [i32; 3],
    pub male_offset: i32,
    pub female_offset: i32,
    /// what it looks like as a pile of at least so many
    pub piles: Vec<(i32, i32)>,
    pub scale: [i32; 3],
    pub ambient: i32,
    pub contrast: i32,
    /// how its picture is taken: from how far, turned how (pitch, yaw and roll), and moved right and down
    pub zoom: i32,
    pub turned: [i32; 3],
    pub moved: [i32; 2],
    /// its number shows even if there's one
    pub stacks: bool,
    /// what it costs in the game's shops
    pub price: i32,
    /// a note, something bought back and a placeholder: of which item, and which looks like it (or -1)
    pub note: [i32; 2],
    pub bought: [i32; 2],
    pub placeholder: [i32; 2],
}

/// How damage looks.
#[derive(Clone, Debug)]
pub struct HitDef {
    /// the sprite behind the number, and the font, or -1
    pub back: i32,
    pub font: i32,
    pub colour: i32,
    /// with `%1` for the damage, and how much lower than usual it is
    pub text: String,
    pub lower: i32,
    /// looks like another, by one of the game's settings: the last is for any other value
    pub varies: Option<(i32, Vec<i32>)>,
}

/// The sprites of a health bar, full and empty.
#[derive(Clone, Debug)]
pub struct BarDef {
    pub front: i32,
    pub back: i32,
}

/// The number of a sprite or a font, or -1.
fn picture(b: &mut Bytes) -> Res<i32> {
    b.big_smart().map(|n| if n == 0x7fff { -1 } else { n })
}

pub fn hitsplat(data: &[u8]) -> Res<HitDef> {
    let mut b = Bytes::new(data);
    let mut d = HitDef { back: -1, font: -1, colour: 0xff_ffff, text: String::new(), lower: 0, varies: None };
    loop {
        match b.u8()? {
            0 => return Ok(d),
            1 => d.font = picture(&mut b)?,
            2 => d.colour = b.u24()?,
            // sprites beside the one behind the number, which none have
            3 | 4 | 6 => drop(picture(&mut b)?),
            5 => d.back = picture(&mut b)?,
            // how it moves and for how long: the recording says when it goes
            7 | 9 | 10 | 14 => b.skip(2)?,
            8 => {
                b.skip(1)?;
                d.text = b.text()?;
            }
            11 => {}
            12 => b.skip(1)?,
            13 => d.lower = b.i16()?,
            op @ (17 | 18) => {
                let setting = b.u16()?;
                b.skip(2)?;
                let id = |b: &mut Bytes| b.u16().map(|n| if n == 0xffff { -1 } else { n });
                let other = if op == 18 { id(&mut b)? } else { -1 };
                let n = b.u8()? + 1;
                let mut kinds = (0..n).map(|_| id(&mut b)).collect::<Res<Vec<_>>>()?;
                kinds.push(other);
                d.varies = Some((setting, kinds));
            }
            _ => return Err(Bad("an unknown field of a hit")),
        }
    }
}

pub fn bar(data: &[u8]) -> Res<BarDef> {
    let mut b = Bytes::new(data);
    let mut d = BarDef { front: -1, back: -1 };
    loop {
        match b.u8()? {
            0 => return Ok(d),
            1 | 5 | 11 => b.skip(2)?,
            2 | 3 | 6 | 14 | 15 => b.skip(1)?,
            4 => {}
            7 => d.front = picture(&mut b)?,
            8 => d.back = picture(&mut b)?,
            _ => return Err(Bad("an unknown field of a health bar")),
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct KitDef {
    pub paint: Paint,
    pub models: Vec<u32>,
}

/// An animation: frames shown for so long each, or a set of curves.
#[derive(Clone, Default, Debug)]
pub struct Sequence {
    pub frames: Vec<u32>,
    pub lengths: Vec<i32>,
    /// how many frames from the end to go back to
    pub step: i32,
    /// items it puts in someone's hands: 512 and up, or 256 and up for a body part, 0 for nothing, or -1
    pub weapon: i32,
    pub shield: i32,
    /// the parts of the body left to how someone stands or walks
    pub left_out: Vec<u8>,
    pub curves: Option<u32>,
    pub start: i32,
    pub end: i32,
    pub curves_left_out: Vec<u8>,
}

/// Reads the next field's number, taking the changes of colour every definition can have.
fn next(b: &mut Bytes, paint: &mut Paint) -> Res<i32> {
    loop {
        let op = b.u8()?;
        if op != 40 && op != 41 {
            return Ok(op);
        }
        let list = (0..b.u8()?).map(|_| Ok((b.u16()? as u16, b.u16()? as u16))).collect::<Res<_>>()?;
        if op == 40 {
            paint.colours = list;
        } else {
            paint.textures = list;
        }
    }
}

/// As `next`, for things with a name, and actions numbered from `action`.
fn next_named(b: &mut Bytes, paint: &mut Paint, used: &mut bool, action: i32, all: i32) -> Res<i32> {
    loop {
        match next(b, paint)? {
            30..=34 => *used |= !b.text()?.eq_ignore_ascii_case("hidden"),
            249 => {
                for _ in 0..b.u8()? {
                    let kind = b.u8()?;
                    b.skip(3)?;
                    match kind {
                        1 => b.skip_text()?,
                        2 => b.skip(8)?,
                        _ => b.skip(4)?,
                    }
                }
            }
            op if op == all => paint.all = Some(b.u16()? as u16),
            op if op >= action && op < action + 3 => {
                b.skip([2, 13, 15][(op - action) as usize])?;
                b.skip_text()?;
            }
            op => return Ok(op),
        }
    }
}

fn model(b: &mut Bytes, wide: bool) -> Res<i32> {
    if wide { b.i32() } else { b.u16() }
}

fn models(b: &mut Bytes, wide: bool) -> Res<Vec<u32>> {
    (0..b.u8()?).map(|_| model(b, wide).map(|m| m as u32)).collect()
}

/// Which other thing something becomes, by a variable of the game.
fn skip_changes(b: &mut Bytes, width: usize, fallback: bool) -> Res<()> {
    b.skip(4 + if fallback { width } else { 0 })?;
    let n = b.u8()? as usize + 1;
    b.skip(n * width)
}

pub fn object(data: &[u8]) -> Res<ObjectDef> {
    let mut b = Bytes::new(data);
    let mut d = ObjectDef { size: (1, 1), animation: -1, scene: -1, sign: -1, scale: [128; 3], thick: THICK, ..ObjectDef::default() };
    // if it doesn't say, things with actions can be used, and those only for the ground
    let (mut says, mut acts) = (None, false);
    // and things in the way have what's dropped on top
    let (mut holds, mut blocks) = (None, true);
    loop {
        match next_named(&mut b, &mut d.paint, &mut acts, 100, 42)? {
            2 => b.skip_text()?,
            0 => {
                let thing = !d.models.is_empty() && d.kinds.first().is_none_or(|k| *k == 10);
                d.used = says.unwrap_or(thing || acts);
                d.table = holds.unwrap_or(blocks);
                return Ok(d);
            }
            19 => says = Some(b.u8()? == 1),
            op @ (1 | 5 | 6 | 7) => {
                let count = b.u8()?;
                let (kinds, wide) = (op == 1 || op == 6, op >= 6);
                // a second list has simpler ones, for the game's low detail
                let more = !d.models.is_empty();
                for _ in 0..count {
                    let one = model(&mut b, wide)? as u32;
                    let kind = if kinds { Some(b.u8()?) } else { None };
                    if !more {
                        d.models.push(one);
                        d.kinds.extend(kind);
                    }
                }
            }
            14 => d.size.0 = b.u8()?,
            15 => d.size.1 = b.u8()?,
            17 => blocks = false,
            27 => blocks = true,
            75 => holds = Some(b.u8()? == 1),
            18 | 22 | 23 | 73 | 74 | 89 | 90 | 94 => {}
            28 => d.thick = b.u8()?,
            69 | 81 | 91 | 95 | 96 => b.skip(1)?,
            21 => d.contoured = true,
            64 => d.bright = true,
            24 => d.animation = Some(b.u16()?).filter(|a| *a != 0xffff).unwrap_or(-1),
            29 => d.ambient = b.i8()?,
            39 => d.contrast = b.i8()? * 25,
            61 => b.skip(2)?,
            68 => d.scene = b.u16()?,
            82 => d.sign = b.u16()?,
            62 => d.mirrored = true,
            65 => d.scale[0] = b.u16()?,
            66 => d.scale[1] = b.u16()?,
            67 => d.scale[2] = b.u16()?,
            op @ 70..=72 => d.offset[(op - 70) as usize] = b.i16()?,
            op @ (77 | 92 | 97 | 98) => {
                skip_changes(&mut b, if op >= 97 { 3 } else { 2 }, op == 92 || op == 98)?;
                d.varies = true;
            }
            78 => b.skip(4)?,
            79 => {
                b.skip(6)?;
                let n = b.u8()? as usize;
                b.skip(2 * n)?;
            }
            93 => b.skip(6)?,
            _ => return Err(Bad("an unknown field of an object")),
        }
    }
}

fn figure() -> FigureDef {
    FigureDef { width: 128, height: 128, size: 1, animation: -1, ..FigureDef::default() }
}

pub fn spot(data: &[u8]) -> Res<FigureDef> {
    let mut b = Bytes::new(data);
    let mut d = figure();
    loop {
        match next(&mut b, &mut d.paint)? {
            0 => return Ok(d),
            op @ (1 | 3) => d.models = vec![model(&mut b, op == 3)? as u32],
            2 => d.animation = b.u16()?,
            4 => d.width = b.u16()?,
            5 => d.height = b.u16()?,
            6 => d.turned = b.u16()?,
            7 => d.ambient = b.u8()?,
            8 => d.contrast = b.u8()?,
            10 => {}
            _ => return Err(Bad("an unknown field of an effect")),
        }
    }
}

/// What's laid over the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    colour: i32,
    /// the colour it has on the minimap instead
    other: Option<i32>,
    /// its texture, or -1
    pub texture: i32,
}

impl Default for Floor {
    fn default() -> Self {
        Self { colour: 0, other: None, texture: -1 }
    }
}

impl Floor {
    /// Its colour, unless it isn't drawn.
    pub fn colour(&self) -> Option<i32> {
        Some(self.colour).filter(|c| *c != 0xff_00ff)
    }

    /// The colour it has on the minimap, if it has one of its own there.
    pub fn mapped(&self) -> Option<i32> {
        self.other.or(self.colour().filter(|_| self.texture < 0))
    }
}

/// Reads the colour of plain ground.
pub fn under(data: &[u8]) -> Res<i32> {
    let mut b = Bytes::new(data);
    let mut colour = 0;
    loop {
        match b.u8()? {
            0 => return Ok(colour),
            1 => colour = b.u24()?,
            _ => return Err(Bad("an unknown field of the ground")),
        }
    }
}

pub fn floor(data: &[u8]) -> Res<Floor> {
    let mut b = Bytes::new(data);
    let mut d = Floor::default();
    loop {
        match b.u8()? {
            0 => return Ok(d),
            1 => d.colour = b.u24()?,
            2 => d.texture = b.u8()?,
            3 => d.texture = Some(b.u16()?).filter(|t| *t != 0xffff).unwrap_or(-1),
            5 | 8 | 10 | 12 => {}
            6 => b.skip_text()?,
            7 => d.other = Some(b.u24()?),
            9 | 15 => b.skip(2)?,
            11 | 14 | 16 => b.skip(1)?,
            13 => b.skip(3)?,
            _ => return Err(Bad("an unknown field of a floor")),
        }
    }
}

/// Reads the sprite a sign of the minimap has, if it's shown there.
pub fn sign(data: &[u8]) -> Res<Option<i32>> {
    let mut b = Bytes::new(data);
    let (mut sprite, mut shown) = (-1, false);
    loop {
        match b.u8()? {
            1 => sprite = b.big_smart()?,
            7 => shown = b.u8()? & 2 != 0,
            2 | 18 | 25 => _ = b.big_smart()?,
            3 | 10..=14 | 17 => b.skip_text()?,
            4 | 5 | 23 => b.skip(3)?,
            6 | 8 | 28..=30 => b.skip(1)?,
            9 | 20 => b.skip(12)?,
            15 => {
                let n = b.u8()? as usize;
                b.skip(4 * n + 4)?;
                let m = b.u8()? as usize;
                b.skip(4 * m + n)?;
            }
            16 => {}
            19 => b.skip(2)?,
            21 | 22 | 24 => b.skip(4)?,
            _ => return Ok(Some(sprite).filter(|s| shown && *s >= 0)),
        }
    }
}

pub fn npc(data: &[u8]) -> Res<FigureDef> {
    let mut b = Bytes::new(data);
    let mut d = figure();
    loop {
        match next_named(&mut b, &mut d.paint, &mut false, 251, 42)? {
            0 => return Ok(d),
            op @ (1 | 61) => d.models = models(&mut b, op == 61)?,
            2 => d.name = b.text()?,
            12 => d.size = b.u8()?.max(1),
            13..=16 | 18 | 74..=79 | 95 | 103 | 114 | 116 | 124 | 126 | 146 => b.skip(2)?,
            17 | 115 | 117 => b.skip(8)?,
            op @ (60 | 62) => {
                let n = b.u8()? as usize;
                b.skip(n * if op == 60 { 2 } else { 4 })?;
            }
            99 | 111 => d.first = true,
            93 | 107 => d.unlisted = true,
            109 | 122 | 123 | 129 | 130 | 145 | 147 => {}
            97 => d.width = b.u16()?,
            98 => d.height = b.u16()?,
            100 => d.ambient = b.i8()?,
            101 => d.contrast = b.i8()? * 5,
            102 => {
                let mut icons = b.u8()?;
                while icons != 0 {
                    if icons & 1 != 0 {
                        b.big_smart()?;
                        if b.u8()? >= 128 {
                            b.skip(1)?;
                        }
                    }
                    icons >>= 1;
                }
            }
            op @ (106 | 118) => skip_changes(&mut b, 2, op == 118)?,
            _ => return Err(Bad("an unknown field of a creature")),
        }
    }
}

pub fn item(data: &[u8]) -> Res<ItemDef> {
    let mut b = Bytes::new(data);
    let mut d = ItemDef { model: -1, male: [-1; 3], female: [-1; 3], scale: [128; 3], zoom: 2000, price: 1, ..ItemDef::default() };
    (d.note, d.bought, d.placeholder) = ([-1; 2], [-1; 2], [-1; 2]);
    let signed = |v: i32| if v > 32_767 { v - 65_536 } else { v };
    loop {
        match next_named(&mut b, &mut d.paint, &mut false, 200, 99)? {
            0 => return Ok(d),
            op @ (1 | 44) => d.model = model(&mut b, op == 44)?,
            4 => d.zoom = b.u16()?,
            op @ (5 | 6) => d.turned[op as usize - 5] = b.u16()?,
            op @ (7 | 8) => d.moved[op as usize - 7] = signed(b.u16()?),
            95 => d.turned[2] = b.u16()?,
            op @ (97 | 98) => d.note[op as usize - 97] = b.u16()?,
            op @ (139 | 140) => d.bought[op as usize - 139] = b.u16()?,
            op @ (148 | 149) => d.placeholder[op as usize - 148] = b.u16()?,
            75 | 90..=94 => b.skip(2)?,
            2 | 3 | 9 | 35..=39 => b.skip_text()?,
            11 => d.stacks = true,
            15 | 16 | 65 | 160 | 251 => {}
            12 => d.price = b.i32()?,
            51..=54 => b.skip(4)?,
            13 | 14 | 27 | 42 | 115 => b.skip(1)?,
            op @ (23 | 45) => (d.male[0], d.male_offset) = (model(&mut b, op == 45)?, b.u8()?),
            op @ (24 | 46) => d.male[1] = model(&mut b, op == 46)?,
            op @ (25 | 48) => (d.female[0], d.female_offset) = (model(&mut b, op == 48)?, b.u8()?),
            op @ (26 | 49) => d.female[1] = model(&mut b, op == 49)?,
            43 => {
                b.skip(1)?;
                while b.u8()? != 0 {
                    b.skip_text()?;
                }
            }
            op @ (47 | 78) => d.male[2] = model(&mut b, op == 47)?,
            op @ (50 | 79) => d.female[2] = model(&mut b, op == 50)?,
            100..=109 => {
                let (id, count) = (b.u16()?, b.u16()?);
                d.piles.push((id, count));
            }
            op @ 110..=112 => d.scale[(op - 110) as usize] = b.u16()?,
            113 => d.ambient = b.i8()?,
            114 => d.contrast = b.i8()? * 5,
            161 => {
                let n = b.u16()? as usize;
                b.skip(2 * n)?;
            }
            _ => return Err(Bad("an unknown field of an item")),
        }
    }
}

impl ItemDef {
    /// The item a pile of `quantity` looks like, if not this one.
    pub fn pile(&self, quantity: i32) -> Option<i32> {
        let mut reached = self.piles.iter().filter(|(_, n)| quantity > 1 && *n > 0 && quantity >= *n);
        reached.next_back().map(|(id, _)| *id)
    }
}

pub fn kit(data: &[u8]) -> Res<KitDef> {
    let mut b = Bytes::new(data);
    let mut d = KitDef::default();
    loop {
        match next(&mut b, &mut d.paint)? {
            0 => return Ok(d),
            1 => b.skip(1)?,
            op @ (2 | 5) => d.models = models(&mut b, op == 5)?,
            3 => {}
            60..=69 => b.skip(2)?,
            70..=79 => b.skip(4)?,
            _ => return Err(Bad("an unknown field of a body part")),
        }
    }
}

pub fn sequence(data: &[u8]) -> Res<Sequence> {
    let mut b = Bytes::new(data);
    let mut d = Sequence { step: -1, weapon: -1, shield: -1, ..Sequence::default() };
    let bytes = |b: &mut Bytes| {
        let n = b.u8()? as usize;
        b.take(n).map(<[u8]>::to_vec)
    };
    loop {
        match b.u8()? {
            0 => return Ok(d),
            1 => {
                let n = b.u16()? as usize;
                check(n * 6 <= b.left(), "an animation's frames")?;
                d.lengths = (0..n).map(|_| b.u16()).collect::<Res<_>>()?;
                d.frames = (0..n).map(|_| b.u16().map(|f| f as u32)).collect::<Res<_>>()?;
                for f in &mut d.frames {
                    *f |= (b.u16()? as u32) << 16;
                }
            }
            2 => d.step = b.u16()?,
            3 => d.left_out = bytes(&mut b)?,
            4 | 19 => {}
            5 | 8..=11 | 16 => b.skip(1)?,
            6 => d.weapon = b.u16()?,
            7 => d.shield = b.u16()?,
            12 => {
                let n = b.u8()? as usize;
                b.skip(4 * n)?;
            }
            13 => d.curves = Some(b.i32()? as u32),
            14 => {
                // sounds, each with its frame
                let n = b.u16()? as usize;
                b.skip(8 * n)?;
            }
            15 => (d.start, d.end) = (b.u16()?, b.u16()?),
            17 => d.curves_left_out = bytes(&mut b)?,
            18 => b.skip_text()?,
            20 => b.skip(5)?,
            _ => return Err(Bad("an unknown field of an animation")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_with_two_models_for_different_kinds() {
        let data = [1, 2, 0, 5, 10, 0, 6, 22, 2, b'x', 0, 14, 3, 40, 1, 0, 1, 0, 2, 62, 70, 0xff, 0xff, 24, 0xff, 0xff, 0];
        let d = object(&data).unwrap();
        assert_eq!((d.models, d.kinds, d.size, d.animation), (vec![5, 6], vec![10, 22], (3, 1), -1));
        assert_eq!((d.paint.colours, d.mirrored, d.offset), (vec![(1, 2)], true, [-1, 0, 0]));
    }

    #[test]
    fn an_objects_first_models_are_the_ones_drawn() {
        for data in [&[6, 1, 0, 0, 0, 5, 12, 6, 2, 0, 0, 0, 6, 12, 0, 0, 0, 7, 13, 62, 0][..], &[1, 1, 0, 5, 12, 5, 1, 0, 6, 62, 0]] {
            let d = object(data).unwrap();
            assert_eq!((d.models, d.kinds, d.mirrored), (vec![5], vec![12], true), "the second list is for low detail");
        }
    }

    #[test]
    fn what_the_minimap_shows_of_things() {
        let d = object(&[68, 0, 7, 82, 1, 0, 0]).unwrap();
        assert_eq!((d.scene, d.sign, d.used), (7, 256, false));
        let used = |data: &[u8]| object(data).unwrap().used;
        // things can be used, and walls if they have an action or say so
        assert!(used(&[5, 1, 0, 5, 0]) && used(&[1, 1, 0, 5, 10, 0]) && !used(&[1, 1, 0, 5, 0, 0]));
        assert!(used(&[1, 1, 0, 5, 0, 30, b'O', 0, 0]) && !used(&[1, 1, 0, 5, 0, 30, b'H', b'i', b'd', b'd', b'e', b'n', 0, 0]));
        assert!(used(&[19, 1, 0]) && !used(&[5, 1, 0, 5, 19, 0, 0]));
        assert!(npc(&[93, 0]).unwrap().unlisted && npc(&[107, 0]).unwrap().unlisted && !npc(&[0]).unwrap().unlisted);
        assert_eq!(sign(&[19, 4, 101, 1, 5, 248, 8, 1, 7, 3, 0]).unwrap(), Some(0x5f8));
        assert_eq!(sign(&[1, 5, 248, 15, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 7, 1, 0]).unwrap(), None, "only on the world map");
        assert_eq!(floor(&[1, 0xff, 0, 0xff, 7, 1, 2, 3, 0]).unwrap().mapped(), Some(0x01_0203));
        assert_eq!((under(&[1, 1, 2, 3, 0]).unwrap(), under(&[2, 0]).is_err()), (0x01_0203, true));
        let own = |data: &[u8]| floor(data).unwrap().mapped();
        assert_eq!([own(&[1, 0xff, 0, 0xff, 0]), own(&[1, 9, 9, 9, 2, 1, 0]), own(&[1, 0, 0, 9, 5, 0])], [None, None, Some(9)]);
        assert!(floor(&[99]).is_err() && sign(&[1]).is_err());
    }

    #[test]
    fn an_unknown_field_or_an_early_end_fails() {
        assert!(object(&[250, 0]).is_err());
        assert!(npc(&[1, 2, 0]).is_err());
        assert!(item(&[3, b'a']).is_err());
        assert!(kit(&[]).is_err());
        assert!(sequence(&[1, 0xff, 0xff, 0]).is_err());
    }

    #[test]
    fn piles_look_different() {
        let d = item(&[1, 0, 9, 100, 0, 20, 0, 2, 101, 0, 21, 0, 5, 0]).unwrap();
        assert_eq!([1, 2, 4, 5, 1000].map(|n| d.pile(n)), [None, Some(20), Some(20), Some(21), Some(21)]);
    }

    #[test]
    fn an_animations_frames_have_both_halves() {
        let d = sequence(&[1, 0, 2, 0, 4, 0, 5, 0, 1, 0, 2, 0, 7, 0, 8, 3, 1, 6, 2, 0, 1, 0]).unwrap();
        assert_eq!((d.frames, d.lengths, d.left_out, d.step), (vec![0x7_0001, 0x8_0002], vec![4, 5], vec![6], 1));
    }
}
