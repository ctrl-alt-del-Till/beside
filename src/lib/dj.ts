import { invoke } from "@tauri-apps/api/core";
import type { TrackRow } from "./views";

export type KeyRelation = "same" | "adjacent" | "relative";

/** A track that mixes with the reference track (compatible key, BPM within ±6 %). */
export interface Match {
  track: TrackRow;
  relation: KeyRelation | null;
  /** 1, 2 (this track at half speed) or 0.5 (double speed). */
  tempo: number | null;
  /** Percent difference after the tempo factor. */
  bpmDiff: number | null;
}

export const matchingTracks = (trackId: number) => invoke<Match[]>("matching_tracks", { trackId });

/** Detail panel tabs, shared by the panel and the "Matching tracks" menu entry. */
export const DETAIL_TABS = ["details", "lyrics", "dj"] as const;
export type DetailTab = (typeof DETAIL_TABS)[number];
