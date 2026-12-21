use mengene::{compress, decompress, Options, Primed};

fn opts(block: usize) -> Options {
    Options {
        bits: 14,
        block,
        threads: 3,
    }
}

fn noise(n: usize, mut s: u64) -> Vec<u8> {
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 24) as u8
        })
        .collect()
}

fn check(data: &[u8], block: usize) -> usize {
    let c = compress(data, opts(block));
    assert!(
        decompress(&c, 3).as_deref() == Ok(data),
        "len {} block {block}",
        data.len()
    );
    c.len()
}

#[test]
fn every_small_length() {
    let n = noise(300, 9);
    for len in 0..300 {
        check(&n[..len], 1 << 20);
        check(&vec![b'a'; len], 97);
    }
}

#[test]
fn shapes() {
    let text = "bir varmış bir yokmuş, evvel zaman içinde. ".repeat(5000);
    assert!(check(text.as_bytes(), 1 << 20) < 1000);
    assert!(check(&vec![0; 500_000], 1 << 20) < 500);
    let few: Vec<u8> = noise(200_000, 3).iter().map(|b| b & 3).collect();
    assert!(check(&few, 1 << 16) < 52_500);
    let ramp: Vec<u8> = (0..60_000u32).flat_map(|i| (i * 7).to_le_bytes()).collect();
    check(&ramp, 50_001);
}

#[test]
fn incompressible_grows_only_by_headers() {
    assert_eq!(check(&noise(100_000, 5), 1 << 20), 100_000 + 26);
}

/// Damaged input must give an error, never a panic or wrong data.
#[test]
fn damaged_input_is_refused() {
    let data = "damage me ".repeat(300).into_bytes();
    let good = compress(&data, opts(1000));
    for cut in 0..good.len() {
        assert!(decompress(&good[..cut], 1).is_err(), "cut {cut}");
    }
    for at in 0..good.len() {
        for flip in [1u8, 0x80, 0xFF] {
            let mut bad = good.clone();
            bad[at] ^= flip;
            // A few bits do not matter: the memory field and the tail of a block's code.
            if let Ok(d) = decompress(&bad, 1) {
                assert!(d == data, "byte {at} flip {flip}");
            }
        }
    }
    for seed in 1..300 {
        let _ = decompress(&noise(200, seed), 1);
    }
}

#[test]
fn primed_blocks_open_alone() {
    let text: String = (0..4000)
        .map(|i| format!("record {i} holds value {} for the test\n", i * 37 % 1009))
        .collect();
    let data = text.as_bytes();
    let (p, code) = Primed::new(&data[..20_000], 14);
    let q = Primed::open(&code, 20_000, 14).unwrap();
    assert_eq!(q.sample(), &data[..20_000]);
    let cold = compress(&data[60_000..64_000], opts(1 << 20)).len();
    let mut blocks: Vec<&[u8]> = data.chunks(4000).collect();
    blocks.push(b"");
    for b in blocks.iter().rev() {
        let c = p.encode(b);
        assert!(c.len() < cold);
        assert_eq!(q.decode(&c, b.len()).as_deref(), Ok(*b));
        assert!(q.decode(&c[..c.len() - 1], b.len()).is_err());
    }
    assert!(Primed::open(&code[..code.len() / 2], 20_000, 14).is_err());
}
