//! Unpacks bzip2 as the game stores it: without the four byte file header, in blocks of 100,000 bytes.

use super::bytes::{Bad, Res, check};

const BLOCK: usize = 100_000;
const BLOCK_START: u64 = 0x3141_5926_5359;
/// Codes are changed for another table's after this many symbols.
const GROUP: usize = 50;
const MAX_BITS: u32 = 20;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// The next `n` (at most 24) bits. Past the end there are zeros, which no block survives for long.
    fn peek(&mut self, n: u32) -> u32 {
        while self.count < n {
            self.held = self.held << 8 | u64::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
            self.count += 8;
        }
        (self.held >> (self.count - n)) as u32 & ((1 << n) - 1)
    }

    fn read(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.count -= n;
        v
    }

    fn bit(&mut self) -> bool {
        self.read(1) == 1
    }

    fn ended(&self) -> bool {
        self.at > self.data.len() + 8
    }
}

/// A table of codes, shortest first, as bzip2 numbers them.
struct Codes {
    /// for each length, the first code past those of that length, and what to add for its symbol
    ends: [u32; MAX_BITS as usize + 1],
    shifts: [i32; MAX_BITS as usize + 1],
    symbols: Vec<u16>,
}

impl Codes {
    fn read(bits: &mut Bits, symbols: usize) -> Res<Self> {
        let mut lengths = Vec::with_capacity(symbols);
        let mut length = bits.read(5);
        for _ in 0..symbols {
            loop {
                check((1..=MAX_BITS).contains(&length), "bzip2 code length")?;
                if !bits.bit() {
                    break;
                }
                length = if bits.bit() { length.wrapping_sub(1) } else { length + 1 };
            }
            lengths.push(length);
        }
        let mut codes = Self { ends: [0; 21], shifts: [0; 21], symbols: Vec::with_capacity(symbols) };
        let mut next = 0u32;
        for l in 1..=MAX_BITS {
            next <<= 1;
            codes.shifts[l as usize] = codes.symbols.len() as i32 - next as i32;
            for (s, _) in lengths.iter().enumerate().filter(|(_, x)| **x == l) {
                codes.symbols.push(s as u16);
                next += 1;
            }
            codes.ends[l as usize] = next;
        }
        Ok(codes)
    }

    fn next(&self, bits: &mut Bits) -> Res<u16> {
        let ahead = bits.peek(MAX_BITS);
        for l in 1..=MAX_BITS {
            let code = ahead >> (MAX_BITS - l);
            if code < self.ends[l as usize] {
                bits.read(l);
                return self.symbols.get((code as i32 + self.shifts[l as usize]) as usize).copied().ok_or(Bad("bzip2 code"));
            }
        }
        Err(Bad("bzip2 code"))
    }
}

/// Unpacks `data`, which must hold exactly `length` bytes.
pub fn unpack(data: &[u8], length: usize) -> Res<Vec<u8>> {
    let mut bits = Bits { data, at: 0, held: 0, count: 0 };
    let mut out = Vec::with_capacity(length.min(1 << 24));
    while u64::from(bits.read(24)) << 24 | u64::from(bits.read(24)) == BLOCK_START {
        bits.read(16); // the checksum: the game checks its own
        bits.read(16);
        block(&mut bits, &mut out, length)?;
        check(!bits.ended(), "bzip2 ends early")?;
    }
    check(out.len() == length, "bzip2 length")?;
    Ok(out)
}

