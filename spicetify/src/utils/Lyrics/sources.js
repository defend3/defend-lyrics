// Finds lyrics in public sources. Adapted for lyrisle (December 2026) from "Word Sync for Spicy Lyrics"
// by a5phalt, https://github.com/a5phalt/spicy-lyrics-word-sync
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The best timing wins (word by word, then line by line, then none). On a tie the earlier source wins:
//   Spotify → AMLL → lrc.red → Unison → LyricsPlus → Deezer → KuGou → LRCLIB   (Deezer and KuGou through lrcmux)
// Deezer, KuGou and LRCLIB often get words wrong. When line-synced lyrics are available, the
// words come from those and the other source only provides the timing.
import { SpotifyFetch } from "../../components/Global/SpotifyFetch.ts";
import { ProjectVersion } from "../../../project/config.ts";
import { $replaceLineSynced, $sourcesOff } from "../stores.ts";
import { getSongSource } from "../songSources.ts";
import Logger from "../Logger.ts";

/** Every source in priority order. Each can be switched off in the Word Sync tab. */
export const LYRICS_SOURCES = [
  { id: "spotify", label: "Spotify", description: "Line by line. Also supplies the words other sources are checked against." },
  { id: "amll", label: "AMLL TTML DB", description: "Word by word, timed by hand and matched by Spotify ID. A few thousand songs, many of them Chinese and Japanese." },
  { id: "lrcred", label: "lrc.red", description: "Word by word. Some timing is made by a model, so a word can be slightly off." },
  { id: "unison", label: "Unison", description: "Word by word and line by line, submitted by people." },
  { id: "lyricsplus", label: "LyricsPlus", description: "Word by word for many popular songs. Unofficial, so it can be slow or stop working." },
  { id: "deezer", label: "Deezer", description: "Word by word." },
  { id: "kugou", label: "KuGou", description: "Word timing only. Its own text is never shown." },
  { id: "lrclib", label: "LRCLIB", description: "Word by word, line by line and plain." },
];

const CONFIG = {
  // Share of words that must match the line-synced lyrics before word timing is trusted
  minWordMatch: 0.6,
  // Largest difference in track length, in seconds
  sourceDurationTolerance: 3,
  // The same for line-synced and plain lyrics from LRCLIB
  durationTolerance: 4,
  // Timeout of one request to a source, in ms
  sourceTimeoutMs: 6000,
  // How long better sources get once a lesser one already has word timing, in ms
  graceMs: 1200,
  // lrc.red asks apps to say who they are
  lrcRedClientId: `lyrisle/${ProjectVersion}`,
};

const AMLL = "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/spotify-lyrics";
const LRCLIB = "https://lrclib.net/api";
const LRCRED = "https://lrc.red";
const UNISON = "https://unison.betterlyrics.org";
// Run by its community. The next one is tried when one is down
const LYRICSPLUS = ["https://lyricsplus.prjktla.my.id", "https://lyricsplus.binimum.org", "https://lyricsplus.prjktla.workers.dev"];
const LRCMUX = "https://api.lrcmux.dev";

const logger = new Logger("Lyrics Sources");
const log = (...a) => logger.debug(...a);

/** JSON from a Spotify endpoint, or null when it has nothing. Other failures are thrown. */
async function spotifyJson(url) {
  const res = await SpotifyFetch(url, { signal: AbortSignal.timeout(CONFIG.sourceTimeoutMs) });
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`Spotify: HTTP ${res.status}`);
  return res.json();
}

// ───────────── Track metadata ─────────────
function metaFromItem(item) {
  const m = item?.metadata;
  if (!m?.title) return null;
  return {
    title: m.title,
    artist: m.artist_name || "",
    album: m.album_title || "",
    duration: Number(m.duration || item?.duration?.milliseconds || 0) / 1000,
  };
}

async function getTrackMeta(trackId) {
  const uri = `spotify:track:${trackId}`;
  const P = Spicetify.Player.data;
  if (P?.item?.uri === uri) return metaFromItem(P.item);

  const q = Spicetify.Queue;
  for (const t of [...(q?.nextTracks || []), ...(q?.prevTracks || [])]) {
    if (t?.contextTrack?.uri === uri) {
      const m = metaFromItem(t.contextTrack);
      if (m) return m;
    }
  }
  try {
    const t = await spotifyJson(`https://api.spotify.com/v1/tracks/${trackId}`);
    if (!t) return null;
    return {
      title: t.name,
      artist: (t.artists || []).map((a) => a.name).join(", "),
      album: t.album?.name || "",
      duration: (t.duration_ms || 0) / 1000,
    };
  } catch (e) {
    log("no metadata for", trackId, e);
    return null;
  }
}

const cleanTitle = (t) =>
  t
    .replace(/\s*[-–]\s*(\d{4}\s+)?(remaster(ed)?|live|mono|stereo|radio edit|single version|edit|version).*$/i, "")
    .replace(/\s*[([](feat|ft|with|prod)\.?[^)\]]*[)\]]/gi, "")
    .trim();
const firstArtist = (a) => a.split(/,|&| feat\.? | ft\.? | x /i)[0].trim();

const cooldownUntil = {}; // source → time until which it asked to be left alone (429)

// null means "not found"; network and server errors are thrown
async function sourceFetch(source, url, init = {}) {
  if (Date.now() < (cooldownUntil[source] || 0)) throw new Error(`${source}: waiting after a 429`);
  const res = await fetch(url, { ...init, signal: AbortSignal.timeout(CONFIG.sourceTimeoutMs) });
  if (res.status === 404) return null;
  if (res.status === 429) {
    cooldownUntil[source] = Date.now() + (Number(res.headers.get("Retry-After")) || 30) * 1000;
  }
  if (!res.ok) throw new Error(`${source}: HTTP ${res.status}`);
  return res;
}


