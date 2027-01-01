//! The keyboard shortcuts as data: which action each key does.

use crate::logic::range::Edge;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Toggle,
    SeekBy(f64),
    Volume(f64),
    Step(i32),
    /// a tick of the game in a recording
    Tick(i32),
    Rate(i32),
    Go(i32),
    Fullscreen,
    Mute,
    SeekFrac(f64),
    Info,
    Clip,
    /// subtitles on or off
    Subs,
    /// subtitles a size larger or smaller
    SubSize(i32),
    ClipSet(Edge),
    Escape,
    OnTop,
}

/// Keys that type nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Escape,
}

pub fn named(k: Key) -> Action {
    match k {
        Key::Left => Action::SeekBy(-5.0),
        Key::Right => Action::SeekBy(5.0),
        Key::Up => Action::Volume(0.05),
        Key::Down => Action::Volume(-0.05),
        Key::Home => Action::SeekFrac(0.0),
        Key::End => Action::SeekFrac(1.0),
        Key::Escape => Action::Escape,
    }
}

/// The action for a typed character: letters in either case; 0–9 jump to that tenth of the video.
/// Next and previous video need Shift, and C is for subtitles, as on YouTube.
pub fn typed(c: char, shift: bool) -> Option<Action> {
    Some(match c.to_ascii_lowercase() {
        ' ' | 'k' => Action::Toggle,
        'j' => Action::SeekBy(-10.0),
        'l' => Action::SeekBy(10.0),
        ',' => Action::Step(-1),
        '.' => Action::Step(1),
        'q' => Action::Tick(-1),
        'e' => Action::Tick(1),
        '<' => Action::Rate(-1),
        '>' => Action::Rate(1),
        'n' if shift => Action::Go(1),
        'p' if shift => Action::Go(-1),
        'f' => Action::Fullscreen,
        'm' => Action::Mute,
        'i' => Action::Info,
        'c' => Action::Subs,
        'x' => Action::Clip,
        '+' | '=' => Action::SubSize(1),
        '-' | '_' => Action::SubSize(-1),
        't' => Action::OnTop,
        '[' => Action::ClipSet(Edge::Start),
        ']' => Action::ClipSet(Edge::End),
        d @ '0'..='9' => Action::SeekFrac(f64::from(d as u32 - '0' as u32) / 10.0),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_shift() {
        assert_eq!(typed('K', false), Some(Action::Toggle));
        assert_eq!(typed('F', true), Some(Action::Fullscreen));
        assert_eq!(typed('7', false), Some(Action::SeekFrac(0.7)));
        assert_eq!((typed('n', false), typed('N', true)), (None, Some(Action::Go(1))));
        assert_eq!(typed('T', false), Some(Action::OnTop));
        assert_eq!((typed('c', false), typed('X', true)), (Some(Action::Subs), Some(Action::Clip)));
        assert_eq!((typed('q', false), typed('E', true)), (Some(Action::Tick(-1)), Some(Action::Tick(1))));
        assert_eq!(typed('z', false), None);
        assert_eq!(named(Key::End), Action::SeekFrac(1.0));
    }
}
