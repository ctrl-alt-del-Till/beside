import { invoke } from "@tauri-apps/api/core";
import type { EditResult } from "./views";

export interface CoverCandidate {
  mbid: string;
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
}

export const coverSearch = (trackIds: number[], query: string | null = null) => invoke<CoverSearch>("cover_search", { trackIds, query });
export const coverApply = (mbid: string, trackIds: number[]) => invoke<EditResult>("cover_apply", { mbid, trackIds });
