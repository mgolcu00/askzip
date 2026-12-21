//! Passage vectors, packed to a few dozen bytes each.
//!
//! The vectors are turned to their own main axes, rounded with one step size, and written with an
//! adaptive arithmetic coder. Axes that carry nothing cost nothing. Exact vectors are never stored:
//! the archive holds the text, so a search recomputes them for the few passages that matter.

use anyhow::{ensure, Context, Result};
use mengene::coder::{Decoder, Encoder};

pub const DIM: usize = 384;
const STEP: f32 = 0.06;
/// Below this many vectors the axes would cost more than they save.
const MIN_FOR_AXES: usize = 2000;
const MAX_LEVEL: i32 = 100;
/// Contexts per axis: zero, sign, then one per magnitude step.
const CTX: usize = 12;

pub struct Vectors {
    pub len: usize,
    mean: Vec<f32>,
    /// `kept` rows of DIM values, or empty when the axes are the original ones.
    axes: Vec<f32>,
    kept: Vec<usize>,
    levels: Vec<i8>,
}

struct Bit {
    p: u16,
    n: u16,
}

impl Bit {
    fn new() -> Self {
        Bit { p: 32768, n: 0 }
    }
    fn p(&self) -> u32 {
        (self.p as u32).clamp(64, 65472)
    }
    fn learn(&mut self, bit: bool) {
        let target = if bit { 65535 } else { 0 };
        self.p = (self.p as i32 + (target - self.p as i32) / (self.n as i32 + 2)) as u16;
        self.n = (self.n + 1).min(254);
    }
}

