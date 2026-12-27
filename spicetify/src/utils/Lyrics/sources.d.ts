export type SourceCredit = {
  name: string;
  url?: string;
  /** The service the source was reached through. */
  via?: string;
  /** Who submitted the lyrics. */
  by?: string;
  byUrl?: string;
  /** Set when the word timing came from another source than the words. */
  timing?: SourceCredit;
};
export const LYRICS_SOURCES: readonly { id: string; label: string; description: string }[];
export function findLyrics(
  trackId: string,
  options?: { isStale?: () => boolean; onPartial?: (lyrics: any) => void }
): Promise<{ lyrics: any | null; failed: boolean }>;
export function findVersions(
  trackId: string,
  onVersion: (source: string, lyrics: any | null, failed: boolean) => void
): Promise<void>;
