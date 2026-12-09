import { invoke } from "@tauri-apps/api/core";
import type { AlbumSummary } from "./library";

export type Reason =
  | { kind: "genre"; value: string }
  | { kind: "style"; value: string }
  | { kind: "playlists"; value: number }
  | { kind: "together"; value: number };

export interface LocalRec {
  album: AlbumSummary;
  reason: Reason;
}

export interface SimilarArtist {
  mbid: string;
  name: string;
  comment: string | null;
  /** Name as in the library, if the artist is there. */
  inLibrary: string | null;
}

export const recommendLocal = (target: { albumId?: number; artist?: string }) =>
  invoke<{ local: LocalRec[] }>("recommend_local", { albumId: target.albumId ?? null, artist: target.artist ?? null }).then((r) => r.local);
export const recommendDiscover = (mbid: string) => invoke<SimilarArtist[]>("recommend_discover", { mbid });
export const recommendOpenArtist = (mbid: string) => invoke("recommend_open_artist", { mbid });
