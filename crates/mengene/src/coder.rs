//! Binary arithmetic coder. Invariant: lo <= hi, and split() returns lo <= mid < hi.

#[derive(Debug)]
pub enum Error {
    Truncated,
}

/// `p` is the 16-bit probability that the next bit is 1.
#[inline]
fn split(lo: u32, hi: u32, p: u32) -> u32 {
    lo + (((hi - lo) as u64 * p as u64) >> 16) as u32
}

pub struct Encoder {
    lo: u32,
    hi: u32,
    pub out: Vec<u8>,
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder {
    pub fn new() -> Self {
        Encoder {
            lo: 0,
            hi: u32::MAX,
            out: Vec::new(),
        }
    }

    #[inline]
    pub fn encode(&mut self, bit: bool, p: u32) {
        let mid = split(self.lo, self.hi, p);
        if bit {
            self.hi = mid;
        } else {
            self.lo = mid + 1;
        }
        while (self.lo ^ self.hi) >> 24 == 0 {
            self.out.push((self.hi >> 24) as u8);
            self.lo <<= 8;
            self.hi = (self.hi << 8) | 255;
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.out.extend_from_slice(&self.hi.to_be_bytes());
        self.out
    }
}

pub struct Decoder<'a> {
    lo: u32,
    hi: u32,
    code: u32,
    at: usize,
    input: &'a [u8],
}

impl<'a> Decoder<'a> {
    pub fn new(input: &'a [u8]) -> Result<Self, Error> {
        let mut d = Decoder {
            lo: 0,
            hi: u32::MAX,
            code: 0,
            at: 0,
            input,
        };
        for _ in 0..4 {
            d.shift()?;
        }
        Ok(d)
    }

    #[inline]
    fn shift(&mut self) -> Result<(), Error> {
        let b = *self.input.get(self.at).ok_or(Error::Truncated)?;
        self.at += 1;
        self.code = (self.code << 8) | b as u32;
        Ok(())
    }

    #[inline]
    pub fn decode(&mut self, p: u32) -> Result<bool, Error> {
        let mid = split(self.lo, self.hi, p);
        let bit = self.code <= mid;
        if bit {
            self.hi = mid;
        } else {
            self.lo = mid + 1;
        }
        while (self.lo ^ self.hi) >> 24 == 0 {
            self.lo <<= 8;
            self.hi = (self.hi << 8) | 255;
            self.shift()?;
        }
        Ok(bit)
    }

    /// True when every input byte was used.
    pub fn done(&self) -> bool {
        self.at == self.input.len()
    }
}
