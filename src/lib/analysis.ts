import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface AnalysisProgress {
  done: number;
  total: number;
}

export interface AnalysisSummary extends AnalysisProgress {
  bpmFound: number;
  keyFound: number;
  danceFound: number;
  failed: number;
  cancelled: boolean;
}

export type AnalysisResult = { Ok: AnalysisSummary } | { Err: string };

export interface AnalysisStatus {
  running: boolean;
  /** Local tracks not analysed yet (BPM, key, danceability). */
  missing: number;
}

export const analysisStatus = () => invoke<AnalysisStatus>("analysis_status");
/** Analyses these tracks, or all local tracks not analysed yet. */
export const analysisStart = (trackIds?: number[]) => invoke("analysis_start", { trackIds: trackIds ?? null });
export const analysisCancel = () => invoke("analysis_cancel");

export const onAnalysisProgress = (cb: (p: AnalysisProgress) => void): Promise<UnlistenFn> =>
  listen<AnalysisProgress>("library://analysis-progress", (e) => cb(e.payload));
export const onAnalysisFinished = (cb: (r: AnalysisResult) => void): Promise<UnlistenFn> =>
  listen<AnalysisResult>("library://analysis-finished", (e) => cb(e.payload));

/** Setting: detected values also go into the files' tags. */
export const SETTING_ANALYSIS_WRITE_TAGS = "analysis.write_tags";
