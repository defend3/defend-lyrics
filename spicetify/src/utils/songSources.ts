import { atom } from "nanostores";

/** Kept apart from `defend:settings`, which is rewritten whole on every change, as this map grows per song. */
const KEY = "defend:songSources";

function read(): Record<string, string> {
  try {
    const parsed = JSON.parse(Spicetify.LocalStorage.get(KEY) ?? "{}");
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

/** The lyrics source picked by hand for a song, by track id. */
export const $songSources = atom<Record<string, string>>(read());
$songSources.listen((sources) => Spicetify.LocalStorage.set(KEY, JSON.stringify(sources)));

export const getSongSource = (trackId: string): string | undefined => $songSources.get()[trackId];

/** Null goes back to picking automatically. */
export function setSongSource(trackId: string, source: string | null): void {
  const next = { ...$songSources.get() };
  if (source) next[trackId] = source;
  else delete next[trackId];
  $songSources.set(next);
}
