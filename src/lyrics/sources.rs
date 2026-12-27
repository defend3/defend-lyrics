//! Finds lyrics when defend isn't running inside Spotify to send them.
//! Adapted from Word Sync for Spicy Lyrics by a5phalt (AGPL-3.0).
use super::{align, line_of, parse, whole_line, Line, Lyrics, Syllable, Timing};
use align::norm;
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
}

impl Meta {
    /// Whole seconds, or nothing when the player doesn't say, so the sources aren't told zero.
    fn length(&self) -> String {
        if self.duration > 0.0 { (self.duration.round() as i64).to_string() } else { String::new() }
    }
}

/// The sources and their names, best first.
pub const SOURCES: [(&str, &str); 7] = [("amll", "AMLL TTML DB"), ("lrcred", "lrc.red"), ("unison", "Unison"), ("lyricsplus", "LyricsPlus"), ("deezer", "Deezer"), ("kugou", "KuGou"), ("lrclib", "LRCLIB")];

/// Asked at once. LRCLIB is quick and has the lines of most songs, which can be up while word timing
/// is looked for.
const FIRST: [&str; 4] = ["amll", "lrcred", "unison", "lrclib"];
/// The others get asked when those have no word timing, or are taking this long.
const HEAD_START: Duration = Duration::from_millis(350);
/// Their text is often wrong, so it's checked against line-synced lyrics when there are some.
const CHECK_TEXT: [&str; 3] = ["deezer", "kugou", "lrclib"];
/// How long better sources get once a lesser one already has word timing.
const GRACE: Duration = Duration::from_millis(500);
/// How long a LyricsPlus server gets before the next one is asked too.
const NEXT_SERVER: Duration = Duration::from_millis(900);
const LYRICSPLUS: [&str; 3] =
    ["https://lyricsplus.prjktla.my.id", "https://lyricsplus.binimum.org", "https://lyricsplus.prjktla.workers.dev"];

pub struct Found {
    pub lyrics: Option<Lyrics>,
    /// A source couldn't be reached, so a better answer may exist later.
    pub failed: bool,
}

/// One for everything, so connections that are already open get used again.
pub fn agent() -> &'static ureq::Agent {
    static ONE: OnceLock<ureq::Agent> = OnceLock::new();
    ONE.get_or_init(new_agent)
}

