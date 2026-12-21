//! Measures search: eval ARCHIVE QUESTIONS.tsv [--words]
//! A question counts as found when a returned passage holds the place of its answer.

use askzip::{archive::Archive, embed::Embedder, search::ask};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1])?;
    let t = Instant::now();
    let z = Archive::open(&bytes)?;
    println!("open the archive: {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    let m = if a.iter().any(|x| x == "--words") {
        None
    } else {
        Some(Embedder::load()?)
    };
    println!("load the model: {} ms", t.elapsed().as_millis());
    let mut starts = std::collections::HashMap::new();
    let mut at = 0;
    for e in z.entries.iter().filter(|e| e.is_text) {
        starts.insert(e.path.as_str(), at);
        at += e.size as usize;
    }
    let file = std::fs::read_to_string(&a[2])?;
    let (mut found, mut ms, mut n, mut opened) = ([0; 3], Vec::new(), 0, 0);
    for row in file.lines() {
        let f: Vec<&str> = row.split('\t').collect();
        let gold = starts[f[0]] + f[1].parse::<usize>()?;
        let t = Instant::now();
        let r = ask(&z, m.as_ref(), f[2], 10)?;
        ms.push(t.elapsed().as_secs_f64() * 1e3);
        opened += r.opened;
        n += 1;
        if let Some(rank) = r
            .hits
            .iter()
            .position(|h| (h.start..h.start + h.text.len()).contains(&gold))
        {
            for (f, k) in found.iter_mut().zip([1, 5, 10]) {
                *f += (rank < k) as usize;
            }
        }
    }
    ms.sort_by(f64::total_cmp);
    let p = |f: usize| f as f64 * 100.0 / n as f64;
    println!(
        "{n} questions: top-1 {:.1}%, top-5 {:.1}%, top-10 {:.1}%",
        p(found[0]),
        p(found[1]),
        p(found[2])
    );
    println!(
        "median {:.0} ms, {:.1} blocks opened of {}",
        ms[n / 2],
        opened as f64 / n as f64,
        z.block_count()
    );
    Ok(())
}
