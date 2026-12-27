import { IsCardMode, PageContainer } from "../../components/Pages/PageView.ts";
import { IsCompactMode } from "../../components/Utils/CompactMode.ts";
import Fullscreen from "../../components/Utils/Fullscreen.ts";
import { SyncNowBarSide } from "../../components/Utils/NowBar.ts";
import { IsQueueOpen } from "../../components/Utils/QueueView.ts";
import { $showNoLyricsNotice } from "../stores.ts";

type NoticeCopy = {
  title: string;
  body: string;
  /** Offer "Try again": the cause is temporary and a refetch can clear it. */
  retry?: boolean;
};

const NOTICES: Record<string, NoticeCopy> = {
  "lyrics-not-found": {
    title: "No lyrics for this song yet",
    body: "None of your sources have lyrics for this track. You can switch sources on or off in Settings → Word Sync.",
  },
  "dj": {
    title: "Lyrics aren't available with the DJ",
    body: "The DJ mixes songs and voiceovers together, so lyrics can't be lined up. Play a song directly to see its lyrics.",
  },
  "ad": {
    title: "An ad is playing",
    body: "Lyrics come back when a song is playing.",
  },
  "unknown-track": {
    title: "This track couldn't be read",
    body: "Spotify didn't say what's playing. Skipping to the next song and back usually fixes this.",
  },
  "unknown-error": {
    title: "Something went wrong",
    body: "An unexpected error stopped the lyrics from loading.",
    retry: true,
  },
  "offline": {
    title: "You're offline",
    body: "Lyrics need an internet connection the first time you play a song. Reconnect and try again.",
    retry: true,
  },
  "service-unavailable": {
    title: "Couldn't reach every source",
    body: "At least one lyrics source didn't answer, and the others have nothing for this song. Give it a minute and try again.",
    retry: true,
  },
  "video-track": {
    title: "Music video lyrics aren't supported",
    body: "Lyrics only work on regular audio tracks. Switch this song to its audio version to see them.",
  },
  "episode-track": {
    title: "Podcast episodes don't have lyrics",
    body: "Lyrics only show for songs.",
  },
  "mixed-track": {
    title: "Video podcasts don't have lyrics",
    body: "Lyrics only show for songs.",
  },
  "local-track": {
    title: "No lyrics for local files",
    body: "This song is a file on your computer, so it can't be looked up online.",
  },
};

export function HasNotice(descriptor: string): boolean {
  return Object.hasOwn(NOTICES, descriptor);
}

/**
 * The notices that only say the song has no lyrics, with nothing to retry.
 * Turning off `$showNoLyricsNotice` hides these; errors keep theirs.
 */
const NO_LYRICS_NOTICES = new Set([
  "lyrics-not-found",
  "local-track",
  "dj",
  "ad",
  "video-track",
  "episode-track",
  "mixed-track",
]);

export const IsNoLyricsNotice = (descriptor: string): boolean => NO_LYRICS_NOTICES.has(descriptor);

// The notice the lyrics area holds, or null while it holds lyrics (or a loader).
let shownNotice: string | null = null;

export function SetShownNotice(descriptor: string | null): void {
  shownNotice = descriptor;
}

function shouldHideLyricsArea(): boolean {
  if (!shownNotice || !PageContainer) return false;
  // The open queue takes the lyrics column, so the column stays.
  if (IsQueueOpen()) return false;
  // The NPV card has its own switch (Hide When a Song Has No Lyrics), which removes it.
  if (IsCardMode) return false;
  if (!$showNoLyricsNotice.get() && NO_LYRICS_NOTICES.has(shownNotice)) return true;
  // Fullscreen, Cinema View and the popup show the song on its own instead of the
  // notice. Compact mode keeps the notice: the song info is already beside it.
  return (
    (shownNotice === "lyrics-not-found" || shownNotice === "local-track" || shownNotice === "dj") &&
    !IsCompactMode() &&
    (Fullscreen.IsOpen || Fullscreen.CinemaViewOpen)
  );
}

