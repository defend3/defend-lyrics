# lyrisle for Spotify

Minimal word-by-word lyrics for Spotify, as a [Spicetify](https://spicetify.app) extension.

## Install

Turn off **Spicy Lyrics** and **Word Sync** first: they add the same page.

1. Copy `dist/lyrisle.js` into Spicetify's `Extensions` folder:
   - Windows: `%appdata%\spicetify\Extensions`
   - macOS and Linux: `~/.config/spicetify/Extensions`
2. Run:

```
spicetify config extensions lyrisle.js
spicetify apply
```

Open lyrics with Spotify's lyrics button in the playback bar (Settings → Interface → Lyrics Button changes that). Settings are in the profile menu, under **lyrisle**.

To remove it: `spicetify config extensions lyrisle.js-`, then `spicetify apply`.

It was called defend up to 1.3. If you had that: `spicetify config extensions defend.js-` before the step above, and delete `defend.js`. Your settings stay.

## Lyrics sources

The best timing wins. On a tie, the earlier source wins.

| Source | Timing |
| --- | --- |
| Spotify | Line by line |
| [AMLL TTML DB](https://github.com/amll-dev/amll-ttml-db) | Word by word, by hand |
| [lrc.red](https://lrc.red) | Word by word |
| [Unison](https://unison.betterlyrics.org) | Word by word, line by line |
| [LyricsPlus](https://github.com/ibratabian17/lyricsplus), unofficial | Word by word, line by line |
| Deezer, through [lrcmux](https://lrcmux.dev) | Word by word |
| KuGou, through [lrcmux](https://lrcmux.dev) | Word timing only |
| [LRCLIB](https://lrclib.net) | Word by word, line by line, plain |

The first four are asked at once, and the rest only if those have no word timing. Line-synced lyrics show while word timing is still being looked for, and the next song's lyrics are loaded ahead. Wrong lyrics? Settings → Word Sync compares what every source has for the playing song and remembers your pick. Word-synced lyrics are saved for 30 days, others for 3.

To find lyrics, the song's title, artist, album, length, ISRC or Spotify ID goes to the sources that are switched on. Your Spotify token only goes to Spotify. Japanese and Chinese romanization downloads its dictionary from jsDelivr the first time it's needed.

## Lyrics over games

With the [lyrisle app for Windows](../README.md) running, the extension sends it the playing song and its lyrics, and the app's buttons control Spotify. Nothing leaves your PC for this, and without the app nothing changes.

## Build

Needs [Bun](https://bun.sh).

```
bun install
bun run build
```

`bun run check` type-checks, `bun run test` tests romanization. To add a source, write a function in `src/utils/Lyrics/sources.js` and list it in `LYRICS_SOURCES`, `WAVES` and `SOURCES`.

## Credits and licence

[AGPL-3.0](LICENSE). This is a modified version, changed in December 2026, of:

- [Spicy Lyrics](https://github.com/Spikerko/spicy-lyrics) by Spikerko: the lyrics page, animations and backgrounds
- [Word Sync for Spicy Lyrics](https://github.com/a5phalt/spicy-lyrics-word-sync) by a5phalt: the lyrics sources

It is not affiliated with either project or with Spotify, and does not use the Spicy Lyrics servers, which are for official builds only. If you share it, share its source under the same licence. Packages inside `lyrisle.js` are listed in [THIRD-PARTY](THIRD-PARTY.md). Lyrics belong to their songwriters and publishers.
