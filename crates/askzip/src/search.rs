//! Asking an archive a question.
//!
//! The small index picks candidates, their blocks are opened, and the candidates are then judged
//! by exact vectors and exact word counts, both taken from the text itself.

use crate::archive::{Archive, BLOCK};
use crate::embed::Embedder;
use crate::text::words;
use crate::vectors::{dot, DIM};
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Candidates by meaning, and blocks opened for their words.
const BY_MEANING: usize = 24;
const BY_WORDS: usize = 4;
const FROM_WORDS: usize = 12;
/// Candidates that get an exact vector.
const EXACT: usize = 24;
/// What a full word match adds to a cosine similarity.
const WORD_WEIGHT: f32 = 0.10;

#[derive(Debug, Clone)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    pub start: usize,
    pub score: f32,
    pub text: String,
}

pub struct Answer {
    pub hits: Vec<Hit>,
    /// How many blocks had to be opened.
    pub opened: usize,
}

pub fn ask(a: &Archive, model: Option<&Embedder>, question: &str, n: usize) -> Result<Answer> {
    let mut query: Vec<String> = words(question).collect();
    query.sort();
    query.dedup();
    let mut picked: BTreeSet<usize> = BTreeSet::new();
    let (mut q, mut near) = (Vec::new(), Vec::new());
    if let (Some(m), Some(v)) = (model, &a.vectors) {
        q = m.query(question)?;
        near = v.scores(&q);
        picked.extend(top(&near, BY_MEANING.max(n)));
    }
    let by_words = a.words.best(
        &query,
        if q.is_empty() {
            BY_WORDS.max(n) * 4
        } else {
            BY_WORDS
        },
    );

    // Open every block a candidate touches.
    let mut need: BTreeSet<usize> = BTreeSet::new();
    let span = |i: usize| {
        let p = &a.passages[i];
        p.start / BLOCK..=(p.start + p.len - 1) / BLOCK
    };
    picked.iter().for_each(|&i| need.extend(span(i)));
    by_words
        .iter()
        .flat_map(|&b| a.passages_in(b))
        .for_each(|i| need.extend(span(i)));
    let blocks: HashMap<usize, Vec<u8>> = need
        .into_par_iter()
        .map(|b| Ok((b, a.block(b)?)))
        .collect::<Result<_>>()?;
    let text = |i: usize| {
        let p = &a.passages[i];
        let mut raw = Vec::with_capacity(p.len);
        for b in span(i) {
            let (from, to) = (
                p.start.max(b * BLOCK) - b * BLOCK,
                (p.start + p.len).min((b + 1) * BLOCK) - b * BLOCK,
            );
            raw.extend_from_slice(&blocks[&b][from..to]);
        }
        String::from_utf8_lossy(&raw).into_owned()
    };

    // Exact word scores for everything in the opened word blocks and for the meaning candidates.
    let mean_len = (a.passages.iter().map(|p| p.len).sum::<usize>() as f32
        / a.passages.len().max(1) as f32)
        .max(1.0);
    let weights: Vec<f32> = query.iter().map(|w| a.words.weight(w)).collect();
    let best = weights.iter().sum::<f32>().max(1e-6);
    let word_score = |t: &str| {
        let mut count: HashMap<String, f32> = HashMap::new();
        words(t).for_each(|w| *count.entry(w).or_default() += 1.0);
        let k = 1.2 * (0.25 + 0.75 * t.len() as f32 / mean_len);
        query
            .iter()
            .zip(&weights)
            .filter_map(|(w, x)| count.get(w).map(|f| x * f / (f + k)))
            .sum::<f32>()
            / best
    };
    let mut found: BTreeMap<usize, (String, f32)> = BTreeMap::new();
    let mut from_words: Vec<(usize, String, f32)> = by_words
        .iter()
        .flat_map(|&b| a.passages_in(b))
        .map(|i| {
            let t = text(i);
            let s = word_score(&t);
            (i, t, s)
        })
        .filter(|x| x.2 > 0.0)
        .collect();
    from_words.sort_by(|x, y| y.2.total_cmp(&x.2));
    let limit = if q.is_empty() {
        FROM_WORDS.max(n)
    } else {
        FROM_WORDS
    };
    from_words
        .into_iter()
        .take(limit)
        .for_each(|(i, t, s)| drop(found.insert(i, (t, s))));
    for i in picked {
        found.entry(i).or_insert_with(|| {
            let t = text(i);
            let s = word_score(&t);
            (t, s)
        });
    }

    // Packed vectors choose who is worth an exact one.
    let mut last: Vec<(usize, String, f32)> = found
        .into_iter()
        .map(|(i, (t, w))| (i, t, w * if q.is_empty() { 1.0 } else { WORD_WEIGHT }))
        .collect();
    if let (Some(m), false) = (model, q.is_empty()) {
        last.sort_by(|x, y| (near[y.0] + y.2).total_cmp(&(near[x.0] + x.2)));
        last.truncate(EXACT.max(n));
        let texts: Vec<&str> = last.iter().map(|x| x.1.as_str()).collect();
        let exact = m.passages(&texts, |_| ())?;
        last.iter_mut()
            .zip(exact.chunks_exact(DIM))
            .for_each(|(x, v)| x.2 += dot(&q, v));
    }
    let mut hits: Vec<Hit> = last
        .into_iter()
        .map(|(i, text, score)| {
            let p = &a.passages[i];
            Hit {
                path: a.file_at(p.start).into(),
                line: p.line,
                start: p.start,
                score,
                text,
            }
        })
        .collect();
    hits.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.start.cmp(&y.start)));
    hits.truncate(n);
    Ok(Answer {
        hits,
        opened: blocks.len(),
    })
}

/// Indexes of the `n` highest values.
fn top(s: &[f32], n: usize) -> Vec<usize> {
    let mut i: Vec<usize> = (0..s.len()).collect();
    if n < i.len() {
        i.select_nth_unstable_by(n, |&a, &b| s[b].total_cmp(&s[a]));
        i.truncate(n);
    }
    i
}