/**
 * Hides or reveals the lyrics area for the notice it holds. The single place that
 * decides it: call after anything that changes the notice, compact mode, fullscreen
 * or the setting.
 */
export function SyncNoLyricsLayout(): void {
  const page = PageContainer;
  if (!page) return;
  const hide = shouldHideLyricsArea();
  const box = page.querySelector<HTMLElement>(".ContentBox");
  const glide = box && box.classList.contains("LyricsHidden") !== hide ? startNowBarGlide(page, box) : null;
  page.querySelector(".ContentBox .LyricsContainer")?.classList.toggle("Hidden", hide);
  box?.classList.toggle("LyricsHidden", hide);
  SyncNowBarSide();
  glide?.();
}

let nowBarGlide: Animation | null = null;

/**
 * Centring the NowBar for a song without lyrics (and back) used to transition `left`, which
 * lays the NowBar out every frame and stuttered under the song change's main-thread work.
 * This moves it at once and slides it with `translate` on the compositor instead.
 * Returns the step to run after the layout change, or null to leave the CSS transition.
 */
function startNowBarGlide(page: HTMLElement, box: HTMLElement): (() => void) | null {
  const nowBar = box.querySelector<HTMLElement>(":scope > .NowBar.Active");
  // The popup lays the NowBar out differently, and the side swap animates it itself.
  if (!nowBar || page.closest(".spicy-pip-wrapper") || nowBar.style.transition) return null;
  if (nowBar.getAnimations().some((animation) => animation !== nowBarGlide)) return null;
  // Read before cancelling, so an interrupted glide continues from where it shows.
  const from = nowBar.getBoundingClientRect();
  nowBarGlide?.cancel();
  nowBarGlide = null;
  nowBar.style.transition = "none";
  return () => {
    const to = nowBar.getBoundingClientRect();
    // The rect read resolved `left` with no transition, so dropping the override starts none.
    nowBar.style.removeProperty("transition");
    const dx = from.left - to.left;
    const dy = from.top - to.top;
    if (Math.abs(dx) < 1 && Math.abs(dy) < 1) return;
    // Same timing as the `left 0.4s` transition it replaces.
    const animation = nowBar.animate(
      [{ translate: `${dx}px ${dy}px` }, { translate: "0 0" }],
      { duration: 400, easing: "ease" }
    );
    nowBarGlide = animation;
    animation.onfinish = animation.oncancel = () => {
      if (nowBarGlide === animation) nowBarGlide = null;
    };
  };
}

$showNoLyricsNotice.listen(() => queueMicrotask(SyncNoLyricsLayout));

const ICONS = {
  retry: `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13.25 8a5.25 5.25 0 1 1-1.54-3.71"/><path d="M13.25 2.75v3h-3"/></svg>`,
};

function makeButton(icon: string, label: string, primary = false): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = primary ? "notice-action notice-action-primary" : "notice-action";
  button.innerHTML = icon;
  const text = document.createElement("span");
  text.textContent = label;
  button.appendChild(text);
  return button;
}

/** Build the notice for `descriptor`. Listeners are tied to `signal`. */
export function BuildLyricsNotice(descriptor: string, signal: AbortSignal, onRetry: () => void): HTMLElement {
  const copy = NOTICES[descriptor];
  const notice = document.createElement("div");
  notice.className = "LyricsNotice";
  notice.dataset.notice = descriptor;

  const title = document.createElement("p");
  title.className = "notice-title";
  title.textContent = copy.title;

  const body = document.createElement("p");
  body.className = "notice-body";
  body.textContent = copy.body;
  notice.append(title, body);

  if (copy.retry) {
    const actions = document.createElement("div");
    actions.className = "notice-actions";
    const retry = makeButton(ICONS.retry, "Try again", true);
    retry.addEventListener("click", onRetry, { signal });
    actions.appendChild(retry);
    notice.append(actions);
  }
  return notice;
}