impl Vectors {
    pub fn build(v: &[f32]) -> Self {
        let len = v.len() / DIM;
        let mut mean = vec![0f32; DIM];
        for row in v.chunks_exact(DIM) {
            for (m, x) in mean.iter_mut().zip(row) {
                *m += x / len as f32;
            }
        }
        let all = if len >= MIN_FOR_AXES {
            rounded(&main_axes(v, &mean))
        } else {
            Vec::new()
        };
        let full: Vec<i8> = {
            use rayon::prelude::*;
            v.par_chunks_exact(DIM)
                .flat_map_iter(|row| {
                    let d: Vec<f32> = row.iter().zip(&mean).map(|(x, m)| x - m).collect();
                    (0..DIM)
                        .map(|j| {
                            let x = if all.is_empty() {
                                d[j]
                            } else {
                                dot(&d, &all[j * DIM..][..DIM])
                            };
                            ((x / STEP).round() as i32).clamp(-MAX_LEVEL, MAX_LEVEL) as i8
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let kept: Vec<usize> = (0..DIM)
            .filter(|&j| (0..len).any(|i| full[i * DIM + j] != 0))
            .collect();
        let levels = full
            .chunks_exact(DIM)
            .flat_map(|r| kept.iter().map(|&j| r[j]))
            .collect();
        let axes = if all.is_empty() {
            all
        } else {
            kept.iter()
                .flat_map(|&j| all[j * DIM..][..DIM].to_vec())
                .collect()
        };
        Vectors {
            len,
            mean,
            axes,
            kept,
            levels,
        }
    }

    /// Similarity of every passage to a query vector.
    pub fn scores(&self, q: &[f32]) -> Vec<f32> {
        let base = dot(q, &self.mean);
        let w: Vec<f32> = if self.axes.is_empty() {
            self.kept.iter().map(|&j| q[j] * STEP).collect()
        } else {
            self.axes
                .chunks_exact(DIM)
                .map(|a| dot(q, a) * STEP)
                .collect()
        };
        if w.is_empty() {
            return vec![base; self.len];
        }
        self.levels
            .chunks_exact(w.len())
            .map(|r| base + r.iter().zip(&w).map(|(l, w)| *l as f32 * w).sum::<f32>())
            .collect()
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = (self.len as u32).to_le_bytes().to_vec();
        out.push(!self.axes.is_empty() as u8);
        out.extend_from_slice(&(self.kept.len() as u16).to_le_bytes());
        for m in &self.mean {
            out.extend_from_slice(&m.to_le_bytes());
        }
        if self.axes.is_empty() {
            for &j in &self.kept {
                out.extend_from_slice(&(j as u16).to_le_bytes());
            }
        }
        for a in self.axes.chunks_exact(DIM) {
            let top = peak(a);
            out.extend_from_slice(&top.to_le_bytes());
            out.extend(a.iter().map(|x| (x / top * 127.0).round() as i8 as u8));
        }
        let mut e = Encoder::new();
        let mut cx: Vec<Bit> = (0..self.kept.len() * CTX).map(|_| Bit::new()).collect();
        let mut put = |c: &mut Bit, bit: bool| {
            e.encode(bit, c.p());
            c.learn(bit);
        };
        for row in self.levels.chunks_exact(self.kept.len().max(1)) {
            for (l, c) in row.iter().zip(cx.chunks_exact_mut(CTX)) {
                put(&mut c[0], *l != 0);
                if *l != 0 {
                    put(&mut c[1], *l < 0);
                    let m = l.unsigned_abs() as usize;
                    for i in 1..=m {
                        put(&mut c[(1 + i).min(CTX - 1)], i < m);
                    }
                }
            }
        }
        out.extend_from_slice(&e.finish());
        out
    }

    /// `count` is how many passages the archive lists; the section must hold exactly that many.
    pub fn read(b: &[u8], count: usize) -> Result<Self> {
        let mut b = Bytes(b);
        let len = u32::from_le_bytes(b.take(4)?.try_into()?) as usize;
        ensure!(len == count, "bad vector section");
        let turned = b.take(1)?[0] == 1;
        let k = u16::from_le_bytes(b.take(2)?.try_into()?) as usize;
        ensure!(k <= DIM, "bad vector section");
        let float = |c: &[u8]| f32::from_le_bytes(c.try_into().unwrap());
        let mean: Vec<f32> = b.take(4 * DIM)?.chunks_exact(4).map(float).collect();
        let (mut kept, mut axes) = ((0..k).collect::<Vec<_>>(), Vec::new());
        if turned {
            for _ in 0..k {
                let top = float(b.take(4)?);
                axes.extend(b.take(DIM)?.iter().map(|x| *x as i8 as f32 / 127.0 * top));
            }
        } else {
            for j in &mut kept {
                *j = u16::from_le_bytes(b.take(2)?.try_into()?) as usize;
                ensure!(*j < DIM, "bad vector section");
            }
        }
        let bad = |_| anyhow::anyhow!("vector section ends too early");
        let mut d = Decoder::new(b.0).map_err(bad)?;
        let mut cx: Vec<Bit> = (0..k * CTX).map(|_| Bit::new()).collect();
        let mut get = |c: &mut Bit| -> Result<bool> {
            let bit = d.decode(c.p()).map_err(bad)?;
            c.learn(bit);
            Ok(bit)
        };
        let mut levels = Vec::new();
        for _ in 0..if k == 0 { 0 } else { len } {
            for c in cx.chunks_exact_mut(CTX) {
                let mut l = 0i32;
                if get(&mut c[0])? {
                    let minus = get(&mut c[1])?;
                    l = 1;
                    while get(&mut c[(1 + l as usize).min(CTX - 1)])? {
                        l += 1;
                        ensure!(l <= MAX_LEVEL, "bad vector section");
                    }
                    if minus {
                        l = -l;
                    }
                }
                levels.push(l as i8);
            }
        }
        Ok(Vectors {
            len,
            mean,
            axes,
            kept,
            levels,
        })
    }
}

pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self
            .0
            .split_at_checked(n)
            .context("archive ends too early")?;
        self.0 = b;
        Ok(a)
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn peak(a: &[f32]) -> f32 {
    a.iter().fold(1e-9f32, |m, x| m.max(x.abs()))
}

/// The axes exactly as the reader will see them, so rounding them adds no hidden error.
fn rounded(axes: &[f32]) -> Vec<f32> {
    axes.chunks_exact(DIM)
        .flat_map(|a| {
            let top = peak(a);
            a.iter()
                .map(move |x| (x / top * 127.0).round() / 127.0 * top)
        })
        .collect()
}

/// Eigenvectors of the covariance matrix, as rows, by cyclic Jacobi rotations.
fn main_axes(v: &[f32], mean: &[f32]) -> Vec<f32> {
    use rayon::prelude::*;
    let n = v.len() / DIM;
    let rows: Vec<&[f32]> = v.chunks_exact(DIM).step_by(n.div_ceil(20_000)).collect();
    let mut a: Vec<f64> = rows
        .par_chunks(512)
        .map(|part| {
            let mut c = vec![0f64; DIM * DIM];
            for r in part {
                let d: Vec<f64> = r.iter().zip(mean).map(|(x, m)| (x - m) as f64).collect();
                for i in 0..DIM {
                    for (c, y) in c[i * DIM..][..DIM].iter_mut().zip(&d) {
                        *c += d[i] * y;
                    }
                }
            }
            c
        })
        .reduce(
            || vec![0f64; DIM * DIM],
            |mut a, b| {
                a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
                a
            },
        );
    let total: f64 = (0..DIM).map(|i| a[i * DIM + i]).sum();
    let mut e = vec![0f64; DIM * DIM];
    (0..DIM).for_each(|i| e[i * DIM + i] = 1.0);
    for _ in 0..30 {
        let off: f64 = (0..DIM)
            .flat_map(|i| (0..i).map(move |j| (i, j)))
            .map(|(i, j)| a[i * DIM + j].powi(2))
            .sum();
        if off.sqrt() <= total * 1e-7 {
            break;
        }
        for p in 0..DIM {
            for q in p + 1..DIM {
                let apq = a[p * DIM + q];
                if apq.abs() <= total * 1e-12 {
                    continue;
                }
                let t = (a[q * DIM + q] - a[p * DIM + p]) / (2.0 * apq);
                let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..DIM {
                    let (x, y) = (a[k * DIM + p], a[k * DIM + q]);
                    a[k * DIM + p] = c * x - s * y;
                    a[k * DIM + q] = s * x + c * y;
                }
                for m in [&mut a, &mut e] {
                    let (lo, hi) = m.split_at_mut(q * DIM);
                    for (x, y) in lo[p * DIM..][..DIM].iter_mut().zip(&mut hi[..DIM]) {
                        (*x, *y) = (c * *x - s * *y, s * *x + c * *y);
                    }
                }
            }
        }
    }
    e.into_iter().map(|x| x as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unit vectors near a 20-dimensional plane, as real embeddings are.
    fn sample(n: usize) -> Vec<f32> {
        let mut s = 7u64;
        let mut r = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 40) as f32 / (1 << 24) as f32 - 0.5
        };
        let base: Vec<f32> = (0..20 * DIM).map(|_| r()).collect();
        (0..n)
            .flat_map(|_| {
                let mut v = vec![0f32; DIM];
                for b in base.chunks_exact(DIM) {
                    let w = r();
                    v.iter_mut().zip(b).for_each(|(v, b)| *v += w * b);
                }
                let l = dot(&v, &v).sqrt();
                v.into_iter().map(move |x| x / l)
            })
            .collect()
    }

    #[test]
    fn packed_scores_stay_close() {
        for n in [1, 50, 2500] {
            let v = sample(n);
            let bytes = Vectors::build(&v).write();
            let back = Vectors::read(&bytes, n).unwrap();
            assert!(Vectors::read(&bytes, n + 1).is_err());
            assert_eq!(back.len, n);
            let q = &v[..DIM];
            for (s, row) in back.scores(q).iter().zip(v.chunks_exact(DIM)) {
                assert!((s - dot(q, row)).abs() < 0.08, "n {n}");
            }
            if n == 2500 {
                assert!(
                    bytes.len() < 20 * (DIM + 4) + 2000 + n * 20,
                    "{}",
                    bytes.len()
                );
            }
            assert!(Vectors::read(&bytes[..bytes.len() / 2], n).is_err());
        }
        assert_eq!(
            Vectors::read(&Vectors::build(&[]).write(), 0).unwrap().len,
            0
        );
    }
}
