/** Timing, caching and limits, in one place. */
export const CONFIG = {
  lyricsFetch: {
    rapidSwitchWindowMs: 1000,
    rapidSwitchBackoffMs: 400,
    loaderRevealDelayMs: 2000,
    safetyNetRefetchDelayMs: 1000,
    // How long word timing gets before line-synced lyrics are shown without it.
    earlyLyricsDelayMs: 350,
    // Quiet time after the playing song's lyrics are in before the next song's lyrics are loaded ahead.
    prefetchDelayMs: 3000,
  },
  cache: {
    wordSyncedTtlDays: 30,
    otherTtlDays: 3,
    artistVisualsTtlDays: 3,
    audioAnalysisTtlMonths: 1,
    audioAnalysisNotFoundTtlHours: 24,
    canvasMediaCacheSize: 4,
  },
  // The desktop app only listens on this PC.
  desktopApp: { url: "ws://127.0.0.1:47835", retryMs: 10000 },
  canvas: {
    loadTimeoutMs: 20000,
    // Pauses before each retry of a failed canvas download; empty disables retries.
    retryDelaysMs: [3000, 10000, 30000],
  },
  token: {
    expiryMarginMs: 60000,
    renewCooldownMs: 10000,
    renewTimeoutMs: 10000,
    // Bounds each single source: the provider load and the Cosmos oauth lookup.
    sourceTimeoutMs: 4000,
    // Bounds the whole lookup, so keep it above 2 × sourceTimeoutMs + renewTimeoutMs,
    // or a slow chain never reaches the last-resort token.
    resolveTimeoutMs: 20000,
  },
  audioAnalysis: {
    timeoutMs: 15000,
  },
  romanization: {
    // How long lyrics wait for the Japanese dictionary before showing kana-only romaji.
    dictionaryWaitMs: 5000,
  },
};
