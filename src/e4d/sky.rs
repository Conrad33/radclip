//! The model some places have for a sky, which is around the camera wherever it goes.
//!
//! It's recorded as the game draws it, with its light already in its colours, along with how bright the
//! player had the game.

use super::bytes::{Res, check};
use super::json::{Json, array, number, unsigned};
use super::model::{UNSEEN, on_texture, rgb};
use super::scene::{Vertex, grey};
use std::sync::Arc;

/// The most corners, and as many triangles, one can have.
const MOST: usize = 16_384;
/// How bright the game is unless the player changes it.
pub const BRIGHTNESS: f32 = 0.8;

#[derive(Debug)]
pub struct Sky {
    /// three to a triangle, in the order they're drawn, from where the camera is
    pub corners: Vec<Vertex>,
    pub brightness: f32,
}

/// Reads one, or None for a place without.
pub fn read(p: &Json) -> Res<Option<Arc<Sky>>> {
    let Some(mesh) = p.get("mesh").filter(|m| m.is_object()) else { return Ok(None) };
    let [vertices, faces, colours, alpha, textures, along] =
        ["vertices", "faces", "colors", "alpha", "textures", "uv_faces"].map(|k| array(mesh, k));
    let (points, n) = (vertices.len() / 3, faces.len() / 3);
    check(points <= MOST && n <= MOST, "too large a sky")?;
    check(colours.len() == n * 3 && along.len() == n * 3 && alpha.len() == n && textures.len() == n, "a sky's lists")?;
    let mut places = Vec::with_capacity(points);
    for v in vertices.as_chunks::<3>().0 {
        let [x, y, z] = [number(&v[0])? as f32, number(&v[1])? as f32, number(&v[2])? as f32];
        check([x, y, z].iter().all(|v| v.abs() <= 1e6), "a sky's place")?;
        // the game's heights go down
        places.push([x, z, -y]);
    }
    let three = |list: &[Json], f: usize| -> Res<[[f32; 3]; 3]> {
        let mut out = [[0.; 3]; 3];
        for (o, v) in out.iter_mut().zip(&list[f * 3..]) {
            *o = *unsigned(Some(v), MOST as i32).and_then(|i| places.get(i as usize)).ok_or(super::bytes::Bad("a sky's corner"))?;
        }
        Ok(out)
    };
    let mut corners = Vec::with_capacity(n * 3);
    for f in 0..n {
        let at = three(faces, f)?;
        let transparency = number(&alpha[f])? as u8;
        let [a, b, c] = [number(&colours[f * 3])? as i32, number(&colours[f * 3 + 1])? as i32, number(&colours[f * 3 + 2])? as i32];
        // the last colour also says that the first is all of it, or that it isn't shown
        if c == -2 || transparency >= UNSEEN {
            continue;
        }
        let shades = if c == -1 { [a; 3] } else { [a, b, c] };
        let texture = number(&textures[f])? as i32;
        let uv = if texture < 0 { [[0.; 2]; 3] } else { on_texture(at, three(along, f)?) };
        corners.extend((0..3).map(|k| {
            let [r, g, b] = if texture < 0 { rgb(shades[k] as u16) } else { grey(shades[k]) };
            Vertex {
                at: at[k],
                colour: [r, g, b, 255 - transparency],
                uv: uv[k],
                texture: texture.saturating_add(1).max(0) as u32,
                lift: 0.,
            }
        }));
    }
    let brightness = mesh.get("brightness").and_then(Json::as_f64).filter(|b| (0.1..=2.).contains(b));
    Ok(Some(Arc::new(Sky { corners, brightness: brightness.map_or(BRIGHTNESS, |b| b as f32) })))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// A sheet far to the north of the camera, of one colour.
    pub fn sheet(colour: i32, brightness: f64) -> Json {
        json!({"mesh": {
            "vertices": [-9000, 9000, 5000, 9000, 9000, 5000, 9000, -9000, 5000, -9000, -9000, 5000],
            "faces": [0, 1, 2, 0, 2, 3], "colors": [colour, 0, -1, colour, colour, colour], "alpha": [0, 0],
            "textures": [-1, -1], "uv_faces": [0, 1, 2, 0, 2, 3], "brightness": brightness}})
    }

    #[test]
    fn skies_are_read() {
        let s = read(&sheet(1000, 1.5)).unwrap().unwrap();
        assert_eq!((s.corners.len(), s.brightness), (6, 1.5));
        assert_eq!(s.corners[0].at, [-9000., 5000., -9000.], "east, north and up");
        assert!(s.corners.iter().all(|c| c.colour == s.corners[0].colour), "one colour, however it's written");
        for none in [json!({"mesh": null, "status": "none"}), json!({})] {
            assert!(read(&none).unwrap().is_none());
        }
        let with = |key: &str, v: Json| {
            let mut p = sheet(1000, 0.7);
            p["mesh"][key] = v;
            read(&p)
        };
        assert!([0., 5.].iter().all(|b| with("brightness", json!(b)).unwrap().unwrap().brightness == BRIGHTNESS));
        assert_eq!(with("alpha", json!([0, 255])).unwrap().unwrap().corners.len(), 3);
        for (key, bad) in [
            ("faces", json!([0, 1, 2, 0, 2, 4])),
            ("faces", json!([0, 1, 2, 0, 2, -1])),
            ("faces", json!([0, 1, 2])),
            ("alpha", json!([])),
            ("vertices", json!(vec![0; (MOST + 1) * 3])),
            ("vertices", json!([2e6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            ("colors", json!(["a", 0, 0, 0, 0, 0])),
        ] {
            assert!(with(key, bad).is_err(), "{key}");
        }
    }
}
