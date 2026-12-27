import { PopupModal } from "../Modal.ts";
import Global from "../Global/Global.ts";
import { SpotifyPlayer } from "../Global/SpotifyPlayer.ts";

/**
 * Tints the settings panel and the toasts with the playing song's cover. Only the hue and
 * its strength are taken (--defend-hue, --defend-chroma); the CSS keeps its own lightness.
 */
const SIZE = 32;
const HUE_BINS = 24;
// Chroma of a clearly colourful cover, which gets the tint at full strength
const FULL_CHROMA = 0.11;

const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);

/** sRGB bytes to OKLab's a and b. */
function oklabAB(red: number, green: number, blue: number): [number, number] {
  const r = linear(red / 255);
  const g = linear(green / 255);
  const b = linear(blue / 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}

/** The cover's main hue in degrees, and how strongly to use it (0 for a grey cover, up to 1). */
export function tintOf(pixels: ArrayLike<number>): { hue: number; strength: number } {
  // Vivid pixels count for more, so a small bright subject beats a large dull background
  const bins = Array.from({ length: HUE_BINS }, () => ({ weight: 0, a: 0, b: 0 }));
  for (let i = 0; i < pixels.length; i += 4) {
    const [a, b] = oklabAB(pixels[i], pixels[i + 1], pixels[i + 2]);
    const weight = a * a + b * b;
    const turn = (Math.atan2(b, a) / (2 * Math.PI) + 1) % 1;
    const bin = bins[Math.min(HUE_BINS - 1, Math.floor(turn * HUE_BINS))];
    bin.weight += weight;
    bin.a += a * weight;
    bin.b += b * weight;
  }
  // A hue on the edge of two bins is counted with its neighbours
  const around = (i: number) => [bins[(i + HUE_BINS - 1) % HUE_BINS], bins[i], bins[(i + 1) % HUE_BINS]];
  const weightAround = (i: number) => around(i).reduce((sum, bin) => sum + bin.weight, 0);
  const top = bins.reduce((best, _, i) => (weightAround(i) > weightAround(best) ? i : best), 0);
  const a = around(top).reduce((sum, bin) => sum + bin.a, 0);
  const b = around(top).reduce((sum, bin) => sum + bin.b, 0);
  const rms = Math.sqrt(weightAround(top) / (pixels.length / 4));
  return {
    hue: Math.round(((Math.atan2(b, a) * 180) / Math.PI + 360) % 360),
    strength: Math.round(Math.min(1, rms / (FULL_CHROMA / 2)) * 100) / 100,
  };
}

const toImageUrl = (uri: string) => uri.replace(/^spotify:image:/, "https://i.scdn.co/image/");

let shown = "";

async function update(): Promise<void> {
  const cover = toImageUrl(SpotifyPlayer.GetCover("standard") ?? "");
  if (cover === shown) return;
  shown = cover;
  let tint = { hue: 280, strength: 0.2 };
  try {
    const blob = await (await fetch(cover)).blob();
    const bitmap = await createImageBitmap(blob, { resizeWidth: SIZE, resizeHeight: SIZE, resizeQuality: "medium" });
    const ctx = new OffscreenCanvas(SIZE, SIZE).getContext("2d")!;
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    tint = tintOf(ctx.getImageData(0, 0, SIZE, SIZE).data);
  } catch {
    // Local files and the placeholder can't be read: they get the neutral tint
  }
  if (cover !== shown) return;
  // On the panel and the toasts alone, so a song change doesn't restyle all of Spotify
  for (const element of [PopupModal, document.querySelector<HTMLElement>(".sltoaster")]) {
    element?.style.setProperty("--defend-hue", String(tint.hue));
    element?.style.setProperty("--defend-chroma", String(tint.strength));
  }
}

export function InitCoverTint(): void {
  Global.Event.listen("playback:songchange", () => void update());
  // The new song can report the old cover at first
  Global.Event.listen("lyrics:apply", () => void update());
  void update();
}
