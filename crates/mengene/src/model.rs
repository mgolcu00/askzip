//! The predictor: a deterministic state machine with two operations, `p` and `update`.
//! Correctness never depends on how good it is, only on both sides running the same one.

use crate::math::Tables;

const CTX: usize = 12;
const PER: usize = 3;
const INPUTS: usize = CTX * PER + 3;
const SETS: usize = 4;
const SET_SIZE: [usize; SETS] = [256, 256 * 8, 256, 256];
/// The record length is searched for again after this many bytes.
const WINDOW: usize = 4096;
const MAX_STRIDE: usize = 128;
const MIN_MATCH: usize = 6;
const MAX_LEN: usize = 65535;

/// One cache line: slot 0 is a tag, slots 1..16 are the bit nodes of a nibble.
/// A node is probability (16 bits) | bit history (8 bits) | count (8 bits).
#[derive(Clone)]
#[repr(align(64))]
struct Bucket([u32; 16]);

const FRESH: u32 = (32768 << 16) | (1 << 8);

#[inline]
fn hash(a: u32, b: u32) -> u32 {
    let h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77).rotate_left(13);
    (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D)
}

/// Moves a 16-bit probability towards the bit; stays in 0..=65535.
#[inline]
fn nudge(p: u16, bit: bool, rate: u32) -> u16 {
    if bit {
        p + ((65535 - p) >> rate)
    } else {
        p - (p >> rate)
    }
}

/// Secondary estimation: refines a probability given a small context.
#[derive(Clone)]
struct Apm {
    t: Vec<u16>,
    at: usize,
}

impl Apm {
    fn new(n: usize, tab: &Tables) -> Self {
        let row: Vec<u16> = (0..25).map(|j| tab.squash((j - 12) * 256) as u16).collect();
        Apm {
            t: row.iter().copied().cycle().take(n * 25).collect(),
            at: 0,
        }
    }
    #[inline]
    fn refine(&mut self, st: i32, cx: usize) -> u32 {
        let pos = (st + 3072) as usize;
        let (j, w) = (pos >> 8, (pos & 255) as u32);
        let base = cx * 25 + j;
        self.at = base + (w >> 7) as usize;
        (self.t[base] as u32 * (256 - w) + self.t[base + 1] as u32 * w) >> 8
    }
    #[inline]
    fn update(&mut self, bit: bool) {
        self.t[self.at] = nudge(self.t[self.at], bit, 7);
    }
}

#[derive(Clone)]
pub struct Model {
    tab: Tables,
    recip: [u32; 256],
    table: Vec<Bucket>,
    mask: usize,
    ctx: [u32; CTX],
    slot: [usize; CTX],
    hist_map: Vec<u16>,
    // Match model
    past: Vec<u8>,
    heads: Vec<u32>,
    match_at: usize,
    match_len: usize,
    match_p: Vec<u16>,
    match_cx: usize,
    expected: Option<bool>,
    // Mixing
    x: [i32; INPUTS],
    w: Vec<[i32; INPUTS]>,
    pick: [usize; SETS],
    outs: [i32; SETS],
    out_p: [u32; SETS],
    w2: Vec<[i32; SETS]>,
    mixed: u32,
    apm1: Apm,
    apm2: Apm,
    // Byte state
    c0: usize,
    c4: u32,
    c8: u32,
    word: u32,
    stride: usize,
    pr: u32,
}

impl Model {
    /// `bits` is log2 of the number of 64-byte buckets.
    pub fn new(bits: u32, len_hint: usize) -> Self {
        let tab = Tables::new();
        let mut recip = [0u32; 256];
        for (i, r) in recip.iter_mut().enumerate() {
            *r = (65536 * 2) / (2 * i as u32 + 3);
        }
        let mut hist_map = vec![0u16; CTX * 256];
        for (i, h) in hist_map.iter_mut().enumerate() {
            // Start from the share of ones in the history.
            let v = (i % 256) as u32;
            let n = 31 - v.max(1).leading_zeros();
            let ones = v.max(1).count_ones() - 1;
            *h = ((ones * 2 + 1) * 65535 / (2 * n + 2)) as u16;
        }
        let mut m = Model {
            apm1: Apm::new(256, &tab),
            apm2: Apm::new(65536, &tab),
            tab,
            recip,
            table: vec![Bucket([0; 16]); 1 << bits],
            mask: (1 << bits) - 1,
            ctx: [0; CTX],
            slot: [0; CTX],
            hist_map,
            past: Vec::with_capacity(len_hint),
            heads: vec![0; 1 << 20],
            match_at: 0,
            match_len: 0,
            match_p: vec![49152; 64],
            match_cx: 0,
            expected: None,
            x: [0; INPUTS],
            w: vec![[14000; INPUTS]; SET_SIZE.iter().sum()],
            pick: [0; SETS],
            outs: [0; SETS],
            out_p: [32768; SETS],
            w2: vec![[65536 / SETS as i32; SETS]; 256],
            mixed: 32768,
            c0: 1,
            c4: 0,
            c8: 0,
            word: 0,
            stride: 4,
            pr: 32768,
        };
        m.contexts();
        m.locate();
        m.predict();
        m
    }

