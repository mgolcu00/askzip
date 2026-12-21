//! Splitting text into passages and words.

/// Passages aim for this many bytes: about what one idea takes, and well inside the model's window.
const TARGET: usize = 700;
const MAX: usize = 1100;
/// Shorter paragraphs are joined with the next one.
const MIN: usize = 300;

/// Byte ranges of the passages of a file. They never overlap and skip blank space between paragraphs.
pub fn passages(text: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    for (a, b) in paragraphs(text) {
        if let Some((s, e)) = open {
            if e - s >= MIN || b - s > MAX {
                out.push((s, e));
                open = None;
            }
        }
        let start = open.map_or(a, |(s, _)| s);
        if b - start <= MAX {
            open = Some((start, b));
        } else {
            split(text, start, b, &mut out);
        }
    }
    out.extend(open);
    out
}

/// Runs of non-blank lines, trimmed.
fn paragraphs(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.trim_end().len();
        if end == at {
            out.extend(open.take());
        } else {
            open = Some((
                open.map_or(at + line.len() - line.trim_start().len(), |o| o.0),
                end,
            ));
        }
        at += line.len();
    }
    out.extend(open);
    out
}

/// Cuts a long paragraph after a line or a sentence, else at a space, else anywhere.
fn split(text: &str, mut a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
    while b - a > MAX {
        let mut stop = a + TARGET + (MAX - TARGET) / 2;
        while !text.is_char_boundary(stop) {
            stop -= 1;
        }
        let part = &text[a..stop];
        let late = |i: &usize| *i >= MIN;
        let cut = part
            .rfind('\n')
            .filter(late)
            .or_else(|| {
                [". ", "? ", "! ", "。"]
                    .iter()
                    .filter_map(|p| part.rfind(p).map(|i| i + p.trim_end().len()))
                    .max()
                    .filter(late)
            })
            .or_else(|| part.rfind(' ').filter(late))
            .unwrap_or(part.len());
        push(text, a, a + cut, out);
        a += cut;
    }
    push(text, a, b, out);
}

fn push(text: &str, a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
    let s = &text[a..b];
    let a = a + s.len() - s.trim_start().len();
    let b = a + text[a..b.max(a)].trim_end().len();
    if b > a {
        out.push((a, b));
    }
}

/// Sentences or lines of a passage, for pointing at the part that answers.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut from = 0;
        let bytes = line.as_bytes();
        for (i, c) in line.char_indices() {
            let end = i + c.len_utf8();
            let stop = matches!(c, '。' | '？' | '！')
                || (matches!(c, '.' | '?' | '!') && bytes.get(end) == Some(&b' '));
            if stop && end - from >= 25 {
                out.push(line[from..end].trim());
                from = end;
            }
        }
        out.push(line[from..].trim());
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Lower-case runs of letters, digits and underscores.
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_cover_every_word_once() {
        let long = "Uzun bir cümle yazıyoruz ve bitmiyor. ".repeat(200);
        let solid = "ş".repeat(5000);
        for text in [
            "",
            "\n\n \n",
            "one",
            "  a\n\n\n b \r\n\r\nc",
            &long,
            &solid,
            &format!("x\n\n{long}\n\n{solid}\nend\n"),
        ] {
            let mut last = 0;
            let mut seen = String::new();
            for (a, b) in passages(text) {
                assert!(a >= last && b > a && b - a <= MAX);
                assert!(text[last..a].trim().is_empty());
                seen.push_str(&text[a..b]);
                last = b;
            }
            assert!(text[last..].trim().is_empty());
            let solid = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(solid(&seen), solid(text));
        }
    }

    #[test]
    fn sentences_and_words() {
        assert_eq!(
            sentences("This is the first full sentence. And a second?\nLine v1.2 stays"),
            [
                "This is the first full sentence.",
                "And a second?",
                "Line v1.2 stays"
            ]
        );
        assert_eq!(
            words("Hello, ERR_4471 Çay!").collect::<Vec<_>>(),
            ["hello", "err_4471", "çay"]
        );
    }
}
