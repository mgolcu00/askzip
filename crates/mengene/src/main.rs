use std::process::ExitCode;

const USAGE: &str = "mengene c|d INPUT OUTPUT [-m BITS] [-b BLOCK_MB] [-t THREADS]";

fn run() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        return Err(USAGE.into());
    }
    let mut o = mengene::Options::default();
    for f in a[3..].chunks(2) {
        let v: usize = f.get(1).and_then(|v| v.parse().ok()).ok_or(USAGE)?;
        match f[0].as_str() {
            "-m" if (10..=24).contains(&v) => o.bits = v as u32,
            "-b" if (1..=1024).contains(&v) => o.block = v << 20,
            "-t" if v > 0 => o.threads = v,
            _ => return Err(USAGE.into()),
        }
    }
    let data = std::fs::read(&a[1]).map_err(|e| format!("{}: {e}", a[1]))?;
    let out = match a[0].as_str() {
        "c" => mengene::compress(&data, o),
        "d" => mengene::decompress(&data, o.threads).map_err(|e| format!("{}: {e:?}", a[1]))?,
        _ => return Err(USAGE.into()),
    };
    std::fs::write(&a[2], out).map_err(|e| format!("{}: {e}", a[2]))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
