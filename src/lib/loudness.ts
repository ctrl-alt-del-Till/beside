import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Loudness measurement for ReplayGain (`library/loudness.rs`). */
export interface LoudnessProgress {
  done: number;
  total: number;
}

export interface LoudnessSummary extends LoudnessProgress {
  failed: number;
  cancelled: boolean;
}

export type LoudnessResult = { Ok: LoudnessSummary } | { Err: string };

export const loudnessStatus = () => invoke<{ running: boolean; missing: number }>("loudness_status");
/** Measures these tracks (again), or all not measured yet. */
export const loudnessStart = (trackIds?: number[]) => invoke("loudness_start", { trackIds: trackIds ?? null });
export const loudnessCancel = () => invoke("loudness_cancel");

export const onLoudnessProgress = (cb: (p: LoudnessProgress) => void): Promise<UnlistenFn> =>
  listen<LoudnessProgress>("library://loudness-progress", (e) => cb(e.payload));
export const onLoudnessFinished = (cb: (r: LoudnessResult) => void): Promise<UnlistenFn> =>
  listen<LoudnessResult>("library://loudness-finished", (e) => cb(e.payload));
