import { invoke } from "@tauri-apps/api/core";
import type { TrackRow } from "./views";

export interface PlaylistInfo {
  id: number;
  name: string;
  folderId: number | null;
  position: number;
  pinned: boolean;
  trackCount: number;
  durationMs: number;
  lastUsedAt: number | null;
  smart: boolean;
}

export interface FolderInfo {
  id: number;
  name: string;
  parentId: number | null;
  position: number;
  collapsed: boolean;
}

export interface PlaylistTree {
  folders: FolderInfo[];
  playlists: PlaylistInfo[];
}

export interface PlaylistDetail {
  id: number;
  name: string;
  rules: import("./smart").SmartRules | null;
  tracks: TrackRow[];
}

export interface AddResult {
  added: number;
  skipped: number;
}

export const playlistTree = () => invoke<PlaylistTree>("playlist_tree");
export const createPlaylist = (name: string, folderId: number | null = null) => invoke<number>("playlist_create", { name, folderId });
export const renamePlaylist = (id: number, name: string) => invoke("playlist_rename", { id, name });
export const deletePlaylist = (id: number) => invoke("playlist_delete", { id });
export const setPlaylistPinned = (id: number, pinned: boolean) => invoke("playlist_set_pinned", { id, pinned });
export const movePlaylist = (id: number, folderId: number | null, beforeId: number | null = null) =>
  invoke("playlist_move", { id, folderId, beforeId });
export const createFolder = (name: string, parentId: number | null = null) => invoke<number>("playlist_folder_create", { name, parentId });
export const renameFolder = (id: number, name: string) => invoke("playlist_folder_rename", { id, name });
export const deleteFolder = (id: number) => invoke("playlist_folder_delete", { id });
export const moveFolder = (id: number, parentId: number | null) => invoke<boolean>("playlist_folder_move", { id, parentId });
export const setFolderCollapsed = (id: number, collapsed: boolean) => invoke("playlist_folder_set_collapsed", { id, collapsed });
export const getPlaylist = (id: number) => invoke<PlaylistDetail | null>("playlist_get", { id });
export const countPresent = (playlistId: number, trackIds: number[]) => invoke<number>("playlist_count_present", { playlistId, trackIds });
export const playlistMembership = (trackIds: number[]) =>
  invoke<[number, number][]>("playlist_membership", { trackIds }).then((rows) => new Map(rows));
export const removeTracksFromPlaylist = (playlistId: number, trackIds: number[]) =>
  invoke<number>("playlist_remove_tracks", { playlistId, trackIds });
export const addToPlaylist = (playlistId: number, trackIds: number[], skipDuplicates: boolean) =>
  invoke<AddResult>("playlist_add", { playlistId, trackIds, skipDuplicates });
export const removeFromPlaylist = (playlistId: number, itemIds: number[]) => invoke("playlist_remove_items", { playlistId, itemIds });
export const moveInPlaylist = (playlistId: number, itemIds: number[], beforeItem: number | null) =>
  invoke("playlist_move_items", { playlistId, itemIds, beforeItem });
export const albumTrackIds = (albumId: number) => invoke<number[]>("album_track_ids", { albumId });

export interface ImportResult {
  playlistId: number;
  name: string;
  added: number;
  /** Entries not found in the library ("Artist - Title" or the path). */
  missing: string[];
}

export interface ExportResult {
  written: number;
  /** Serato: tracks on another drive than the _Serato_ folder. */
  skipped: string[];
  file: string;
}

export const importM3u = (path: string, folderId: number | null = null) => invoke<ImportResult>("playlist_import_m3u", { path, folderId });
export const exportM3u = (id: number, path: string) => invoke<ExportResult>("playlist_export_m3u", { id, path });
export const exportSerato = (id: number, seratoDir: string) => invoke<ExportResult>("playlist_export_serato", { id, seratoDir });