// ISRC identifies the exact recording, so it matches more reliably than a title
async function getIsrc(trackId) {
  const ALPHABET = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
  try {
    let n = 0n;
    for (const c of trackId) n = n * 62n + BigInt(ALPHABET.indexOf(c));
    const gid = n.toString(16).padStart(32, "0");
    const t = await spotifyJson(
      `https://spclient.wg.spotify.com/metadata/4/track/${gid}?market=from_token`
    );
    const id = (t?.external_id || []).find((e) => e.type === "isrc")?.id;
    if (id) return id.toUpperCase();
  } catch (e) {
    log("no ISRC from spclient", e);
  }
  try {
    const t = await spotifyJson(`https://api.spotify.com/v1/tracks/${trackId}`);
    return t?.external_ids?.isrc?.toUpperCase() || null;
  } catch (e) {
    log("no ISRC from the Web API", e);
    return null;
  }
}


const norm = (t) =>
  (t || "").normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
const VARIANTS = [
  /remix|ремикс/i, /\blive\b|концерт/i, /acoustic|акустич/i, /instrumental|инструментал/i,
  /karaoke|караоке/i, /sped up|nightcore/i, /slowed/i, /\bdemo\b|демо/i,
  /english ver|английская/i, /japanese ver/i, /korean ver/i, /\bcover\b|кавер/i,
];
const variantKey = (t) => VARIANTS.map((re) => +re.test(t || "")).join("");
const startsEither = (a, b) => !!a && !!b && (a.startsWith(b) || b.startsWith(a));

const sameDuration = (sec, meta) =>
  !meta.duration || !sec || Math.abs(sec - meta.duration) <= CONFIG.sourceDurationTolerance;

function sameTrack(title, artist, durationSec, meta) {
  if (!sameDuration(durationSec, meta) || variantKey(title) !== variantKey(meta.title)) return false;
  const a = norm(artist);
  const b = norm(firstArtist(meta.artist));
  return startsEither(norm(cleanTitle(title)), norm(cleanTitle(meta.title))) && !!b && (a.includes(b) || (!!a && b.includes(a)));
}

// Builds a line from its syllables. Times come from the outer syllables; the last one always ends a word
function makeGroup(syllables) {
  if (!syllables.length) return null;
  syllables.forEach((s, i) => {
    if (!Number.isFinite(s.EndTime)) s.EndTime = syllables[i + 1]?.StartTime ?? s.StartTime + 0.3;
    s.EndTime = Math.max(s.EndTime, s.StartTime);
  });
  syllables[syllables.length - 1].IsPartOfWord = false;
  return {
    StartTime: Math.min(...syllables.map((s) => s.StartTime)),
    EndTime: Math.max(...syllables.map((s) => s.EndTime)),
    Syllables: syllables,
  };
}

// The best kind of lyrics that can be built: word-synced, line-synced or plain.
// content: lines with syllables; texts: every line, including untimed ones
function buildLyrics({ content, texts, extra }, sourceInfo) {
  if (content.length) {
    content.sort((a, b) => a.Lead.StartTime - b.Lead.StartTime);
    // Without lines of several syllables this is not word sync
    const byWord = content.some((l) => l.Lead.Syllables.length > 1);
    return {
      Type: byWord ? "Syllable" : "Line",
      StartTime: content[0].Lead.StartTime,
      EndTime: Math.max(...content.map((l) => l.Lead.EndTime)),
      Content: byWord
        ? content
        : content.map((l) => ({
            Type: "Vocal",
            Text: l.Lead.Syllables[0].Text,
            StartTime: l.Lead.StartTime,
            EndTime: l.Lead.EndTime,
            OppositeAligned: l.OppositeAligned,
          })),
      ...extra,
      ...sourceInfo,
    };
  }
  if (texts.length) return { Type: "Static", Lines: texts.map((Text) => ({ Text })), ...extra, ...sourceInfo };
  return null;
}

