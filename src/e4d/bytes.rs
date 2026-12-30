//! Reads numbers out of a file's bytes, checking there are enough left. Game data and recordings are
//! big-endian.

/// Why something couldn't be read, for tests and logs; what the user sees is written by the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad(pub &'static str);

pub type Res<T> = Result<T, Bad>;

/// Fails with `why` unless `ok`.
pub fn check(ok: bool, why: &'static str) -> Res<()> {
    if ok { Ok(()) } else { Err(Bad(why)) }
}

#[derive(Clone, Copy)]
pub struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// The same data, read from `at`.
    pub fn from(data: &'a [u8], at: usize) -> Res<Self> {
        check(at <= data.len(), "past the end")?;
        Ok(Self { data, at })
    }

    pub fn left(&self) -> usize {
        self.data.len() - self.at
    }

    pub fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        check(n <= self.left(), "past the end")?;
        let part = &self.data[self.at..self.at + n];
        self.at += n;
        Ok(part)
    }

    pub fn skip(&mut self, n: usize) -> Res<()> {
        self.take(n).map(|_| ())
    }

    fn array<const N: usize>(&mut self) -> Res<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    pub fn u8(&mut self) -> Res<i32> {
        Ok(i32::from(self.array::<1>()?[0]))
    }

    pub fn i8(&mut self) -> Res<i32> {
        Ok(i32::from(self.array::<1>()?[0] as i8))
    }

    pub fn u16(&mut self) -> Res<i32> {
        Ok(i32::from(u16::from_be_bytes(self.array()?)))
    }

    pub fn i16(&mut self) -> Res<i32> {
        Ok(i32::from(i16::from_be_bytes(self.array()?)))
    }

    pub fn u24(&mut self) -> Res<i32> {
        let [a, b, c] = self.array()?;
        Ok(i32::from_be_bytes([0, a, b, c]))
    }

    pub fn i32(&mut self) -> Res<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub fn f32(&mut self) -> Res<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    /// The next byte, still to be read.
    pub fn peek(&self) -> Res<u8> {
        self.data.get(self.at).copied().ok_or(Bad("past the end"))
    }

    /// One byte for -64 to 63, two for -16384 to 16383.
    pub fn smart(&mut self) -> Res<i32> {
        if self.peek()? < 128 { Ok(self.u8()? - 64) } else { Ok(self.u16()? - 49152) }
    }

    /// One byte for up to 127, two for up to 32767.
    pub fn unsigned_smart(&mut self) -> Res<i32> {
        if self.peek()? < 128 { self.u8() } else { Ok(self.u16()? - 32_768) }
    }

    /// Two bytes, or four with the top bit set.
    pub fn big_smart(&mut self) -> Res<i32> {
        if self.peek()? < 128 { self.u16() } else { Ok(self.i32()? & 0x7fff_ffff) }
    }

    /// Text that ends with a zero, in the letters all of the game's fonts have.
    pub fn text(&mut self) -> Res<String> {
        let mut out = String::new();
        loop {
            match self.u8()? {
                0 => return Ok(out),
                c => out.push(char::from(c as u8)),
            }
        }
    }

    /// Skips text that ends with a zero.
    pub fn skip_text(&mut self) -> Res<()> {
        while self.u8()? != 0 {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_stop_at_the_end() {
        let mut b = Bytes::new(&[1, 2, 3]);
        assert_eq!(b.u16(), Ok(0x0102));
        assert_eq!(b.u16(), Err(Bad("past the end")));
        assert_eq!(b.u8(), Ok(3));
        assert_eq!(b.left(), 0);
    }

    #[test]
    fn smarts_take_one_or_two_bytes() {
        let mut b = Bytes::new(&[0, 127, 0xc0, 0x00, 0xff, 0xff, 0x80, 0x00]);
        assert_eq!([b.smart(), b.smart(), b.smart(), b.smart(), b.smart()], [Ok(-64), Ok(63), Ok(0), Ok(16383), Ok(-16384)]);
        let mut b = Bytes::new(&[0x12, 0x34, 0x80, 0x01, 0x00, 0x00]);
        assert_eq!([b.big_smart(), b.big_smart()], [Ok(0x1234), Ok(0x10000)]);
    }
}
