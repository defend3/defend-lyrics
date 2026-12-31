<p align="center"><img src="docs/hero.png" alt="lyrisle: word-by-word Spotify lyrics over your games"></p>

<p align="center">
  <a href="https://github.com/defend3/lyrisle/releases/latest"><img alt="Download" src="https://img.shields.io/github/v/release/defend3/lyrisle?label=download&style=for-the-badge&color=6d4aff"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%26%2011-3a2a5e?style=for-the-badge">
  <a href="LICENSE"><img alt="AGPL-3.0" src="https://img.shields.io/badge/licence-AGPL--3.0-3a2a5e?style=for-the-badge"></a>
</p>

Spotify lyrics that light up word by word, on top of whatever you're playing. A small Windows app in Rust that works with Spotify Free and Premium, and gets along with [Hindsight](https://github.com/surfzz/hindsight).

There are two parts, and each works without the other:

| | What it does | Needed? |
| --- | --- | --- |
| **The Windows app** | Lyrics over your games, the island, and lyrics in Hindsight clips | This is the main one |
| **[The Spicetify extension](#the-spicetify-extension)** | Lyrics inside Spotify itself | Optional. With it, the app gets lyrics sooner |

## Install

1. Download **`lyrisle.exe`** from the [latest release](https://github.com/defend3/lyrisle/releases/latest).
2. Open it. It installs itself for your account, adds a Start menu entry and starts. No admin rights needed.
3. Play something in the Spotify desktop app.

The app isn't signed, so Windows may warn you: **More info → Run anyway**. After that it keeps itself up to date and keeps your settings. Remove it like any other app, under **Settings → Apps → Installed apps**.

> [!NOTE]
> Hindsight is optional. If it's on your PC, lyrisle only shows while Hindsight is open, which you can turn off under **Hindsight → Only While Hindsight Is Open**. If it isn't, lyrisle always shows and leaves those settings out.

## Lyrics overlay

<img src="docs/overlay.png" alt="The panel, glass bar and floating text">

A panel, a glass bar or floating text, over any game that runs in a window or borderless.

- **Drag** it anywhere, pull an **edge** to resize it, or a **corner** to make the words bigger too
- **Click a line** to play from there, and **scroll** to reach the others
- Held notes swell and glow, duets sit on both sides, and long lines always wrap
- The **pin** keeps it in place and lets clicks through to the game. Click it again to let go

<sub>In these pictures the words and the cover are stand-ins, not the song's own. In the app you see the real ones. lyrisle isn't connected to the artists shown.</sub>

## Dynamic island

<img src="docs/island.png" alt="The island closed, and open with its controls">

The line being sung, at the top of your screen. Point at it for the cover, seek bar, shuffle, repeat and volume. Long lines slide through, so it never changes size.

It comes in four styles: Dynamic Island, Notch, Live Activity and Card. Albums that have a moving cover on Apple Music get it here too, and there's a setting to turn that off.

## Make it yours

<img src="docs/settings.png" alt="The settings window">

Colours come from the album cover, and nearly everything can be changed: fonts, letter case, spacing, brightness, word effects, backgrounds, corners, timing for all songs or just one, and which lyrics sources are used. There are no keyboard shortcuts to clash with your games.

## With Hindsight

- When Hindsight's own island is on, this one sits under it and only adds what it lacks: lyrics, shuffle, repeat and volume.
- Hindsight records the game without what's over it, so the lyrics overlay and the island are added to each clip a few seconds after you save it, where they were on your screen. The clip as it was is kept in `Videos\lyrisle\Originals`. This uses the FFmpeg that Hindsight comes with. A separate copy, or a see-through animation to add by hand, are there as options.


## Where lyrics come from

The best timing wins: [AMLL TTML DB](https://github.com/amll-dev/amll-ttml-db), [lrc.red](https://lrc.red), [Unison](https://unison.betterlyrics.org), [LyricsPlus](https://github.com/ibratabian17/lyricsplus), Deezer and KuGou through [lrcmux](https://lrcmux.dev), and [LRCLIB](https://lrclib.net).

To find lyrics, the song's title, artist, album and length go to those sites. It asks GitHub for new versions a few times a day, which can be turned off. Nothing else leaves your PC, there's no account and no tracking. The app also listens on `127.0.0.1:47835`, where only Spotify's own page can connect: the [Spicetify extension](#the-spicetify-extension) can send it lyrics and press Spotify's buttons.

## The Spicetify extension

The same word-by-word lyrics inside Spotify itself. It works by itself, and the app isn't needed for it, or the other way round. Together, the app gets the next song's lyrics ahead of time, Spotify's own lyrics and romanization.

1. Install [Spicetify](https://spicetify.app). Turn off Spicy Lyrics and Word Sync if you have them, as they add the same page.
2. Open PowerShell and paste this:

```powershell
$to = "$env:APPDATA\spicetify\Extensions"
New-Item -ItemType Directory -Force $to | Out-Null
Invoke-WebRequest https://raw.githubusercontent.com/defend3/lyrisle/main/spicetify/dist/lyrisle.js -OutFile "$to\lyrisle.js"
spicetify config extensions lyrisle.js
spicetify apply
```

The same lines update it. If you had it when it was called defend, run `spicetify config extensions defend.js-` first. Your settings stay. More about it, and its source, are in [`spicetify`](spicetify).

## Good to know

- With Animated Covers on, the artist and title are looked up on Apple Music's public website. Nothing is signed in to.
- Exclusive fullscreen covers every overlay. Use borderless.
- Without the extension, the volume slider is Spotify's in Windows' mixer, so it also changes how loud it is in recordings.
- Lyrics without timing only show in the panel.

## Build

With [Rust](https://rustup.rs) on Windows:

```
cargo build --release
```

On Linux, `./build.sh` makes the same exe with mingw-w64 and the Rust source. `cargo test` runs the tests, and `lyrisle.exe --demo` plays a made-up song without Spotify.

See [what changed in each version](CHANGELOG.md).

## Credits

- Lyrics sources adapted from [Word Sync for Spicy Lyrics](https://github.com/a5phalt/spicy-lyrics-word-sync) by a5phalt
- Bloom animation from [Spicy Lyrics](https://github.com/Spikerko/spicy-lyrics) by Spikerko
- Moving background ported from [Kawarp](https://github.com/better-lyrics/kawarp) by Better Lyrics ([MIT](KAWARP-LICENSE))
- [Inter](https://rsms.me/inter/) by Rasmus Andersson ([OFL](assets/INTER-LICENSE))

Not affiliated with any of them, Spotify or Hindsight. Nothing of Hindsight's is included or changed. Lyrics belong to their songwriters and publishers. The song in the pictures is made up.

## Licence

Copyright © 2026 defend3. The code is under [AGPL-3.0](LICENSE): share a changed version, and you have to share its source too, with the credits kept. The name and icon aren't included, so changed versions need their own. See [NOTICE](NOTICE.md).