// LRC with a time for every word: [00:13.18]<00:13.18>Gutt <00:13.66>te <00:13.91>
function parseWordLrc(lrc) {
  const content = [];
  for (const raw of lrc.split(/\r?\n/)) {
    if (!/^\s*\[\d+:/.test(raw)) continue;
    const parts = [...raw.matchAll(/<(\d+(?::\d+)+(?:\.\d+)?)>([^<]*)/g)].map((m) => ({ time: ttmlTime(m[1]), raw: m[2] }));
    const syllables = [];
    parts.forEach((w, i) => {
      if (!w.raw.trim()) return; // an empty stamp only ends the previous word
      syllables.push({
        Text: w.raw.trim(),
        IsPartOfWord: !/\s$/.test(w.raw) && !/^\s/.test(parts[i + 1]?.raw || ""),
        StartTime: w.time,
        EndTime: parts[i + 1]?.time ?? NaN,
      });
    });
    const lead = makeGroup(syllables);
    if (lead) content.push({ Type: "Vocal", OppositeAligned: false, Lead: lead });
  }
  return { content, texts: [], extra: {} };
}
// "12.5", "1:02.3", "1:02:03.4", "12.5s", "300ms"
function ttmlTime(v) {
  if (!v) return NaN;
  if (v.endsWith("ms")) return parseFloat(v) / 1000;
  return v.replace(/s$/, "").split(":").reduce((acc, p) => acc * 60 + parseFloat(p), 0);
}

function parseTtml(xml) {
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  if (doc.getElementsByTagName("parsererror").length) throw new Error("could not parse TTML");
  // Namespace prefixes differ between sources, so look elements up without them
  const all = (name) => [...doc.getElementsByTagNameNS("*", name)];
  const attr = (el, name) => [...el.attributes].find((a) => a.localName === name)?.value;

  // list receives syllables, backgrounds receives background vocal groups
  function walk(node, list, backgrounds, isBackground) {
    const endWord = () => list.length && (list[list.length - 1].IsPartOfWord = false);
    for (const child of node.childNodes) {
      if (child.nodeType === 3) {
        if (/\s/.test(child.data)) endWord();
        continue;
      }
      if (child.nodeType !== 1) continue;
      if (child.localName === "br") {
        endWord();
        continue;
      }
      const role = attr(child, "role");
      if (role === "x-bg") {
        const bg = [];
        walk(child, bg, backgrounds, true);
        endWord();
        const group = makeGroup(bg);
        if (group) backgrounds.push(group);
        continue;
      }
      if (role?.startsWith("x-")) continue; // translation, romanization
      if (child.children.length) {
        walk(child, list, backgrounds, isBackground);
        continue;
      }
      const raw = child.textContent;
      const text = (isBackground ? raw.replace(/[()]/g, "") : raw).trim();
      const start = ttmlTime(child.getAttribute("begin"));
      if (/^\s/.test(raw) || !text) endWord();
      if (!text || !Number.isFinite(start)) continue;
      list.push({
        Text: text,
        IsPartOfWord: !/\s$/.test(raw),
        StartTime: start,
        EndTime: ttmlTime(child.getAttribute("end")),
      });
    }
  }

  // The whole line, without translation and romanization
  const lineText = (p) => {
    const copy = p.cloneNode(true);
    for (const el of [...copy.getElementsByTagNameNS("*", "span")]) {
      const role = attr(el, "role");
      if (role?.startsWith("x-") && role !== "x-bg") el.remove();
    }
    for (const br of [...copy.getElementsByTagNameNS("*", "br")]) br.replaceWith("\n");
    return copy.textContent.trim();
  };

  const content = [];
  const texts = [];
  const paragraphs = all("p");
  for (const [i, p] of paragraphs.entries()) {
    const text = lineText(p);
    texts.push(...text.split("\n").map((t) => t.trim()).filter(Boolean));
    const syllables = [];
    const backgrounds = [];
    walk(p, syllables, backgrounds, false);
    if (!syllables.length && !backgrounds.length) {
      // A line that is not split into words
      const start = ttmlTime(p.getAttribute("begin"));
      if (!text || !Number.isFinite(start)) continue;
      const end = [p.getAttribute("end"), paragraphs[i + 1]?.getAttribute("begin")].map(ttmlTime).find(Number.isFinite);
      syllables.push({ Text: text.replace(/\s+/g, " "), IsPartOfWord: false, StartTime: start, EndTime: end ?? start + 4 });
    }
    const lead = makeGroup(syllables) || backgrounds.shift();
    for (const bg of backgrounds) {
      lead.StartTime = Math.min(lead.StartTime, bg.StartTime);
      lead.EndTime = Math.max(lead.EndTime, bg.EndTime);
    }
    content.push({
      Type: "Vocal",
      OppositeAligned: ["v2", "v2000"].includes(attr(p, "agent")), // the second voice
      Lead: lead,
      ...(backgrounds.length ? { Background: backgrounds } : {}),
    });
  }

  const writers = [
    ...all("songwriter").map((e) => e.textContent.trim()),
    ...all("meta").filter((e) => e.getAttribute("key") === "songwriter").map((e) => e.getAttribute("value")),
  ].filter(Boolean);
  return {
    content,
    texts,
    extra: writers.length ? { SongWriters: [...new Set(writers)] } : {},
  };
}

// Each source passes what it finds to add(lyrics, credit), which returns true
// once word-synced lyrics are found and there is no need to look further.

// ── AMLL TTML DB ──
// A public domain (CC0) collection on GitHub, one file per Spotify track.
async function fromAmll(meta, isrc, add, trackId) {
  const res = await sourceFetch("amll", `${AMLL}/${trackId}.ttml`);
  if (!res) return;
  const xml = await res.text();
  const author = xml.match(/key="ttmlAuthorGithubLogin" value="([\w-]+)"/)?.[1];
  add(buildLyrics(parseTtml(xml), {}), {
    name: "AMLL TTML DB",
    url: "https://github.com/amll-dev/amll-ttml-db",
    by: author,
    byUrl: author && `https://github.com/${author}`,
  });
}

// ── lrc.red ──
async function fromLrcRed(meta, isrc, add) {
  const init = { headers: { "X-Client-ID": CONFIG.lrcRedClientId } };
  const byIsrc = async (code) => {
    const res = await sourceFetch("lrcred", `${LRCRED}/s/${encodeURIComponent(code)}.ttml`, init);
    if (!res) return false;
    const lyrics = buildLyrics(parseTtml(await res.text()), {});
    return add(lyrics, { name: "lrc.red", url: `${LRCRED}/s/${code}` });
  };

  if (isrc && (await byIsrc(isrc))) return;

  // A reissue can carry another ISRC, so search by title too
  const q = `${firstArtist(meta.artist)} ${cleanTitle(meta.title)}`;
  const res = await sourceFetch("lrcred", `${LRCRED}/search.json?${new URLSearchParams({ q })}`, init);
  const hits = ((await res?.json())?.hits || [])
    .filter((h) => h.isrc !== isrc && sameTrack(h.title, h.artist, h.duration, meta))
    // timings made by people go before those made by a model
    .sort((a, b) => !!a.byModel - !!b.byModel || Math.abs(a.duration - meta.duration) - Math.abs(b.duration - meta.duration));
  for (const h of hits.slice(0, 3)) {
    if (await byIsrc(h.isrc)) return;
  }
}

// ── Unison ──
async function fromUnison(meta, isrc, add) {
  const params = { song: cleanTitle(meta.title), artist: firstArtist(meta.artist) };
  if (meta.duration) params.duration = Math.round(meta.duration);
  if (isrc) params.isrc = isrc;
  const res = await sourceFetch("unison", `${UNISON}/lyrics?${new URLSearchParams(params)}`);
  const rec = (await res?.json())?.data;
  if (!rec) return;
  // A title match can be another version of the song (remix, live)
  if (rec.matchedBy !== "isrc" && variantKey(rec.song) !== variantKey(meta.title)) return;

  const addRecord = (r) => {
    if (!r.lyrics) return false;
    const info = {};
    let lyrics;
    if (r.format === "ttml") {
      lyrics = buildLyrics(parseTtml(r.lyrics), info);
    } else {
      lyrics = r.format === "lrc" ? buildLyrics(parseWordLrc(r.lyrics), info) : null;
      if (lyrics?.Type !== "Syllable") {
        const plain = toSpicyLyrics(
          r.format === "lrc" ? { syncedLyrics: r.lyrics } : { plainLyrics: r.lyrics },
          undefined,
          meta.duration
        );
        lyrics = plain && { ...plain, ...info };
      }
    }
    return add(lyrics, {
      name: "Unison",
      url: `${UNISON}/song/${encodeURIComponent(r.videoId)}`,
      by: r.submitter?.displayName,
      byUrl: r.submitter?.keyId && `${UNISON}/curator/${encodeURIComponent(r.submitter.keyId)}`,
    });
  };

  if (addRecord(rec)) return;
  // The top version has no word timing: check the other versions for the same video
  const vRes = await sourceFetch("unison", `${UNISON}/lyrics/variants/${encodeURIComponent(rec.videoId)}`);
  for (const r of (await vRes?.json())?.data || []) {
    if (r.id !== rec.id && addRecord(r)) return;
  }
}

// { text, start, end, words: [{ text, start, end }] } in ms → lines with syllables
function contentFromLines(lines) {
  const content = [];
  lines.forEach((line, i) => {
    if (!line.text?.trim() && !line.words?.length) return;
    const lineEnd = line.end ?? lines[i + 1]?.start ?? line.start + 4000;
    const words = (line.words?.length ? line.words : [line]).filter((w) => w.text && Number.isFinite(w.start));
    const syllables = [];
    words.forEach((w, j) => {
      if (!w.text.trim()) return;
      // Bad data: the first word "stretches" from the end of the previous line
      if (j === 0 && words.length > 1 && w.end - w.start > 10000) w = { ...w, start: w.end - 1000 };
      syllables.push({
        Text: w.text.trim(),
        IsPartOfWord: !/\s$/.test(w.text) && !/^\s/.test(words[j + 1]?.text || ""),
        StartTime: w.start / 1000,
        EndTime: (w.end ?? words[j + 1]?.start ?? lineEnd) / 1000,
      });
    });
    const lead = makeGroup(syllables);
    if (lead) content.push({ Type: "Vocal", OppositeAligned: false, Lead: lead });
  });
  return content;
}

// ── LRCLIB ──
// Lyricsfile 1.0 (github.com/tranxuanthang/lyricsfile): the YAML LRCLIB keeps word timing in.
// A full YAML parser is not needed: "lines" only holds lists with one-line fields.
function parseLyricsfile(yaml) {
  if (!/^version:\s*['"]?1\.0\b/m.test(yaml)) return null;
  const scalar = (v) => {
    if (/^'(?:[^']|'')*'$/.test(v)) return v.slice(1, -1).replace(/''/g, "'");
    if (/^"(?:[^"\\]|\\.)*"$/.test(v)) return JSON.parse(v);
    if (/^['"|>&*!]/.test(v)) throw new Error("unsupported Lyricsfile value: " + v);
    return v;
  };
  const lines = [];
  let inLines = false;
  let lineIndent = -1;
  let target = null; // the line or word whose fields are being read
  for (const raw of yaml.split(/\r?\n/)) {
    if (/^[a-z_]+:/i.test(raw)) {
      inLines = /^lines:\s*$/.test(raw);
      continue;
    }
    if (!inLines || !raw.trim() || /^\s*#/.test(raw)) continue;
    const m = raw.match(/^(\s*)(- +)?([a-z_]+):(?: +(.*?))?\s*$/i);
    if (!m) throw new Error("unsupported Lyricsfile line: " + raw);
    const [, indent, dash, key, value] = m;
    if (dash) {
      if (lineIndent < 0) lineIndent = indent.length;
      const isLine = indent.length === lineIndent;
      target = isLine ? { words: [] } : {};
      (isLine ? lines : lines[lines.length - 1].words).push(target);
    }
    if (key === "text") target.text = scalar(value ?? "");
    else if (key === "start_ms" && /^\d+$/.test(value)) target.start = Number(value);
    else if (key === "end_ms" && /^\d+$/.test(value)) target.end = Number(value);
  }
  return lines.filter((l) => Number.isFinite(l.start));
}

async function fromLrclib(meta, isrc, add) {
  const credit = { name: "LRCLIB", url: "https://lrclib.net" };
  const info = {};
  let error = null;
  // no custom headers, so there is no CORS preflight
  const get = async (path, params) => {
    try {
      return (await sourceFetch("lrclib", `${LRCLIB}/${path}?${new URLSearchParams(params)}`))?.json();
    } catch (e) {
      error = e;
      return null;
    }
  };
  const gap = (r) => Math.abs(r.duration - meta.duration);
  const addWords = (records) => {
    const list = records
      .filter((r) => r?.hasWordSync && r.lyricsfile && sameTrack(r.trackName, r.artistName, r.duration, meta))
      .sort((a, b) => gap(a) - gap(b));
    for (const r of list.slice(0, 5)) {
      try {
        const content = contentFromLines(parseLyricsfile(r.lyricsfile) || []);
        const lyrics = buildLyrics({ content, texts: [], extra: {} }, info);
        if (lyrics?.Type === "Syllable" && add(lyrics, credit)) return true;
      } catch (e) {
        log("LRCLIB: could not parse record", r.id, e);
      }
    }
    return false;
  };

  // 1. Exact match
  const exact = await get("get", {
    artist_name: meta.artist,
    track_name: meta.title,
    album_name: meta.album,
    duration: Math.round(meta.duration),
  });
  if (addWords([exact])) return;

  // 2. Search with a cleaned title: word timing first, then the closest synced record by length
  let best = exact?.syncedLyrics ? exact : null;
  let plain = exact?.plainLyrics ? exact : null;
  const searches = [
    { track_name: cleanTitle(meta.title), artist_name: firstArtist(meta.artist) },
    { q: `${firstArtist(meta.artist)} ${cleanTitle(meta.title)}` },
  ];
  for (const params of searches) {
    const list = (await get("search", params)) || [];
    if (addWords(list)) return;
    const ok = list
      .filter((r) => !r.instrumental && (!meta.duration || gap(r) <= CONFIG.durationTolerance))
      .sort((a, b) => gap(a) - gap(b));
    best ||= ok.find((r) => r.syncedLyrics);
    plain ||= ok.find((r) => r.plainLyrics);
    if (best) break;
  }
  const rec = best || plain;
  const lyrics = rec && toSpicyLyrics(rec, undefined, meta.duration);
  if (lyrics) add({ ...lyrics, ...info }, credit);
  if (error) throw error;
}

// ── Deezer and KuGou through lrcmux ──
const fromLrcmux = (source, label) => async (meta, isrc, add) => {
  const base = { sources: source, level: "word", strict: "true" };
  if (meta.duration) base.duration = Math.round(meta.duration);
  const names = { artist: firstArtist(meta.artist), title: cleanTitle(meta.title) };
  const get = async (params) =>
    (await sourceFetch("lrcmux", `${LRCMUX}/get?${new URLSearchParams({ ...base, ...params })}`))?.json();

  let rec = isrc ? await get({ isrc, ...names }) : null;
  if (rec && !sameDuration(rec.track?.duration, meta)) rec = null;
  if (!rec) {
    rec = await get(names);
    if (rec && !sameTrack(rec.track?.title, rec.track?.artist, rec.track?.duration, meta)) rec = null;
  }
  if (rec?.meta?.level !== "word") return;
  const lyrics = buildLyrics({ content: contentFromLines(rec.lines || []), texts: [], extra: {} }, {});
  if (lyrics?.Type === "Syllable") add(lyrics, { name: label, url: "https://lrcmux.dev", via: "lrcmux" });
};

// ── LyricsPlus ──
let lyricsPlusServer = 0; // the last one that answered

async function askLyricsPlus(params) {
  let error;
  for (let i = 0; i < LYRICSPLUS.length; i++) {
    const at = (lyricsPlusServer + i) % LYRICSPLUS.length;
    try {
      // Each server has its own rate limit, so each counts as a source of its own here
      const res = await sourceFetch(LYRICSPLUS[at], `${LYRICSPLUS[at]}/v2/lyrics/get?${new URLSearchParams(params)}`);
      lyricsPlusServer = at;
      return res && (await res.json());
    } catch (e) {
      error = e;
    }
  }
  throw error;
}

async function fromLyricsPlus(meta, isrc, add) {
  const params = { title: meta.title, artist: meta.artist };
  if (meta.album) params.album = meta.album;
  if (meta.duration) params.duration = meta.duration;
  const res = (isrc && (await askLyricsPlus({ ...params, isrc }))) || (await askLyricsPlus(params));
  if (!res?.lyrics?.length) return;

  // It searches by name, so make sure it found this song
  const picked = { ...res.metadata, ...res.processingTime?.selectedSongMetadata };
  const sameRecording = isrc && picked.songISRC?.toUpperCase() === isrc;
  if (!sameRecording && picked.title && !sameTrack(picked.title, picked.artist, undefined, meta)) return;

  const seconds = (part) => ({ StartTime: part.time / 1000, EndTime: (part.time + part.duration) / 1000 });
  const syllablesOf = (parts) =>
    parts
      .filter((s) => s.text?.trim())
      .map((s, i, all) => ({
        Text: s.text.trim(),
        IsPartOfWord: !/\s$/.test(s.text) && !/^\s/.test(all[i + 1]?.text || ""),
        ...seconds(s),
      }));
  const content = [];
  const texts = [];
  for (const line of res.lyrics) {
    if (!line.text?.trim()) continue;
    texts.push(line.text.trim());
    if (res.type === "None") continue;
    // The server makes up word timing for some line-synced lyrics, and marks it
    const real = (line.syllabus || []).filter((s) => !s.synthetic);
    const whole = [{ Text: line.text.trim(), IsPartOfWord: false, ...seconds(line) }];
    const aside = line.element?.isBackground;
    const lead = makeGroup(syllablesOf(real.filter((s) => !s.isBackground)));
    const background = makeGroup(syllablesOf(real.filter((s) => s.isBackground)));
    if (aside && content.length) {
      (content[content.length - 1].Background ??= []).push(lead || background || makeGroup(whole));
      continue;
    }
    content.push({
      Type: "Vocal",
      OppositeAligned: ["v2", "v2000"].includes(line.element?.singer),
      Lead: lead || background || makeGroup(whole),
      ...(lead && background ? { Background: [background] } : {}),
    });
  }
  const writers = res.metadata?.songWriters?.filter(Boolean);
  add(buildLyrics({ content, texts, extra: writers?.length ? { SongWriters: writers } : {} }, {}), {
    name: "LyricsPlus",
    url: "https://github.com/ibratabian17/lyricsplus",
  });
}

// ── Trusted text + word timing from another source ──
const CJK = "\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}ー々";
const TOKEN_RE = new RegExp(`[${CJK}]|[^\\s${CJK}]+`, "gu");
const CJK_RE = new RegExp(`[${CJK}]`, "u");

// Words of a line (single characters in Chinese and Japanese); punctuation stays with its word
function tokenize(text) {
  const tokens = [];
  for (const m of text.matchAll(TOKEN_RE)) {
    const end = m.index + m[0].length;
    const last = tokens[tokens.length - 1];
    if (last && !norm(m[0]) && last.end === m.index) {
      last.text += m[0];
      last.end = end;
    } else tokens.push({ text: m[0], end });
  }
  return tokens.map((t) => ({ text: t.text, key: norm(t.text), joined: t.end < text.length && !/\s/.test(text[t.end]) }));
}

function similar(a, b) {
  if (a === b) return 3;
  const max = Math.max(a.length, b.length);
  if (Math.min(a.length, b.length) < 3) return 0;
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    }
    row = next;
  }
  return 1 - row[b.length] / max >= 0.6 ? 1.5 : 0;
}

// ref: line-synced lyrics whose text is trusted; timed: word-synced lyrics used for timing only.
// Returns null when the two texts are too different
function applyWordTimings(ref, timed) {
  const lines = ref.Content.filter((l) => l.Text?.trim()).map((l) => ({ src: l, tokens: tokenize(l.Text.trim()) }));
  const refTokens = lines.flatMap((l) => l.tokens.map((t) => Object.assign(t, { line: l.src })));

  const words = [];
  const groups = timed.Content.flatMap((l) => [l.Lead, ...(l.Background || [])]);
  for (const { Syllables } of groups) {
    let joined = false;
    for (const s of Syllables) {
      const last = words[words.length - 1];
      if (joined && !CJK_RE.test(s.Text) && !CJK_RE.test(last.text)) {
        last.text += s.Text;
        last.end = s.EndTime;
      } else words.push({ text: s.Text, start: s.StartTime, end: s.EndTime });
      joined = s.IsPartOfWord;
    }
  }
  const cand = words
    .flatMap((w) => {
      const parts = tokenize(w.text);
      const step = (w.end - w.start) / (parts.length || 1);
      return parts.map((t, i) => ({ key: t.key, start: w.start + step * i, end: w.start + step * (i + 1) }));
    })
    .filter((t) => t.key)
    .sort((a, b) => a.start - b.start);

  // Best in-order match; a word has to sound close to its own line
  const n = refTokens.length;
  const m = cand.length;
  if (!n || !m) return null;
  let reach = 6; // how far a word may be from its line (seconds)
  const score = (i, j) => {
    const { line, key } = refTokens[i];
    const away = Math.max(line.StartTime - cand[j].start, cand[j].start - line.EndTime, 0);
    if (!key || away > reach) return 0;
    const sim = similar(key, cand[j].key);
    return sim && sim - away * 0.2;
  };
  const align = () => {
    const best = Array.from({ length: n + 1 }, () => new Float32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        const pair = score(i, j);
        best[i][j] = Math.max(best[i + 1][j], best[i][j + 1], pair > 0 ? best[i + 1][j + 1] + pair : 0);
      }
    }
    const pairs = [];
    for (let i = 0, j = 0; i < n && j < m; ) {
      if (best[i][j] === best[i + 1][j]) i++;
      else if (best[i][j] === best[i][j + 1]) j++;
      else pairs.push([refTokens[i++], cand[j++]]);
    }
    return pairs;
  };

  let pairs = align();
  // A source can be shifted as a whole (another release): align it by line starts
  const firsts = new Set(lines.map((l) => l.tokens[0]));
  const offsets = pairs.filter(([t]) => firsts.has(t)).map(([t, c]) => c.start - t.line.StartTime).sort((a, b) => a - b);
  const offset = offsets[offsets.length >> 1] || 0;
  if (offsets.length >= 5 && Math.abs(offset) > 0.3) {
    log(`timing offset: ${offset.toFixed(2)} s`);
    for (const c of cand) {
      c.start -= offset;
      c.end -= offset;
    }
  }
  reach = 2.5;
  pairs = align();
  for (const [t, c] of pairs) {
    t.start = Math.max(c.start, 0);
    t.stop = Math.max(c.end, 0);
  }
  log(`words matched: ${pairs.length} of ${n}`);
  if (pairs.length / n < CONFIG.minWordMatch) return null;

  const content = lines.map(({ src, tokens }) => {
    const vocal = { Type: "Vocal", OppositeAligned: !!src.OppositeAligned };
    const known = tokens.filter((t) => t.start !== undefined).length;
    // Almost nothing matched: highlighting the whole line is more honest
    if (known < tokens.length / 2) {
      const whole = { Text: src.Text.trim(), IsPartOfWord: false, StartTime: src.StartTime, EndTime: src.EndTime };
      return { ...vocal, Lead: makeGroup([whole]) };
    }
    // Unmatched words share the gap between their neighbours
    for (let i = 0; i < tokens.length; i++) {
      if (tokens[i].start !== undefined) continue;
      let k = i;
      while (k < tokens.length && tokens[k].start === undefined) k++;
      const run = tokens.slice(i, k);
      const prev = tokens[i - 1];
      const next = tokens[k];
      const need = 0.12 * run.length;
      let from = prev ? prev.stop : Math.min(src.StartTime, next.start - need);
      let to = next ? next.start : Math.max(from + need, Math.min(src.EndTime, from + 0.5 * run.length));
      let share = run;
      if (to - from < need) {
        // No gap: split the time of the previous word
        if (prev) {
          from = prev.start;
          share = [prev, ...run];
        }
        to = Math.max(to, from + 0.05 * share.length);
      }
      const total = share.reduce((sum, t) => sum + t.text.length, 0);
      const perChar = (to - from) / total;
      for (const t of share) {
        t.start = from;
        from += perChar * t.text.length;
        t.stop = from;
      }
      i = k - 1;
    }
    return {
      ...vocal,
      Lead: makeGroup(
        tokens.map((t, i) => ({
          Text: t.text,
          IsPartOfWord: t.joined,
          StartTime: t.start,
          EndTime: Math.min(t.stop, Math.max(tokens[i + 1]?.start ?? Infinity, t.start)),
        }))
      ),
    };
  });
  const lyrics = buildLyrics({ content, texts: [], extra: {} }, {});
  return lyrics?.Type === "Syllable" ? { ...ref, ...lyrics } : null;
}


function parseLrc(lrc) {
  const out = [];
  for (const raw of lrc.split(/\r?\n/)) {
    const stamps = [...raw.matchAll(/\[(\d+):(\d+(?:[.:]\d+)?)\]/g)];
    if (!stamps.length) continue;
    const text = raw.replace(/\[[^\]]*\]|<\d+:[^>]*>/g, "").trim();
    for (const s of stamps) {
      out.push({ time: Number(s[1]) * 60 + parseFloat(s[2].replace(":", ".")), text });
    }
  }
  return out.sort((a, b) => a.time - b.time);
}