fn new_agent() -> ureq::Agent {
    // Windows' own secure connections and certificates. ureq doesn't pick these by itself.
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(6)))
        .http_status_as_error(false)
        .user_agent(concat!("defend-lyrics/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The body, or nothing when the source has nothing.
pub fn get(url: &str, params: &[(&str, &str)]) -> Result<Option<String>> {
    let mut req = agent().get(url).header("X-Client-ID", concat!("defend-lyrics/", env!("CARGO_PKG_VERSION")));
    for (k, v) in params.iter().filter(|(_, v)| !v.is_empty()) {
        req = req.query(k, v);
    }
    let mut res = req.call()?;
    match res.status().as_u16() {
        200 => Ok(Some(res.body_mut().with_config().limit(20 << 20).read_to_string()?)),
        404 => Ok(None),
        n => bail!("HTTP {n}"),
    }
}

fn json(url: &str, params: &[(&str, &str)]) -> Result<Value> {
    Ok(get(url, params)?.map_or(Ok(Value::Null), |b| serde_json::from_str(&b))?)
}

/// The title without "(feat. …)", "- Remastered 2011" and the like.
pub fn clean_title(t: &str) -> String {
    let low = t.to_lowercase();
    let mut end = t.len();
    for sep in [" - ", " – "] {
        if let Some(i) = low.find(sep) {
            let tail = low[i + sep.len()..].trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
            if ["remaster", "live", "mono", "stereo", "radio edit", "single version", "edit", "version"].iter().any(|w| tail.starts_with(w)) && t.is_char_boundary(i) {
                end = end.min(i);
            }
        }
    }
    let mut out = String::new();
    let mut rest = &t[..end];
    while let Some(i) = rest.find(['(', '[']) {
        let Some(j) = rest[i..].find([')', ']']).map(|j| i + j + 1) else { break };
        let inner = rest[i + 1..j].to_lowercase();
        out.push_str(&rest[..i]);
        if !["feat", "ft", "with ", "prod"].iter().any(|w| inner.starts_with(w)) {
            out.push_str(&rest[i..j]);
        }
        rest = &rest[j..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The title without "(feat. …)", "[ft. …]" or a "feat. …" at its end, for showing.
pub fn trim_feat(t: &str) -> String {
    const MARKS: [&str; 4] = ["feat.", "ft.", "feat ", "featuring "];
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find(['(', '[']) {
        let Some(j) = rest[i..].find([')', ']']).map(|j| i + j + 1) else { break };
        let inner = rest[i + 1..j].trim_start().to_lowercase();
        out.push_str(&rest[..i]);
        if !MARKS.iter().any(|m| inner.starts_with(m)) && !inner.starts_with("ft ") {
            out.push_str(&rest[i..j]);
        }
        rest = &rest[j..];
    }
    out.push_str(rest);
    let low = out.to_ascii_lowercase();
    if let Some(i) = [" feat. ", " ft. ", " featuring "].iter().filter_map(|m| low.find(m)).min().filter(|i| *i > 0) {
        // What follows the names, like "- Remix", stays
        let tail = out[i..].find(" - ").map_or(String::new(), |k| out[i + k..].to_string());
        out = out[..i].trim_end_matches([' ', '-']).to_string() + &tail;
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { t.into() } else { out }
}

/// The first of several artists. Names that have a comma themselves stay whole.
pub fn main_artist(a: &str) -> &str {
    const WHOLE: [&str; 4] = ["Tyler, The Creator", "Earth, Wind & Fire", "Crosby, Stills", "Blood, Sweat & Tears"];
    let from = WHOLE.iter().find(|w| a.to_lowercase().starts_with(&w.to_lowercase())).map_or(0, |w| w.len());
    a.get(from..).and_then(|rest| rest.find(", ")).map_or(a, |i| &a[..from + i])
}

pub fn first_artist(a: &str) -> String {
    let low = a.to_lowercase();
    let cut = [",", "&", ";", " feat", " ft", " x "].iter().filter_map(|s| low.find(s)).min().unwrap_or(a.len());
    a.get(..cut).unwrap_or(a).trim().to_string()
}

/// Remixes, live versions and so on have to match, or the timing is for another recording.
fn variant(t: &str) -> Vec<bool> {
    let low = t.to_lowercase();
    ["remix", "live", "acoustic", "instrumental", "karaoke", "sped up", "nightcore", "slowed", "demo", "cover"]
        .iter()
        .map(|w| low.split(|c: char| !c.is_alphanumeric() && c != ' ').any(|p| p.trim() == *w || p.contains(&format!("{w} ")) || p.ends_with(&format!(" {w}"))))
        .collect()
}

fn same_track(title: &str, artist: &str, duration: Option<f64>, m: &Meta) -> bool {
    if duration.is_some_and(|d| d > 0.0 && m.duration > 0.0 && (d - m.duration).abs() > 3.0) || variant(title) != variant(&m.title) {
        return false;
    }
    let (a, b) = (norm(&clean_title(title)), norm(&clean_title(&m.title)));
    let (x, y) = (norm(artist), norm(&first_artist(&m.artist)));
    !a.is_empty() && !b.is_empty() && (a.starts_with(&b) || b.starts_with(&a)) && !y.is_empty() && (x.contains(&y) || (!x.is_empty() && y.contains(&x)))
}

fn from_ttml(xml: &str, credit: &str) -> Option<Lyrics> {
    let (lines, text) = parse::ttml(xml)?;
    Lyrics::new(lines, credit).or_else(|| Lyrics::plain(&text, credit))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

type Answers = Vec<Lyrics>;

const AMLL: &str = "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/spotify-lyrics";

/// A song in AMLL's list: its file, artists, and names, each also the way they're compared.
struct Listed {
    id: String,
    artist: String,
    names: Vec<(String, String)>,
}

fn read_index(index: &str) -> Vec<Listed> {
    let values = |meta: &Value, key: &str| -> Vec<String> {
        let all = meta.as_array().into_iter().flatten().find(|p| p[0] == key);
        all.and_then(|p| p[1].as_array()).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
    };
    let read = |l: &str| {
        let v: Value = serde_json::from_str(l).ok()?;
        let names = values(&v["metadata"], "musicName").into_iter().map(|n| (norm(&clean_title(&n)), n)).collect();
        Some(Listed { id: text(&v, "id").into(), artist: values(&v["metadata"], "artists").join(", "), names })
    };
    index.lines().filter_map(read).collect()
}

/// The list of songs, read once and then kept in memory. It's 3 MB, so it's only fetched again
/// after a week, and the old one does until the new one is here.
fn listed() -> Result<Arc<Vec<Listed>>> {
    static LIST: Mutex<Option<Arc<Vec<Listed>>>> = Mutex::new(None);
    let mut list = LIST.lock().unwrap();
    if let Some(l) = &*list {
        return Ok(l.clone());
    }
    let fetch = || -> Result<String> {
        let i = get(&format!("{AMLL}/index.jsonl"), &[])?.unwrap_or_default();
        crate::cache::write("amll-index", &i);
        Ok(i)
    };
    let index = match crate::cache::read("amll-index", 365) {
        Some(i) => {
            if crate::cache::read("amll-index", 7).is_none() {
                std::thread::spawn(move || {
                    if let Ok(i) = fetch() {
                        *LIST.lock().unwrap() = Some(Arc::new(read_index(&i)));
                    }
                });
            }
            i
        }
        None => fetch()?,
    };
    let all = Arc::new(read_index(&index));
    *list = Some(all.clone());
    Ok(all)
}

/// Gets the slow parts out of the way before the first song needs them.
pub fn warm_up() {
    std::thread::spawn(|| drop(listed()));
}

fn amll(m: &Meta) -> Result<Answers> {
    let title = norm(&clean_title(&m.title));
    let id = listed()?.iter().find(|l| l.names.iter().any(|(n, full)| *n == title && same_track(full, &l.artist, None, m))).map(|l| l.id.clone());
    let Some(id) = id else { return Ok(vec![]) };
    let xml = get(&format!("{AMLL}/{id}.ttml"), &[])?.unwrap_or_default();
    Ok(from_ttml(&xml, "AMLL TTML DB").into_iter().collect())
}

fn lrcred(m: &Meta) -> Result<Answers> {
    let q = format!("{} {}", first_artist(&m.artist), clean_title(&m.title));
    let found = json("https://lrc.red/search.json", &[("q", &q)])?;
    let mut hits: Vec<&Value> = found["hits"].as_array().into_iter().flatten().collect();
    hits.retain(|h| same_track(text(h, "title"), text(h, "artist"), h["duration"].as_f64(), m));
    // Timing made by people goes before timing made by a model
    hits.sort_by_key(|h| (h["byModel"].as_bool().unwrap_or(false), ((h["duration"].as_f64().unwrap_or(0.0) - m.duration).abs() * 100.0) as i64));
    let mut out = vec![];
    for h in hits.iter().take(3) {
        let Some(xml) = get(&format!("https://lrc.red/s/{}.ttml", text(h, "isrc")), &[])? else { continue };
        out.extend(from_ttml(&xml, "lrc.red"));
        if out.last().is_some_and(|l| l.timing == Timing::Word) {
            break;
        }
    }
    Ok(out)
}

fn unison(m: &Meta) -> Result<Answers> {
    const BASE: &str = "https://unison.betterlyrics.org/lyrics";
    let duration = m.length();
    let first = json(BASE, &[("song", &clean_title(&m.title)), ("artist", &first_artist(&m.artist)), ("duration", &duration)])?;
    let rec = &first["data"];
    if rec.is_null() || variant(text(rec, "song")) != variant(&m.title) {
        return Ok(vec![]);
    }
    let read = |r: &Value| {
        let (body, by) = (text(r, "lyrics"), text(&r["submitter"], "displayName"));
        let credit = if by.is_empty() { "Unison".into() } else { format!("Unison, by {by}") };
        match text(r, "format") {
            "ttml" => from_ttml(body, &credit),
            "lrc" => Lyrics::new(parse::word_lrc(body), &credit)
                .filter(|l| l.timing == Timing::Word)
                .or_else(|| Lyrics::new(parse::lrc(body, m.duration), &credit)),
            _ => Lyrics::plain(body, &credit),
        }
    };
    let mut out: Answers = read(rec).into_iter().collect();
    if out.first().is_none_or(|l| l.timing != Timing::Word) {
        let more = json(&format!("{BASE}/variants/{}", text(rec, "videoId")), &[])?;
        out.extend(more["data"].as_array().into_iter().flatten().filter(|r| r["id"] != rec["id"]).filter_map(read));
    }
    Ok(out)
}

fn lyricsplus(m: &Meta) -> Result<Answers> {
    let duration = if m.duration > 0.0 { m.duration.to_string() } else { String::new() };
    let params = [("title", m.title.as_str()), ("artist", &m.artist), ("album", &m.album), ("duration", &duration)];
    // They're copies of each other: a slow one doesn't hold up the search
    let (tx, rx) = mpsc::channel();
    let mut last = Ok(Value::Null);
    let mut waiting = 0;
    let owned: Vec<(&'static str, String)> = params.iter().zip(["title", "artist", "album", "duration"]).map(|(p, k)| (k, p.1.to_string())).collect();
    let mut servers = LYRICSPLUS.into_iter();
    loop {
        let more = servers.next();
        if let Some(server) = more {
            let (tx, owned) = (tx.clone(), owned.clone());
            waiting += 1;
            std::thread::spawn(move || {
                let params: Vec<_> = owned.iter().map(|(k, v)| (*k, v.as_str())).collect();
                drop(tx.send(json(&format!("{server}/v2/lyrics/get"), &params)))
            });
        } else if waiting == 0 {
            break;
        }
        if let Ok(answer) = rx.recv_timeout(if more.is_some() { NEXT_SERVER } else { Duration::from_secs(8) }) {
            waiting -= 1;
            last = answer;
            if last.is_ok() {
                break;
            }
        } else if more.is_none() {
            break;
        }
    }
    Ok(read_lyricsplus(&last?, m).into_iter().collect())
}

fn read_lyricsplus(v: &Value, m: &Meta) -> Option<Lyrics> {
    let picked = &v["processingTime"]["selectedSongMetadata"];
    let picked = if picked["title"].is_string() { picked } else { &v["metadata"] };
    // It searches by name, so make sure it found this song
    if picked["title"].is_string() && !same_track(text(picked, "title"), text(picked, "artist"), None, m) {
        return None;
    }
    let rows = v["lyrics"].as_array()?;
    if v["type"] == "None" {
        let all: Vec<_> = rows.iter().map(|l| text(l, "text")).collect();
        return Lyrics::plain(&all.join("\n"), "LyricsPlus");
    }
    let span = |p: &Value| {
        let start = p["time"].as_f64().unwrap_or(0.0) / 1000.0;
        (start, start + p["duration"].as_f64().unwrap_or(0.0) / 1000.0)
    };
    let flag = |p: &Value, k: &str| p[k].as_bool().unwrap_or(false);
    let lines = rows.iter().filter(|l| !flag(&l["element"], "isBackground") && !text(l, "text").trim().is_empty()).filter_map(|l| {
        let opposite = matches!(text(&l["element"], "singer"), "v2" | "v2000");
        // The server makes up word timing for some line-synced lyrics, and marks it
        let parts: Vec<&Value> = l["syllabus"].as_array().into_iter().flatten()
            .filter(|s| !flag(s, "synthetic") && !flag(s, "isBackground") && !text(s, "text").trim().is_empty()).collect();
        let syllables = parts.iter().enumerate().map(|(i, s)| {
            let (raw, (start, end)) = (text(s, "text"), span(s));
            let next = parts.get(i + 1).is_some_and(|n| text(n, "text").starts_with(char::is_whitespace));
            Syllable { text: raw.trim().into(), start, end, joined: !raw.ends_with(char::is_whitespace) && !next, roman: None }
        });
        line_of(syllables.collect(), opposite).or_else(|| {
            let (start, end) = span(l);
            Some(Line { opposite, ..whole_line(text(l, "text"), start, end) })
        })
    });
    Lyrics::new(lines.collect(), "LyricsPlus")
}

fn lrcmux(m: &Meta, source: &str, label: &str) -> Result<Answers> {
    let duration = m.length();
    let v = json("https://api.lrcmux.dev/get", &[("sources", source), ("level", "word"), ("strict", "true"), ("duration", &duration),
        ("artist", &first_artist(&m.artist)), ("title", &clean_title(&m.title))])?;
    let t = &v["track"];
    if v["meta"]["level"] != "word" || !same_track(text(t, "title"), text(t, "artist"), t["duration"].as_f64(), m) {
        return Ok(vec![]);
    }
    let rows: Vec<&Value> = v["lines"].as_array().into_iter().flatten().collect();
    let sec = |v: &Value| v.as_f64().map(|n| n / 1000.0);
    let lines = rows.iter().enumerate().filter_map(|(i, l)| {
        let start = sec(&l["start"])?;
        let end = sec(&l["end"]).or(rows.get(i + 1).and_then(|n| sec(&n["start"]))).unwrap_or(start + 4.0);
        let words = l["words"].as_array().filter(|w| !w.is_empty()).map_or(std::slice::from_ref(*l), |w| w);
        parse::timed_words(words.iter().filter_map(|w| Some((text(w, "text"), sec(&w["start"])?, sec(&w["end"])))), end)
    });
    Ok(Lyrics::new(lines.collect(), label).into_iter().filter(|l| l.timing == Timing::Word).collect())
}

fn lrclib(m: &Meta) -> Result<Answers> {
    let duration = m.length();
    let exact = json("https://lrclib.net/api/get", &[("artist_name", &m.artist), ("track_name", &m.title), ("album_name", &m.album), ("duration", &duration)])?;
    let mut out = vec![];
    let mut read = |r: &Value| {
        if !same_track(text(r, "trackName"), text(r, "artistName"), r["duration"].as_f64(), m) {
            return;
        }
        if r["hasWordSync"].as_bool().unwrap_or(false) {
            out.extend(parse::lyricsfile(text(r, "lyricsfile")).and_then(|l| Lyrics::new(l, "LRCLIB")));
        }
        out.extend(Lyrics::new(parse::lrc(text(r, "syncedLyrics"), m.duration), "LRCLIB").or_else(|| Lyrics::plain(text(r, "plainLyrics"), "LRCLIB")));
    };
    read(&exact);
    if exact["syncedLyrics"].is_null() {
        let found = json("https://lrclib.net/api/search", &[("track_name", &clean_title(&m.title)), ("artist_name", &first_artist(&m.artist))])?;
        let mut all: Vec<Value> = found.as_array().cloned().unwrap_or_default();
        all.sort_by_key(|r| ((r["duration"].as_f64().unwrap_or(0.0) - m.duration).abs() * 100.0) as i64);
        all.iter().take(8).for_each(&mut read);
    }
    Ok(out)
}

fn ask(name: &str, m: &Meta) -> Result<Answers> {
    match name {
        "amll" => amll(m),
        "lrcred" => lrcred(m),
        "unison" => unison(m),
        "lyricsplus" => lyricsplus(m),
        "deezer" => lrcmux(m, "deezer", "Deezer"),
        "kugou" => lrcmux(m, "kugou", "KuGou"),
        "lrclib" => lrclib(m),
        _ => Ok(vec![]),
    }
}

/// What the answers so far decide: the best word-synced lyrics, going by priority.
/// `late` stops waiting for sources that haven't answered.
fn decide(sources: &[&str], got: &HashMap<&str, Answers>, text: Option<&Lyrics>, late: bool) -> Option<Lyrics> {
    for name in sources {
        let Some(answers) = got.get(name) else {
            if late { continue } else { return None }
        };
        for l in answers.iter().filter(|l| l.timing == Timing::Word) {
            match text {
                Some(t) if CHECK_TEXT.contains(name) => {
                    if let Some(merged) = align::apply(t, l) {
                        return Some(merged);
                    }
                }
                // KuGou's own text is never shown
                _ if *name == "kugou" => {}
                _ => return Some(l.clone()),
            }
        }
    }
    None
}

fn best_line(answers: &[Lyrics], timing: Timing) -> Option<&Lyrics> {
    answers.iter().find(|l| l.timing == timing)
}

/// The best lyrics for a song. `partial` gets the first ones that will do, while better are looked for.
pub fn search(m: &Meta, off: &[String], partial: impl Fn(Lyrics)) -> Found {
    let m = m.clone();
    search_with(off, partial, move |name| ask(name, &m))
}

fn search_with(off: &[String], partial: impl Fn(Lyrics), ask: impl Fn(&'static str) -> Result<Answers> + Clone + Send + 'static) -> Found {
    let (mut lines, mut plain, mut failed): (Option<Lyrics>, Option<Lyrics>, bool) = (None, None, false);
    let all: Vec<&'static str> = SOURCES.iter().map(|s| s.0).filter(|n| !off.iter().any(|o| o == n)).collect();
    let (first, mut rest): (Vec<_>, Vec<_>) = all.iter().copied().partition(|n| FIRST.contains(n));
    let (tx, rx) = mpsc::channel();
    let start = |names: Vec<&'static str>| {
        for name in names {
            let (tx, ask) = (tx.clone(), ask.clone());
            std::thread::spawn(move || drop(tx.send((name, ask(name)))));
        }
    };
    let begun = Instant::now();
    let mut asked = first.len();
    start(first);
    let mut got: HashMap<&str, Answers> = HashMap::new();
    let (mut deadline, mut shown): (Option<Instant>, bool) = (None, false);
    loop {
        if !rest.is_empty() && deadline.is_none() && (got.len() == asked || begun.elapsed() >= HEAD_START) {
            asked += rest.len();
            start(std::mem::take(&mut rest));
        }
        // Once there's word timing, the ones that weren't asked aren't needed
        if got.len() == asked && (rest.is_empty() || deadline.is_some()) {
            break;
        }
        let until = deadline.unwrap_or(begun + if rest.is_empty() { Duration::from_secs(20) } else { HEAD_START });
        let answer = rx.recv_timeout(until.saturating_duration_since(Instant::now()));
        let Ok((name, answer)) = answer else {
            if deadline.is_some() || rest.is_empty() { break } else { continue }
        };
        let answer = answer.unwrap_or_else(|_| {
            failed = true;
            vec![]
        });
        let had_lines = lines.is_some();
        lines = lines.or_else(|| best_line(&answer, Timing::Line).cloned());
        plain = plain.or_else(|| best_line(&answer, Timing::None).cloned());
        let word = best_line(&answer, Timing::Word).cloned();
        if word.is_some() {
            deadline.get_or_insert(Instant::now() + GRACE);
        }
        got.insert(name, answer);
        if let Some(l) = decide(&all, &got, lines.as_ref(), false) {
            return Found { lyrics: Some(l), failed: false };
        }
        // Something to read beats waiting
        let now = word.filter(|_| !CHECK_TEXT.contains(&name)).or_else(|| lines.clone().filter(|_| !had_lines));
        if let Some(l) = now.filter(|_| !shown) {
            shown = true;
            partial(l);
        }
    }
    match decide(&all, &got, lines.as_ref(), true) {
        Some(l) => Found { lyrics: Some(l), failed: false },
        None => Found { lyrics: lines.or(plain), failed },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str, artist: &str) -> Meta {
        Meta { title: title.into(), artist: artist.into(), album: String::new(), duration: 200.0 }
    }

    #[test]
    fn titles_and_artists_match_across_sources() {
        assert_eq!(clean_title("Care (feat. Someone) - 2011 Remaster"), "Care");
        assert_eq!(clean_title("(I Can't) Wait - Live at Home"), "(I Can't) Wait");
        for (from, to) in [("Care (feat. X & Y)", "Care"), ("Care [ft. X] (Remix)", "Care (Remix)"), ("Care ft. X", "Care"), ("Care feat. X - Remix", "Care - Remix"), ("Soft (Left) Feature", "Soft (Left) Feature"), ("(Ft. X) Care", "Care")] {
            assert_eq!(trim_feat(from), to);
        }
        assert_eq!((main_artist("Drake, THE-DREAM"), main_artist("Tyler, The Creator, Kali Uchis"), main_artist("Simon & Garfunkel")), ("Drake", "Tyler, The Creator", "Simon & Garfunkel"));
        assert_eq!(first_artist("Tyler & Friends, Other"), "Tyler");
        let m = meta("Care", "beabadoobee");
        assert!(same_track("Care", "Beabadoobee", Some(201.0), &m));
        assert!(!same_track("Care (Remix)", "Beabadoobee", Some(201.0), &m));
        assert!(!same_track("Care", "Beabadoobee", Some(230.0), &m));
        assert!(!same_track("Care", "Someone Else", None, &m));
        assert!(!variant("Alive").contains(&true) && variant("Care - Live").contains(&true));
    }

    #[test]
    fn lyricsplus_drops_made_up_timing() {
        let m = meta("Care", "beabadoobee");
        let v = |synthetic: bool, title: &str| serde_json::json!({"type":"Word","metadata":{"title":title,"artist":"beabadoobee"},"lyrics":[
            {"time":1000,"duration":2000,"text":"Two words","element":{"singer":"v2"},"syllabus":[{"time":1000,"duration":500,"text":"Two ","synthetic":synthetic},{"time":1500,"duration":500,"text":"words","synthetic":synthetic}]}]});
        assert_eq!(read_lyricsplus(&v(false, "Care"), &m).unwrap().timing, Timing::Word);
        assert_eq!(read_lyricsplus(&v(true, "Care"), &m).unwrap().timing, Timing::Line);
        assert!(read_lyricsplus(&v(false, "Other Song"), &m).is_none());
    }

    #[test]
    fn a_slow_source_only_holds_back_lesser_ones_until_late() {
        let word = Lyrics { timing: Timing::Word, lines: vec![], credit: "Deezer".into() };
        let got = HashMap::from([("deezer", vec![word])]);
        assert!(decide(&["lyricsplus", "deezer"], &got, None, false).is_none());
        assert_eq!(decide(&["lyricsplus", "deezer"], &got, None, true).unwrap().credit, "Deezer");
    }

    /// A made-up set of sources: how long each takes, and what it has.
    fn race(have: &'static [(&str, u64, Option<Timing>)]) -> (Option<String>, Vec<Timing>, u128) {
        let shown = std::cell::RefCell::new(vec![]);
        let start = Instant::now();
        let found = search_with(&[], |l| shown.borrow_mut().push(l.timing), |name| {
            let Some((_, ms, timing)) = have.iter().find(|h| h.0 == name) else { return Ok(vec![]) };
            std::thread::sleep(Duration::from_millis(*ms));
            Ok(timing.map(|timing| Lyrics { timing, lines: vec![], credit: name.into() }).into_iter().collect())
        });
        (found.lyrics.map(|l| l.credit), shown.into_inner(), start.elapsed().as_millis())
    }

    #[test]
    fn the_quickest_good_answer_wins() {
        // The best source answers: nobody is waited for
        let (who, _, ms) = race(&[("amll", 50, Some(Timing::Word)), ("lrcred", 3000, None), ("unison", 3000, None)]);
        assert!(who.unwrap() == "amll" && ms < 300, "{ms}");
        // Lines are up while word timing is still coming
        let (who, shown, ms) = race(&[("lrclib", 50, Some(Timing::Line)), ("lyricsplus", 300, Some(Timing::Word))]);
        assert!(who.unwrap() == "lyricsplus" && shown == [Timing::Line] && ms < 900, "{ms}");
        // A slow better source only gets a moment
        let (who, shown, ms) = race(&[("amll", 5000, None), ("lrcred", 50, Some(Timing::Word))]);
        assert!(who.unwrap() == "lrcred" && shown == [Timing::Word] && ms < 1000, "{ms}");
        // A slow first round doesn't hold up the second
        let (who, _, ms) = race(&[("unison", 1500, None), ("lyricsplus", 100, Some(Timing::Word))]);
        assert!(who.unwrap() == "lyricsplus" && ms < 1300, "{ms}");
        assert_eq!(race(&[]).0, None);
    }
}

#[cfg(test)]
mod online {
    /// Needs the internet: a secure page has to load.
    #[test]
    #[ignore]
    fn reaches_a_secure_page() {
        let r = super::get("https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/README.md", &[]);
        println!("{:?}", r.as_ref().map(|b| b.as_ref().map(|b| b.len())));
        assert!(r.unwrap().is_some());
    }

    #[test]
    #[ignore]
    fn finds_a_real_song() {
        let m = super::Meta { title: "STYX HELIX (feat. Nobody)".into(), artist: "MYTH & ROID".into(), album: String::new(), duration: 0.0 };
        let l = super::amll(&m).unwrap();
        println!("{:?} {} lines", l[0].timing, l[0].lines.len());
        assert_eq!(l[0].timing, super::Timing::Word);
    }
}
