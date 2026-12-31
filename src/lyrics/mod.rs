//! Lyrics as this app uses them, and what "Join Split Words (Held Words)" does to them.
pub mod align;
pub mod parse;
pub mod sources;

use crate::settings::Merge;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A piece of a word (or a whole one) with its own time, in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Syllable {
    pub text: String,
    pub start: f64,
    pub end: f64,
    /// The word goes on in the next syllable, so no space follows.
    pub joined: bool,
    /// In Latin letters, when defend worked that out, and whether the word goes on after that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roman: Option<(String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// Sung by the second voice of a duet.
    pub opposite: bool,
    pub syllables: Vec<Syllable>,
}

impl Line {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for s in &self.syllables {
            out.push_str(&s.text);
            if !s.joined {
                out.push(' ');
            }
        }
        out.trim_end().to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Timing {
    None,
    Line,
    Word,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub timing: Timing,
    pub lines: Vec<Line>,
    pub credit: String,
}

/// A line from its syllables. Missing ends run to the next syllable, and the last one ends a word.
pub fn line_of(mut syllables: Vec<Syllable>, opposite: bool) -> Option<Line> {
    for i in 0..syllables.len() {
        if !syllables[i].end.is_finite() {
            syllables[i].end = syllables.get(i + 1).map_or(syllables[i].start + 0.3, |n| n.start);
        }
        syllables[i].end = syllables[i].end.max(syllables[i].start);
    }
    syllables.last_mut()?.joined = false;
    let start = syllables.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
    let end = syllables.iter().map(|s| s.end).fold(0.0, f64::max);
    Some(Line { start, end, opposite, syllables })
}

pub fn whole_line(text: &str, start: f64, end: f64) -> Line {
    let syllable = Syllable { text: text.trim().into(), start, end, joined: false, roman: None };
    Line { start, end, opposite: false, syllables: vec![syllable] }
}

/// What's outside of brackets. `inside` says whether it starts in them, and is left as it ends.
fn unbracketed(text: &str, inside: &mut bool) -> String {
    text.chars().filter(|c| match c {
        '(' | '（' => {
            *inside = true;
            false
        }
        ')' | '）' => {
            *inside = false;
            false
        }
        _ => !*inside,
    }).collect()
}

/// Whether the first bracket is one that closes, so what it closes began earlier.
fn closes_first(text: &str) -> bool {
    text.chars().find(|c| "()（）".contains(*c)).is_some_and(|c| c == ')' || c == '）')
}

impl Lyrics {
    /// Without ad-libs, the things in brackets that are sung behind the words. The rest keeps its timing.
    pub fn without_adlibs(&self) -> Self {
        let mut lines: Vec<Line> = vec![];
        let mut open = false;
        for l in &self.lines {
            // Brackets may run on over several lines, but one that's never closed only counts for its own
            let mut inside = open && closes_first(&l.text());
            let mut kept: Vec<Syllable> = vec![];
            for s in &l.syllables {
                let text = unbracketed(&s.text, &mut inside);
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text == s.text {
                    kept.push(s.clone());
                } else if text.chars().any(char::is_alphanumeric) {
                    let roman = s.roman.as_ref().map(|(r, joined)| (unbracketed(r, &mut false).trim().to_string(), *joined)).filter(|r| !r.0.is_empty());
                    kept.push(Syllable { text, roman, ..s.clone() });
                } else if let Some(k) = kept.last_mut() {
                    // The word before it ends here
                    k.joined = false;
                    k.roman.iter_mut().for_each(|r| r.1 = false);
                }
            }
            open = inside;
            // Only what was sung between the words may be left, like a comma
            if !kept.iter().any(|s| s.text.chars().any(char::is_alphanumeric)) {
                continue;
            }
            if kept.len() == l.syllables.len() {
                lines.push(Line { syllables: kept, ..l.clone() });
            } else {
                lines.extend(line_of(kept, l.opposite));
            }
        }
        if lines.is_empty() { self.clone() } else { Self { lines, ..self.clone() } }
    }

    /// The best kind of lyrics these lines make: without a line of several syllables it is not word sync.
    pub fn new(mut lines: Vec<Line>, credit: &str) -> Option<Self> {
        if lines.is_empty() {
            return None;
        }
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        let word = lines.iter().any(|l| l.syllables.len() > 1);
        Some(Self { timing: if word { Timing::Word } else { Timing::Line }, lines, credit: credit.into() })
    }

