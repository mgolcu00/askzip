# Benchmark

## Data

- **Text:** every article of SQuAD 1.1 (train and dev): 490 Wikipedia articles,
  20,958 paragraphs, 15,574,419 bytes, one `.txt` file per article with
  paragraphs separated by blank lines.
- **Questions:** the 1,190 questions of XQuAD, written by people for SQuAD and
  translated into Turkish by professional translators. Each question has the
  byte offset of its answer in its article.
- **Counted as found:** a returned passage contains the answer's offset. Many
  questions have more than one passage that answers them, so the numbers
  understate a little.

```sh
python3 bench/squad.py /tmp/askzip-bench        # downloads 36 MB, writes wiki/ en.tsv tr.tsv
cargo build --release --examples
target/release/askzip pack /tmp/askzip-bench/wiki -o wiki.askz
target/release/examples/eval wiki.askz /tmp/askzip-bench/en.tsv
target/release/examples/eval wiki.askz /tmp/askzip-bench/tr.tsv
target/release/examples/eval wiki.askz /tmp/askzip-bench/tr.tsv --words   # without the model
```

## Size

| | Bytes | Of the text |
|---|---:|---:|
| text blocks | 3,581,546 | 23.0% |
| sample | 270,815 | 1.7% |
| meaning | 1,125,856 | 7.2% |
| words | 598,525 | 3.8% |
| passages, blocks, files | 41,615 | 0.3% |
| **askzip** | **5,618,474** | **36.1%** |
| `zip -9 -r` | 6,131,553 | 39.4% |
| `tar` + `gzip -9` | 5,840,468 | 37.5% |
| `tar` + `zstd --ultra -22` | 4,339,311 | 27.9% |
| `tar` + `xz -9e` | 4,283,328 | 27.5% |

The text alone, sample included, takes 24.7%, so it is smaller than with
xz (27.5%) even though every 16 KB block opens alone.

## Search

| | Top 1 | Top 5 | Top 10 |
|---|---:|---:|---:|
| English | 77.3% | 93.2% | 95.0% |
| Turkish | 40.7% | 62.2% | 68.1% |
| English, words only | 63.1% | 79.8% | 82.6% |
| Turkish, words only | 14.5% | 24.1% | 28.2% |

For reference, the same model with full float vectors and no compression,
searched by brute force in Python, puts the right paragraph in the top 5 for
90.9% of English and 63.2% of Turkish questions; plain BM25 for 88.5% and
25.5%. The packed index plus the exact second look gets back what the packing
loses. The words-only rows are lower than BM25 because askzip lists words per
block and drops words that are in more than one block in eight, to keep the
index at 3.8% of the text.

## Time

Apple M5 Max, macOS, the search model on the GPU, while other builds were
running on the same machine:

| | |
|---|---|
| pack 15.6 MB | about 2 minutes |
| open the archive | 1 to 2 s |
| one question, archive open | 0.2 s median |
| unpack all | 9.5 s (44 s of CPU time over 12 cores) |

## What was tried and dropped

- macOS's built-in `NLContextualEmbedding`: 7% top 5 on another set of
  questions. It is not trained for search.
- 1-bit vectors (48 bytes): 67% top 5 in English before the exact second look,
  against 87% for the rotated and rounded vectors at about the same size.
- Half precision on the CPU and exact reranking of fewer than 24 candidates:
  slightly worse, not much faster.
