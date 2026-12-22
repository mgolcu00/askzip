<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.svg">
  <img alt="askzip: 15.6 MB of Wikipedia in 5.6 MB with a search index, smaller than zip at 6.1 MB" src="docs/media/hero-light.svg" width="880">
</picture>

[![License: MIT or Apache-2.0](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-2b54d9)](#license)
![unsafe: forbidden](https://img.shields.io/badge/unsafe-forbidden-2b54d9)

**A zip you can ask questions.** askzip packs a folder into one file that is
smaller than a zip of it, and answers questions about it in plain language
without unpacking it. Ask in Turkish about English text and it still finds the
passage. Everything runs on your machine.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/demo-en-dark.gif">
    <img src="docs/media/demo-en-light.gif" alt="askzip packs 490 Wikipedia articles from 15.6 MB to 5.6 MB, then answers a question asked in Turkish with the right English passage, opening 21 of 951 blocks" width="880">
  </picture>
</p>

## Quick start

```sh
cargo install --locked --git https://github.com/mgolcu00/askzip askzip

askzip pack wiki/                           # wiki.askz  490 files, 15.6 MB -> 5.6 MB (36.1%), checked
askzip ask wiki.askz "Who won Super Bowl 50?"
askzip ask wiki.askz "Super Bowl 50'yi kim kazandı?"
askzip ask wiki.askz                        # one question per line
askzip unpack wiki.askz                     # every file back, byte for byte
```

`ask --json` prints the results for scripts, `-n 10` returns more of them, and
`pack --no-meaning` leaves the model out for a smaller file searched by words.

## Why

Search usually costs space. To search a folder by meaning you keep the files,
plus a vector index that is often as large as the text, plus a database to
hold it. Compression goes the other way: a zip is small, but to find anything
you unpack it all.

askzip keeps one file that is both. On the benchmark below the whole archive,
search index included, is 8% smaller than `zip -9` and answers 93% of real
questions with the right passage in its top five.

## Results

490 Wikipedia articles (15,574,419 bytes) and the 1,190 questions people wrote
about them for [SQuAD](https://rajpurkar.github.io/SQuAD-explorer/). The same
questions in professional Turkish translation come from
[XQuAD](https://github.com/google-deepmind/xquad). A question counts as answered
when a returned passage contains the place of its answer.

| File | Size | Finds by meaning |
|---|---:|---|
| the articles | 15.6 MB | |
| `zip -9` | 6.13 MB | no |
| `gzip -9` (tar) | 5.84 MB | no |
| **askzip** | **5.62 MB** | **yes** |
| `zstd --ultra -22` (tar) | 4.34 MB | no |
| `xz -9e` (tar) | 4.28 MB | no |

| Questions | Right passage first | In the top 5 | In the top 10 |
|---|---:|---:|---:|
| English, askzip | 77.3% | **93.2%** | 95.0% |
| English, words only (`--no-meaning`) | 63.1% | 79.8% | 82.6% |
| Turkish, askzip | 40.7% | **62.2%** | 68.1% |
| Turkish, words only | 14.5% | 24.1% | 28.2% |

A question takes about 0.2 s on an Apple M5 Max and opens about 20 of the 951
blocks. Packing takes about 2 minutes, most of it the search model reading every
passage. Opening an archive takes one to two seconds, so for many questions run
`askzip ask wiki.askz` and type them one per line.
[docs/BENCHMARK.md](docs/BENCHMARK.md) has the details and how to rerun them.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/flow-dark.svg">
  <img alt="Read the small index, open a few blocks, rank the candidates exactly" src="docs/media/flow-light.svg" width="880">
</picture>

**Small blocks that compress like one stream.** Text is cut into 16 KB blocks
so any one of them opens alone. Small blocks normally compress badly, because
each starts with an empty model. askzip first lets the model read a 1 MB sample
of the archive itself, stores that sample once, and starts every block from a
copy of the warmed model. On 7 MB of Rust documentation a cold 4 KB block came
out at 40.7% of its size and a warmed one at 21.7%, below zstd with a 1 MB
dictionary (25.8%). The compressor,
[Mengene](crates/mengene), predicts each bit from twelve contexts and a match
model, mixes them with a small integer network and codes them arithmetically.
It uses integers only, so every machine decodes the same bytes.

**Meaning in about 50 bytes a passage.** Each passage of about 700 bytes gets a
384-number vector from
[multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small).
Stored as floats that is 1,536 bytes, twice the text. askzip turns the vectors
to their own main axes, rounds them with one step, drops the axes that carry
nothing and codes the rest adaptively: 49 bytes a passage here, 7% of the text.

**Exact where it matters.** The packed vectors only have to pick about 24
candidates. Their blocks are opened and the model reads the candidates again,
so the final order uses exact vectors that were never stored. A small list of
which blocks hold which words catches names and codes that meaning misses. The
reply points at the sentence closest to the question.

The parts are known ideas: context mixing, dictionary priming, transform coding
of vectors, recomputing embeddings instead of storing them (as
[LEANN](https://github.com/yichuan-w/LEANN) does). As far as I know, no other tool
puts them in one file that is smaller than a zip.

## Install

You need [Rust](https://rustup.rs); the command is in the quick start above.
The first `pack` or `ask` downloads the search model once from Hugging Face:
488 MB, checked against pinned SHA-256 hashes, kept in `~/.cache/askzip`
(`ASKZIP_MODEL` picks another folder). After that askzip needs no network. On
macOS it runs the model on the GPU; elsewhere, or with `ASKZIP_CPU=1`, on the
CPU, where packing is several times slower.

## Limits

- Version 0.0.1. The file format may still change.
- Only UTF-8 text is searched. Other files are stored and come back exact, but
  PDFs, images and office files are not read, and binary data compresses worse
  than with xz.
- Everything is held in memory while packing and unpacking.
- Packing is slow: about 1 MB a second for compression, plus the model.
- Empty folders, symbolic links, owners and permissions other than the
  executable bit are not kept. Packing says what it left out.
- Questions in a different language from the text find the answer less often:
  62% in the top five for Turkish questions on English text.
- Like any decompressor, a hostile archive can cost time. askzip checks
  every section, refuses sizes it cannot trust before it allocates, and never
  writes outside the target folder or into an existing one.

## Layout

| Path | What |
|---|---|
| [crates/mengene](crates/mengene) | the compressor, a library with no dependencies |
| [crates/askzip](crates/askzip) | the archive, the search and the CLI |
| [docs/FORMAT.md](docs/FORMAT.md) | the file format |
| [docs/BENCHMARK.md](docs/BENCHMARK.md) | the measurements and how to rerun them |
| [bench](bench) | builds the benchmark folder and questions |

## License

MIT or Apache-2.0, at your option. The search model is MIT licensed by its
authors. The benchmark data (SQuAD, XQuAD) is CC BY-SA 4.0 and is downloaded,
not included.
