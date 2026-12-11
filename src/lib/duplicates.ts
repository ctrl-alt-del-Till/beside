import { invoke } from "@tauri-apps/api/core";
import type { TrackRow } from "./views";

export interface DupTrack {
  track: TrackRow;
  cover: string | null;
  fileSize: number;
  playlists: number;
}

/** sameAlbum: real duplicates; edition/otherAlbums: the same song on another release. */
export type DupKind = "sameAlbum" | "edition" | "otherAlbums";

export interface DupGroup {
  signature: string;
  kind: DupKind;
  /** The suggested version first. */
  tracks: DupTrack[];
  keep: number;
}

export interface DuplicateReport {
  groups: DupGroup[];
  albums: { albums: string[]; groups: number[] }[];
}

export interface ResolveResult {
  trashed: number;
  failed: string[];
}

export const findDuplicates = () => invoke<DuplicateReport>("duplicates_find");
export const countDuplicates = () => invoke<number>("duplicates_count");
export const ignoreDuplicates = (trackIds: number[]) => invoke("duplicates_ignore", { trackIds });
/** Only after the user confirmed: merges into `keep`, moves the others' files to the recycle bin. */
export const resolveDuplicates = (keep: number, remove: number[]) => invoke<ResolveResult>("duplicates_resolve", { keep, remove });
