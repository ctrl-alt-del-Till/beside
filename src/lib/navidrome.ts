import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ScanSummary } from "./library";

export interface NavidromeStatus {
  url: string | null;
  user: string | null;
  /** Songs only on the server. */
  tracks: number;
  /** Local tracks with a copy on the server (fallback). */
  linked: number;
  lastSync: number | null;
  error: string | null;
}

export const NAVIDROME_PREFIX = "navidrome:";

/** True for songs that are only on the Navidrome server (no file here). */
export const isRemotePath = (path: string | null | undefined) => !!path?.startsWith(NAVIDROME_PREFIX);

export const navidromeStatus = () => invoke<NavidromeStatus>("navidrome_status");
export const navidromeConnect = (url: string, user: string, password: string) =>
  invoke<NavidromeStatus>("navidrome_connect", { url, user, password });
export const navidromeSync = () => invoke<void>("navidrome_sync");
export const navidromeDisconnect = () => invoke<NavidromeStatus>("navidrome_disconnect");

export const onNavidromeSynced = (cb: (r: { Ok: ScanSummary } | { Err: string }) => void): Promise<UnlistenFn> =>
  listen<{ Ok: ScanSummary } | { Err: string }>("navidrome://sync-finished", (e) => cb(e.payload));
