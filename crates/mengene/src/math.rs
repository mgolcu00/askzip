//! Integer-only logistic tables. No floats: both sides must agree bit for bit on every machine.

/// Stretch domain is [-LIM, LIM], in units of 1/256 nat.
pub const LIM: i32 = 3071;
/// round(exp(-1/256) * 2^32)
const DECAY: u64 = 4278222805;

#[derive(Clone)]
pub struct Tables {
    squash: Vec<u16>,
    stretch: Vec<i16>,
}

impl Tables {
    pub fn new() -> Self {
        let mut squash = vec![0u16; (2 * LIM + 1) as usize];
        let mut e: u64 = 1 << 32;
        for x in 0..=LIM as usize {
            let p = ((1u64 << 48) / ((1u64 << 32) + e)).clamp(1, 65535);
            squash[LIM as usize + x] = p as u16;
            squash[LIM as usize - x] = (65536 - p) as u16;
            e = (e * DECAY) >> 32;
        }
        let mut stretch = vec![0i16; 4096];
        let mut x = 0usize;
        for (i, s) in stretch.iter_mut().enumerate() {
            let p = (i as u32 * 16 + 8) as u16;
            while x < 2 * LIM as usize && squash[x] < p {
                x += 1;
            }
            *s = (x as i32 - LIM) as i16;
        }
        Tables { squash, stretch }
    }

    /// Logistic function; the result is a 16-bit probability in 1..=65535.
    #[inline]
    pub fn squash(&self, x: i32) -> u32 {
        self.squash[(x.clamp(-LIM, LIM) + LIM) as usize] as u32
    }

    /// Inverse of `squash`, for p in 0..65536.
    #[inline]
    pub fn stretch(&self, p: u32) -> i32 {
        self.stretch[((p >> 4) & 4095) as usize] as i32
    }
}
