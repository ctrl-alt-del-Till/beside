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
  /** BPM/key analysis: progress while it runs (null otherwise), last result, tracks still missing values. */
  analysis: { running: boolean; progress: AnalysisProgress | null; last: AnalysisSummary | null; missing: number | null };
  analyze: (trackIds?: number[]) => Promise<void>;
  cancelAnalysis: () => Promise<void>;
}

export function useLibrary(): LibraryState {
  const [status, setStatus] = useState<LibraryStatus | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [lastScan, setLastScan] = useState<ScanSummary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [analysis, setAnalysis] = useState<LibraryState["analysis"]>({ running: false, progress: null, last: null, missing: null });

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
        else setError(r.Err);
        setRevision((n) => n + 1);
        refresh();
        refreshAnalysis();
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
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [refresh, refreshAnalysis]);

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
  };
}
