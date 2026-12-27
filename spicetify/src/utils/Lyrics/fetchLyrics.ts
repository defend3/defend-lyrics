import { $currentLyricsData, $currentLyricsType, $currentlyFetching, $replaceLineSynced, $sourcesOff } from "../stores.ts";
import { SpotifyPlayer } from "../../components/Global/SpotifyPlayer.ts";
import PageView, { PageContainer } from "../../components/Pages/PageView.ts";
import Global from "../../components/Global/Global.ts";
import { JapaneseRomajiIsCurrent, ProcessLyrics } from "./ProcessLyrics.ts";
import { IsEmptyLyrics } from "./EmptyLines.ts";
import Logger from "../Logger.ts";
import { SetShownNotice, SyncNoLyricsLayout } from "./LyricsNotice.ts";
import { GetExpireStore } from "../../modules/Store.ts";
import { HideLyricsSkeleton, IsLyricsSkeletonEnabled, ShowLyricsSkeleton } from "./LyricsSkeleton.ts";
import { onExperimentChange } from "../experiments.ts";
import { CONFIG } from "../config.ts";
import { ClearPinnedCredits } from "./Applyer/Credits/PinnedCredits.ts";
import ApplyLyrics from "./Global/Applyer.ts";
import { findLyrics } from "./sources.js";
import { setSongSource } from "../songSources.ts";

const lyricsLogger = new Logger("Lyrics Pipeline");
const lyricsCacheLogger = new Logger("Lyrics Cache");

const LyricsStore = GetExpireStore<any>("defend_Lyrics", 1, {
  Unit: "Days",
  Duration: CONFIG.cache.wordSyncedTtlDays,
});

/**
 * Lyrics saved for a track, or undefined. Lyrics without word timing are looked up again
 * sooner, since a source may have gained it. So are lyrics romanized in the other Japanese spelling.
 */
async function readCache(trackId: string): Promise<any> {
  const lyrics = await LyricsStore.GetItem(trackId);
  if (!lyrics || !JapaneseRomajiIsCurrent(lyrics)) return undefined;
  const age = Date.now() - (lyrics.savedAt ?? 0);
  if (lyrics.Type !== "Syllable" && age > CONFIG.cache.otherTtlDays * 86_400_000) return undefined;
  return lyrics;
}

function setRomanizationClass(hasTransliterations: boolean | undefined): void {
  PageContainer?.classList.toggle("Lyrics_RomanizationAvailable", !!hasTransliterations);
}

/**
 * Shared "lyrics are ready" presentation: toggle the romanization class, hide the
 * loader, publish the type, reveal the containers and view controls, and clear the
 * fetching flag. Used by every successful return path.
 */
function presentLyrics(lyricsData: any): void {
  setRomanizationClass(lyricsData?.HasTransliterations);
  HideLoaderContainer();
  $currentLyricsType.set(lyricsData.Type);
  SetShownNotice(null);
  SyncNoLyricsLayout();
  PageView.AppendViewControls(true);
  $currentlyFetching.set(false);
}

/**
 * A lyrics fetch result: the descriptor (a lyrics payload, or a keyword naming
 * the notice to show), the HTTP-ish status, and the uri the fetch was made for.
 * The uri lets ApplyLyrics recognise — and drop — a result that only lands
 * after the user has already skipped to another track.
 */
export type FetchLyricsResult = [object | string, number, string?] | null;

/**
 * The uri of the fetch currently in flight, or `null`. A second request for the
 * same uri is de-duplicated; a request for a different one supersedes it, and
 * ApplyLyrics drops the older result by its uri.
 */
let inFlightUri: string | null = null;

/**
 * The uri of the most recent fetch request. Unlike `inFlightUri` this is never
 * cleared, so a fetch that finishes *after* the one that superseded it still
 * sees that it lost the race.
 */
let latestRequestedUri: string | null = null;

/** True when the fetch for `uri` has been overtaken and its result must not be shown. */
function isStaleFetch(uri: string): boolean {
  if (latestRequestedUri !== null && latestRequestedUri !== uri) return true;
  const currentUri = SpotifyPlayer.GetUri();
  return currentUri != null && currentUri !== uri;
}

/** When the last fetch reached the network stage, backed off or not. */
let lastNetworkStageAt = 0;

/** Ends the pending backoff early and tells its fetch to give up. */
let cancelPendingBackoff: (() => void) | null = null;