    /// Probability that the next bit is 1, in 1..=65535.
    #[inline]
    pub fn p(&self) -> u32 {
        self.pr
    }

    pub fn bytes(&self) -> &[u8] {
        &self.past
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.past
    }

    pub fn update(&mut self, bit: bool) {
        self.learn(bit);
        self.c0 = (self.c0 << 1) | bit as usize;
        if self.c0 >= 256 {
            self.end_byte((self.c0 & 255) as u8);
            self.c0 = 1;
            self.contexts();
            self.locate();
        } else if self.c0 >= 16 && self.c0 < 32 {
            self.locate();
        }
        self.predict();
    }

    fn learn(&mut self, bit: bool) {
        let node = self.node();
        for i in 0..CTX {
            let e = &mut self.table[self.slot[i]].0[node];
            let (p, h, n) = (*e >> 16, (*e >> 8) & 255, *e & 255);
            let hm = &mut self.hist_map[i * 256 + h as usize];
            *hm = nudge(*hm, bit, 7);
            let r = self.recip[n as usize];
            let p = if bit {
                p + (((65535 - p) * r) >> 16)
            } else {
                p - ((p * r) >> 16)
            };
            // The history keeps its leading one, then the last seven bits.
            let h2 = (h << 1) | bit as u32;
            let h2 = if h2 > 255 { (h2 & 127) | 128 } else { h2 };
            let limit = if i < 2 { 250 } else { 60 };
            *e = (p << 16) | (h2 << 8) | (n + 1).min(limit);
        }
        if let Some(want) = self.expected {
            let q = &mut self.match_p[self.match_cx];
            *q = nudge(*q, want == bit, 6);
            if want != bit {
                self.match_len = 0;
            }
        }
        let target = if bit { 65535 } else { 0 };
        for s in 0..SETS {
            let err = ((target - self.out_p[s] as i32) * 5) >> 4;
            let w = &mut self.w[self.pick[s]];
            for (w, x) in w.iter_mut().zip(&self.x) {
                *w = (*w + ((x * err + 0x4000) >> 15)).clamp(-(1 << 19), 1 << 19);
            }
        }
        let err = (target - self.mixed as i32) >> 5;
        for (w, x) in self.w2[self.c0].iter_mut().zip(&self.outs) {
            *w = (*w + ((x * err + 0x4000) >> 15)).clamp(-(1 << 19), 1 << 19);
        }
        self.apm1.update(bit);
        self.apm2.update(bit);
    }

    #[inline]
    fn node(&self) -> usize {
        if self.c0 < 16 {
            self.c0
        } else {
            let depth = 27 - (self.c0 as u32).leading_zeros();
            (1 << depth) | (self.c0 & ((1 << depth) - 1))
        }
    }

    fn end_byte(&mut self, c: u8) {
        self.past.push(c);
        self.c8 = (self.c8 << 8) | (self.c4 >> 24);
        self.c4 = (self.c4 << 8) | c as u32;
        self.word = if c.is_ascii_alphanumeric() || c >= 128 {
            hash(self.word, c.to_ascii_lowercase() as u32 + 1)
        } else {
            0
        };
        let n = self.past.len();
        if n.is_multiple_of(WINDOW) && n >= WINDOW + MAX_STRIDE {
            self.stride = self.find_stride();
        }
        if self.match_len > 0 {
            self.match_at += 1;
            self.match_len = (self.match_len + 1).min(MAX_LEN);
        }
        if n >= MIN_MATCH {
            let h = (hash(self.c4, self.c8 & 0xFFFF) >> 12) as usize;
            if self.match_len == 0 {
                let at = self.heads[h] as usize;
                let mut len = 0;
                while len < at && len < 400 && self.past[at - 1 - len] == self.past[n - 1 - len] {
                    len += 1;
                }
                if len >= MIN_MATCH {
                    self.match_at = at;
                    self.match_len = len;
                }
            }
            self.heads[h] = n as u32;
        }
    }

    /// The shortest distance at which bytes repeat about as often as at the best one.
    fn find_stride(&self) -> usize {
        let n = self.past.len();
        let now = &self.past[n - WINDOW..];
        let mut score = [0u32; MAX_STRIDE + 1];
        for (s, v) in score.iter_mut().enumerate().skip(2) {
            let then = &self.past[n - WINDOW - s..n - s];
            *v = now.iter().zip(then).map(|(a, b)| (a == b) as u32).sum();
        }
        let top = score.iter().copied().max().unwrap_or(0);
        (2..=MAX_STRIDE)
            .find(|&s| score[s] * 10 >= top * 9)
            .unwrap_or(4)
    }

    /// The byte `back` positions before the next one, or 0.
    #[inline]
    fn before(&self, back: usize) -> u32 {
        self.past
            .len()
            .checked_sub(back)
            .map_or(0, |i| self.past[i] as u32)
    }

