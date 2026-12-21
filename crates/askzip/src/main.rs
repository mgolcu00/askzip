use anyhow::{bail, ensure, Context, Result};
use askzip::archive::{has_meaning, is_text, pack, Archive};
use askzip::embed::{self, Embedder};
use askzip::search::{ask, Answer};
use askzip::vectors::{dot, DIM};
use askzip::{files, text};
use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "askzip: zip it, ask it

  askzip pack PATH [-o FILE.askz] [--no-meaning]   pack a file or folder
  askzip ask FILE.askz [QUESTION] [-n 3] [--json]  search by meaning and by words
  askzip unpack FILE.askz [-o FOLDER]              get every file back, byte for byte
  askzip info FILE.askz                            what is inside, and what it costs

Without QUESTION, ask reads one question per line.
--no-meaning packs without the search model; such an archive finds words only.";

struct Args {
    rest: Vec<String>,
    out: Option<PathBuf>,
    count: usize,
    json: bool,
    meaning: bool,
}

fn args() -> Result<Args> {
    let mut a = Args {
        rest: Vec::new(),
        out: None,
        count: 3,
        json: false,
        meaning: true,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "-o" => a.out = Some(it.next().context("-o needs a path")?.into()),
            "-n" => {
                a.count = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .filter(|n| (1..=100).contains(n))
                    .context("-n needs a number from 1 to 100")?
            }
            "--json" => a.json = true,
            "--no-meaning" => a.meaning = false,
            "-h" | "--help" => a.rest = vec!["help".into()],
            "-V" | "--version" => a.rest = vec!["version".into()],
            f if f.starts_with('-') && f.len() > 1 => bail!("unknown option {f}\n\n{USAGE}"),
            _ => a.rest.push(x),
        }
    }
    Ok(a)
}