/**
 * Skipping through uncached tracks would otherwise ask every source about each of
 * them. An uncached fetch right after another waits a moment and only goes to the
 * network if the user is still on the track. Resolves `false` if superseded.
 */
function backOffIfSwitchingFast(): Promise<boolean> {
  const { rapidSwitchWindowMs, rapidSwitchBackoffMs } = CONFIG.lyricsFetch;
  const now = performance.now();
  const switchingFast = now - lastNetworkStageAt < rapidSwitchWindowMs;
  lastNetworkStageAt = now;
  if (!switchingFast) return Promise.resolve(true);

  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      cancelPendingBackoff = null;
      resolve(true);
    }, rapidSwitchBackoffMs);
    cancelPendingBackoff = () => {
      clearTimeout(timer);
      cancelPendingBackoff = null;
      resolve(false);
    };
  });
}

/** The lyrics on screen, when they are `uri`'s. */
function currentLyricsFor(uri: string): any {
  const saved = $currentLyricsData.get();
  if (!saved.startsWith("{")) return undefined;
  try {
    const data = JSON.parse(saved);
    return data?.uri === uri ? data : undefined;
  } catch {
    return undefined;
  }
}

export default async function fetchLyrics(uri: string): Promise<FetchLyricsResult> {
  if (!uri) return null;
  if (inFlightUri === uri) {
    // Line-synced lyrics may already be up while word timing is looked for: a rebuilt page shows those.
    const early = currentLyricsFor(uri);
    if (!early) return null;
    presentLyrics(early);
    return [early, 200, uri];
  }

  // Whatever is waiting out a backoff has been skipped past
  cancelPendingBackoff?.();

  inFlightUri = uri;
  latestRequestedUri = uri;
  $currentlyFetching.set(true);

  try {
    const result = await runFetchLyrics(uri);
    return result ? [result[0], result[1], uri] : null;
  } finally {
    // Only release the lock if we still hold it — a newer fetch may have taken over.
    if (inFlightUri === uri) {
      inFlightUri = null;
      $currentlyFetching.set(false);
      schedulePrefetch();
    }
  }
}

/** Why the playing item can't have lyrics, or null when it can. */
function unsupported(uri: string): string | null {
  if (SpotifyPlayer.IsDJ()) return "dj";
  const contentType = SpotifyPlayer.GetContentType();
  // Ads can be audio or video, so this goes before the media checks.
  if (contentType === "ad") return "ad";
  const mediaType = SpotifyPlayer.GetMediaType();
  if (mediaType === "video") return "video-track";
  if (mediaType === "mixed") return "mixed-track";
  if (mediaType && mediaType !== "audio") return "unknown-track";
  if (contentType === "episode") return "episode-track";
  if (contentType !== "track") return "unknown-track";
  return uri.startsWith("spotify:local:") ? "local-track" : null;
}

/** Counts changes to where lyrics come from, so a search begun before one isn't saved or shown. */
let sourcesEpoch = 0;

/** Romanizes and saves what the sources found. Null when nothing in it can be shown. */
async function prepare(uri: string, found: any, saveFor: number | null): Promise<any> {
  const lyrics = structuredClone(found);
  const romanizedInFull = await ProcessLyrics(lyrics);
  if (IsEmptyLyrics(lyrics)) return null;
  lyrics.uri = uri;
  lyrics.savedAt = Date.now();
  // Lyrics whose romanization was cut short aren't saved, so the next play romanizes them in full.
  if (saveFor === sourcesEpoch && romanizedInFull) await LyricsStore.SetItem(uri.split(":")[2], lyrics);
  return lyrics;
}

