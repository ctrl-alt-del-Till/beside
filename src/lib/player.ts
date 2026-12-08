import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type PlayerStatus = "stopped" | "playing" | "paused";
export type ReplayGainMode = "off" | "track" | "album";

export interface PlayableTrack {
  id: number;
  title: string;
  artist: string;
  album: string;
  albumId: number | null;
  durationMs: number;
  format: string;
  cover: string | null;
}

export interface PlayerState {
  status: PlayerStatus;
  track: PlayableTrack | null;
  index: number | null;
  queueLen: number;
  positionMs: number;
  durationMs: number;
  volume: number;
  replayGain: ReplayGainMode;
  error: string | null;
}

export const playerState = () => invoke<PlayerState>("player_state");
export const playAlbum = (albumId: number, startIndex?: number) => invoke("player_play_album", { albumId, startIndex });
export const playTracks = (trackIds: number[], startIndex?: number) => invoke("player_play_tracks", { trackIds, startIndex });
export const enqueue = (trackIds: number[]) => invoke("player_enqueue", { trackIds });
export const togglePlay = () => invoke("player_toggle");
export const nextTrack = () => invoke("player_next");
export const previousTrack = () => invoke("player_previous");
export const seek = (positionMs: number) => invoke("player_seek", { positionMs: Math.max(0, Math.round(positionMs)) });
export const setVolume = (volume: number) => invoke("player_set_volume", { volume });
export const setReplayGain = (mode: ReplayGainMode) => invoke("player_set_replay_gain", { mode });

export const onPlayerState = (cb: (s: PlayerState) => void): Promise<UnlistenFn> =>
  listen<PlayerState>("player://state", (e) => cb(e.payload));
export const onPlayerPosition = (cb: (ms: number) => void): Promise<UnlistenFn> =>
  listen<number>("player://position", (e) => cb(e.payload));

export function formatTime(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = (total % 60).toString().padStart(2, "0");
  return h > 0 ? `${h}:${m.toString().padStart(2, "0")}:${s}` : `${m}:${s}`;
}
