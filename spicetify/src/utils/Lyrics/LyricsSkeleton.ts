import { PageContainer } from "../../components/Pages/PageView.ts";
import { isExperimentEnabled } from "../experiments.ts";

// Shaped like lyrics: each entry is one line, wrapped into rows of these widths (%).
// Fixed, so the placeholder never reshuffles.
const LINES = [[82, 46], [68], [88, 71, 34], [57], [79, 52], [64], [86, 40], [73, 58]];

// The label is only for screen readers; the bars say it to everyone else.
export const SkeletonMarkup = `
  <div class="LyricsSkeleton">
    <div class="SkeletonLines" aria-hidden="true">
      ${LINES.map(
        (rows, i) =>
          `<div class="SkeletonLine" style="--i: ${i}">${rows.map((w) => `<div class="SkeletonRow" style="width: ${w}%"></div>`).join("")}</div>`
      ).join("")}
    </div>
    <span class="SkeletonLabel" role="status">Loading lyrics</span>
  </div>`;

export const IsLyricsSkeletonEnabled = () => isExperimentEnabled("lyricsSkeleton");

const getSkeleton = () =>
  PageContainer?.querySelector<HTMLElement>(".LyricsContainer .LyricsSkeleton") ?? null;

export function ShowLyricsSkeleton(): void {
  getSkeleton()?.classList.add("active");
}

export function HideLyricsSkeleton(): void {
  getSkeleton()?.classList.remove("active");
}

/**
 * Show the skeleton and resolve once it has been painted, so the synchronous
 * lyrics build that follows blocks behind a visible placeholder instead of a
 * frozen view. Its animations are transform/opacity only, which the compositor
 * keeps running while the main thread is busy.
 */
export function PaintLyricsSkeleton(): Promise<void> {
  ShowLyricsSkeleton();
  // rAF never fires in a hidden document (minimized window, PiP owning the page).
  if (document.hidden) return Promise.resolve();
  return new Promise((resolve) => {
    const fallback = setTimeout(resolve, 100);
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        clearTimeout(fallback);
        resolve();
      })
    );
  });
}