async function runFetchLyrics(uri: string): Promise<[object | string, number] | null> {
  lyricsLogger.debug("Fetch requested", uri);
  const LyricsContent = PageContainer?.querySelector(".LyricsContainer .LyricsContent");
  if (!LyricsContent) return null;
  LyricsContent.classList.remove("offline");

  const reason = unsupported(uri);
  if (reason) return [reason, 400];

  if (IsLyricsSkeletonEnabled()) ShowLyricsSkeleton();
  LyricsContent.classList.add("HiddenTransitioned");

  if ($currentLyricsData.get() === `NO_LYRICS:${uri}`) return ["lyrics-not-found", 404];
  const current = currentLyricsFor(uri);
  if (current) {
    presentLyrics(current);
    return [current, 200];
  }

  const show = (lyrics: any): [object, number] => {
    if (!isStaleFetch(uri)) {
      $currentLyricsData.set(JSON.stringify(lyrics));
      presentLyrics(lyrics);
    }
    return [lyrics, 200];
  };

  const trackId = uri.split(":")[2];
  try {
    const cached = await readCache(trackId);
    if (cached) return show({ ...cached, uri });
  } catch (error) {
    // Evict it, or every retry reads the same broken entry until it expires.
    lyricsCacheLogger.error("Error reading a cache entry", error);
    await LyricsStore.RemoveItem(trackId).catch(() => {});
  }

  if (!navigator.onLine) return ["offline", 400];

  // Skipped past during the cache lookup or the backoff: the newer fetch owns the loader.
  if (isStaleFetch(uri)) return null;
  ShowLoaderContainer(uri);
  if (!(await backOffIfSwitchingFast()) || isStaleFetch(uri)) return null;

  // Line-synced lyrics usually land well before word timing. If the search takes longer than a
  // moment after that, they go up first and the word-synced ones replace them.
  const epoch = sourcesEpoch;
  let searching = true;
  let shownEarly: string | null = null;
  let early: any = null;
  let earlyTimer: ReturnType<typeof setTimeout> | undefined;
  const showEarly = async () => {
    const lyrics = await prepare(uri, early, null).catch((): null => null);
    if (!lyrics || !searching || epoch !== sourcesEpoch || isStaleFetch(uri)) return;
    shownEarly = lyrics.Type;
    await ApplyLyrics([...show(lyrics), uri]);
  };

  try {
    const { lyrics: found, failed } = await findLyrics(trackId, {
      isStale: () => isStaleFetch(uri),
      onPartial: (lyrics) => {
        early = lyrics;
        earlyTimer ??= setTimeout(showEarly, CONFIG.lyricsFetch.earlyLyricsDelayMs);
      },
    });
    searching = false;
    clearTimeout(earlyTimer);

    const lyrics = found && (await prepare(uri, found, failed ? null : epoch));
    if (isStaleFetch(uri) || epoch !== sourcesEpoch) return null;
    if (!lyrics && shownEarly) return null;
    if (!lyrics) return failed ? ["service-unavailable", 0] : ["lyrics-not-found", 404];
    // The same lyrics are already up; painting them again would only jump the scroll.
    if (shownEarly === lyrics.Type) return null;
    return show(lyrics);
  } catch (error) {
    searching = false;
    clearTimeout(earlyTimer);
    lyricsLogger.error("Error fetching lyrics", error);
    if (shownEarly) return null;
    return ["unknown-error", 0];
  }
}

/** Lyrics for the desktop app, whether or not the lyrics page is open. Null when there are none. */
export async function LoadLyrics(uri: string, onEarly: (lyrics: any) => void): Promise<any> {
  if (unsupported(uri)) return null;
  // The page may be looking them up already
  if (inFlightUri === uri) await searchToFinish();
  const trackId = uri.split(":")[2];
  const ready = currentLyricsFor(uri) ?? (await readCache(trackId).catch((): undefined => undefined));
  if (ready) return ready;
  const epoch = sourcesEpoch;
  const isStale = () => SpotifyPlayer.GetUri() !== uri;
  const { lyrics, failed } = await findLyrics(trackId, { isStale, onPartial: onEarly });
  return lyrics && !isStale() ? prepare(uri, lyrics, failed ? null : epoch) : null;
}

// ─── Next song ───────────────────────────────────────────────────────────────

let prefetchTimer: ReturnType<typeof setTimeout> | undefined;
let prefetchRun = 0;

/** Saves the next song's lyrics while the current one plays, so they show at once. */
async function prefetchNext(): Promise<void> {
  const run = ++prefetchRun;
  const epoch = sourcesEpoch;
  const next = (Spicetify.Queue as any)?.nextTracks?.[0]?.contextTrack?.uri;
  if (!PageContainer || !navigator.onLine || !next?.startsWith("spotify:track:")) return;
  // The song that's playing comes first, and schedules this again when it's done
  if (inFlightUri) return;
  try {
    const trackId = next.split(":")[2];
    if (await readCache(trackId)) return;
    const { lyrics, failed } = await findLyrics(trackId, { isStale: () => run !== prefetchRun });
    if (lyrics && !failed) await prepare(next, lyrics, epoch);
  } catch (error) {
    lyricsLogger.warn("Couldn't load the next song's lyrics ahead", error);
  }
}

function schedulePrefetch(): void {
  clearTimeout(prefetchTimer);
  prefetchTimer = setTimeout(prefetchNext, CONFIG.lyricsFetch.prefetchDelayMs);
}

