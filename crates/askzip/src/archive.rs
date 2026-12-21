//! The file format. See docs/FORMAT.md.

use crate::text;
use crate::vectors::{Bytes, Vectors};
use crate::words::Words;
use anyhow::{bail, ensure, Context, Result};
use mengene::{crc32, Primed};
use rayon::prelude::*;
use serde_json::{json, Value};

const MAGIC: &[u8; 8] = b"ASKZIP\x00\x01";
/// Text is cut into blocks of this size. One block is the least a search has to open.
pub const BLOCK: usize = 16 << 10;
/// Most of the text the model may read before it starts on the blocks.
const MAX_SAMPLE: usize = 1 << 20;
const BITS: u32 = 17;

pub struct File {
    pub path: String,
    pub data: Vec<u8>,
    pub executable: bool,
    /// Seconds since 1970.
    pub modified: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub is_text: bool,
    pub executable: bool,
    pub modified: u64,
}

/// A passage of the text stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub start: usize,
    pub len: usize,
    /// Line of its file, from 1.
    pub line: usize,
}

pub fn is_text(data: &[u8]) -> bool {
    std::str::from_utf8(data).is_ok_and(|s| !s.contains('\0'))
}

/// Turns passages into vectors, one row of `vectors::DIM` values each.
pub type Embed<'a> = &'a dyn Fn(&[&str]) -> Result<Vec<f32>>;

/// Packs files into archive bytes. Without `embed` the archive finds words but not meaning.
pub fn pack(files: &[File], model: &str, embed: Option<Embed>) -> Result<Vec<u8>> {
    let (mut entries, mut text, mut other, mut passages) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for f in files {
        let plain = is_text(&f.data);
        if plain {
            let s = std::str::from_utf8(&f.data)?;
            let (mut line, mut seen) = (1, 0);
            for (a, b) in text::passages(s) {
                line += s[seen..a].matches('\n').count();
                seen = a;
                passages.push(Passage {
                    start: text.len() + a,
                    len: b - a,
                    line,
                });
            }
            text.extend_from_slice(&f.data);
        } else {
            other.extend_from_slice(&f.data);
        }
        entries.push(json!([
            f.path,
            f.data.len(),
            plain as u8,
            f.executable as u8,
            f.modified
        ]));
    }
    let slice = |p: &Passage| std::str::from_utf8(&text[p.start..p.start + p.len]).unwrap();

    let blocks: Vec<&[u8]> = text.chunks(BLOCK).collect();
    let sample_blocks = (blocks.len() / 8).min(MAX_SAMPLE / BLOCK);
    let every = blocks.len().checked_div(sample_blocks).unwrap_or(1);
    let in_sample = |i: usize| i.is_multiple_of(every) && i / every < sample_blocks;
    let sample: Vec<u8> = (0..sample_blocks)
        .flat_map(|i| blocks[i * every].iter().copied())
        .collect();
    let (primed, sample_code) = Primed::new(&sample, BITS);
    let coded: Vec<Vec<u8>> = blocks
        .par_iter()
        .enumerate()
        .map(|(i, b)| {
            if in_sample(i) {
                return Vec::new();
            }
            let c = primed.encode(b);
            if c.len() < b.len() {
                c
            } else {
                b.to_vec()
            }
        })
        .collect();
    let mut table = Vec::new();
    for (b, c) in blocks.iter().zip(&coded) {
        table.extend_from_slice(&(c.len() as u16).to_le_bytes());
        table.extend_from_slice(&crc32(b).to_le_bytes());
    }

    let mut places = Vec::new();
    let (mut end, mut line) = (0, 0);
    for p in &passages {
        varint(&mut places, (p.start - end) as u64);
        varint(&mut places, p.len as u64);
        // Lines restart with every file, so the step is signed.
        let step = p.line as i64 - line;
        varint(&mut places, ((step << 1) ^ (step >> 63)) as u64);
        (end, line) = (p.start + p.len, p.line as i64);
    }

    let vectors = match embed {
        Some(f) => {
            let texts: Vec<&str> = passages.iter().map(slice).collect();
            Vectors::build(&f(&texts)?).write()
        }
        None => Vec::new(),
    };
    let words = Words::build(
        blocks.len(),
        passages.iter().map(|p| (p.start / BLOCK, slice(p))),
    )
    .write();

    let head = json!({
        "model": if embed.is_some() { model } else { "" },
        "text": text.len(), "passages": passages.len(), "sample": sample_blocks, "every": every, "files": entries,
    });
    let threads = rayon::current_num_threads();
    let squeeze = |d: &[u8]| {
        mengene::compress(
            d,
            mengene::Options {
                bits: 20,
                block: 4 << 20,
                threads,
            },
        )
    };
    let mut out = MAGIC.to_vec();
    for s in [
        squeeze(&serde_json::to_vec(&head)?),
        table,
        squeeze(&places),
        words,
        vectors,
        sample_code,
        coded.concat(),
        squeeze(&other),
    ] {
        out.extend_from_slice(&(s.len() as u64).to_le_bytes());
        out.extend_from_slice(&crc32(&s).to_le_bytes());
        out.extend_from_slice(&s);
    }
    Ok(out)
}