function lineLyrics(lines, trackId, dur) {
  const content = [];
  lines.forEach((l, i) => {
    if (!l.text) return; // empty lines are pauses: they only end the previous line
    const next = lines[i + 1];
    const end = next ? Math.min(next.time, l.time + 10) : Math.max(l.time + 4, Math.min(dur, l.time + 8));
    content.push({
      Type: "Vocal",
      Text: l.text,
      StartTime: l.time,
      EndTime: Math.max(end, l.time + 0.1),
      OppositeAligned: false,
    });
  });
  if (!content.length) return null;
  return {
    id: trackId,
    Type: "Line",
    StartTime: content[0].StartTime,
    EndTime: content[content.length - 1].EndTime,
    Content: content,
  };
}

function staticLyrics(lines, trackId) {
  const kept = lines.map((t) => t.trim()).filter(Boolean);
  return kept.length ? { id: trackId, Type: "Static", Lines: kept.map((Text) => ({ Text })) } : null;
}

function toSpicyLyrics(rec, trackId, durationSec) {
  const dur = durationSec || rec.duration || 0;
  return (
    (rec.syncedLyrics && lineLyrics(parseLrc(rec.syncedLyrics), trackId, dur)) ||
    (rec.plainLyrics && staticLyrics(rec.plainLyrics.split(/\r?\n/), trackId)) ||
    null
  );
}

