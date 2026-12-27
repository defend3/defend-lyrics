import Logger from "./Logger.ts";

const frameLogger = new Logger("Animation Frame");

/**
 * One requestAnimationFrame loop shared by everything that repaints every frame
 * (the lyrics animator and the Kawarp backgrounds), so they draw on the same frames.
 */

type FrameCallback = (timestamp: number) => void;

const callbacks = new Set<FrameCallback>();

// One-shot callbacks for the next rendered frame (see requestSharedFrame).
let pending = new Map<number, FrameCallback>();
let nextPendingId = 1;

const run = (callback: FrameCallback, timestamp: number) => {
  // One throwing subscriber must not stop the others (or the loop).
  try {
    callback(timestamp);
  } catch (err) {
    frameLogger.error("Animation frame callback failed", err);
  }
};

const frame = (timestamp: number) => {
  for (const callback of callbacks) run(callback, timestamp);
  if (pending.size > 0) {
    // Swap first: callbacks that schedule themselves again land on the next frame.
    const due = pending;
    pending = new Map();
    for (const callback of due.values()) run(callback, timestamp);
  }
};

// Popup Lyrics shows the page in a Document PiP window, which paints on its own
// frame clock. Driven from the main window's frames, about one popup frame in
// twenty was painted between two updates and showed the scroll standing still.
// While the popup is open its frames drive the loop; the main window keeps
// ticking only to notice it closing, since a closed window's frames just stop.
// Spotify's own Miniplayer is a Document PiP window too, hence the wrapper check.
const popupWindow = (): Window | null => {
  const w = (window as { documentPictureInPicture?: { window?: Window | null } })
    .documentPictureInPicture?.window;
  return w && !w.closed && w.document.querySelector(".spicy-pip-wrapper") ? w : null;
};

let drivingPopup: Window | null = null;

const popupLoop = (timestamp: number) => {
  const popup = popupWindow();
  if (!popup || popup !== drivingPopup) {
    drivingPopup = null;
    return;
  }
  // Callers compare against this window's performance.now(); the popup's clock
  // has its own origin.
  frame(timestamp + (popup.performance.timeOrigin - performance.timeOrigin));
  popup.requestAnimationFrame(popupLoop);
};

const loop = (timestamp: number) => {
  const popup = popupWindow();
  if (!popup) {
    drivingPopup = null;
    frame(timestamp);
  } else if (drivingPopup !== popup) {
    drivingPopup = popup;
    popup.requestAnimationFrame(popupLoop);
  }
  requestAnimationFrame(loop);
};

requestAnimationFrame(loop);

/** Run `callback` on every rendered frame. Returns a function that unsubscribes it. */
export function onAnimationFrame(callback: FrameCallback): () => void {
  callbacks.add(callback);
  return () => callbacks.delete(callback);
}

/**
 * requestAnimationFrame, but on the shared loop, for JS-driven motion that should
 * draw together with the lyrics.
 */
export function requestSharedFrame(callback: FrameCallback): number {
  const id = nextPendingId++;
  pending.set(id, callback);
  return id;
}

export function cancelSharedFrame(id: number): void {
  pending.delete(id);
}