    pub fn plain(text: &str, credit: &str) -> Option<Self> {
        let lines: Vec<_> =
            text.lines().map(str::trim).filter(|t| !t.is_empty()).map(|t| whole_line(t, 0.0, 0.0)).collect();
        (!lines.is_empty()).then(|| Self { timing: Timing::None, lines, credit: credit.into() })
    }

    /// Lyrics as the defend extension sends them from inside Spotify.
    pub fn from_defend(v: &Value) -> Option<Self> {
        let text = |v: &Value| v["Text"].as_str().unwrap_or_default().to_string();
        let roman = |v: &Value| {
            let text = v["TransliteratedText"].as_str().map(str::trim).filter(|r| !r.is_empty())?;
            Some((text.to_string(), v["TransliteratedIsPartOfWord"].as_bool().or(v["IsPartOfWord"].as_bool()).unwrap_or(false)))
        };
        let credit = {
            let c = &v["credit"];
            let name = |c: &Value| c["name"].as_str().unwrap_or("defend").to_string();
            if c["timing"].is_object() { format!("{} · timing {}", name(c), name(&c["timing"])) } else { name(c) }
        };
        if v["Type"] == "Static" {
            let lines: Vec<_> = v["Lines"].as_array()?.iter().map(text).collect();
            return Self::plain(&lines.join("\n"), &credit);
        }
        let lines = v["Content"].as_array()?.iter().filter_map(|l| {
            let opposite = l["OppositeAligned"].as_bool().unwrap_or(false);
            let Some(parts) = l["Lead"]["Syllables"].as_array() else {
                let mut line = Line { opposite, ..whole_line(l["Text"].as_str()?, l["StartTime"].as_f64()?, l["EndTime"].as_f64()?) };
                line.syllables[0].roman = roman(l);
                return Some(line);
            };
            let syllables = parts.iter().filter_map(|s| {
                Some(Syllable {
                    text: text(s),
                    start: s["StartTime"].as_f64()?,
                    end: s["EndTime"].as_f64()?,
                    joined: s["IsPartOfWord"].as_bool().unwrap_or(false),
                    roman: roman(s),
                })
            });
            line_of(syllables.filter(|s| !s.text.trim().is_empty()).collect(), opposite)
        });
        Self::new(lines.collect(), &credit)
    }
}

/// One thing drawn and lifted as a whole: a syllable, or a held word drawn letter by letter.
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub joined: bool,
    /// Letters with their own times, when the word is held long enough to swell letter by letter.
    pub letters: Vec<(String, f64, f64)>,
}

const HELD: f64 = 1.0;

/// Scripts written without spaces: a "word" there can run the whole line, so it stays as timed.
fn unspaced(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

fn dash(c: Option<char>) -> bool {
    matches!(c, Some('-' | '/' | '‐'..='―'))
}

/// How the parts of words are drawn, from the settings of the same names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Join {
    pub merge: Merge,
    /// Letters keep the pace of the syllables they came from, rather than being spread evenly.
    pub pace: bool,
    pub romanize: bool,
}

impl Default for Join {
    fn default() -> Self {
        Self { merge: Merge::Held, pace: true, romanize: false }
    }
}

/// A line timed as a whole comes as one piece. Its words (or characters, in scripts without spaces)
/// have to be pieces of their own, or it couldn't wrap.
fn split(s: Syllable) -> Vec<Syllable> {
    let total = s.text.chars().count();
    if !s.text.trim().contains(char::is_whitespace) && !(total > 4 && s.text.chars().any(unspaced)) {
        return vec![s];
    }
    let each = (s.end - s.start) / total.max(1) as f64;
    let mut out: Vec<Syllable> = Vec::new();
    let mut word = String::new();
    let mut from = 0;
    let mut push = |text: &mut String, from: usize, to: usize, joined: bool| {
        if !text.is_empty() {
            out.push(Syllable { text: std::mem::take(text), start: s.start + each * from as f64, end: s.start + each * to as f64, joined, roman: None });
        }
    };
    for (i, c) in s.text.chars().enumerate() {
        if c.is_whitespace() {
            push(&mut word, from, i, false);
            from = i + 1;
            continue;
        }
        // A sign like 。 stays with the character before it
        if !word.is_empty() && unspaced(c) && c.is_alphanumeric() {
            push(&mut word, from, i, true);
            from = i;
        }
        word.push(c);
    }
    push(&mut word, from, total, s.joined);
    out
}

