import { atom } from "nanostores";

/** lyrisle was called defend up to 1.3. What it saves keeps that name, so nobody loses their settings. */
export const SETTINGS_KEY = "defend:settings";

function readSettingsBlob(): Record<string, any> {
  const raw = Spicetify.LocalStorage.get(SETTINGS_KEY);
  if (raw === null || raw === undefined) return {};
  try {
    return JSON.parse(raw);
  } catch {
    return {};
  }
}

function saveSettingsBlob(obj: Record<string, any>) {
  Spicetify.LocalStorage.set(SETTINGS_KEY, JSON.stringify(obj));
}

// How the synced lyrics move. "spring" is the original renderer; "bloom" fills
// each line behind one soft edge, swells held words letter by letter, and
// follows the song with a staggered scroll.
export type RendererVisualStyle = "spring" | "bloom";
export const RENDERER_VISUAL_STYLES: readonly RendererVisualStyle[] = ["spring", "bloom"];
export const RENDERER_VISUAL_STYLE_LABELS: Record<RendererVisualStyle, string> = {
  spring: "Spring (Default)",
  bloom: "Bloom",
};

const _settings: Record<string, any> = readSettingsBlob();

/**
 * An atom backed by the settings blob. Exported so feature modules (e.g.
 * `experiments.ts`) can register their own persisted settings without having to
 * add a line here for every one.
 */
export function persistAtom<T>(key: string, defaultValue: T) {
  const store = atom<T>(_settings[key] !== undefined ? _settings[key] : defaultValue);
  store.listen((v) => {
    _settings[key] = v;
    saveSettingsBlob(_settings);
  });
  return store;
}

