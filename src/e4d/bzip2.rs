//! Unpacks bzip2 as the game stores it: without the four byte file header, in blocks of 100,000 bytes.

use super::bytes::{Bad, Res, check};
use super::hands;

const BLOCK: usize = 100_000;
const BLOCK_START: u64 = 0x3141_5926_5359;
/// What comes after the last block.
const END: u64 = 0x1772_4538_5090;
/// From how many bytes on it's worth using several threads.
const LARGE: usize = 64 << 10;
/// Codes are changed for another table's after this many symbols.
const GROUP: usize = 50;
const MAX_BITS: u32 = 20;
const SHORT: u32 = 10;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    /// The bits from number `bit` on.
    fn from(data: &'a [u8], bit: usize) -> Self {
        let mut b = Self { data, at: bit / 8, held: 0, count: 0 };
        b.read(bit as u32 % 8);
        b
    }

    /// The number of the next bit.
    fn place(&self) -> usize {
        self.at * 8 - self.count as usize
    }

    /// What says whether a block follows.
    fn pattern(&mut self) -> u64 {
        u64::from(self.read(24)) << 24 | u64::from(self.read(24))
    }

    /// The next `n` (at most 24) bits. Past the end there are zeros, which no block survives for long.
    fn peek(&mut self, n: u32) -> u32 {
        while self.count < n {
            if let Some(four) = self.data.get(self.at..self.at + 4) {
                self.held = self.held << 32 | u64::from(u32::from_be_bytes([four[0], four[1], four[2], four[3]]));
                self.at += 4;
                self.count += 32;
                break;
            }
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
    /// for each way the next `SHORT` bits can be, the symbol and length of the code they start with, or 0
    /// for a longer one
    short: Vec<(u16, u8)>,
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
        let mut codes = Self { ends: [0; 21], shifts: [0; 21], symbols: Vec::with_capacity(symbols), short: vec![(0, 0); 1 << SHORT] };
        let mut next = 0u32;
        for l in 1..=MAX_BITS {
            next <<= 1;
            codes.shifts[l as usize] = codes.symbols.len() as i32 - next as i32;
            for (s, _) in lengths.iter().enumerate().filter(|(_, x)| **x == l) {
                codes.symbols.push(s as u16);
                if l <= SHORT {
                    let from = (next << (SHORT - l)) as usize;
                    // there can be more codes than fit, in damaged data
                    codes.short.iter_mut().skip(from).take(1 << (SHORT - l)).for_each(|c| *c = (s as u16, l as u8));
                }
                next += 1;
            }
            codes.ends[l as usize] = next;
        }
        Ok(codes)
    }

    fn next(&self, bits: &mut Bits) -> Res<u16> {
        let ahead = bits.peek(MAX_BITS);
        let (symbol, length) = self.short[(ahead >> (MAX_BITS - SHORT)) as usize];
        if length > 0 {
            bits.count -= u32::from(length);
            return Ok(symbol);
        }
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
    if data.len() >= LARGE
        && let Some(out) = together(data, length)
    {
        return Ok(out);
    }
    one_by_one(data, length)
}

/// Where a block may start, in bits: nothing but the pattern there says so.
fn starts(data: &[u8]) -> Vec<usize> {
    let (mut held, mut out) = (0u64, vec![]);
    for (i, b) in data.iter().enumerate() {
        held = held << 8 | u64::from(*b);
        // the pattern can end at any bit of this byte
        for back in (0..8).rev().filter(|back| held >> back & 0xffff_ffff_ffff == BLOCK_START) {
            out.extend(((i + 1) * 8).checked_sub(back + 48));
        }
    }
    out
}

/// Unpacks blocks on several threads. None if they don't follow each other as they should: a pattern that
/// looks like a block's start can be part of another's data, though that's rare.
fn together(data: &[u8], length: usize) -> Option<Vec<u8>> {
    let starts = starts(data);
    if starts.len() < 2 || starts[0] != 0 {
        return None;
    }
    let all = hands::each(&starts, usize::MAX, |start| {
        let mut bits = Bits::from(data, start + 48);
        bits.read(16); // its checksum
        bits.read(16);
        let mut out = Vec::with_capacity(BLOCK * 2);
        let good = block(&mut bits, &mut out, length).is_ok() && !bits.ended();
        good.then(|| (bits.place(), out))
    });
    // all there are, or none
    let all = all.into_iter().collect::<Option<Vec<(usize, Vec<u8>)>>>()?;
    let follow = all.iter().zip(&starts[1..]).all(|(b, next)| b.0 == *next);
    let last = Bits::from(data, all.last()?.0).pattern();
    let whole = all.iter().map(|b| b.1.len()).sum::<usize>() == length;
    (follow && last == END && whole).then(|| {
        let mut out = Vec::with_capacity(length);
        for (_, b) in &all {
            out.extend_from_slice(b);
        }
        out
    })
}

fn one_by_one(data: &[u8], length: usize) -> Res<Vec<u8>> {
    let mut bits = Bits::from(data, 0);
    let mut out = Vec::with_capacity(length.min(1 << 24));
    while bits.pattern() == BLOCK_START {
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

    const WORDS: &str = "The same words, the same words, and the same words again. ";

    fn text() -> Vec<u8> {
        let mut t = vec![b'a'; 300];
        t.extend(WORDS.repeat(3).bytes());
        t
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn packed() -> Vec<u8> {
        bytes(PACKED)
    }

    #[test]
    fn unpacks_runs_and_words() {
        assert_eq!(unpack(&packed(), text().len()), Ok(text()));
    }

    /// What `bzip2 -1` makes of the words 4,000 times over, in several blocks.
    const BLOCKS: &str = concat!(
        "3141592653598315316600328013804005040026e39c803000f1a450d34c0009aaa6934d180052a8130099821274424ce824d69154b5a0",
        "931412629154b3a824e0849f4849ce4424d8849f2915462552599549794504e89413ca4552e4849dd412754126021276424ca824f29154",
        "b82904ff4504e415497c6282b24ca6b37386e076012f032700800a08004dc739006001e341434d300026aa1468182052aa300019a0939a",
        "09354126de8a2a9608499a09325154b55049bd049b54127ca09345154b3411605525d9282714504ea8a05bd049d0849c504990849cd049",
        "8a093b28aa5d9093ee2a093aa4552ca1093f98a0ac9329acc991f6bf001c9709c0200282001371ce4018006c6a2869a600029551823680",
        "0a554f6a86834f50d090dc486090e22a8b38121824322a8ba84873121de121e624322a8b42430486e2a8b11545cc55171121dc243e090d",
        "2121b890e8243f4551791545dc551628243d177245385090ecf1c893",
    );

    #[test]
    fn blocks_are_the_same_together_as_one_by_one() {
        let (z, t) = (bytes(BLOCKS), WORDS.repeat(4000).into_bytes());
        assert!(starts(&z).len() > 2);
        assert_eq!(one_by_one(&z, t.len()), Ok(t.clone()));
        assert!(together(&z, t.len()).is_some_and(|out| out == t));
        // whatever is wrong is left to the other way
        assert!(together(&z, t.len() - 1).is_none());
        assert!(together(&z[..z.len() - 12], t.len()).is_none());
        assert!(together(&z[1..], t.len()).is_none());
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