/// Joins the parts of words as asked. A joined word of two to seven letters that's held for a second
/// or more lights up letter by letter. Every other word stays as it was timed.
pub fn units(line: &Line, join: Join) -> Vec<Unit> {
    let mut shown = line.syllables.clone();
    for s in shown.iter_mut().filter(|_| join.romanize) {
        if let Some((text, joined)) = s.roman.take() {
            (s.text, s.joined) = (text, joined);
        }
    }
    let shown: Vec<Syllable> = shown.into_iter().flat_map(split).collect();
    let s = &shown;
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let mut end = i;
        while s[end].joined && end + 1 < s.len() && !dash(s[end].text.chars().last()) && !dash(s[end + 1].text.chars().next()) {
            end += 1;
        }
        let run = &s[i..=end];
        let letters: usize = run.iter().map(|p| p.text.chars().count()).sum();
        let length = run[run.len() - 1].end - run[0].start;
        let one_word = !run.iter().any(|p| p.text.contains(char::is_whitespace) || p.text.chars().any(unspaced));
        let held = (2..=7).contains(&letters) && length >= HELD;
        // Sung without a gap, no part much faster or slower for its letters than the word
        let even = run.windows(2).all(|w| w[1].start - w[0].end <= 0.1)
            && run.iter().all(|p| {
                let (time, share) = ((p.end - p.start) / length.max(0.001), p.text.chars().count() as f64 / letters.max(1) as f64);
                time >= share / 3.0 && time <= share * 3.0
            });
        let joins = match join.merge {
            Merge::Off => run.len() == 1 && held,
            Merge::Held => held,
            Merge::Steady => even || run.len() == 1 && held,
            Merge::Full => true,
        };
        if one_word && joins && s.len() > 1 {
            let (from, each) = (run[0].start, length / letters as f64);
            let timed = run.iter().flat_map(|p| {
                let n = p.text.chars().count().max(1) as f64;
                let step = (p.end - p.start) / n;
                p.text.chars().enumerate().map(move |(k, c)| {
                    (c.to_string(), p.start + step * k as f64, p.start + step * (k + 1) as f64)
                })
            });
            out.push(Unit {
                text: run.iter().map(|p| p.text.as_str()).collect(),
                start: run[0].start,
                end: run[run.len() - 1].end,
                joined: run[run.len() - 1].joined,
                letters: if !held {
                    Vec::new()
                } else if join.pace {
                    timed.collect()
                } else {
                    timed.enumerate().map(|(k, (c, _, _))| (c, from + each * k as f64, from + each * (k + 1) as f64)).collect()
                },
            });
        } else {
            out.extend(run.iter().map(|p| Unit {
                text: p.text.clone(),
                start: p.start,
                end: p.end,
                joined: p.joined,
                letters: Vec::new(),
            }));
        }
        i = end + 1;
    }
    out
}

/// What is being sung at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum At {
    Line(usize),
    /// An instrumental break before line `next`, from `start` to `end`.
    Break { next: usize, start: f64, end: f64 },
    /// Between two lines close together, or past the last one: the line that was sung last.
    After(usize),
    Nothing,
}

/// Shorter ones are only a pause. The same as in Spicy Lyrics.
const BREAK: f64 = 3.0;

pub fn at(lines: &[Line], t: f64) -> At {
    let next = lines.partition_point(|l| l.start <= t);
    // With lines that overlap, the one that began last leads
    if next > 0 && t < lines[next - 1].end {
        return At::Line(next - 1);
    }
    let before = lines[..next].iter().map(|l| l.end).fold(0.0, f64::max);
    if let Some(l) = lines.get(next) {
        if l.start - before >= BREAK {
            // The line comes up a moment before it's sung
            return if t < l.start - 0.5 { At::Break { next, start: before, end: l.start - 0.5 } } else { At::After(next) };
        }
    }
    if next > 0 { At::After(next - 1) } else if lines.is_empty() { At::Nothing } else { At::After(0) }
}

/// A line on its own comes in this long before it's sung, so it's in place for its first word.
pub const EARLY: f64 = 0.3;
/// When the line before it is still being sung, it comes in this much late at most.
const LATE: f64 = 0.25;

/// How long a line stays before a break once it's been sung, to be seen all lit.
const HOLD: f64 = 0.4;

/// Looking ahead mustn't end the line before a break early.
pub fn sung_out(place: At, t: f64) -> At {
    match place {
        At::Break { next, start, .. } if next > 0 && t < start + HOLD => At::Line(next - 1),
        At::Break { next, start, end } if next > 0 => At::Break { next, start: start + HOLD, end },
        _ => place,
    }
}

