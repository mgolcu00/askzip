//! The search model: multilingual-e5-small, run on this machine.

use crate::bert::{Bert, WINDOW};
use crate::vectors::DIM;
use anyhow::{ensure, Context, Result};
use candle_core::Device;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use tokenizers::{Tokenizer, TruncationParams};

/// Written into archives: a query must use the model the passages were read with.
pub const NAME: &str = "intfloat/multilingual-e5-small@614241f";
const SOURCE: &str = "https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3";
const FILES: [(&str, &str, u64); 2] = [
    (
        "tokenizer.json",
        "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
        17_082_730,
    ),
    (
        "model.safetensors",
        "1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477",
        470_641_600,
    ),
];
const BATCH: usize = 64;

pub struct Embedder {
    model: Bert,
    tokenizer: Tokenizer,
}

/// `$ASKZIP_MODEL`, or a folder in the user's cache.
pub fn folder() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("ASKZIP_MODEL") {
        return Ok(d.into());
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cache")));
    Ok(cache
        .context("no home folder; set ASKZIP_MODEL")?
        .join("askzip/multilingual-e5-small-614241f"))
}

/// Downloads what is missing, once, and checks every file against its known hash.
pub fn fetch() -> Result<PathBuf> {
    let dir = folder()?;
    fs::create_dir_all(&dir)?;
    for (name, want, bytes) in FILES {
        let to = dir.join(name);
        // A file of the right size was checked against its hash when it was downloaded.
        match fs::metadata(&to) {
            Ok(m) if m.len() == bytes => continue,
            Ok(_) => fs::remove_file(&to)?,
            Err(_) => {}
        }
        let part = dir.join(format!("{name}.{}.part", std::process::id()));
        let mut body = ureq::get(format!("{SOURCE}/{name}"))
            .call()
            .with_context(|| format!("could not download {name}"))?;
        let size: u64 = body
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or(0);
        let mut from = body.body_mut().as_reader();
        let mut out = fs::File::create(&part)?;
        let fail = |e: std::io::Error| {
            let _ = fs::remove_file(&part);
            e
        };
        let (mut hash, mut buf, mut done, mut shown) = (Sha256::new(), vec![0u8; 1 << 20], 0u64, 0);
        loop {
            let n = from.read(&mut buf).map_err(fail)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(fail)?;
            done += n as u64;
            if size > 50 << 20 && done * 100 / size > shown {
                shown = done * 100 / size;
                eprint!(
                    "\rdownloading the search model, once: {shown}% of {} MB",
                    size / 1_000_000
                );
            }
        }
        if shown > 0 {
            eprintln!();
        }
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != want {
            let _ = fs::remove_file(&part);
        }
        ensure!(
            got == want,
            "{name}: the download does not match its known hash"
        );
        fs::rename(&part, &to)?;
    }
    Ok(dir)
}

impl Embedder {
    pub fn load() -> Result<Self> {
        let dir = fetch()?;
        let device = if std::env::var_os("ASKZIP_CPU").is_some() {
            Device::Cpu
        } else {
            gpu()
        };
        let (tokenizer, model) = std::thread::scope(|s| {
            let t = s.spawn(|| Tokenizer::from_file(dir.join("tokenizer.json")));
            let weights = fs::read(dir.join("model.safetensors"))?;
            let model = Bert::load(&weights, &device)?;
            anyhow::Ok((t.join().unwrap(), model))
        })?;
        let mut tokenizer = tokenizer.map_err(anyhow::Error::msg)?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: WINDOW,
                ..Default::default()
            }))
            .map_err(anyhow::Error::msg)?;
        tokenizer.with_padding(None);
        Ok(Embedder { model, tokenizer })
    }

    pub fn query(&self, q: &str) -> Result<Vec<f32>> {
        self.run("query: ", &[q], |_| ())
    }

    /// One row of DIM values per text, in order. `progress` hears how many are done.
    pub fn passages(&self, texts: &[&str], progress: impl Fn(usize)) -> Result<Vec<f32>> {
        self.run("passage: ", texts, progress)
    }

    fn run(&self, prefix: &str, texts: &[&str], progress: impl Fn(usize)) -> Result<Vec<f32>> {
        let mut out = vec![0f32; texts.len() * DIM];
        // Similar lengths share a batch, so little is spent on padding.
        let mut order: Vec<usize> = (0..texts.len()).collect();
        order.sort_by_key(|&i| texts[i].len());
        let mut done = 0;
        for ids in order.chunks(BATCH) {
            let batch: Vec<String> = ids
                .iter()
                .map(|&i| format!("{prefix}{}", texts[i]))
                .collect();
            let enc = self
                .tokenizer
                .encode_batch(batch, true)
                .map_err(anyhow::Error::msg)?;
            let long = enc.iter().map(|e| e.get_ids().len()).max().unwrap_or(0);
            let lengths: Vec<usize> = enc.iter().map(|e| e.get_ids().len()).collect();
            // Token 1 is padding.
            let tokens = enc
                .iter()
                .flat_map(|e| {
                    e.get_ids()
                        .iter()
                        .copied()
                        .chain(std::iter::repeat(1))
                        .take(long)
                })
                .collect();
            for (row, &i) in self.model.forward(tokens, &lengths)?.iter().zip(ids) {
                out[i * DIM..][..DIM].copy_from_slice(row);
            }
            done += ids.len();
            progress(done);
        }
        ensure!(
            out.iter().all(|x| x.is_finite()),
            "the model returned a broken vector"
        );
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
fn gpu() -> Device {
    Device::new_metal(0).unwrap_or(Device::Cpu)
}

#[cfg(not(target_os = "macos"))]
fn gpu() -> Device {
    Device::Cpu
}