struct Block {
    at: usize,
    size: usize,
    crc: u32,
}

pub struct Archive<'a> {
    pub entries: Vec<Entry>,
    pub passages: Vec<Passage>,
    pub words: Words,
    /// Empty when the archive was packed without an index of meaning.
    pub vectors: Option<Vectors>,
    pub model: String,
    pub text_len: usize,
    pub sizes: Vec<(&'static str, usize)>,
    blocks: Vec<Block>,
    primed: Primed,
    sample: (usize, usize),
    body: &'a [u8],
    other: &'a [u8],
}

const SECTIONS: [&str; 8] = [
    "files", "blocks", "passages", "words", "meaning", "sample", "text", "other",
];

fn threads() -> usize {
    rayon::current_num_threads()
}

/// Settings of the small sections, and how far they may expand: honest lists stay far below.
const SECTION_BITS: u32 = 20;
const MAX_RATIO: u64 = 4096;

fn small_section(s: &[u8]) -> Result<Vec<u8>> {
    Ok(mengene::decompress_bounded(
        s,
        threads(),
        SECTION_BITS,
        s.len() as u64 * MAX_RATIO + 4096,
    )?)
}

/// Whether an archive carries an index of meaning, read from the section table alone.
pub fn has_meaning(input: &[u8]) -> bool {
    let mut b = Bytes(input);
    let _ = b.take(8);
    for name in SECTIONS {
        let Some(len) = b
            .take(8)
            .ok()
            .and_then(|l| usize::try_from(u64::from_le_bytes(l.try_into().unwrap())).ok())
        else {
            return false;
        };
        if name == "meaning" {
            return len > 0;
        }
        if b.take(4).and_then(|_| b.take(len)).is_err() {
            return false;
        }
    }
    false
}

impl<'a> Archive<'a> {
    pub fn open(input: &'a [u8]) -> Result<Self> {
        let mut b = Bytes(input);
        ensure!(
            input.starts_with(b"ASKZIP\0"),
            "this is not an askzip archive"
        );
        ensure!(b.take(8)? == MAGIC, "this archive needs a newer askzip");
        let mut s: Vec<&'a [u8]> = Vec::new();
        for name in SECTIONS {
            let len = u64::from_le_bytes(b.take(8)?.try_into()?);
            let crc = u32::from_le_bytes(b.take(4)?.try_into()?);
            let part = b.take(usize::try_from(len)?)?;
            // Text blocks and other files carry their own checksums, tested when they are opened.
            ensure!(
                name == "text" || name == "other" || crc32(part) == crc,
                "the archive is damaged ({name})"
            );
            s.push(part);
        }
        ensure!(b.0.is_empty(), "the archive has extra bytes at the end");
        let head: Value = serde_json::from_slice(&small_section(s[0])?)?;
        let num = |v: &Value| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .context("bad file list")
        };
        let text_len = num(&head["text"])?;
        let (count, sample_blocks, every) = (
            num(&head["passages"])?,
            num(&head["sample"])?,
            num(&head["every"])?,
        );
        let mut entries = Vec::new();
        for f in head["files"].as_array().context("bad file list")? {
            entries.push(Entry {
                path: f[0].as_str().context("bad file list")?.into(),
                size: num(&f[1])? as u64,
                is_text: num(&f[2])? == 1,
                executable: num(&f[3])? == 1,
                modified: num(&f[4])? as u64,
            });
        }
        let total = entries
            .iter()
            .filter(|e| e.is_text)
            .try_fold(0u64, |a, e| a.checked_add(e.size));
        ensure!(total == Some(text_len as u64), "bad file list");

        let n = text_len.div_ceil(BLOCK);
        ensure!(
            s[1].len() == n * 6
                && every > 0
                && sample_blocks <= n
                && sample_blocks <= MAX_SAMPLE / BLOCK,
            "bad block table"
        );
        ensure!(
            sample_blocks == 0
                || (sample_blocks - 1)
                    .checked_mul(every)
                    .is_some_and(|i| i < n),
            "bad block table"
        );
        let mut at = 0;
        let blocks: Vec<Block> = s[1]
            .chunks_exact(6)
            .map(|b| {
                let size = u16::from_le_bytes([b[0], b[1]]) as usize;
                at += size;
                Block {
                    at: at - size,
                    size,
                    crc: u32::from_le_bytes(b[2..].try_into().unwrap()),
                }
            })
            .collect();
        ensure!(at == s[6].len(), "bad block table");

