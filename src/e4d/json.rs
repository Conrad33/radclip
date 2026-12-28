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

pub fn array<'a>(row: &'a Json, key: &str) -> &'a [Json] {
    row.get(key).and_then(Json::as_array).map_or(&[], Vec::as_slice)
}

/// A whole number from 0 to `max`.
pub fn unsigned(v: Option<&Json>, max: i32) -> Option<i32> {
    let n = v?.as_f64()?;
    (n >= 0. && n <= f64::from(max) && n == n.round()).then_some(n as i32)
}