fn block(bits: &mut Bits, out: &mut Vec<u8>, length: usize) -> Res<()> {
    check(!bits.bit(), "bzip2 randomized")?;
    let origin = bits.read(24) as usize;
    let used = bits.read(16);
    let mut recent: Vec<u8> = vec![];
    for hi in 0..16u32 {
        if used >> (15 - hi) & 1 == 1 {
            let low = bits.read(16);
            recent.extend((0..16u32).filter(|lo| low >> (15 - lo) & 1 == 1).map(|lo| (hi * 16 + lo) as u8));
        }
    }
    check(!recent.is_empty(), "bzip2 symbols")?;
    let symbols = recent.len() + 2;
    let tables = bits.read(3) as usize;
    check((2..=6).contains(&tables), "bzip2 tables")?;
    let mut order: Vec<u8> = (0..tables as u8).collect();
    let selectors = (0..bits.read(15))
        .map(|_| {
            let mut n = 0;
            while bits.bit() {
                n += 1;
                check(n < tables, "bzip2 selector")?;
            }
            order[..=n].rotate_right(1);
            Ok(order[0])
        })
        .collect::<Res<Vec<u8>>>()?;
    let tables = (0..tables).map(|_| Codes::read(bits, symbols)).collect::<Res<Vec<Codes>>>()?;

    // the last column of the block's sorted rotations
    let mut last: Vec<u32> = Vec::with_capacity(BLOCK);
    let (mut run, mut unit) = (0usize, 1usize);
    'groups: for s in &selectors {
        for _ in 0..GROUP {
            let symbol = usize::from(tables[usize::from(*s)].next(bits)?);
            if symbol < 2 {
                check(unit <= BLOCK, "bzip2 run")?;
                run += unit << symbol;
                unit <<= 1;
                continue;
            }
            if run > 0 {
                check(last.len() + run <= BLOCK, "bzip2 run")?;
                last.resize(last.len() + run, u32::from(recent[0]));
                (run, unit) = (0, 1);
            }
            if symbol == symbols - 1 {
                break 'groups;
            }
            recent[..symbol].rotate_right(1);
            check(last.len() < BLOCK, "bzip2 block")?;
            last.push(u32::from(recent[0]));
        }
    }
    check(origin < last.len(), "bzip2 origin")?;

    // follow the rotations: the byte in the low 8 bits, the next place above them
    let mut starts = [0u32; 256];
    for b in &last {
        starts[*b as usize] += 1;
    }
    let mut sum = 0;
    for s in &mut starts {
        sum += std::mem::replace(s, sum);
    }
    for i in 0..last.len() {
        let b = (last[i] & 255) as usize;
        last[starts[b] as usize] |= (i as u32) << 8;
        starts[b] += 1;
    }
    let mut at = last[origin] >> 8;
    let (mut same, mut previous) = (0, None);
    for _ in 0..last.len() {
        let entry = last[at as usize];
        at = entry >> 8;
        let byte = entry as u8;
        if same == 4 {
            // after four of the same byte: how many more
            out.resize(out.len() + usize::from(byte), previous.unwrap_or(0));
            (same, previous) = (0, None);
        } else {
            same = if previous == Some(byte) { same + 1 } else { 1 };
            previous = Some(byte);
            out.push(byte);
        }
        check(out.len() <= length, "bzip2 length")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `bzip2 -1` makes of `text()`, without its first four bytes.
    const PACKED: &str = concat!(
        "3141592653593b7efd420000191380c025040026e39c800008200050a64c4c83230454d4f50f51a1a34d1c32d214c308548f6d512e620b",
        "3776421d367d43b43084bf0e1807d6ce50ca1f217019fc5dc914e14240edfbf508",
    );

    fn text() -> Vec<u8> {
        let mut t = vec![b'a'; 300];
        t.extend("The same words, the same words, and the same words again. ".repeat(3).bytes());
        t
    }

    fn packed() -> Vec<u8> {
        (0..PACKED.len()).step_by(2).map(|i| u8::from_str_radix(&PACKED[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn unpacks_runs_and_words() {
        assert_eq!(unpack(&packed(), text().len()), Ok(text()));
    }

    #[test]
    fn damaged_data_fails() {
        assert!(unpack(&[], 4).is_err());
        assert!(unpack(&packed(), text().len() - 1).is_err());
        let whole = packed();
        // the end marker and checksum take the last ten bytes, and the block may end within the one before
        for cut in 0..whole.len() - 12 {
            assert!(unpack(&whole[..cut], text().len()).is_err(), "cut at {cut}");
        }
        // any changed byte either fails or gives something of the right length, and never panics
        for i in 0..whole.len() {
            let mut z = whole.clone();
            z[i] ^= 0x55;
            if let Ok(out) = unpack(&z, text().len()) {
                assert_eq!(out.len(), text().len());
            }
        }
    }
}