// Setting atoms (persisted)
// "none" paints nothing, so a theme's own background (an image, say) shows through.
export type BackgroundStyle = "dynamic" | "artist" | "cover" | "color" | "none";
export const BACKGROUND_STYLES: readonly BackgroundStyle[] = ["dynamic", "artist", "cover", "color", "none"];
export const $backgroundStyle = persistAtom<BackgroundStyle>("backgroundStyle", "dynamic");
// Blur radius (px) for the two image styles, "artist" and "cover".
export const $backgroundBlur = persistAtom<number>("backgroundBlur", 0);
// Lyrics text size as a percentage of what each view uses by default.
export const $lyricsSize = persistAtom<number>("lyricsSize", 100);
export const $rendererVisualStyle = persistAtom<RendererVisualStyle>("rendererVisualStyle", "spring");
export const isBloomRenderer = (): boolean => $rendererVisualStyle.get() === "bloom";
// Shown as "Fade Away Previous Lines"; the key keeps its old name.
export const $minimalLyricsMode = persistAtom<boolean>("minimalLyricsMode", false);
// Which words sung in syllables are shown as one word: none, all, those whose
// parts line up evenly, or those long enough to be drawn letter by letter.
export type SyllableMerge = "off" | "full" | "steady" | "held";
export const $syllableMerge = persistAtom<SyllableMerge>("syllableMerge", "off");
// A joined word drawn letter by letter times its letters by the syllables it
// was joined from, instead of spreading them evenly over the whole word.
export const $syllablePace = persistAtom<boolean>("syllablePace", false);
// With romanization on, whether it replaces the line's text or shows as a
// smaller row under each line.
export type RomanizationDisplay = "replace" | "underLine";
export const $romanizationDisplay = persistAtom<RomanizationDisplay>("romanizationDisplay", "underLine");
// Tinted box drawn behind a lyrics line while the pointer is over it.
export const $lineHoverBackground = persistAtom<boolean>("lineHoverBackground", true);
// Wide inset on the side a duet line leans away from, so the two voices read as
// separate columns. Off gives duet lines the same slight padding as every line.
export const $duetLinePadding = persistAtom<boolean>("duetLinePadding", true);
// When a song ends on a duet line sung from the right, the credits under it
// (writers, provider, community info) move to the right with it.
export const $creditsFollowLastLine = persistAtom<boolean>("creditsFollowLastLine", false);
// Credits held at the bottom of the lyrics instead of scrolling after the last line:
// the source and community line only, or the songwriters too.
export type PinnedCredits = "off" | "noWriters" | "full";
export const $pinnedCredits = persistAtom<PinnedCredits>("pinnedCredits", "off");
export const $showNpvDynamicBg = persistAtom<boolean>("showNpvDynamicBg", true);
// Never inject the lyrics card into the Now Playing sidebar at all.
export const $disableNpvLyrics = persistAtom<boolean>("disableNpvLyrics", false);
// Pull the whole NPV lyrics card out of the sidebar while the current track has
// no lyrics, instead of leaving it up showing the "no lyrics" notice.
export const $hideNpvLyricsWhenUnavailable = persistAtom<boolean>(
  "hideNpvLyricsWhenUnavailable",
  true
);
// Off: a song that simply has no lyrics (not found, local file, DJ, podcast...) shows
// only the song info instead of the notice. Errors still show theirs. The NPV card
// has its own switch above.
export const $showNoLyricsNotice = persistAtom<boolean>("showNoLyricsNotice", true);
// In Fullscreen and Cinema View, a song with no lyrics opens the queue in the lyrics column,
// and the next song with lyrics closes it again.
export const $showQueueWhenNoLyrics = persistAtom<boolean>("showQueueWhenNoLyrics", false);
// Which button in the playback bar opens the lyrics page. "spotify" takes over Spotify's own,
// "both" leaves that one opening Spotify's lyrics.
export type LyricsButton = "spotify" | "defend" | "both";
export const $lyricsButton = persistAtom<LyricsButton>("lyricsButton", "spotify");
export const $lockedMediaBox =persistAtom<boolean>("lockedMediaBox", false);
export const $popupLyricsAllowed = persistAtom<boolean>("popupLyricsAllowed", true);
export const $viewControlsPosition = persistAtom<string>("viewControlsPosition", "Top");
export const $timelineOutsideMediaContent = persistAtom<boolean>(
  "timelineOutsideMediaContent",
  true
);
// Volume band below the playback controls in Fullscreen / Cinema View / Popup Lyrics.
export const $showVolumeSlider = persistAtom<boolean>("showVolumeSlider", true);
// Unsynced lyrics scroll through at the song's pace: "basic" follows loudness, "advanced" the voice.
export type StaticAutoScroll = "off" | "basic" | "advanced";
export const $staticAutoScroll = persistAtom<StaticAutoScroll>("staticAutoScroll", "off");
// Where the song's release year sits in the NowBar's artists row.
export type ReleaseYearPosition = "off" | "left" | "right";
export const $releaseYearPosition = persistAtom<ReleaseYearPosition>("releaseYearPosition", "off");
// Playback timing offset in milliseconds (bipolar: negative = earlier, positive = later)
export const $playbackOffset = persistAtom<number>("playbackOffset", 0);
// Clicking a line seeks this much earlier, so Spotify's ~300ms fade-in on seek
// doesn't swallow the start of the line.
export const $seekFadeCompensation = persistAtom<boolean>("seekFadeCompensation", true);
// Start auto-scrolling to a line this many ms before it becomes active.
export const $scrollLeadEnabled = persistAtom<boolean>("scrollLeadEnabled", false);
export const $scrollLeadMs = persistAtom<number>("scrollLeadMs", 250);
// Spring-driven auto-scroll instead of the browser's native smooth scroll.
export const $smoothScrolling = persistAtom<boolean>("smoothScrolling", false);
// A button back to the line being sung while a hand scroll has left it out of view.
export const $showScrollToActive = persistAtom<boolean>("showScrollToActive", true);
// Word Sync: lyrics sources switched off, by id (see LYRICS_SOURCES in Lyrics/sources.js).
export const $sourcesOff = persistAtom<string[]>("sourcesOff", []);
// Off keeps Spotify's line-synced lyrics as they are instead of looking for word timing.
export const $replaceLineSynced = persistAtom<boolean>("replaceLineSynced", true);

// Runtime (ephemeral) atoms
export const $currentLyricsType = atom<string>("None");
export const $lyricsContainerExists = atom<boolean>(false);
export const $currentlyFetching = atom<boolean>(false);
export const $currentLyricsData = atom<string>("");