// ── Spotify ──
const spotifyLyrics = (trackId) =>
  spotifyJson(`https://spclient.wg.spotify.com/color-lyrics/v2/track/${trackId}?format=json&vocalRemoval=false&market=from_token`);

async function fromSpotify(meta, isrc, add, answer) {
  const res = await answer;
  const found = res?.lyrics;
  if (!found?.lines?.length) return;
  // "♪" marks an instrumental break, which ends the line before it
  const lines = found.lines.map((l) => ({ time: Number(l.startTimeMs) / 1000, text: (l.words || "").replace(/♪/g, "").trim() }));
  const lyrics =
    found.syncType === "UNSYNCED"
      ? staticLyrics(lines.map((l) => l.text))
      : lineLyrics(lines, undefined, meta.duration);
  add(lyrics, { name: "Spotify" });
}

// Asked together, one wave after the other. The second is only asked when the first has no word timing.
const WAVES = [["spotify", "amll", "lrcred", "unison"], ["lyricsplus", "deezer", "kugou", "lrclib"]];
// Sources whose text is not trusted when there is something to check it against
const CHECK_TEXT = new Set(["deezer", "lrclib", "kugou"]);
const SOURCES = {
  spotify: fromSpotify,
  amll: fromAmll,
  lrcred: fromLrcRed,
  unison: fromUnison,
  lyricsplus: fromLyricsPlus,
  lrclib: fromLrclib,
  deezer: fromLrcmux("deezer", "Deezer"),
  kugou: fromLrcmux("kugou", "KuGou"),
};
const RANK = { Static: 1, Line: 2, Syllable: 3 };
const isWordSynced = (answers) => answers.some((a) => a.lyrics.Type === "Syllable");
const lineOf = (answers) => answers.find((a) => a.lyrics.Type === "Line");
// The sort is stable, so on a tie the earlier answer stays first
const bestOf = (answers, trackId) => {
  const top = [...answers].sort((a, b) => RANK[b.lyrics.Type] - RANK[a.lyrics.Type])[0];
  return top ? { ...top.lyrics, id: trackId, credit: top.credit } : null;
};

