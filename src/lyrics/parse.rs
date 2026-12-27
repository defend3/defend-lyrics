//! The formats lyrics come in: TTML, LRC (with or without word times) and LRCLIB's Lyricsfile.
use super::{line_of, whole_line, Line, Syllable};
use roxmltree::Node;

/// "12.5", "1:02.3", "1:02:03.4", "12.5s", "300ms"
pub fn time(v: &str) -> Option<f64> {
    let v = v.trim();
    if let Some(ms) = v.strip_suffix("ms") {
        return ms.parse::<f64>().ok().map(|n| n / 1000.0);
    }
    v.trim_end_matches('s').split(':').try_fold(0.0, |acc, p| p.parse::<f64>().ok().map(|n| acc * 60.0 + n))
}

/// Attributes and elements are matched without their namespaces, which differ between sources.
fn attr<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

fn end_word(list: &mut [Syllable]) {
    if let Some(last) = list.last_mut() {
        last.joined = false;
    }
}

/// Background vocals, translations and romanizations (all marked with an `x-` role) are left out.
fn walk(node: Node, list: &mut Vec<Syllable>) {
    for child in node.children() {
        if child.is_text() {
            if child.text().unwrap_or_default().contains(char::is_whitespace) {
                end_word(list);
            }
            continue;
        }
        if !child.is_element() {
            continue;
        }
        if child.tag_name().name() == "br" || attr(&child, "role").is_some_and(|r| r.starts_with("x-")) {
            end_word(list);
            continue;
        }
        if child.children().any(|c| c.is_element()) {
            walk(child, list);
            continue;
        }
        let raw = child.text().unwrap_or_default();
        let text = raw.trim();
        if raw.starts_with(char::is_whitespace) || text.is_empty() {
            end_word(list);
        }
        let Some(start) = attr(&child, "begin").and_then(time) else { continue };
        if !text.is_empty() {
            let end = attr(&child, "end").and_then(time).unwrap_or(f64::NAN);
            list.push(Syllable { text: text.into(), start, end, joined: !raw.ends_with(char::is_whitespace), roman: None });
        }
    }
}

