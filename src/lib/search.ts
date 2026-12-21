import { invoke } from "@tauri-apps/api/core";
import type { AlbumSummary } from "./library";
import type { TrackRow } from "./views";

export interface SearchFilters {
  genres: string[];
  minRating: number | null;
  formats: string[];
  bpmMin: number | null;
  bpmMax: number | null;
  /** Camelot codes ("8A"). */
  keys: string[];
  /** Only Hi-Res tracks (lossless, 24 bit or above 48 kHz). */
  hiRes: boolean;
}

export const NO_FILTERS: SearchFilters = { genres: [], minRating: null, formats: [], bpmMin: null, bpmMax: null, keys: [], hiRes: false };

export const hasFilters = (f: SearchFilters) =>
  f.genres.length > 0 || f.minRating !== null || f.formats.length > 0 || f.bpmMin !== null || f.bpmMax !== null || f.keys.length > 0 || f.hiRes;

export interface ArtistHit {
  name: string;
  trackCount: number;
  cover: string | null;
}

/** A song whose lyrics contain the query, with the best matching line. */
export interface LyricHit {
  track: TrackRow;
  line: string;
}

export interface SearchResults {
  /** From two words on: songs whose lyrics hold the words as a phrase. */
  lyrics: LyricHit[];
  albums: AlbumSummary[];
  artists: ArtistHit[];
  tracks: TrackRow[];
  trackTotal: number;
  corrected: boolean;
  tookMs: number;
}

export interface FilterOptions {
  genres: string[];
  formats: string[];
  keys: string[];
}

export const searchLibrary = (query: string, filters: SearchFilters) =>
  invoke<SearchResults>("search_library", { query, filters });
export const searchFilterOptions = () => invoke<FilterOptions>("search_filter_options");
