# The askzip file format, version 1

All numbers are little-endian. "Squeezed" means compressed with Mengene's own
container (`mengene::compress`, 20 table bits, 4 MiB blocks).

```
magic     8 bytes  "ASKZIP" 0x00 0x01
section × 8, in this order:
  length  u64
  crc32   u32      over the section bytes (not checked for "text" and "other",
                   whose blocks carry their own checksums)
  bytes   length
```

Nothing may follow the last section.

| # | Section | Contents |
|---|---|---|
| 0 | files | squeezed JSON: `model` (search model id or ""), `text` (bytes of text), `passages` (count), `sample` (blocks in the sample), `every` (sample spacing), `files`: `[path, size, is_text, executable, modified]` per file, in archive order |
| 1 | blocks | per text block: coded size `u16` (0 = in the sample, equal to the block size = stored raw), CRC-32 of the raw block `u32` |
| 2 | passages | squeezed varints per passage: gap from the end of the previous passage, length, line step (zigzag) |
| 3 | words | block lists per word, see below |
| 4 | meaning | packed passage vectors, see below; empty without a search model |
| 5 | sample | the sample blocks, coded with a fresh model |
| 6 | text | the coded text blocks, back to back |
| 7 | other | squeezed concatenation of the files that are not text |

## Text

The text files (valid UTF-8 without NUL) are joined in archive order into one
stream and cut into 16 KiB blocks. Block `i` is in the sample when
`i % every == 0 && i / every < sample`. A model with 2^17 buckets reads the
sample blocks in order; every other block is coded by a copy of that model, so
it opens on its own.

## Passages

Passages are byte ranges of the text stream, at most 1,100 bytes, cut at blank
lines, then line ends, sentence ends or spaces. Small paragraphs are joined up
to 300 bytes. Lines count from 1 within each file.

## Words

Words are lower-cased runs of letters, digits and `_`, hashed (FNV-1a, folded
to 26 bits). For each word the archive lists the blocks in which a passage
holding it starts. A word in more than one block in eight keeps an empty list.

```
blocks u32, words u32, then a bit stream (most significant bit first):
  per word in hash order: hash gap (Rice), list length + 1 (Elias gamma),
                          block gaps (Rice)
```

The Rice parameter is `floor(log2(0.7 × range / count))`, at least 0.

## Meaning

```
rows u32, turned u8, kept axes k u16, mean 384 × f32
turned = 1: per axis: scale f32, 384 × i8 (value = i8 / 127 × scale)
turned = 0: k × u16 indexes of the kept dimensions
then levels: an arithmetic-coded stream, rows × k values
```

Each vector minus the mean is projected on the kept axes and rounded with step
0.06 to a level in -100..=100. Axes come from the covariance of the vectors
when there are at least 2,000 of them; axes where every level is 0 are
dropped. Levels are coded per axis with adaptive binary contexts: zero, sign,
then one bit per magnitude step. The similarity of a query `q` with passage
`r` is `q · mean + Σ level[r][j] × 0.06 × (q · axis[j])`.
