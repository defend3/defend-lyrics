import { $lyricsButton } from "../../utils/stores.ts";
import Global from "../Global/Global.ts";
import { SpotifyPlayer } from "../Global/SpotifyPlayer.ts";

/**
 * Makes Spotify's own lyrics button open and close defend's page, so defend
 * doesn't need a button of its own in the playback bar.
 */
const NATIVE = '[data-testid="lyrics-button"]';
const BAR = '[data-testid="now-playing-bar"], .Root__now-playing-bar, .main-nowPlayingBar-extraControls';

const nativeButton = (): HTMLButtonElement | null =>
  [...document.querySelectorAll<HTMLButtonElement>(NATIVE)].find((button) => button.closest(BAR)) ?? null;

const playingHasPage = (): boolean => SpotifyPlayer.GetContentType() === "track" || SpotifyPlayer.IsDJ();
const takesOver = (): boolean => $lyricsButton.get() === "spotify" && playingHasPage();

export function InitSpotifyLyricsButton(ownButton: HTMLElement | undefined, toggle: () => void, isOpen: () => boolean) {
  let watched: HTMLButtonElement | null = null;

  const sync = () => {
    const button = nativeButton();
    if (button !== watched) {
      observer.disconnect();
      watched = button;
      if (button) observer.observe(button, { attributes: true, attributeFilter: ["disabled", "aria-disabled"] });
    }
    const active = !!button && takesOver();
    if (button) {
      // Spotify turns its button off for songs it has no lyrics for, but defend may have some
      if (active) {
        if (button.disabled) button.disabled = false;
        if (button.getAttribute("aria-disabled") === "true") button.setAttribute("aria-disabled", "false");
      }
      button.toggleAttribute("data-defend", active);
      button.toggleAttribute("data-defend-open", active && isOpen());
    }
    // Defend's own button steps in when Spotify's isn't there
    ownButton?.style.setProperty("display", active ? "none" : "inline-block", "important");
    document.body.classList.toggle("SpicyLyrics_RemoveSpotifyLyricsButton", $lyricsButton.get() === "defend");
  };
  const observer = new MutationObserver(sync);

  // On the document's capture phase, so it runs before Spotify's own handler
  document.addEventListener(
    "click",
    (event) => {
      const button = event.target instanceof Element ? event.target.closest(NATIVE) : null;
      if (!button?.closest(BAR) || !takesOver()) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      toggle();
    },
    true
  );

  $lyricsButton.listen(sync);
  Global.Event.listen("playbar:controls", sync);
  Global.Event.listen("playback:songchange", sync);
  Global.Event.listen("platform:history", () => queueMicrotask(sync));
  // Spotify swaps the button in and out without the playback bar event always firing
  setInterval(() => {
    if (nativeButton() !== watched) sync();
  }, 1000);
  sync();
}
