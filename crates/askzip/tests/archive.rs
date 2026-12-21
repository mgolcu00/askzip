use askzip::archive::{pack, Archive, Entry, File, BLOCK};
use askzip::files;
use askzip::search::ask;
use askzip::vectors::DIM;
use mengene as _;

fn file(path: &str, data: impl Into<Vec<u8>>) -> File {
    File {
        path: path.into(),
        data: data.into(),
        executable: path.ends_with(".sh"),
        modified: 1_700_000_000,
    }
}

fn noise(n: usize, mut s: u64) -> Vec<u8> {
    std::iter::repeat_with(|| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 24) as u8
    })
    .take(n)
    .collect()
}

fn folder() -> Vec<File> {
    let mut long = String::new();
    for i in 0..9000 {
        long += &format!(
            "Kayıt {i}: the pump in hall {} ran for {} hours.\n",
            i % 17,
            i * 31 % 97
        );
        if i % 6 == 0 {
            long.push('\n');
        }
    }
    long += "\nThe spare key is with the neighbour, code QX_7781.\n";
    vec![
        file("a/long.txt", long),
        file("a/pic.bin", noise(40_000, 3)),
        file("empty", ""),
        file("nul.txt", b"text\0with a zero".to_vec()),
        file("run.sh", "#!/bin/sh\r\necho hi\r\n"),
        file("solid.txt", "é".repeat(BLOCK)),
        file("z/son.md", "# Bitti\n\nson satır, yeni satır yok"),
    ]
}

/// Stands in for the model: a vector made from letters.
fn letters(texts: &[&str]) -> anyhow::Result<Vec<f32>> {
    Ok(texts
        .iter()
        .flat_map(|t| {
            let mut v = vec![0.01f32; DIM];
            t.bytes().for_each(|b| v[b as usize] += 1.0);
            let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.into_iter().map(move |x| x / l)
        })
        .collect())
}

#[test]
fn every_byte_comes_back() {
    let all = folder();
    for n in 0..=all.len() {
        for embed in [None, Some(&letters as askzip::archive::Embed)] {
            let bytes = pack(&all[..n], "letters", embed).unwrap();
            let z = Archive::open(&bytes).unwrap();
            let back = z.unpack().unwrap();
            assert_eq!(back.len(), n);
            for ((b, f), e) in back.iter().zip(&all).zip(&z.entries) {
                assert!(*b == f.data, "{}", f.path);
                assert_eq!(
                    (&e.path, e.executable, e.modified),
                    (&f.path, f.executable, f.modified)
                );
            }
            assert_eq!(z.vectors.is_some(), embed.is_some());
        }
    }
}

#[test]
fn rare_words_are_found_with_file_and_line() {
    let all = folder();
    let bytes = pack(&all, "", None).unwrap();
    let z = Archive::open(&bytes).unwrap();
    let hits = ask(&z, None, "where is qx_7781?", 3).unwrap().hits;
    assert_eq!(hits[0].path, "a/long.txt");
    let text = std::str::from_utf8(&all[0].data).unwrap();
    let passage: String = text
        .lines()
        .skip(hits[0].line - 1)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(passage.starts_with(&hits[0].text));
    assert!(hits[0].text.contains("QX_7781"));
    assert!(ask(&z, None, "zzzz", 3).unwrap().hits.is_empty());
    assert!(ask(&z, None, "", 3).unwrap().hits.is_empty());
}

/// A damaged archive gives an error, never a panic and never wrong files.
#[test]
fn damage_is_noticed() {
    let all = vec![
        file(
            "a.txt",
            "some text that repeats, some text that ends. ".repeat(900),
        ),
        file("b.bin", noise(3000, 5)),
    ];
    let good = pack(&all, "letters", Some(&letters)).unwrap();
    let try_it = |b: &[u8]| Archive::open(b).and_then(|z| z.unpack());
    for cut in (0..good.len()).step_by(7) {
        assert!(try_it(&good[..cut]).is_err(), "cut {cut}");
    }
    for at in (0..good.len()).step_by(3) {
        let mut bad = good.clone();
        bad[at] ^= 1 << (at % 8);
        if let Ok(files) = try_it(&bad) {
            assert!(
                files.iter().zip(&all).all(|(b, f)| *b == f.data),
                "byte {at}"
            );
        }
    }
}

#[test]
fn unsafe_paths_are_refused() {
    let root = std::env::temp_dir().join(format!("askzip-test-{}", std::process::id()));
    for path in ["../up", "/etc/x", "a/../../b", "", "a\\..\\b"] {
        let e = Entry {
            path: path.into(),
            size: 0,
            is_text: true,
            executable: false,
            modified: 0,
        };
        assert!(files::write(&root, &[e], &[Vec::new()]).is_err(), "{path}");
        assert!(!root.exists());
    }
    let all = folder();
    let bytes = pack(&all, "", None).unwrap();
    let z = Archive::open(&bytes).unwrap();
    files::write(&root, &z.entries, &z.unpack().unwrap()).unwrap();
    assert!(
        files::write(&root, &z.entries, &z.unpack().unwrap()).is_err(),
        "never writes into an existing folder"
    );
    let (again, left) = files::read(&root).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(left.is_empty());
    assert_eq!(again.len(), all.len());
    for (x, y) in again.iter().zip(&all) {
        assert!(
            x.path == y.path
                && x.data == y.data
                && x.executable == y.executable
                && x.modified == y.modified,
            "{}",
            y.path
        );
    }
}

/// A tiny section must not be able to claim gigabytes.
#[test]
fn bombs_are_refused_before_work() {
    let bomb = mengene::compress(
        &vec![0u8; 8 << 20],
        mengene::Options {
            bits: 20,
            block: 4 << 20,
            threads: 2,
        },
    );
    assert!(bomb.len() < 2000);
    assert!(mengene::decompress_bounded(&bomb, 2, 20, (bomb.len() * 4096) as u64).is_err());
    let mut lying = bomb.clone();
    lying[4] = 24;
    assert!(mengene::decompress_bounded(&lying, 2, 20, u64::MAX).is_err());
    assert_eq!(
        mengene::decompress_bounded(&bomb, 2, 20, 8 << 20)
            .unwrap()
            .len(),
        8 << 20
    );
}

#[test]
fn backslash_names_are_refused_when_packing() {
    let root = std::env::temp_dir().join(format!("askzip-bs-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a\\b.txt"), "x").unwrap();
    let r = files::read(&root);
    std::fs::remove_dir_all(&root).unwrap();
    assert!(r.is_err());
}
