//! Which text blocks hold which words. Enough to find rare names and error codes;
//! exact counts come from the text once a block is open.

use crate::text::words;
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashMap};

/// Words are stored as short hashes. A clash only opens a block for nothing.
const HASH_BITS: u32 = 26;
/// Words in more than one of this many blocks say little and are not listed.
const COMMON: u32 = 8;

pub struct Words {
    blocks: u32,
    /// Blocks per word. Common words have an empty list.
    lists: HashMap<u32, Vec<u32>>,
}

fn hash(w: &str) -> u32 {
    let h = w.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    ((h ^ (h >> 32)) as u32) >> (32 - HASH_BITS)
}

impl Words {
    /// Takes passages with the block each one starts in, in order.
    pub fn build<'a>(blocks: usize, passages: impl Iterator<Item = (usize, &'a str)>) -> Self {
        let mut lists: HashMap<u32, Vec<u32>> = HashMap::new();
        for (b, text) in passages {
            for w in words(text) {
                let l = lists.entry(hash(&w)).or_default();
                if l.last() != Some(&(b as u32)) {
                    l.push(b as u32);
                }
            }
        }
        let blocks = blocks as u32;
        lists
            .values_mut()
            .filter(|l| l.len() as u32 * COMMON > blocks.max(8 * COMMON))
            .for_each(|l| *l = Vec::new());
        Words { blocks, lists }
    }

    /// How much a word tells: rare words weigh more, unknown words most.
    pub fn weight(&self, w: &str) -> f32 {
        let n = self.blocks as f32;
        let df = match self.lists.get(&hash(w)) {
            Some(l) if l.is_empty() => n / 2.0,
            Some(l) => l.len() as f32,
            None => 0.0,
        };
        (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
    }

    /// The blocks that hold the most telling words of the query, best first.
    pub fn best(&self, query: &[String], n: usize) -> Vec<usize> {
        let mut score: BTreeMap<u32, f32> = BTreeMap::new();
        for w in query {
            for b in self.lists.get(&hash(w)).into_iter().flatten() {
                *score.entry(*b).or_default() += self.weight(w);
            }
        }
        let mut s: Vec<(u32, f32)> = score.into_iter().collect();
        s.sort_by(|a, b| b.1.total_cmp(&a.1));
        s.into_iter().take(n).map(|(b, _)| b as usize).collect()
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::from(self.blocks.to_le_bytes());
        out.extend_from_slice(&(self.lists.len() as u32).to_le_bytes());
        let mut w = BitWriter { out, acc: 0, n: 0 };
        let skip = rice(1 << HASH_BITS, self.lists.len() as u32);
        let mut last = 0;
        let sorted: BTreeMap<_, _> = self.lists.iter().collect();
        for (h, l) in sorted {
            w.rice(h - last, skip);
            last = *h;
            w.gamma(l.len() as u32 + 1);
            let k = rice(self.blocks, l.len() as u32);
            let mut at = 0;
            for b in l {
                w.rice(b - at, k);
                at = *b;
            }
        }
        w.finish()
    }

    pub fn read(b: &[u8]) -> Result<Self> {
        let word = |i: usize| {
            b.get(i..i + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .context("word section ends too early")
        };
        let (blocks, n) = (word(0)?, word(4)?);
        let mut r = BitReader { b: &b[8..], at: 0 };
        let skip = rice(1 << HASH_BITS, n);
        let mut lists = HashMap::new();
        let mut last = 0u32;
        for _ in 0..n {
            last = last
                .checked_add(r.rice(skip)?)
                .context("bad word section")?;
            let len = r.gamma()? - 1;
            ensure!(len <= blocks, "bad word section");
            let k = rice(blocks, len);
            let mut l = Vec::new();
            let mut at = 0u32;
            for _ in 0..len {
                at = at.checked_add(r.rice(k)?).context("bad word section")?;
                ensure!(at < blocks, "bad word section");
                l.push(at);
            }
            lists.insert(last, l);
        }
        Ok(Words { blocks, lists })
    }
}

/// The Rice parameter for `n` sorted values below `range`.
fn rice(range: u32, n: u32) -> u32 {
    (range as u64 * 7 / 10 / n.max(1) as u64).max(1).ilog2()
}

struct BitWriter {
    out: Vec<u8>,
    acc: u8,
    n: u32,
}

impl BitWriter {
    fn bit(&mut self, b: bool) {
        self.acc = self.acc << 1 | b as u8;
        self.n += 1;
        if self.n == 8 {
            self.out.push(self.acc);
            (self.acc, self.n) = (0, 0);
        }
    }
    fn bits(&mut self, v: u32, n: u32) {
        (0..n).rev().for_each(|i| self.bit(v >> i & 1 == 1));
    }
    fn rice(&mut self, v: u32, k: u32) {
        (0..v >> k).for_each(|_| self.bit(true));
        self.bit(false);
        self.bits(v, k);
    }
    fn gamma(&mut self, v: u32) {
        let n = v.ilog2();
        self.bits(0, n);
        self.bits(v, n + 1);
    }
    fn finish(mut self) -> Vec<u8> {
        while self.n > 0 {
            self.bit(false);
        }
        self.out
    }
}

struct BitReader<'a> {
    b: &'a [u8],
    at: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Result<bool> {
        let b = self
            .b
            .get(self.at / 8)
            .context("word section ends too early")?;
        self.at += 1;
        Ok(b >> (7 - (self.at - 1) % 8) & 1 == 1)
    }
    fn bits(&mut self, n: u32) -> Result<u32> {
        (0..n).try_fold(0, |v, _| Ok(v << 1 | self.bit()? as u32))
    }
    fn rice(&mut self, k: u32) -> Result<u32> {
        let mut q = 0u32;
        while self.bit()? {
            q += 1;
            ensure!((q as u64) << k <= u32::MAX as u64, "bad word section");
        }
        Ok(q << k | self.bits(k)?)
    }
    fn gamma(&mut self) -> Result<u32> {
        let mut n = 0;
        while !self.bit()? {
            n += 1;
            ensure!(n < 32, "bad word section");
        }
        Ok(1 << n | self.bits(n)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_rare_words_after_a_round_trip() {
        let texts: Vec<String> = (0..500)
            .map(|i| format!("the common text {} and code{} here", i % 40, i))
            .collect();
        let w = Words::build(500, texts.iter().map(String::as_str).enumerate());
        let bytes = w.write();
        let r = Words::read(&bytes).unwrap();
        assert_eq!(r.lists, w.lists);
        let q: Vec<String> = words("the CODE321").collect();
        assert_eq!(r.best(&q, 3), [321]);
        assert!(r.weight("code321") > r.weight("the"));
        assert!(r.weight("missing") > r.weight("code321"));
        assert!(Words::read(&bytes[..bytes.len() / 2]).is_err());
    }
}
