//! Mengene: a context-mixing compressor. The property to prove: decompress(compress(x)) == Ok(x).
#![forbid(unsafe_code)]

mod coder;
mod math;
mod model;

use coder::{Decoder, Encoder};
use model::Model;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const MAGIC: [u8; 4] = *b"MNG\x01";
const HEADER: usize = 13;
const BLOCK_HEADER: usize = 13;
pub const MAX_BLOCK: usize = 1 << 30;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Truncated,
    Checksum,
}

#[derive(Clone, Copy)]
pub struct Options {
    /// Model memory per block: 2^bits buckets of 64 bytes. 10..=24.
    pub bits: u32,
    /// Bytes per independent block. Larger is smaller output, fewer threads.
    pub block: usize,
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { bits: 22, block: 64 << 20, threads: 4 }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut t = [0u32; 256];
    for i in 0..256u32 {
        t[i as usize] = (0..8).fold(i, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 });
    }
    !data.iter().fold(!0u32, |c, b| t[((c ^ *b as u32) & 255) as usize] ^ (c >> 8))
}

/// Small blocks do not need the full table.
fn table_bits(bits: u32, len: usize) -> u32 {
    let need = usize::BITS - (len / 2).leading_zeros() + 1;
    bits.min(need.max(10))
}

fn encode_block(data: &[u8], bits: u32) -> Vec<u8> {
    let mut m = Model::new(table_bits(bits, data.len()), data.len());
    let mut e = Encoder::new();
    for &c in data {
        for i in (0..8).rev() {
            let bit = (c >> i) & 1 == 1;
            e.encode(bit, m.p());
            m.update(bit);
        }
    }
    e.finish()
}

fn decode_block(input: &[u8], len: usize, bits: u32) -> Result<Vec<u8>, Error> {
    // The length is untrusted, so it sizes no large buffer up front.
    let mut m = Model::new(table_bits(bits, len), len.min(1 << 20));
    let mut d = Decoder::new(input).map_err(|_| Error::Truncated)?;
    for _ in 0..len * 8 {
        let bit = d.decode(m.p()).map_err(|_| Error::Truncated)?;
        m.update(bit);
    }
    if !d.done() {
        return Err(Error::Invalid);
    }
    Ok(m.into_bytes())
}

/// Runs `f` over 0..n on a few threads, keeping the order of results.
fn parallel<T: Send>(n: usize, threads: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, n.max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let r = f(i);
                *slots[i].lock().unwrap() = Some(r);
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().unwrap().unwrap()).collect()
}

pub fn compress(data: &[u8], o: Options) -> Vec<u8> {
    let bits = o.bits.clamp(10, 24);
    let blocks: Vec<&[u8]> = data.chunks(o.block.clamp(1, MAX_BLOCK)).collect();
    let coded = parallel(blocks.len(), o.threads, |i| encode_block(blocks[i], bits));
    let mut out = MAGIC.to_vec();
    out.push(bits as u8);
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    for (raw, c) in blocks.iter().zip(coded) {
        let stored = c.len() >= raw.len();
        let body: &[u8] = if stored { raw } else { &c };
        out.push(!stored as u8);
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32(raw).to_le_bytes());
        out.extend_from_slice(body);
    }
    out
}

struct Block<'a> {
    coded: bool,
    len: usize,
    crc: u32,
    body: &'a [u8],
}

pub fn decompress(input: &[u8], threads: usize) -> Result<Vec<u8>, Error> {
    let head = input.get(..HEADER).ok_or(Error::Truncated)?;
    let bits = head[4] as u32;
    if head[..4] != MAGIC || !(10..=24).contains(&bits) {
        return Err(Error::Invalid);
    }
    let total = u64::from_le_bytes(head[5..13].try_into().unwrap());
    let mut rest = &input[HEADER..];
    let mut blocks = Vec::new();
    let mut sum = 0u64;
    while !rest.is_empty() {
        let h = rest.get(..BLOCK_HEADER).ok_or(Error::Truncated)?;
        let word = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        let (len, size) = (word(1) as usize, word(5) as usize);
        let body = rest[BLOCK_HEADER..].get(..size).ok_or(Error::Truncated)?;
        if h[0] > 1 || len == 0 || len > MAX_BLOCK || (h[0] == 0 && size != len) {
            return Err(Error::Invalid);
        }
        sum += len as u64;
        blocks.push(Block { coded: h[0] == 1, len, crc: word(9), body });
        rest = &rest[BLOCK_HEADER + size..];
    }
    if sum != total {
        return Err(Error::Invalid);
    }
    let parts = parallel(blocks.len(), threads, |i| {
        let b = &blocks[i];
        let raw = if b.coded { decode_block(b.body, b.len, bits)? } else { b.body.to_vec() };
        if crc32(&raw) == b.crc { Ok(raw) } else { Err(Error::Checksum) }
    });
    let mut out = Vec::new();
    for p in parts {
        out.extend_from_slice(&p?);
    }
    Ok(out)
}
