//! Puts one source's word timing on another source's words. Ported from Word Sync for Spicy Lyrics
//! by a5phalt (github.com/a5phalt/spicy-lyrics-word-sync, AGPL-3.0).
use super::{line_of, Line, Lyrics, Syllable, Timing};

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x3005..=0x3006)
}

/// Lower case letters and digits only, without accents common in Latin script.
pub fn norm(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ō' | 'ő' => 'o',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            c => c,
        })
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Words, or single characters in Chinese and Japanese. Punctuation stays with its word.
fn tokenize(text: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for word in text.split_whitespace() {
        let mut open = false;
        for c in word.chars() {
            match out.last_mut() {
                Some(last) if open && (!c.is_alphanumeric() || (!cjk(c) && !last.0.chars().any(cjk))) => last.0.push(c),
                _ => {
                    out.push((c.to_string(), true));
                    open = true;
                }
            }
        }
        if let Some(last) = out.last_mut() {
            last.1 = false;
        }
    }
    out
}

fn similar(a: &str, b: &str) -> f32 {
    if a == b {
        return 3.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 3 {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut next = vec![i];
        for j in 1..=b.len() {
            next.push((row[j] + 1).min(next[j - 1] + 1).min(row[j - 1] + usize::from(a[i - 1] != b[j - 1])));
        }
        row = next;
    }
    if 1.0 - row[b.len()] as f32 / a.len().max(b.len()) as f32 >= 0.6 { 1.5 } else { 0.0 }
}

struct Word {
    text: String,
    key: String,
    joined: bool,
    line: usize,
    time: Option<(f64, f64)>,
}

struct Heard {
    key: String,
    start: f64,
    end: f64,
}

/// The best in-order match. A word has to sound within `reach` seconds of its own line.
fn pair(words: &[Word], heard: &[Heard], lines: &[Line], reach: f64) -> Vec<(usize, usize)> {
    let (n, m) = (words.len(), heard.len());
    let score = |i: usize, j: usize| {
        let line = &lines[words[i].line];
        let away = (line.start - heard[j].start).max(heard[j].start - line.end).max(0.0);
        if words[i].key.is_empty() || away > reach {
            return 0.0;
        }
        let s = similar(&words[i].key, &heard[j].key);
        if s > 0.0 { s - away as f32 * 0.2 } else { 0.0 }
    };
    let mut best = vec![0f32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let p = score(i, j);
            let both = if p > 0.0 { best[at(i + 1, j + 1)] + p } else { 0.0 };
            best[at(i, j)] = best[at(i + 1, j)].max(best[at(i, j + 1)]).max(both);
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if best[at(i, j)] == best[at(i + 1, j)] {
            i += 1;
        } else if best[at(i, j)] == best[at(i, j + 1)] {
            j += 1;
        } else {
            out.push((i, j));
            i += 1;
            j += 1;
        }
    }
    out
}

/// `text`: line-synced lyrics whose words are trusted. `timed`: word-synced ones used for their
/// timing only. Nothing when the two are too different.
pub fn apply(text: &Lyrics, timed: &Lyrics) -> Option<Lyrics> {
    let lines = &text.lines;
    let mut words: Vec<Word> = Vec::new();
    for (line, l) in lines.iter().enumerate() {
        words.extend(tokenize(&l.text()).into_iter().map(|(t, joined)| Word { key: norm(&t), text: t, joined, line, time: None }));
    }
    let mut heard: Vec<Heard> = Vec::new();
    for l in &timed.lines {
        let mut whole: Vec<(String, f64, f64)> = Vec::new();
        let mut joined = false;
        for s in &l.syllables {
            match whole.last_mut() {
                Some(w) if joined && !s.text.chars().any(cjk) && !w.0.chars().any(cjk) => {
                    w.0.push_str(&s.text);
                    w.2 = s.end;
                }
                _ => whole.push((s.text.clone(), s.start, s.end)),
            }
            joined = s.joined;
        }
        for (t, start, end) in whole {
            let parts = tokenize(&t);
            let step = (end - start) / parts.len().max(1) as f64;
            heard.extend(parts.iter().enumerate().map(|(i, (p, _))| Heard { key: norm(p), start: start + step * i as f64, end: start + step * (i + 1) as f64 }));
        }
    }
    heard.retain(|h| !h.key.is_empty());
    heard.sort_by(|a, b| a.start.total_cmp(&b.start));
    if words.is_empty() || heard.is_empty() || words.len() * heard.len() > 6_000_000 {
        return None;
    }

    // A source can be shifted as a whole (another release): line it up by where lines start
    let mut offsets: Vec<f64> = pair(&words, &heard, lines, 6.0)
        .into_iter()
        .filter(|(i, _)| *i == 0 || words[i - 1].line != words[*i].line)
        .map(|(i, j)| heard[j].start - lines[words[i].line].start)
        .collect();
    offsets.sort_by(f64::total_cmp);
    if offsets.len() >= 5 && offsets[offsets.len() / 2].abs() > 0.3 {
        let by = offsets[offsets.len() / 2];
        heard.iter_mut().for_each(|h| {
            h.start -= by;
            h.end -= by;
        });
    }
    let pairs = pair(&words, &heard, lines, 2.5);
    if (pairs.len() as f64) < words.len() as f64 * 0.6 {
        return None;
    }
    for (i, j) in pairs {
        words[i].time = Some((heard[j].start.max(0.0), heard[j].end.max(0.0)));
    }

    let mut out = Vec::new();
    for (n, src) in lines.iter().enumerate() {
        let mine: Vec<&Word> = words.iter().filter(|w| w.line == n).collect();
        let known = mine.iter().filter(|w| w.time.is_some()).count();
        // Almost nothing matched: lighting the whole line is more honest
        if known * 2 < mine.len() || known == 0 {
            out.push(src.clone());
            continue;
        }
        let mut times: Vec<Option<(f64, f64)>> = mine.iter().map(|w| w.time).collect();
        let mut i = 0;
        // Unmatched words share the gap between their neighbours
        while i < times.len() {
            if times[i].is_some() {
                i += 1;
                continue;
            }
            let k = (i..times.len()).find(|k| times[*k].is_some()).unwrap_or(times.len());
            let (prev, next) = (i.checked_sub(1).and_then(|p| times[p]), times.get(k).copied().flatten());
            let need = 0.12 * (k - i) as f64;
            let mut from = prev.map_or_else(|| src.start.min(next.map_or(src.start, |n| n.0 - need)), |p| p.1);
            let mut to = next.map_or_else(|| (from + need).max(src.end.min(from + 0.5 * (k - i) as f64)), |n| n.0);
            let mut first = i;
            if to - from < need {
                // No gap: split the time of the word before
                if let Some(p) = prev {
                    from = p.0;
                    first = i - 1;
                }
                to = to.max(from + 0.05 * (k - first) as f64);
            }
            let total: usize = mine[first..k].iter().map(|w| w.text.chars().count()).sum();
            for x in first..k {
                let len = (to - from).max(0.0) * mine[x].text.chars().count() as f64 / total.max(1) as f64;
                let start = if x == first { from } else { times[x - 1].map_or(from, |t| t.1) };
                times[x] = Some((start, start + len));
            }
            i = k;
        }
        let syllables = mine.iter().enumerate().map(|(x, w)| {
            let (start, end) = times[x].unwrap_or((src.start, src.end));
            let next = times.get(x + 1).copied().flatten().map_or(f64::INFINITY, |t| t.0.max(start));
            Syllable { text: w.text.clone(), start, end: end.min(next), joined: w.joined, roman: None }
        });
        out.extend(line_of(syllables.collect(), src.opposite));
    }
    let l = Lyrics::new(out, &format!("{} · timing {}", text.credit, timed.credit))?;
    (l.timing == Timing::Word).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::whole_line;

    fn sung(rows: &[(&str, f64)]) -> Lyrics {
        let lines = rows.iter().map(|(t, at)| {
            let s = t.split(' ').enumerate().map(|(i, w)| Syllable { text: w.into(), start: at + i as f64 * 0.5, end: at + i as f64 * 0.5 + 0.4, joined: false, roman: None });
            line_of(s.collect(), false).unwrap()
        });
        Lyrics::new(lines.collect(), "Timed").unwrap()
    }

    #[test]
    fn keeps_the_trusted_words_and_takes_the_timing() {
        let text = Lyrics::new(vec![whole_line("Paper boats are drifting, slowly", 10.0, 13.0), whole_line("Every window", 14.0, 16.0)], "Text").unwrap();
        let got = apply(&text, &sung(&[("paper boat are drifting slowly", 10.1), ("every windows", 14.1)])).unwrap();
        assert_eq!(got.lines[0].text(), "Paper boats are drifting, slowly");
        assert_eq!(got.credit, "Text · timing Timed");
        assert!((got.lines[0].syllables[1].start - 10.6).abs() < 1e-6);
        assert!(got.lines[0].syllables.windows(2).all(|w| w[0].end <= w[1].start + 1e-9));
    }

    #[test]
    fn refuses_another_songs_words() {
        let text = Lyrics::new(vec![whole_line("Paper boats are drifting", 10.0, 13.0)], "Text").unwrap();
        assert!(apply(&text, &sung(&[("nothing like it here", 10.0)])).is_none());
    }

    #[test]
    fn splits_chinese_by_character() {
        assert_eq!(tokenize("你好, world").iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["你", "好,", "world"]);
    }
}
