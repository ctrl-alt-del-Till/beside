import { locale } from "../i18n";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface LibraryStatus {
  folders: string[];
  trackCount: number;
  albumCount: number;
  scanning: boolean;
}

export type ScanPhase = "discovering" | "reading" | "finishing" | "covers" | "remote";

export interface ScanProgress {
  phase: ScanPhase;
  done: number;
  total: number;
}

export interface ScanSummary {
  added: number;
  updated: number;
  removed: number;
  unchanged: number;
  failed: number;
  failedPaths: string[];
  cancelled: boolean;
  elapsedMs: number;
}

/** Payload of the finished event: Rust's Result<ScanSummary, String>. */
export type ScanResult = { Ok: ScanSummary } | { Err: string };

export interface AlbumSummary {
  id: number;
  title: string;
  artist: string;
  year: number | null;
  trackCount: number;
  /** Cover cache key, null if the album has no cover. */
  cover: string | null;
}

export type CoverSize = "l" | "s";

/** URL of a cached cover thumbnail: "l" = 600 px, "s" = 160 px. */
export const coverUrl = (key: string, size: CoverSize = "l") => convertFileSrc(`${key}_${size}.jpg`, "cover");

export const listAlbums = () => invoke<AlbumSummary[]>("list_albums");
export const libraryStatus = () => invoke<LibraryStatus>("library_status");
export const addMusicFolder = (path: string) => invoke<LibraryStatus>("add_music_folder", { path });
export const removeMusicFolder = (path: string) => invoke<LibraryStatus>("remove_music_folder", { path });
export const rescanLibrary = () => invoke<LibraryStatus>("rescan_library");
export const rescanLibraryFull = () => invoke<LibraryStatus>("rescan_library_full");

export const onScanProgress = (cb: (p: ScanProgress) => void): Promise<UnlistenFn> =>
  listen<ScanProgress>("library://scan-progress", (e) => cb(e.payload));

export const onScanFinished = (cb: (r: ScanResult) => void): Promise<UnlistenFn> =>
  listen<ScanResult>("library://scan-finished", (e) => cb(e.payload));

const nf = new Intl.NumberFormat(locale);
export const formatCount = (n: number) => nf.format(n);