        let places = small_section(s[2])?;
        let mut p = Bytes(&places);
        let (mut passages, mut end, mut line) = (Vec::new(), 0usize, 0i64);
        for _ in 0..count {
            let start = end
                .checked_add(read_varint(&mut p)? as usize)
                .context("bad passage list")?;
            let len = read_varint(&mut p)? as usize;
            let z = read_varint(&mut p)?;
            line = line.wrapping_add((z >> 1) as i64 ^ -((z & 1) as i64));
            end = start
                .checked_add(len)
                .filter(|e| *e <= text_len && len > 0)
                .context("bad passage list")?;
            passages.push(Passage {
                start,
                len,
                line: line.max(1) as usize,
            });
        }

        // The model reads its sample while the indexes load.
        let sample_len: usize = (0..sample_blocks)
            .map(|i| block_len(i * every, text_len))
            .sum();
        let (primed, (words, vectors)) = rayon::join(
            || Primed::open(s[5], sample_len, BITS),
            || {
                rayon::join(
                    || Words::read(s[3]),
                    || {
                        (!s[4].is_empty())
                            .then(|| Vectors::read(s[4], count))
                            .transpose()
                    },
                )
            },
        );
        let vectors = vectors?;
        ensure!(
            vectors.as_ref().is_none_or(|v| v.len == count),
            "bad vector section"
        );
        Ok(Archive {
            entries,
            passages,
            words: words?,
            vectors,
            model: head["model"].as_str().unwrap_or("").into(),
            text_len,
            sizes: SECTIONS
                .into_iter()
                .zip(s.iter().map(|s| s.len()))
                .collect(),
            blocks,
            primed: primed?,
            sample: (sample_blocks, every),
            body: s[6],
            other: s[7],
        })
    }

    pub fn block(&self, i: usize) -> Result<Vec<u8>> {
        let (b, len) = (&self.blocks[i], block_len(i, self.text_len));
        let (count, every) = self.sample;
        let raw = if i.is_multiple_of(every) && i / every < count {
            self.primed.sample()[i / every * BLOCK..][..len].to_vec()
        } else {
            let code = &self.body[b.at..b.at + b.size];
            if b.size == len {
                code.to_vec()
            } else {
                self.primed.decode(code, len)?
            }
        };
        ensure!(crc32(&raw) == b.crc, "the archive is damaged (block {i})");
        Ok(raw)
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Passages that start in a block.
    pub fn passages_in(&self, block: usize) -> std::ops::Range<usize> {
        let first = |at: usize| self.passages.partition_point(|p| p.start < at);
        first(block * BLOCK)..first((block + 1) * BLOCK)
    }

    /// The path of the file a place in the text stream belongs to.
    pub fn file_at(&self, at: usize) -> &str {
        let mut end = 0;
        for e in self.entries.iter().filter(|e| e.is_text) {
            end += e.size as usize;
            if at < end {
                return &e.path;
            }
        }
        ""
    }

    /// Every file, byte for byte.
    pub fn unpack(&self) -> Result<Vec<Vec<u8>>> {
        let text = (0..self.blocks.len())
            .into_par_iter()
            .map(|i| self.block(i))
            .collect::<Result<Vec<_>>>()?
            .concat();
        // The size is known from the file list, so a lying section stops before it expands.
        let want: u64 = self
            .entries
            .iter()
            .filter(|e| !e.is_text)
            .map(|e| e.size)
            .sum();
        let other = mengene::decompress_bounded(self.other, threads(), SECTION_BITS, want)?;
        ensure!(
            other.len() as u64 == want,
            "the file list does not match the data"
        );
        let (mut t, mut o) = (Bytes(&text), Bytes(&other));
        let files = self
            .entries
            .iter()
            .map(|e| {
                Ok(if e.is_text { &mut t } else { &mut o }
                    .take(e.size as usize)?
                    .to_vec())
            })
            .collect::<Result<_>>()?;
        if !t.0.is_empty() || !o.0.is_empty() {
            bail!("the file list does not match the data");
        }
        Ok(files)
    }
}

fn block_len(i: usize, text_len: usize) -> usize {
    BLOCK.min(text_len - i * BLOCK)
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(b: &mut Bytes) -> Result<u64> {
    let mut v = 0u64;
    for shift in (0..63).step_by(7) {
        let c = b.take(1)?[0];
        v |= ((c & 127) as u64) << shift;
        if c < 128 {
            return Ok(v);
        }
    }
    bail!("bad number")
}
