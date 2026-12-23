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
  sampleRate: number | null;
  bitDepth: number | null;
  cover: string | null;
  explicit: boolean;
  /** Appended by AutoMix. */
  automix: boolean;
  /** Internet radio: no length, no seeking. */
  live: boolean;
}

/** The way from the file to the device (see `SignalPath` in `playback/mod.rs`). */
export interface SignalPath {
  format: string;
  sourceRate: number | null;
  sourceBits: number | null;
  /** DSD converted to PCM at this rate. */
  dsdPcmRate: number | null;
  resampled: boolean;
  replayGainDb: number | null;
  /** The ReplayGain value comes from BeSide's own measurement. */
  replayGainMeasured: boolean;
  eq: boolean;
  attenuated: boolean;
  device: string;
  outputRate: number;
  outputChannels: number;
  outputFormat: string;
  exclusive: boolean;
  dop: boolean;
  bitPerfect: boolean;
  /** Error code when exclusive mode was refused (shared mode is used then). */
  exclusiveError: string | null;
}

export interface OutputMode {
  exclusive: boolean;
  dop: boolean;
  fixedVolume: boolean;
}

export const getOutputMode = () => invoke<OutputMode>("player_get_output_mode");
export const setOutputMode = (mode: OutputMode) => invoke("player_set_output_mode", { mode });
/** Exclusive mode exists on Windows so far (WASAPI). */
export const exclusiveSupported = () => /Windows|Mac OS X/.test(navigator.userAgent);

export interface OutputDevices {
  devices: { id: string; name: string }[];
  defaultName: string | null;
  selected: string | null;
}

export const outputDevices = () => invoke<OutputDevices>("player_devices");
/** null: the system default device. */
export const setOutputDevice = (id: string | null) => invoke("player_set_device", { id });

export interface PlayerState {
  status: PlayerStatus;
  track: PlayableTrack | null;
  index: number | null;
  queueLen: number;
  /** Changes whenever the queue's content changes. */
  queueRev: number;
  positionMs: number;
  durationMs: number;
  volume: number;
  replayGain: ReplayGainMode;
  replayGainPreferMeasured: boolean;
  error: string | null;
  signal: SignalPath | null;
  /** Volume held at 100 % (exclusive mode with fixed volume, or DoP). */
  volumeFixed: boolean;
}

export const playerState = () => invoke<PlayerState>("player_state");
export const playAlbum = (albumId: number, startIndex?: number) => invoke("player_play_album", { albumId, startIndex });
export const playTracks = (trackIds: number[], startIndex?: number) => invoke("player_play_tracks", { trackIds, startIndex });
export const enqueue = (trackIds: number[]) => invoke("player_enqueue", { trackIds });
export const getQueue = () => invoke<PlayableTrack[]>("player_queue");
/** Plays the queue entry at `index`. */
export const jumpTo = (index: number) => invoke("player_jump", { index });
export const togglePlay = () => invoke("player_toggle");
export const nextTrack = () => invoke("player_next");
export const previousTrack = () => invoke("player_previous");
export const seek = (positionMs: number) => invoke("player_seek", { positionMs: Math.max(0, Math.round(positionMs)) });
export const setVolume = (volume: number) => invoke("player_set_volume", { volume });
export const setReplayGain = (mode: ReplayGainMode) => invoke("player_set_replay_gain", { mode });
export const setReplayGainPreferMeasured = (on: boolean) => invoke("player_set_replay_gain_prefer_measured", { on });
export const getAutomix = () => invoke<boolean>("player_get_automix");
export const setAutomix = (on: boolean) => invoke("player_set_automix", { on });
/** Fired in this window when AutoMix is switched, so other toggles follow. */
export const AUTOMIX_EVENT = "beside:automix";
export const getCrossfade = () => invoke<number>("player_get_crossfade");
export const setCrossfade = (ms: number) => invoke("player_set_crossfade", { ms });

export const onPlayerState = (cb: (s: PlayerState) => void): Promise<UnlistenFn> =>
  listen<PlayerState>("player://state", (e) => cb(e.payload));
/** Spectrum frames on/off (only while the analyser is visible). */
export const setSpectrum = (enabled: boolean) => invoke("player_set_spectrum", { enabled });
/** Band levels 0–255, about 30 per second while playing. */
export const onSpectrum = (cb: (levels: number[]) => void): Promise<UnlistenFn> =>
  listen<number[]>("player://spectrum", (e) => cb(e.payload));
export const onPlayerPosition = (cb: (ms: number) => void): Promise<UnlistenFn> =>
  listen<number>("player://position", (e) => cb(e.payload));

export function formatTime(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = (total % 60).toString().padStart(2, "0");
  return h > 0 ? `${h}:${m.toString().padStart(2, "0")}:${s}` : `${m}:${s}`;
}
