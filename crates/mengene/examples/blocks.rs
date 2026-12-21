//! Experiment: how small are independently readable blocks, with and without a warmed-up model?
//! Usage: blocks FILE BITS PRIMER_KB
#![allow(dead_code)]
#[path = "../src/coder.rs"]
mod coder;
#[path = "../src/math.rs"]
mod math;
#[path = "../src/model.rs"]
mod model;
use coder::{Decoder, Encoder};
use model::Model;
use std::time::Instant;

fn encode(m: &mut Model, data: &[u8]) -> Vec<u8> {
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

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&a[1]).unwrap();
    let (bits, primer): (u32, usize) =
        (a[2].parse().unwrap(), a[3].parse::<usize>().unwrap() << 10);
    // The primer is a spread-out sample of the archive itself, stored once as the first block.
    const PIECE: usize = 4096;
    let pieces = primer / PIECE;
    let every = if pieces == 0 {
        usize::MAX
    } else {
        (data.len() / PIECE / pieces).max(1)
    };
    let (mut sample, mut rest) = (Vec::new(), Vec::new());
    for (i, p) in data.chunks(PIECE).enumerate() {
        if every != usize::MAX && i % every == 0 && sample.len() < primer {
            sample.extend_from_slice(p)
        } else {
            rest.extend_from_slice(p)
        }
    }
    let mut warm = Model::new(bits, 0);
    let t = Instant::now();
    let head = if sample.is_empty() {
        0
    } else {
        encode(&mut warm, &sample).len()
    };
    println!(
        "isitma {} ms, orneklem {} -> {head}",
        t.elapsed().as_millis(),
        sample.len()
    );
    for size in [4096usize, 16384, 65536] {
        let (mut total, mut n, mut ms) = (head, 0, 0.0);
        for (i, b) in rest.chunks(size).enumerate() {
            let c = encode(&mut warm.clone(), b);
            total += c.len() + 4;
            n += 1;
            if i % 50 == 0 {
                let t = Instant::now();
                let mut m = warm.clone();
                let mut d = Decoder::new(&c).ok().unwrap();
                for _ in 0..b.len() * 8 {
                    let bit = d.decode(m.p()).ok().unwrap();
                    m.update(bit);
                }
                ms += t.elapsed().as_secs_f64() * 1000.0;
                assert!(m.into_bytes().ends_with(b));
            }
        }
        println!(
            "blok {size}: {total} = %{:.1}, bir blogu acma {:.1} ms",
            total as f64 * 100.0 / data.len() as f64,
            ms / ((n + 49) / 50) as f64
        );
    }
}