/** One lookup of a track, shared by the sources asked about it. */
function startSearch(trackId) {
  const track = Promise.all([getTrackMeta(trackId), getIsrc(trackId)]);
  track.catch(() => {}); // handled where it is awaited
  let spotify = null;
  const failed = new Set();

  /**
   * Everything a source has, as [{ lyrics, credit }]. `ref` is a line-synced answer whose words
   * are trusted over the source's own. `keepOwnText` accepts a text that differs from it.
   */
  const run = async (name, ref, keepOwnText = false) => {
    const answers = [];
    try {
      // Needs nothing but the id, so it doesn't wait for the track's details
      if (name === "spotify") spotify ??= spotifyLyrics(trackId);
      spotify?.catch(() => {});
      const [meta, isrc] = await track;
      if (!meta) throw new Error("no track details");
      await SOURCES[name](
        meta,
        isrc,
        (lyrics, credit) => {
          if (!lyrics) return false;
          log(name, "found:", lyrics.Type);
          if (lyrics.Type === "Syllable" && CHECK_TEXT.has(name) && ref) {
            const merged = applyWordTimings(ref.lyrics, lyrics);
            if (merged) {
              lyrics = merged;
              credit = { ...ref.credit, timing: credit };
            } else if (!keepOwnText || name === "kugou") return false; // too different: keep looking
          }
          answers.push({ lyrics, credit });
          return lyrics.Type === "Syllable";
        },
        name === "spotify" ? spotify : trackId
      );
    } catch (e) {
      failed.add(name);
      logger.warn(`source failed: ${name}`, e);
    }
    return answers;
  };
  return { run, failed };
}

