import { Loader2 } from "lucide-react";
import { t } from "../i18n";
import type { AnalysisProgress } from "../lib/analysis";
import { formatCount, type ScanProgress } from "../lib/library";

interface Props {
  scanning: boolean;
  progress: ScanProgress | null;
  /** BPM/key analysis, shown when no scan runs. */
  analysing?: boolean;
  analysis?: AnalysisProgress | null;
  /** Sound quality check, shown when nothing else runs. */
  checking?: boolean;
  check?: AnalysisProgress | null;
  /** Loudness measurement, shown when nothing else runs. */
  measuring?: boolean;
  measure?: AnalysisProgress | null;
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
    case "remote":
      return t.scan.remote(formatCount(progress.done));
  }
}

export function analysisLabel(p: AnalysisProgress | null | undefined): string {
  return t.scan.analysing(formatCount(p?.done ?? 0), p ? formatCount(p.total) : "…");
}

export function ScanIndicator({ scanning, progress, analysing, analysis, checking, check, measuring, measure }: Props) {
  if (!scanning && !analysing && !checking && measuring) {
    const pct = measure && measure.total > 0 ? (measure.done / measure.total) * 100 : null;
    return <Indicator label={t.scan.measuringLoudness(formatCount(measure?.done ?? 0), measure ? formatCount(measure.total) : "…")} pct={pct} />;
  }
  if (!scanning && !analysing && checking) {
    const pct = check && check.total > 0 ? (check.done / check.total) * 100 : null;
    return <Indicator label={t.scan.checkingQuality(formatCount(check?.done ?? 0), check ? formatCount(check.total) : "…")} pct={pct} />;
  }
  if (!scanning && analysing) {
    const pct = analysis && analysis.total > 0 ? (analysis.done / analysis.total) * 100 : null;
    return <Indicator label={analysisLabel(analysis)} pct={pct} />;
  }
  if (!scanning) return null;
  const pct = (progress?.phase === "reading" || progress?.phase === "covers") && progress.total > 0 ? (progress.done / progress.total) * 100 : null;
  return <Indicator label={scanLabel(progress)} pct={pct} />;
}

function Indicator({ label, pct }: { label: string; pct: number | null }) {
  return (
    <div className="scan-indicator" role="status">
      <div className="scan-label">
        <Loader2 size={14} className="spin" />
        <span>{label}</span>
      </div>
      <div className={`scan-bar${pct === null ? " indeterminate" : ""}`}>
        <div style={{ width: pct === null ? undefined : `${pct}%` }} />
      </div>
    </div>
  );
}