    fn contexts(&mut self) {
        let (s, col) = (self.stride, (self.past.len() % self.stride) as u32);
        let (up, up2) = (self.before(s), self.before(2 * s));
        let left_up = self.before(s + 1);
        let place = col | (s as u32) << 8;
        // Where the byte lands if the column keeps its slope, or follows its left neighbour.
        let slope = up.wrapping_mul(2).wrapping_sub(up2) & 255;
        let drift = up.wrapping_add(self.c4 & 255).wrapping_sub(left_up) & 255;
        let (c4, c8) = (self.c4, self.c8);
        let c = [
            c4 & 0xFF,
            c4 & 0xFFFF,
            c4 & 0xFF_FFFF,
            c4,
            hash(c4, c8 & 0xFFFF),
            hash(self.word, c4 & 0xFF),
            c4 & 0x00FF_FF00,
            c4 & 0xF0F0_F0FF,
            hash(place, up | up2 << 8),
            hash(place, up | (c4 & 0xFF) << 8),
            hash(place, slope | drift << 8),
            hash(place, c4 & 0xFFFF),
        ];
        for (i, c) in c.into_iter().enumerate() {
            self.ctx[i] = hash(c, i as u32 + 1);
        }
    }

    /// Finds the bucket of each context for the current nibble.
    fn locate(&mut self) {
        for i in 0..CTX {
            let h = if self.c0 == 1 {
                self.ctx[i]
            } else {
                hash(self.ctx[i], self.c0 as u32)
            };
            let tag = (h & 0xFFFF) | 0x10000;
            let base = (hash(h, 7) as usize) & self.mask;
            let mut best = base;
            let mut low = u32::MAX;
            let mut found = false;
            for k in 0..3 {
                let j = base ^ k;
                let b = &self.table[j].0;
                if b[0] == tag {
                    best = j;
                    found = true;
                    break;
                }
                let n = b[1] & 255;
                if n < low {
                    low = n;
                    best = j;
                }
            }
            if !found {
                let b = &mut self.table[best].0;
                *b = [FRESH; 16];
                b[0] = tag;
            }
            self.slot[i] = best;
        }
    }

    fn predict(&mut self) {
        let node = self.node();
        let mut seen = 0;
        for i in 0..CTX {
            let e = self.table[self.slot[i]].0[node];
            let (p, h, n) = (e >> 16, (e >> 8) & 255, e & 255);
            let x = &mut self.x[i * PER..i * PER + PER];
            if n == 0 {
                x.fill(0);
            } else {
                if i < 5 {
                    seen += 1;
                }
                x[0] = self.tab.stretch(p);
                x[1] = (p as i32 - 32768) >> 5;
                x[2] = self.tab.stretch(self.hist_map[i * 256 + h as usize] as u32);
            }
        }
        // The match model bets on the byte that followed the last occurrence.
        self.expected = None;
        let mut len_class = 0;
        let (mut a, mut b) = (0, 0);
        if self.match_len > 0 {
            let want = self.past[self.match_at] as usize | 256;
            let used = 31 - (self.c0 as u32).leading_zeros();
            if want >> (8 - used) == self.c0 {
                let bit = (want >> (7 - used)) & 1 == 1;
                let l = self.match_len;
                len_class = if l < 16 {
                    l
                } else {
                    (12 + (31 - (l as u32).leading_zeros())) as usize
                };
                self.match_cx = len_class;
                let q = self.match_p[len_class] as u32;
                a = self.tab.stretch(q);
                b = (q as i32 - 32768) >> 5;
                if !bit {
                    a = -a;
                    b = -b;
                }
                self.expected = Some(bit);
            }
        }
        self.x[CTX * PER] = a;
        self.x[CTX * PER + 1] = b;
        self.x[CTX * PER + 2] = 256;

        let c1 = (self.c4 & 255) as usize;
        self.pick = [
            self.c0,
            256 + seen * 256 + len_class * 8 + (31 - (self.c0 as u32).leading_zeros()) as usize,
            256 + 2048 + c1,
            512 + 2048 + self.past.len() % self.stride,
        ];
        for s in 0..SETS {
            let w = &self.w[self.pick[s]];
            let dot: i64 = w
                .iter()
                .zip(&self.x)
                .map(|(w, x)| *w as i64 * *x as i64)
                .sum();
            let o = ((dot >> 16) as i32).clamp(-crate::math::LIM, crate::math::LIM);
            self.outs[s] = o;
            self.out_p[s] = self.tab.squash(o);
        }
        let dot: i64 = self.w2[self.c0]
            .iter()
            .zip(&self.outs)
            .map(|(w, x)| *w as i64 * *x as i64)
            .sum();
        let st = ((dot >> 16) as i32).clamp(-crate::math::LIM, crate::math::LIM);
        self.mixed = self.tab.squash(st);
        let p1 = self.apm1.refine(st, self.c0);
        let cx = (hash(self.c4 & 0xFFFF, self.c0 as u32) >> 16) as usize;
        let p2 = self.apm2.refine(st, cx);
        self.pr = ((self.mixed * 2 + p1 + p2) >> 2).clamp(1, 65535);
    }
}
