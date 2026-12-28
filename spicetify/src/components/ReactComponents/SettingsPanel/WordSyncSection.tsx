import { useStore } from "@nanostores/react";
import { LYRICS_SOURCES } from "../../../utils/Lyrics/sources.js";
import { $replaceLineSynced, $sourcesOff } from "../../../utils/stores.ts";
import { SpotifyPlayer } from "../../Global/SpotifyPlayer.ts";
import { Toggle } from "./components.tsx";
import { RefreshButton, VersionPicker } from "./SongVersions.tsx";
import { useCurrentUri } from "./useCurrentUri.ts";
import { WordSyncIcon } from "./icons.tsx";
import type { GroupDef, SectionDef } from "./model.ts";

// Built once: the Control components must keep their identity across renders.
const groups: GroupDef[] = [
  {
    title: "This Song",
    settings: [
      {
        id: "refreshLyrics",
        label: "Refresh Lyrics",
        description: "Look this song up again, in case a source has something better now.",
        keywords: "reload clear cache wrong",
        useDisabled: () => !useCurrentUri()?.startsWith("spotify:track:") && "Play a song to use this.",
        useNote: () => {
          useCurrentUri();
          const title = SpotifyPlayer.GetName();
          return !!title && `Playing: “${title}”`;
        },
        Control: RefreshButton,
      },
      {
        id: "songSource",
        label: "Wrong Lyrics?",
        description: "See what every source has for this song and pick one. lyrisle remembers it for next time.",
        keywords: "bad timing words choose source version fix",
        stacked: true,
        useDisabled: () => !useCurrentUri()?.startsWith("spotify:track:") && "Play a song to use this.",
        Control: VersionPicker,
      },
    ],
  },
  {
    settings: [
      {
        id: "replaceLineSynced",
        label: "Replace Line-synced Lyrics",
        description: "Look for word timing even when Spotify has line-synced lyrics. Off keeps Spotify's as they are.",
        keywords: "word sync karaoke",
        useDisabled: () => useStore($sourcesOff).includes("spotify") && "Turn on Spotify below to change this.",
        Control: ({ disabled, label }) => (
          <Toggle
            label={label}
            checked={useStore($replaceLineSynced)}
            onChange={(v) => $replaceLineSynced.set(v)}
            disabled={disabled}
          />
        ),
      },
    ],
  },
  {
    title: "Sources",
    settings: LYRICS_SOURCES.map(({ id, label: name, description }) => ({
      id: `source:${id}`,
      label: name,
      description,
      keywords: "word sync source provider",
      Control: ({ label }: { label: string }) => {
        const off = useStore($sourcesOff);
        return (
          <Toggle
            label={label}
            checked={!off.includes(id)}
            onChange={(v) => $sourcesOff.set(v ? off.filter((s) => s !== id) : [...off, id])}
          />
        );
      },
    })),
  },
];

export const wordSyncSection: SectionDef = {
  id: "wordsync",
  title: "Word Sync",
  icon: WordSyncIcon,
  intro: "Where lyrics come from, best timing first. Changes look the playing song up again.",
  groups: () => groups,
};