/**
 * What every source has for a track, switched off or not. `onVersion` is called for each as
 * it answers, with null lyrics when it has none.
 */
export async function findVersions(trackId, onVersion) {
  const { run, failed } = startSearch(trackId);
  const report = (name, answers) => onVersion(name, bestOf(answers, trackId), failed.has(name));
  const spotify = await run("spotify");
  report("spotify", spotify);
  const ref = lineOf(spotify);
  await Promise.all(
    LYRICS_SOURCES.map((s) => s.id)
      .filter((name) => name !== "spotify")
      .map(async (name) => report(name, name === "kugou" && !ref ? [] : await run(name, ref, true)))
  );
}

/** What one source has for a track, as `findVersions` would show it. */
async function findVersion(trackId, name) {
  const { run } = startSearch(trackId);
  const ref = CHECK_TEXT.has(name) ? lineOf(await run("spotify")) : undefined;
  if (name === "kugou" && !ref) return null;
  return bestOf(await run(name, ref, true), trackId);
}

/**
 * The best lyrics for a track. Sources in a wave run at once, and their answers are weighed in
 * priority order, so the first word-synced one ends the search.
 * `onPartial` gets the best lyrics so far while word timing is still being looked for.
 * `failed` says a source couldn't be reached, so a better answer may exist later.
 */
