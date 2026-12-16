import { invoke } from "@tauri-apps/api/core";
import type { EditResult } from "./views";

export type CoverSource = "musicbrainz" | "discogs";

export interface CoverCandidate {
  source: CoverSource;
  /** MusicBrainz or Discogs release id. */
  id: string;
  title: string;
  artist: string;
  date: string | null;
  country: string | null;
  media: string | null;
  trackCount: number | null;
  thumb: string;
}

export interface CoverSearch {
  artist: string;
  album: string;
  candidates: CoverCandidate[];
  /** Discogs was asked too (token set). */
  discogs: boolean;
  /** Errors of a source that failed while the other answered. */
  warnings: string[];
}

export const candidateKey = (c: CoverCandidate) => `${c.source}:${c.id}`;

export const coverSearch = (trackIds: number[], query: string | null = null) => invoke<CoverSearch>("cover_search", { trackIds, query });
export const coverApply = (c: CoverCandidate, trackIds: number[]) =>
  invoke<EditResult>("cover_apply", { source: c.source, id: c.id, trackIds });
