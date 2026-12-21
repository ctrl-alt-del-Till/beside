import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { EditResult } from "./views";

export interface LyricLine {
  timeMs: number;
  text: string;
  /** Word timing (enhanced LRC), if the lyrics have it; the texts joined give the line. */
  words?: { timeMs: number; text: string }[];
}

/** Lyrics of a file: the tag text and, if available, synced lines (LRC in the tag or a .lrc file). */
export interface TrackLyrics {
  plain: string | null;
  lines: LyricLine[];
}

export type LookupStatus = "found" | "instrumental" | "notFound" | "error";

export interface LyricsCandidate {
  trackId: number;
  status: LookupStatus;
  plain: string | null;
  synced: string | null;
  hasExisting: boolean;
  error: string | null;
}

export const lyricsLookup = (trackIds: number[]) => invoke<LyricsCandidate[]>("lyrics_lookup", { trackIds });
export const lyricsSave = (items: { trackId: number; plain: string; synced: string | null }[]) =>
  invoke<EditResult>("lyrics_save", { items });
export const getLyrics = (trackId: number) => invoke<TrackLyrics>("get_lyrics", { trackId });

export const onLyricsProgress = (cb: (p: { done: number; total: number }) => void): Promise<UnlistenFn> =>
  listen<{ done: number; total: number }>("lyrics://progress", (e) => cb(e.payload));

/** Fired on window after lyrics were written, so open detail panels reload them. */
export const LYRICS_SAVED_EVENT = "lyrics-saved";

/** Index of the line being sung at `positionMs`, or -1 before the first line. */
export function currentLine(lines: LyricLine[], positionMs: number): number {
  let lo = 0;
  let hi = lines.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].timeMs <= positionMs) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}
