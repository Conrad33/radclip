//! Reading fields out of a recording's rows: numbers that must be finite, and what to use when a field
//! isn't there.

use super::bytes::{Bad, Res};
pub use serde_json::Value as Json;

pub fn number(v: &Json) -> Res<f64> {
    v.as_f64().filter(|n| n.is_finite()).ok_or(Bad("not a number"))
}

fn given<'a>(row: &'a Json, key: &str) -> Option<&'a Json> {
    row.get(key).filter(|v| !v.is_null())
}

pub fn float(row: &Json, key: &str, or: f64) -> Res<f64> {
    given(row, key).map_or(Ok(or), number)
}

pub fn int(row: &Json, key: &str, or: i32) -> Res<i32> {
    float(row, key, f64::from(or)).map(|n| n as i32)
}

/// An entry of a list.
pub fn at(list: &[Json], i: usize) -> Res<f64> {
    number(list.get(i).ok_or(Bad("a short list"))?)
}

pub fn flag(row: &Json, key: &str) -> bool {
    row.get(key).and_then(Json::as_bool).unwrap_or(false)
}

pub fn text<'a>(row: &'a Json, key: &str, or: &'a str) -> &'a str {
    row.get(key).and_then(Json::as_str).unwrap_or(or)
}

/// A moment written as the game's recorder and the archive do (2026-01-31T10:20:30.5Z, in UTC), in seconds
/// since 1970.
pub fn time(row: &Json, key: &str) -> Option<i64> {
    let s = row.get(key)?.as_str()?.strip_suffix('Z')?.as_bytes();
    let marks = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    let whole = s.len() == 19 || s.get(19) == Some(&b'.');
    if !whole || marks.iter().any(|(i, c)| s[*i] != *c) {
        return None;
    }
    let part = |from: usize, to: usize, most: i64| {
        let n = s[from..to].iter().try_fold(0, |n, c| c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0')))?;
        (n <= most).then_some(n)
    };
    let (year, month, day) = (part(0, 4, 9999)?, part(5, 7, 12)?, part(8, 10, 31)?);
    // days, counting years from March so that a leap day is a year's last
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + day - 719_469;
    Some(days * 86400 + part(11, 13, 23)? * 3600 + part(14, 16, 59)? * 60 + part(17, 19, 60)?)
}

pub fn array<'a>(row: &'a Json, key: &str) -> &'a [Json] {
    row.get(key).and_then(Json::as_array).map_or(&[], Vec::as_slice)
}

/// A whole number from 0 to `max`.
pub fn unsigned(v: Option<&Json>, max: i32) -> Option<i32> {
    let n = v?.as_f64()?;
    (n >= 0. && n <= f64::from(max) && n == n.round()).then_some(n as i32)
}
