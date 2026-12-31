//! Maps with small numbers as keys, for what's looked up so often that the usual hashing takes most of the time.
//! It doesn't hold out against keys chosen to collide, so it's only for maps with a limit on their size.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub type Quick<K, V> = HashMap<K, V, BuildHasherDefault<Mix>>;

#[derive(Default)]
pub struct Mix(u64);

impl Mix {
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut v = [0; 8];
            v[..c.len()].copy_from_slice(c);
            self.add(u64::from_le_bytes(v));
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.add(v.into());
    }

    fn write_i32(&mut self, v: i32) {
        self.add(v as u32 as u64);
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    fn finish(&self) -> u64 {
        // the map uses the lowest and highest bits, and multiplying only mixes upwards
        self.0 ^ self.0 >> 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::BuildHasher;

    #[test]
    fn neighbours_are_spread_out() {
        let of = |k: (i32, i32, i32)| BuildHasherDefault::<Mix>::default().hash_one(k);
        let all: Vec<u64> = (0..4).flat_map(|p| (0..64).flat_map(move |x| (0..64).map(move |y| (p, x, y)))).map(of).collect();
        let n = all.len();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), n);
        let low = all.iter().map(|h| h & (2 * n as u64 - 1)).collect::<HashSet<_>>().len();
        assert!(low > n / 2, "{low} places for {n} keys");
    }
}