fn main() {
    if let Err(e) = run() {
        eprintln!("askzip: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let a = args()?;
    let rest: Vec<&str> = a.rest.iter().map(String::as_str).collect();
    match rest.as_slice() {
        ["pack", path] => do_pack(Path::new(path), &a),
        ["ask", file] => do_ask(file, None, &a),
        ["ask", file, q @ ..] => do_ask(file, Some(q.join(" ")), &a),
        ["unpack", file] => do_unpack(Path::new(file), &a),
        ["info", file] => do_info(file),
        ["version"] => {
            println!("askzip {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

fn size(n: usize) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

fn load(file: &str) -> Result<Vec<u8>> {
    fs::read(file).with_context(|| file.to_string())
}

fn do_pack(path: &Path, a: &Args) -> Result<()> {
    let t = Instant::now();
    let path = path
        .canonicalize()
        .with_context(|| path.display().to_string())?;
    let out = match &a.out {
        Some(o) => o.clone(),
        None => PathBuf::from(format!(
            "{}.askz",
            path.file_name()
                .context("choose a name with -o")?
                .to_string_lossy()
        )),
    };
    ensure!(
        fs::symlink_metadata(&out).is_err(),
        "{} already exists",
        out.display()
    );
    let (found, left) = files::read(&path)?;
    left.iter()
        .for_each(|p| eprintln!("left out, not a regular file: {}", p.display()));
    let raw: usize = found.iter().map(|f| f.data.len()).sum();
    let live = std::io::stderr().is_terminal();
    let bytes = if a.meaning && found.iter().any(|f| is_text(&f.data)) {
        let m = Embedder::load()?;
        let read = |texts: &[&str]| {
            let v = m.passages(texts, |done| {
                if live {
                    eprint!("\rreading {done} of {} passages", texts.len());
                }
            });
            if live {
                eprint!("\r\x1b[K");
            }
            v
        };
        pack(&found, embed::NAME, Some(&read))?
    } else {
        pack(&found, "", None)?
    };
    // Nothing is written until the archive has given every byte back.
    let back = Archive::open(&bytes)?.unpack()?;
    ensure!(
        back.iter().zip(&found).all(|(b, f)| *b == f.data) && back.len() == found.len(),
        "the packed data did not match the files; nothing was written"
    );
    let mut f = fs::File::create_new(&out).with_context(|| out.display().to_string())?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    let share = bytes.len() as f64 * 100.0 / raw.max(1) as f64;
    println!(
        "{}  {} files, {} -> {} ({share:.1}%), checked, {:.1} s",
        out.display(),
        found.len(),
        size(raw),
        size(bytes.len()),
        t.elapsed().as_secs_f64()
    );
    Ok(())
}

fn do_ask(file: &str, question: Option<String>, a: &Args) -> Result<()> {
    let bytes = load(file)?;
    // The archive and the model load side by side.
    let (z, m) = std::thread::scope(|s| {
        let z = s.spawn(|| Archive::open(&bytes));
        let m = has_meaning(&bytes).then(Embedder::load);
        (z.join().unwrap(), m)
    });
    let z = z?;
    let m = match (&z.vectors, m) {
        (Some(_), Some(m)) => {
            ensure!(
                z.model == embed::NAME,
                "this archive was packed with another search model: {}",
                z.model
            );
            Some(m?)
        }
        _ => None,
    };
    let one = |q: &str| -> Result<()> {
        let t = Instant::now();
        let r = ask(&z, m.as_ref(), q, a.count)?;
        show(&z, m.as_ref(), q, r, t, a.json)
    };
    if let Some(q) = question {
        return one(&q);
    }
    let live = std::io::stdin().is_terminal();
    let prompt = || {
        if live {
            print!("\n\x1b[1m?\x1b[0m ");
            let _ = std::io::stdout().flush();
        }
    };
    prompt();
    for q in std::io::stdin().lock().lines() {
        let q = q?;
        if !q.trim().is_empty() {
            one(q.trim())?;
        }
        prompt();
    }
    Ok(())
}

fn show(
    z: &Archive,
    m: Option<&Embedder>,
    q: &str,
    r: Answer,
    t: Instant,
    json: bool,
) -> Result<()> {
    if json {
        let hits: Vec<_> = r.hits.iter().map(|h| serde_json::json!({"path": h.path, "line": h.line, "score": h.score, "text": h.text})).collect();
        println!("{}", serde_json::json!({"question": q, "hits": hits}));
        return Ok(());
    }
    if r.hits.is_empty() {
        println!("nothing found");
        return Ok(());
    }
    // Point at the sentence of each passage that is closest to the question.
    let parts: Vec<Vec<&str>> = r.hits.iter().map(|h| text::sentences(&h.text)).collect();
    let mut close: Vec<f32> = Vec::new();
    if let Some(m) = m {
        let flat: Vec<&str> = parts.iter().flatten().copied().collect();
        let v = m.query(q)?;
        close = m
            .passages(&flat, |_| ())?
            .chunks_exact(DIM)
            .map(|p| dot(&v, p))
            .collect();
    }
    let ms = t.elapsed().as_millis();
    let color = std::io::stdout().is_terminal();
    let paint = |s: &str, code: &str| {
        if color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    };
    let mut at = 0;
    for (h, p) in r.hits.iter().zip(&parts) {
        let c = close.get(at..at + p.len()).unwrap_or(&[]);
        at += p.len();
        let best = (0..c.len()).max_by(|&i, &j| c[i].total_cmp(&c[j]));
        println!("\n{}", paint(&format!("{}:{}", h.path, h.line), "36"));
        // The best sentence with its neighbours, or the start of the passage.
        let from = best.map_or(0, |b| b.saturating_sub(1));
        for (i, s) in p.iter().enumerate().skip(from).take(3) {
            println!(
                "  {}",
                if Some(i) == best {
                    paint(s, "1")
                } else {
                    paint(s, "2")
                }
            );
        }
    }
    println!(
        "\n{}",
        paint(
            &format!("{ms} ms, opened {} of {} blocks", r.opened, z.block_count()),
            "2"
        )
    );
    Ok(())
}

fn do_unpack(file: &Path, a: &Args) -> Result<()> {
    let bytes = load(&file.to_string_lossy())?;
    let z = Archive::open(&bytes)?;
    let to = match &a.out {
        Some(o) => o.clone(),
        None => {
            PathBuf::from(file.file_name().context("choose a folder with -o")?).with_extension("")
        }
    };
    files::write(&to, &z.entries, &z.unpack()?)?;
    println!("{}  {} files", to.display(), z.entries.len());
    Ok(())
}

fn do_info(file: &str) -> Result<()> {
    let bytes = load(file)?;
    let z = Archive::open(&bytes)?;
    let raw: u64 = z.entries.iter().map(|e| e.size).sum();
    println!(
        "{} files, {} in, {} packed, {} passages",
        z.entries.len(),
        size(raw as usize),
        size(bytes.len()),
        z.passages.len()
    );
    println!(
        "model: {}",
        if z.model.is_empty() {
            "none, words only"
        } else {
            &z.model
        }
    );
    for (name, n) in &z.sizes {
        println!(
            "  {name:<9}{:>10}  {:>5.1}%",
            size(*n),
            *n as f64 * 100.0 / raw.max(1) as f64
        );
    }
    Ok(())
}
