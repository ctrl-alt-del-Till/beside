import { invoke } from "@tauri-apps/api/core";
import type { EditResult, TagChanges } from "./views";

export interface DiscogsStatus {
  user: string | null;
}

export interface ReleaseHit {
  id: number;
  title: string;
  year: string | null;
  country: string | null;
  label: string | null;
  catno: string | null;
  format: string | null;
  thumb: string | null;
}

export interface ReleaseTrack {
  position: string;
  title: string;
  artist: string | null;
  durationS: number | null;
  disc: number;
  number: number;
}

export interface Release {
  id: number;
  artist: string;
  title: string;
  year: number | null;
  genres: string[];
  styles: string[];
  label: string | null;
  catno: string | null;
  country: string | null;
  coverUrl: string | null;
  thumb: string | null;
  tracks: ReleaseTrack[];
}

/** TagChanges keys Discogs can fill. */
export type DiscogsField =
  | "title"
  | "artist"
  | "albumArtist"
  | "album"
  | "genre"
  | "year"
  | "trackNo"
  | "discNo"
  | "comment"
  | "label"
  | "catalogNumber"
  | "country";

export interface FieldChange {
  field: DiscogsField;
  current: string;
  new: string;
}

export interface TrackProposal {
  trackId: number;
  matched: number | null;
  changes: FieldChange[];
}

export interface Proposal {
  release: Release;
  tracks: TrackProposal[];
  hasCover: boolean;
}

export interface SearchResult {
  releaseId: number | null;
  query: string;
  hits: ReleaseHit[];
}

export const discogsStatus = () => invoke<DiscogsStatus>("discogs_status");
export const discogsConnect = (token: string) => invoke<DiscogsStatus>("discogs_connect", { token });
export const discogsDisconnect = () => invoke<DiscogsStatus>("discogs_disconnect");
export const discogsSearch = (trackIds: number[], query: string | null) => invoke<SearchResult>("discogs_search", { trackIds, query });
export const discogsProposal = (releaseId: number, trackIds: number[]) => invoke<Proposal>("discogs_proposal", { releaseId, trackIds });
export const discogsApply = (items: { trackId: number; changes: Partial<TagChanges> }[], coverUrl: string | null) =>
  invoke<EditResult>("discogs_apply", { items, coverUrl });

export const DISCOGS_TOKEN_PAGE = "https://www.discogs.com/settings/developers";