/// `at` for a list of lines, which moves on `lead` seconds before a line is sung. It never leaves one
/// that's still being sung, though: with lines that overlap the first keeps its place until it's done,
/// unless the one after the next has begun. The same as in Spicy Lyrics.
pub fn at_list(lines: &[Line], t: f64, lead: f64) -> At {
    let place = sung_out(at(lines, t + lead), t);
    let (At::Line(i) | At::After(i)) = place else { return place };
    let sung_now = |j: &usize| lines[*j].start <= t && t < lines[*j].end;
    let near = i.saturating_sub(8)..(i + 1).min(lines.len());
    let (Some(first), Some(last)) = (near.clone().find(sung_now), near.rev().find(sung_now)) else { return place };
    let brief = lines.get(first + 2).is_none_or(|l| lines[first].end <= l.start);
    if brief || last - first < 2 { At::Line(first) } else { At::Line(last) }
}

/// `at` for showing one line at a time: the next one waits until the current one has been sung.
pub fn at_alone(lines: &[Line], t: f64) -> At {
    let place = sung_out(at(lines, t + EARLY), t);
    if let At::Line(i) | At::After(i) = place {
        if i > 0 && i < lines.len() {
            let start = lines[i].start;
            if start <= t + EARLY && t < lines[i - 1].end.clamp(start - EARLY, start + LATE) {
                return At::Line(i - 1);
            }
        }
    }
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str, start: f64, end: f64, joined: bool) -> Syllable {
        Syllable { text: text.into(), start, end, joined, roman: None }
    }

    #[test]
    fn lines_timed_as_a_whole_can_wrap() {
        let u = units(&whole_line("I'm in a mind, a still", 2.0, 4.0), Join::default());
        assert_eq!(u.iter().map(|u| u.text.as_str()).collect::<Vec<_>>(), ["I'm", "in", "a", "mind,", "a", "still"]);
        assert_eq!((u[0].start, u[5].end), (2.0, 4.0));
        let u = units(&whole_line("夜空を見た。", 0.0, 1.0), Join::default());
        assert_eq!(u.iter().map(|u| (u.text.as_str(), u.joined)).collect::<Vec<_>>(), [("夜", true), ("空", true), ("を", true), ("見", true), ("た。", false)]);
    }

    #[test]
    fn held_words_join_and_keep_the_syllables_pace() {
        let line = line_of(vec![s("ho", 0.0, 0.2, true), s("ney", 0.2, 1.4, false), s("mo", 2.0, 2.1, true), s("ment", 2.1, 2.4, false)], false).unwrap();
        let u = units(&line, Join::default());
        assert_eq!(u.iter().map(|u| u.text.as_str()).collect::<Vec<_>>(), ["honey", "mo", "ment"]);
        let starts: Vec<f64> = u[0].letters.iter().map(|l| (l.1 * 100.0).round() / 100.0).collect();
        assert_eq!(starts, [0.0, 0.1, 0.2, 0.6, 1.0]);
        assert!(u[1].letters.is_empty() && u[1].joined);
    }

    #[test]
    fn dashes_and_unspaced_scripts_stay_split() {
        let line = line_of(vec![s("ah-", 0.0, 1.0, true), s("ah", 1.0, 2.5, false), s("夜", 3.0, 4.0, true), s("空", 4.0, 5.0, false)], false).unwrap();
        assert_eq!(units(&line, Join::default()).iter().map(|u| u.text.as_str()).collect::<Vec<_>>(), ["ah-", "ah", "夜", "空"]);
    }

    #[test]
    fn a_line_before_a_break_is_sung_to_its_end() {
        let l = vec![whole_line("a", 10.0, 12.0), whole_line("(b)", 12.5, 14.0), whole_line("c", 30.0, 31.0)];
        assert_eq!(at_alone(&l, 13.8), At::Line(1));
        assert_eq!(at_alone(&l, 14.3), At::Line(1));
        assert_eq!(at_alone(&l, 14.5), At::Break { next: 2, start: 14.4, end: 29.5 });
        assert_eq!(at_alone(&l, 29.3), At::After(2));
    }

    #[test]
    fn a_list_stays_until_a_line_is_sung() {
        let l = |start, end| whole_line("words", start, end);
        let shown = |lines: &[Line], t| match at_list(lines, t, 0.35) { At::Line(i) | At::After(i) => i, _ => 99 };
        // Right after each other, then with a pause: it moves on early only once the line is done
        let lines = [l(1.0, 3.0), l(3.0, 5.0), l(6.0, 8.0)];
        assert_eq!([2.7, 2.99, 3.0, 4.99, 5.3, 5.7].map(|t| shown(&lines, t)), [0, 0, 1, 1, 1, 2]);
        // Overlapping
        let lines = [l(1.0, 4.0), l(3.0, 6.0), l(6.5, 8.0)];
        assert_eq!([2.9, 3.5, 3.99, 4.0].map(|t| shown(&lines, t)), [0, 0, 0, 1]);
        // One that's held through the next two gives way
        let lines = [l(1.0, 9.0), l(3.0, 5.0), l(5.0, 7.0), l(7.0, 8.0)];
        assert_eq!([4.0, 5.5].map(|t| shown(&lines, t)), [0, 2]);
    }

    #[test]
    fn finds_what_is_sung() {
        let l = vec![whole_line("a", 10.0, 12.0), whole_line("b", 13.0, 15.0), whole_line("c", 30.0, 31.0)];
        assert_eq!(at(&l, 3.0), At::Break { next: 0, start: 0.0, end: 9.5 });
        assert_eq!(at(&l, 9.7), At::After(0));
        assert_eq!(at(&l, 11.0), At::Line(0));
        assert_eq!(at(&l, 12.5), At::After(0));
        assert_eq!(at(&l, 20.0), At::Break { next: 2, start: 15.0, end: 29.5 });
        assert_eq!(at(&l, 99.0), At::After(2));
    }

    #[test]
    fn reads_what_defend_sends() {
        let v = serde_json::json!({"Type":"Syllable","credit":{"name":"Spotify","timing":{"name":"Deezer"}},"Content":[{"OppositeAligned":true,"Lead":{"Syllables":[
            {"Text":"Pa","StartTime":1.0,"EndTime":1.2,"IsPartOfWord":true},{"Text":"per","StartTime":1.2,"EndTime":1.5,"IsPartOfWord":false}]}}]});
        let l = Lyrics::from_defend(&v).unwrap();
        assert_eq!((l.timing, l.lines[0].text().as_str(), l.lines[0].opposite, l.credit.as_str()), (Timing::Word, "Paper", true, "Spotify · timing Deezer"));
    }

    #[test]
    fn a_line_alone_is_sung_to_its_end() {
        let l = |start, end| whole_line("words", start, end);
        // Right after each other, after a pause, and overlapping
        let lines = [l(1.0, 3.0), l(3.0, 5.0), l(6.0, 8.0), l(7.0, 9.0)];
        let shown = |t| match at_alone(&lines, t) { At::Line(i) | At::After(i) => i, _ => 99 };
        assert_eq!([2.9, 2.99, 3.01].map(shown), [0, 0, 1]);
        assert_eq!([4.9, 5.75].map(shown), [1, 2]);
        assert_eq!([6.9, 7.2, 7.3].map(shown), [2, 2, 3]);
    }

    #[test]
    fn adlibs_can_be_left_out() {
        let words = |start: f64, text: &str| line_of(text.split(' ').enumerate().map(|(i, w)| s(w, start + i as f64, start + i as f64 + 1.0, false)).collect(), false).unwrap();
        let shown = |lines: Vec<Line>| Lyrics { timing: Timing::Word, lines, credit: String::new() }.without_adlibs();
        let l = shown(vec![words(0.0, "Go hard (go hard) tonight (yeah)"), words(10.0, "(Ooh, ooh)"), words(20.0, "Stay（ah）"), words(30.0, "Up (all"), words(40.0, "night) long"), words(50.0, "Left (open"), words(60.0, "but fine")]);
        assert_eq!(l.lines.iter().map(Line::text).collect::<Vec<_>>(), ["Go hard tonight", "Stay", "Up", "long", "Left", "but fine"]);
        // What stays keeps its time, and the line ends with it
        assert_eq!((l.lines[0].syllables[2].start, l.lines[0].start, l.lines[0].end), (4.0, 0.0, 5.0));
        let whole = shown(vec![whole_line("Go hard (go hard) tonight", 2.0, 5.0)]);
        assert_eq!((whole.lines[0].text(), whole.lines[0].end), ("Go hard tonight".into(), 5.0));
        // A song that's all in brackets keeps them
        assert_eq!(shown(vec![words(0.0, "(La la)")]).lines.len(), 1);
    }
}
