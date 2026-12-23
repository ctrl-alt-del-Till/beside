import { errorText } from "./errors";
import { useCallback, useEffect, useState } from "react";
import {
  addMusicFolder,
  libraryStatus,
  onScanFinished,
  onScanProgress,
  removeMusicFolder,
  rescanLibrary,
  rescanLibraryFull,
  type LibraryStatus,
  type ScanProgress,
  type ScanSummary,
} from "./library";
import { onQualityFinished, onQualityProgress, qualityCancel, qualityStart, qualityStatus, type QualityProgress, type QualitySummary } from "./quality";
import { loudnessCancel, loudnessStart, loudnessStatus, onLoudnessFinished, onLoudnessProgress, type LoudnessProgress, type LoudnessSummary } from "./loudness";
import { analysisCancel, analysisStart, analysisStatus, onAnalysisFinished, onAnalysisProgress, type AnalysisProgress, type AnalysisSummary } from "./analysis";

export interface LibraryState {
  status: LibraryStatus | null;
  progress: ScanProgress | null;
  lastScan: ScanSummary | null;
  error: string | null;
  /** Increments whenever a scan finished, so views know to reload. */
  revision: number;
  addFolder: (path: string) => Promise<void>;
  removeFolder: (path: string) => Promise<void>;
  rescan: () => Promise<void>;
  rescanFull: () => Promise<void>;
  /** BPM/key/danceability analysis: progress while it runs (null otherwise), last result, tracks still missing values. */
  analysis: { running: boolean; progress: AnalysisProgress | null; last: AnalysisSummary | null; missing: number | null };
  analyze: (trackIds?: number[]) => Promise<void>;
  cancelAnalysis: () => Promise<void>;
  /** Sound quality check (DR, authenticity), same shape as `analysis`. */
  quality: { running: boolean; progress: QualityProgress | null; last: QualitySummary | null; missing: number | null };
  checkQuality: (trackIds?: number[]) => Promise<void>;
  cancelQuality: () => Promise<void>;
  /** Loudness measurement for ReplayGain, same shape as `analysis`. */
  loudness: { running: boolean; progress: LoudnessProgress | null; last: LoudnessSummary | null; missing: number | null };
  measureLoudness: (trackIds?: number[]) => Promise<void>;
  cancelLoudness: () => Promise<void>;
}

export function useLibrary(): LibraryState {
  const [status, setStatus] = useState<LibraryStatus | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [lastScan, setLastScan] = useState<ScanSummary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [analysis, setAnalysis] = useState<LibraryState["analysis"]>({ running: false, progress: null, last: null, missing: null });

  const [quality, setQuality] = useState<LibraryState["quality"]>({ running: false, progress: null, last: null, missing: null });
  const refreshQuality = useCallback(
    () => qualityStatus().then((s) => setQuality((q) => ({ ...q, running: s.running, missing: s.missing })), console.error),
    [],
  );

  const [loudness, setLoudness] = useState<LibraryState["loudness"]>({ running: false, progress: null, last: null, missing: null });
  const refreshLoudness = useCallback(
    () => loudnessStatus().then((s) => setLoudness((l) => ({ ...l, running: s.running, missing: s.missing })), console.error),
    [],
  );

  const refreshAnalysis = useCallback(
    () => analysisStatus().then((s) => setAnalysis((a) => ({ ...a, running: s.running, missing: s.missing })), console.error),
    [],
  );

  const refresh = useCallback(() => libraryStatus().then(setStatus, (e) => setError(errorText(e))), []);

  useEffect(() => {
    refresh();
    const unlisten = [
      onScanProgress((p) => {
        setProgress(p);
        setStatus((s) => (s && !s.scanning ? { ...s, scanning: true } : s));
      }),
      onScanFinished((r) => {
        setProgress(null);
        if ("Ok" in r) setLastScan(r.Ok);
        else setError(errorText(r.Err));
        setRevision((n) => n + 1);
        refresh();
        refreshAnalysis();
        refreshQuality();
        refreshLoudness();
      }),
      onLoudnessProgress((p) => setLoudness((l) => ({ ...l, running: true, progress: p }))),
      onLoudnessFinished((r) => {
        setLoudness((l) => ({ ...l, running: false, progress: null, last: "Ok" in r ? r.Ok : l.last }));
        if ("Err" in r) setError(errorText(r.Err));
        refreshLoudness();
      }),
      onQualityProgress((p) => setQuality((q) => ({ ...q, running: true, progress: p }))),
      onQualityFinished((r) => {
        setQuality((q) => ({ ...q, running: false, progress: null, last: "Ok" in r ? r.Ok : q.last }));
        if ("Err" in r) setError(errorText(r.Err));
        setRevision((n) => n + 1);
        refreshQuality();
      }),
      onAnalysisProgress((p) => setAnalysis((a) => ({ ...a, running: true, progress: p }))),
      onAnalysisFinished((r) => {
        setAnalysis((a) => ({ ...a, running: false, progress: null, last: "Ok" in r ? r.Ok : a.last }));
        if ("Err" in r) setError(errorText(r.Err));
        setRevision((n) => n + 1);
        refreshAnalysis();
      }),
    ];
    refreshAnalysis();
    refreshQuality();
    refreshLoudness();
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [refresh, refreshAnalysis, refreshQuality, refreshLoudness]);

  const run = useCallback(async (action: () => Promise<LibraryStatus>) => {
    try {
      setError(null);
      setStatus(await action());
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  return {
    status,
    progress,
    lastScan,
    error,
    revision,
    addFolder: (path) => run(() => addMusicFolder(path)),
    removeFolder: (path) => run(() => removeMusicFolder(path)),
    rescan: () => run(rescanLibrary),
    rescanFull: () => run(rescanLibraryFull),
    analysis,
    analyze: async (trackIds) => {
      await analysisStart(trackIds);
      setAnalysis((a) => ({ ...a, running: true, progress: null }));
    },
    cancelAnalysis: () => analysisCancel().then(() => undefined),
    quality,
    checkQuality: async (trackIds) => {
      await qualityStart(trackIds);
      setQuality((q) => ({ ...q, running: true, progress: null }));
    },
    cancelQuality: () => qualityCancel().then(() => undefined),
    loudness,
    measureLoudness: async (trackIds) => {
      await loudnessStart(trackIds);
      setLoudness((l) => ({ ...l, running: true, progress: null }));
    },
    cancelLoudness: () => loudnessCancel().then(() => undefined),
  };
}
