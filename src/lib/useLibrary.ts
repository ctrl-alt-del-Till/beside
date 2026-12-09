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
}

export function useLibrary(): LibraryState {
  const [status, setStatus] = useState<LibraryStatus | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [lastScan, setLastScan] = useState<ScanSummary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);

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
      }),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [refresh]);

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
  };
}