// Stops a search for a song that may no longer be next
Global.Event.listen("playback:songchange", () => {
  prefetchRun++;
  clearTimeout(prefetchTimer);
});

// ─── Word Sync settings ──────────────────────────────────────────────────────

/** A search still running used the old sources, so it's left to end first. */
async function searchToFinish(): Promise<void> {
  while (inFlightUri) await new Promise((r) => setTimeout(r, 50));
}

/** Looks the playing song up again with the sources now switched on. Saved lyrics came from the old set. */
async function onSourcesChanged(): Promise<void> {
  await searchToFinish();
  await caches.delete("defend_Lyrics").catch(() => false);
  $currentLyricsData.set("");
  const uri = SpotifyPlayer.GetUri();
  if (PageContainer && uri) await ApplyLyrics(await fetchLyrics(uri));
}
let sourcesTimer: ReturnType<typeof setTimeout> | undefined;
for (const store of [$sourcesOff, $replaceLineSynced]) {
  // Several switches flipped in a row make one lookup
  store.listen(() => {
    sourcesEpoch++;
    prefetchRun++;
    clearTimeout(sourcesTimer);
    sourcesTimer = setTimeout(onSourcesChanged, 800);
  });
}

// ─── This song ───────────────────────────────────────────────────────────────

/** Drops what was found for the playing song and looks it up again. */
export async function RefreshLyrics(): Promise<void> {
  const uri = SpotifyPlayer.GetUri();
  if (!uri) return;
  sourcesEpoch++;
  await searchToFinish();
  await LyricsStore.RemoveItem(uri.split(":")[2]).catch(() => {});
  if (SpotifyPlayer.GetUri() !== uri) return;
  $currentLyricsData.set("");
  if (PageContainer) await ApplyLyrics(await fetchLyrics(uri));
}

/** Shows `lyrics` for a song from now on, or goes back to picking automatically when null. */
export async function UseSongSource(uri: string, source: string | null, lyrics?: any): Promise<void> {
  setSongSource(uri.split(":")[2], source);
  if (!source || !lyrics) return RefreshLyrics();
  sourcesEpoch++;
  await searchToFinish();
  const ready = await prepare(uri, lyrics, sourcesEpoch);
  if (!ready || SpotifyPlayer.GetUri() !== uri) return;
  $currentLyricsData.set(JSON.stringify(ready));
  if (!PageContainer) return;
  presentLyrics(ready);
  await ApplyLyrics([ready, 200, uri]);
}

// ─── Loader ──────────────────────────────────────────────────────────────────

let ContainerShowLoaderTimeout: ReturnType<typeof setTimeout> | null = null;

const loaderContainer = () =>
  PageContainer?.querySelector<HTMLElement>(".LyricsContainer .loaderContainer") ?? null;

/** Show the loader container after a delay */
function ShowLoaderContainer(uri: string): void {
  // The skeleton went up when the fetch started; it replaces the spinner.
  if (IsLyricsSkeletonEnabled() || !loaderContainer()) return;
  if (ContainerShowLoaderTimeout) clearTimeout(ContainerShowLoaderTimeout);
  ContainerShowLoaderTimeout = setTimeout(() => {
    ContainerShowLoaderTimeout = null;
    if (isStaleFetch(uri) || inFlightUri !== uri) return;
    loaderContainer()?.classList.add("active");
  }, CONFIG.lyricsFetch.loaderRevealDelayMs);
}

/** Hide the loader container and clear any pending timeout */
export function HideLoaderContainer(): void {
  if (ContainerShowLoaderTimeout) clearTimeout(ContainerShowLoaderTimeout);
  ContainerShowLoaderTimeout = null;
  loaderContainer()?.classList.remove("active");
}

// The CSS hides whichever loader the experiment isn't using, so flipping it
// mid-fetch hands the loading state across to the other one.
onExperimentChange((experiment) => {
  if (experiment.id !== "lyricsSkeleton" || !$currentlyFetching.get()) return;
  if (IsLyricsSkeletonEnabled()) {
    HideLoaderContainer();
    ShowLyricsSkeleton();
  } else {
    HideLyricsSkeleton();
    loaderContainer()?.classList.add("active");
  }
});

/** Clear the lyrics container content */
export function ClearLyricsPageContainer(): void {
  const lyricsContent = PageContainer?.querySelector<HTMLElement>(".LyricsContainer .LyricsContent");
  if (lyricsContent) lyricsContent.innerHTML = "";
  ClearPinnedCredits();
}
