import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface QualityProgress {
  done: number;
  total: number;
}

export interface QualitySummary extends QualityProgress {
  /** Lossless files with a suspicious result. */
  suspicious: number;
  failed: number;
  cancelled: boolean;
}

export type QualityResult = { Ok: QualitySummary } | { Err: string };

/** See `Verdict` in `library/quality.rs`. */
export type QualityVerdict = "ok" | "lossy" | "upsampled" | "padded" | "na";

export const qualityStatus = () => invoke<{ running: boolean; missing: number }>("quality_status");
/** Checks these tracks (again), or all not checked yet. */
export const qualityStart = (trackIds?: number[]) => invoke("quality_start", { trackIds: trackIds ?? null });
export const qualityCancel = () => invoke("quality_cancel");

export const onQualityProgress = (cb: (p: QualityProgress) => void): Promise<UnlistenFn> =>
  listen<QualityProgress>("library://quality-progress", (e) => cb(e.payload));
export const onQualityFinished = (cb: (r: QualityResult) => void): Promise<UnlistenFn> =>
  listen<QualityResult>("library://quality-finished", (e) => cb(e.payload));

export interface Spectrogram {
  cols: number;
  rows: number;
  sampleRate: number;
  /** rows × cols levels 0–255 (−120…0 dB), top row = highest frequency. */
  data: Uint8Array;
}

export async function spectrogram(trackId: number): Promise<Spectrogram> {
  const buf = await invoke<ArrayBuffer>("quality_spectrogram", { trackId });
  const view = new DataView(buf);
  return {
    cols: view.getUint16(0, true),
    rows: view.getUint16(2, true),
    sampleRate: view.getUint32(4, true),
    data: new Uint8Array(buf, 8),
  };
}

export const isSuspicious = (v: string | null | undefined) => v === "lossy" || v === "upsampled" || v === "padded";

/** DR value colours as on the DR database: 1–7 bad, 8–13 fair, 14+ good. */
export const drClass = (dr: number) => (dr >= 14 ? "good" : dr >= 8 ? "fair" : "bad");