fn line_text(p: Node) -> String {
    let mut out = String::new();
    for n in p.descendants() {
        let hidden = n.ancestors().take_while(|a| *a != p).any(|a| attr(&a, "role").is_some_and(|r| r.starts_with("x-")));
        if n.is_text() && !hidden {
            out.push_str(n.text().unwrap_or_default());
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Timed lines, and the text of every line for files without times.
pub fn ttml(xml: &str) -> Option<(Vec<Line>, String)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let ps: Vec<Node> = doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "p").collect();
    let (mut lines, mut texts) = (Vec::new(), Vec::new());
    for (i, p) in ps.iter().enumerate() {
        let text = line_text(*p);
        let opposite = matches!(attr(p, "agent"), Some("v2" | "v2000"));
        let mut syllables = Vec::new();
        walk(*p, &mut syllables);
        if let Some(line) = line_of(syllables, opposite) {
            lines.push(line);
        } else if let Some(start) = attr(p, "begin").and_then(time).filter(|_| !text.is_empty()) {
            let next = ps.get(i + 1).and_then(|n| attr(n, "begin")).and_then(time);
            let end = attr(p, "end").and_then(time).or(next).unwrap_or(start + 4.0);
            lines.push(Line { opposite, ..whole_line(&text, start, end) });
        }
        texts.push(text);
    }
    Some((lines, texts.join("\n")))
}

/// Every `<open>time<close>rest` in a line, as (time, text up to the next one).
fn stamps(line: &str, open: char, close: char) -> Vec<(f64, &str)> {
    let mut out = Vec::new();
    let mut parts = line.split(open);
    parts.next();
    for part in parts {
        if let Some((stamp, rest)) = part.split_once(close) {
            if let Some(t) = stamp.contains(':').then(|| time(stamp)).flatten() {
                out.push((t, rest));
            }
        }
    }
    out
}

/// LRC with a time for every word: `[00:13.18]<00:13.18>Gutt <00:13.66>te <00:13.91>`
pub fn word_lrc(lrc: &str) -> Vec<Line> {
    lrc.lines()
        .filter(|l| l.trim_start().starts_with('['))
        .filter_map(|l| {
            let parts = stamps(l, '<', '>');
            let syllables = parts.iter().enumerate().filter(|(_, (_, raw))| !raw.trim().is_empty()).map(|(i, (t, raw))| {
                let next = parts.get(i + 1);
                Syllable {
                    text: raw.trim().into(),
                    start: *t,
                    end: next.map_or(f64::NAN, |n| n.0),
                    joined: !raw.ends_with(char::is_whitespace) && !next.is_some_and(|n| n.1.starts_with(char::is_whitespace)), roman: None,
                }
            });
            line_of(syllables.collect(), false)
        })
        .collect()
}

/// Lines from (start, text). Empty ones are pauses: they only end the line before.
pub fn from_starts(mut rows: Vec<(f64, String)>, duration: f64) -> Vec<Line> {
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ends: Vec<f64> = rows.iter().skip(1).map(|r| r.0).collect();
    rows.iter()
        .enumerate()
        .filter(|(_, (_, text))| !text.trim().is_empty())
        .map(|(i, (t, text))| {
            let end = match ends.get(i) {
                Some(next) => next.min(t + 10.0),
                None => (t + 4.0).max(duration.min(t + 8.0)),
            };
            whole_line(text, *t, end.max(t + 0.1))
        })
        .collect()
}

pub fn lrc(text: &str, duration: f64) -> Vec<Line> {
    let mut rows = Vec::new();
    for raw in text.lines() {
        let found = stamps(raw, '[', ']');
        let Some((_, rest)) = found.last() else { continue };
        let mut words = String::new();
        let mut inside = false;
        for c in rest.chars() {
            match c {
                '<' => inside = true,
                '>' if inside => inside = false,
                c if !inside => words.push(c),
                _ => {}
            }
        }
        rows.extend(found.iter().map(|(t, _)| (*t, words.trim().replace('♪', ""))));
    }
    from_starts(rows, duration)
}

/// Lyricsfile 1.0, the YAML LRCLIB keeps word timing in. Its `lines` only hold lists of one-line fields.
pub fn lyricsfile(yaml: &str) -> Option<Vec<Line>> {
    if !yaml.lines().any(|l| l.starts_with("version:") && l.contains("1.0")) {
        return None;
    }
    #[derive(Default)]
    struct Item {
        text: String,
        start: Option<f64>,
        end: Option<f64>,
        words: Vec<Item>,
    }
    let scalar = |v: &str| -> Option<String> {
        if v.len() > 1 && v.starts_with('\'') && v.ends_with('\'') {
            return Some(v[1..v.len() - 1].replace("''", "'"));
        }
        if v.starts_with('"') {
            return serde_json::from_str(v).ok();
        }
        (!v.starts_with(['\'', '|', '>', '&', '*', '!'])).then(|| v.to_string())
    };
    let mut lines: Vec<Item> = Vec::new();
    let (mut inside, mut line_indent, mut in_word) = (false, None, false);
    for raw in yaml.lines() {
        if raw.starts_with(|c: char| c.is_ascii_alphabetic()) {
            inside = raw.trim_end() == "lines:";
            continue;
        }
        let body = raw.trim();
        if !inside || body.is_empty() || body.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        let field = body.strip_prefix("- ").map(str::trim_start);
        if field.is_some() {
            in_word = indent != *line_indent.get_or_insert(indent);
            if in_word { lines.last_mut()?.words.push(Item::default()) } else { lines.push(Item::default()) }
        }
        let (key, value) = field.unwrap_or(body).split_once(':')?;
        let value = value.trim();
        let line = lines.last_mut()?;
        // Fields after the words belong to the line again when they are indented like it
        let item = if in_word && (field.is_some() || indent > line_indent? + 2) { line.words.last_mut()? } else { line };
        match key {
            "text" => item.text = scalar(value)?,
            "start_ms" => item.start = value.parse::<f64>().ok().map(|n| n / 1000.0),
            "end_ms" => item.end = value.parse::<f64>().ok().map(|n| n / 1000.0),
            _ => {}
        }
    }
    let starts: Vec<Option<f64>> = lines.iter().map(|l| l.start).collect();
    Some(
        lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let start = l.start?;
                let end = l.end.or(starts.get(i + 1).copied().flatten()).unwrap_or(start + 4.0);
                let words = if l.words.is_empty() { std::slice::from_ref(l) } else { &l.words };
                timed_words(words.iter().filter_map(|w| Some((w.text.as_str(), w.start?, w.end))), end)
            })
            .collect(),
    )
}

