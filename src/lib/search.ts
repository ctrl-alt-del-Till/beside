import { invoke } from "@tauri-apps/api/core";
import type { AlbumSummary } from "./library";
import type { TrackRow } from "./views";

export interface SearchFilters {
  genres: string[];
  minRating: number | null;
  formats: string[];
  bpmMin: number | null;
  bpmMax: number | null;
}

export const NO_FILTERS: SearchFilters = { genres: [], minRating: null, formats: [], bpmMin: null, bpmMax: null };

export const hasFilters = (f: SearchFilters) =>
  f.genres.length > 0 || f.minRating !== null || f.formats.length > 0 || f.bpmMin !== null || f.bpmMax !== null;

export interface ArtistHit {
  name: string;
  trackCount: number;
  cover: string | null;
}

export interface SearchResults {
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
}

export const searchLibrary = (query: string, filters: SearchFilters) =>
  invoke<SearchResults>("search_library", { query, filters });
export const searchFilterOptions = () => invoke<FilterOptions>("search_filter_options");
