import type { SourceCredit } from "../../sources.js";
import { IsPIP } from "../../../../components/Utils/PopupLyrics.ts";
import { openSettingsPanel } from "../../../settings.ts";
import { CreditsRow } from "./CreditsRow.ts";

// Opened from the main window: followed from Popup Lyrics, a link opens an
// in-client window instead of the browser.
function link(text: string, url: string | undefined): HTMLElement | string {
  if (!url) return text;
  const a = document.createElement("a");
  a.classList.add("LyricsProviderViaLink");
  a.href = url;
  a.target = "_blank";
  a.rel = "noopener";
  a.textContent = text;
  a.addEventListener("click", (event) => {
    event.preventDefault();
    window.open(url, "_blank");
  });
  return a;
}

function fill(value: HTMLElement, credit: SourceCredit): void {
  value.replaceChildren(link(credit.name, credit.url));
  if (credit.via) value.append(` via ${credit.via}`);
  if (credit.by) value.append(" · submitted by ", link(credit.by, credit.byUrl));
}

/** Where the words and the timing came from. lrc.red and Unison ask for a linked credit. */
export function ApplyLyricsProvider(data: { credit?: SourceCredit }, container: HTMLElement): void {
  if (!data?.credit || !container) return;
  const row = document.createElement("div");
  row.classList.add("LyricsProvider");
  fill(CreditsRow(row, "Provided by", ""), data.credit);
  if (!IsPIP) {
    // Opens Word Sync, where another source can be picked for this song
    const fix = document.createElement("button");
    fix.type = "button";
    fix.className = "LyricsProviderViaLink";
    fix.textContent = "Wrong lyrics?";
    fix.addEventListener("click", () => openSettingsPanel("wordsync"));
    row.append(" · ", fix);
  }
  container.appendChild(row);

  if (!data.credit.timing) return;
  const timing = document.createElement("div");
  timing.classList.add("LyricsProvider");
  fill(CreditsRow(timing, "Word timing by", ""), data.credit.timing);
  container.appendChild(timing);
}