/// A line from words that carry their own spaces. `end` closes the last one.
pub fn timed_words<'a>(words: impl Iterator<Item = (&'a str, f64, Option<f64>)>, end: f64) -> Option<Line> {
    let words: Vec<_> = words.collect();
    let many = words.len() > 1;
    let syllables = words.iter().enumerate().filter(|(_, w)| !w.0.trim().is_empty()).map(|(i, (text, start, stop))| {
        let next = words.get(i + 1);
        let stop = stop.or(next.map(|n| n.1)).unwrap_or(end);
        // Bad data: a first word that stretches from the end of the line before
        let start = if i == 0 && many && stop - start > 10.0 { stop - 1.0 } else { *start };
        Syllable {
            text: text.trim().into(),
            start,
            end: stop,
            joined: !text.ends_with(char::is_whitespace) && !next.is_some_and(|n| n.0.starts_with(char::is_whitespace)), roman: None,
        }
    });
    line_of(syllables.collect(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ttml_without_background_or_translation() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div>
            <p begin="1.0" end="3.0" ttm:agent="v2"><span begin="1.0" end="1.4">Pa</span><span begin="1.4" end="1.8">per</span> <span begin="2.0" end="3.0">boats</span><span ttm:role="x-bg"><span begin="2.5" end="3">(ooh)</span></span><span ttm:role="x-translation">nope</span></p>
            <p begin="00:05.5" end="00:07">No word times</p></div></body></tt>"#;
        let (l, _) = ttml(xml).unwrap();
        assert_eq!(l[0].text(), "Paper boats");
        assert!(l[0].opposite && l[0].syllables.len() == 3);
        assert_eq!((l[1].text().as_str(), l[1].start, l[1].end), ("No word times", 5.5, 7.0));
    }

    #[test]
    fn reads_lrc_with_pauses_and_word_times() {
        let l = lrc("[ar:Someone]\n[00:01.00]One\n[00:03.00]\n[00:20.00][00:30.00]Twice", 40.0);
        assert_eq!(l.iter().map(|l| (l.text(), l.start, l.end)).collect::<Vec<_>>(),
            [("One".into(), 1.0, 3.0), ("Twice".into(), 20.0, 30.0), ("Twice".into(), 30.0, 38.0)]);
        let w = word_lrc("[00:13.18]<00:13.18>Gutt<00:13.66>te <00:13.91>Nacht<00:14.50>");
        assert_eq!((w[0].text().as_str(), w[0].end), ("Guttte Nacht", 14.5));
    }

    #[test]
    fn reads_a_lyricsfile() {
        let y = "version: '1.0'\nlines:\n- text: 'It''s fine'\n  start_ms: 1000\n  end_ms: 2000\n  words:\n  - text: 'It''s '\n    start_ms: 1000\n  - text: fine\n    start_ms: 1500\n    end_ms: 1900\n- text: \"Next\"\n  start_ms: 3000\n";
        let l = lyricsfile(y).unwrap();
        assert_eq!((l[0].text().as_str(), l[0].syllables[0].end, l[1].end), ("It's fine", 1.5, 7.0));
    }
}
