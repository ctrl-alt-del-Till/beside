import { Loader2 } from "lucide-react";
import { t } from "../i18n";
import { formatCount, type ScanProgress } from "../lib/library";

interface Props {
  scanning: boolean;
  progress: ScanProgress | null;
}

export function scanLabel(progress: ScanProgress | null): string {
  if (!progress) return t.scan.checking;
  switch (progress.phase) {
    case "discovering":
      return t.scan.discovering(formatCount(progress.done));
    case "reading":
      return t.scan.reading(formatCount(progress.done), formatCount(progress.total));
    case "finishing":
      return t.scan.finishing;
    case "covers":
      return t.scan.covers(formatCount(progress.done), formatCount(progress.total));
  }
}

export function ScanIndicator({ scanning, progress }: Props) {
  if (!scanning) return null;
  const pct = (progress?.phase === "reading" || progress?.phase === "covers") && progress.total > 0 ? (progress.done / progress.total) * 100 : null;
  return (
    <div className="scan-indicator" role="status">
      <div className="scan-label">
        <Loader2 size={14} className="spin" />
        <span>{scanLabel(progress)}</span>
      </div>
      <div className={`scan-bar${pct === null ? " indeterminate" : ""}`}>
        <div style={{ width: pct === null ? undefined : `${pct}%` }} />
      </div>
    </div>
  );
}
