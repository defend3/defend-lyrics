import { useStore } from "@nanostores/react";
import { useEffect, useRef, useState } from "react";
import { RefreshLyrics, UseSongSource } from "../../../utils/Lyrics/fetchLyrics.ts";
import { findVersions, LYRICS_SOURCES } from "../../../utils/Lyrics/sources.js";
import { $songSources } from "../../../utils/songSources.ts";
import { useCurrentUri } from "./useCurrentUri.ts";

const TYPE_LABELS: Record<string, string> = { Syllable: "Word by word", Line: "Line by line", Static: "No timing" };

export function RefreshButton({ disabled }: { disabled: boolean }) {
  const [busy, setBusy] = useState(false);
  const refresh = async () => {
    setBusy(true);
    try {
      await RefreshLyrics();
    } finally {
      setBusy(false);
    }
  };
  return (
    <button type="button" className="sl-sp-btn" disabled={disabled || busy} onClick={refresh}>
      {busy ? "Looking…" : "Refresh"}
    </button>
  );
}

/** The first words, so two versions can be told apart. */
function preview(lyrics: any): string {
  const lines =
    lyrics.Type === "Static"
      ? lyrics.Lines.map((l: any) => l.Text)
      : lyrics.Content.map(
          (l: any) => l.Text ?? l.Lead.Syllables.map((s: any) => (s.IsPartOfWord ? s.Text : `${s.Text} `)).join("")
        );
  return lines.slice(0, 2).join(" / ").replace(/\s+/g, " ").trim();
}

type Version = { lyrics: any | null; failed: boolean };

export function VersionPicker({ disabled }: { disabled: boolean }) {
  const uri = useCurrentUri();
  const picked = useStore($songSources)[uri?.split(":")[2] ?? ""];
  const [versions, setVersions] = useState<Record<string, Version> | null>(null);
  const run = useRef(0);

  // Another song: what was found belongs to the last one
  useEffect(() => {
    run.current++;
    setVersions(null);
    return () => void run.current++;
  }, [uri]);

  const search = () => {
    const mine = ++run.current;
    setVersions({});
    void findVersions(uri!.split(":")[2], (source, lyrics, failed) => {
      if (mine === run.current) setVersions((all) => ({ ...all, [source]: { lyrics, failed } }));
    });
  };

  if (disabled || !uri) return null;
  const pickedLabel = LYRICS_SOURCES.find((s) => s.id === picked)?.label;
  return (
    <div className="sl-sp-versions">
      <div className="sl-sp-versions-head">
        <span>{pickedLabel ? `Using ${pickedLabel} for this song` : "Picked automatically"}</span>
        {pickedLabel && (
          <button type="button" className="sl-sp-btn" onClick={() => UseSongSource(uri, null)}>
            Back to automatic
          </button>
        )}
        <button type="button" className="sl-sp-btn" onClick={search}>
          {versions ? "Search again" : "Compare sources"}
        </button>
      </div>
      {versions && (
        <ul className="sl-sp-versions-list">
          {LYRICS_SOURCES.map(({ id, label }) => {
            const version = versions[id];
            const lyrics = version?.lyrics;
            const words = lyrics?.credit?.timing ? `words from ${lyrics.credit.name}` : null;
            return (
              <li key={id}>
                <button
                  type="button"
                  className="sl-sp-version"
                  disabled={!lyrics}
                  aria-pressed={picked === id}
                  onClick={() => UseSongSource(uri, id, lyrics)}
                >
                  <span className="sl-sp-version-name">
                    {label}
                    <span className="sl-sp-version-type">
                      {!version
                        ? "Looking…"
                        : lyrics
                          ? [TYPE_LABELS[lyrics.Type], words].filter(Boolean).join(", ")
                          : version.failed
                            ? "Didn't answer"
                            : "Nothing for this song"}
                    </span>
                  </span>
                  {lyrics && <span className="sl-sp-version-preview">{preview(lyrics)}</span>}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