export async function findLyrics(trackId, { isStale = () => false, onPartial = (_lyrics) => {} } = {}) {
  // The source picked by hand for this song goes before everything else
  const picked = getSongSource(trackId);
  if (picked && SOURCES[picked]) {
    const lyrics = await findVersion(trackId, picked);
    if (lyrics) return { lyrics, failed: false };
  }

  const off = $sourcesOff.get();
  const isOn = (name) => !off.includes(name);
  const { run, failed } = startSearch(trackId);
  const found = [];
  const best = () => bestOf(found, trackId);

  if (isOn("spotify") && !$replaceLineSynced.get()) {
    const answers = await run("spotify");
    if (lineOf(answers)) return { lyrics: bestOf(answers, trackId), failed: false };
  }

  for (const wave of WAVES) {
    // Skipped past: don't ask the remaining sources for a song nobody is listening to
    if (isStale()) return { lyrics: null, failed: true };
    const ref = lineOf(found);
    const running = new Map();
    for (const name of wave) if (isOn(name) && name !== "kugou") running.set(name, run(name, ref));
    if (wave.includes("kugou") && isOn("kugou")) {
      // KuGou's own text is never shown, so without lines to put its timing on it waits for LRCLIB's
      const lines = ref ? Promise.resolve(ref) : Promise.resolve(running.get("lrclib") ?? []).then(lineOf);
      running.set("kugou", lines.then((line) => (line ? run("kugou", line) : [])));
    }
    const names = wave.filter((name) => running.has(name));
    for (const [i, name] of names.entries()) {
      // A slow source doesn't hold back word timing that a later one already has
      const later = names.slice(i + 1).map((n) =>
        running.get(n).then((answers) => (isWordSynced(answers) ? answers : Promise.reject(new Error("no word timing"))))
      );
      const outOfTime = Promise.any(later).then(
        () => new Promise((resolve) => setTimeout(resolve, CONFIG.graceMs, [])),
        () => new Promise(() => {})
      );
      const answers = await Promise.race([running.get(name), outOfTime]);
      if (!answers.length) continue;
      found.push(...answers);
      if (isWordSynced(answers)) return { lyrics: best(), failed: false };
      onPartial(best());
    }
  }
  return { lyrics: best(), failed: failed.size > 0 || !!picked };
}
