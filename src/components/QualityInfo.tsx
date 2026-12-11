import { locale, t } from "../i18n";
import { AlertTriangle, CheckCircle2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useApp } from "../lib/app";
import { errorText } from "../lib/errors";
import { drClass, isSuspicious, qualityStart, spectrogram, type Spectrogram } from "../lib/quality";
import type { TrackRow } from "../lib/views";

const khzFmt = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
const khz = (hz: number) => `${khzFmt.format(hz / 1000)} kHz`;

/** Text for a track's check result. */
export function verdictText(tr: Pick<TrackRow, "qualityVerdict" | "qualityCutoff">): string {
  const cut = tr.qualityCutoff ? khz(tr.qualityCutoff) : "?";
  switch (tr.qualityVerdict) {
    case "ok":
      return t.quality.verdicts.ok;
    case "lossy":
      return t.quality.verdicts.lossy(cut);
    case "upsampled":
      return t.quality.verdicts.upsampled(cut);
    case "padded":
      return t.quality.verdicts.padded;
    case "na":
      return t.quality.verdicts.na;
    default:
      return t.quality.verdicts.unreadable;
  }
}

/** DR value as a small coloured badge. */
export function DrBadge({ dr, title }: { dr: number; title?: string }) {
  return (
    <span className={`dr-badge ${drClass(dr)}`} title={title ?? t.quality.drHint}>
      DR {dr}
    </span>
  );
}

/** "Sound quality" block of the detail panel. */
export function QualitySection({ track, checked }: { track: TrackRow; checked: boolean }) {
  const app = useApp();
  const [showSpectrum, setShowSpectrum] = useState(false);
  const suspicious = isSuspicious(track.qualityVerdict);
  return (
    <>
      <div className="track-detail-label">{t.quality.title}</div>
      {checked ? (
        <div className="quality-info">
          <div className="quality-line">
            {track.dr !== null && <DrBadge dr={track.dr} />}
            <span className={suspicious ? "quality-warn" : "quality-ok"}>
              {suspicious ? <AlertTriangle size={14} /> : <CheckCircle2 size={14} />}
              {verdictText(track)}
            </span>
          </div>
          {track.qualityVerdict === "na" && track.qualityCutoff && <div className="muted">{t.quality.bandwidth(khz(track.qualityCutoff))}</div>}
        </div>
      ) : (
        <div className="quality-info muted">
          {t.quality.notChecked} ·{" "}
          <button
            className="link-btn"
            onClick={() => qualityStart([track.id]).then(() => app.toast(t.menu.checkQualityStarted), (e) => app.toast(errorText(e)))}
          >
            {t.quality.checkNow}
          </button>
        </div>
      )}
      <button className="btn small-btn quality-spectrum-btn" onClick={() => setShowSpectrum(true)}>
        {t.quality.showSpectrogram}
      </button>
      {showSpectrum && <SpectrogramDialog track={track} onClose={() => setShowSpectrum(false)} />}
    </>
  );
}

/** Colour map: dark blue → purple → orange → yellow (like common spectrum tools). */
function colour(v: number): [number, number, number] {
  const stops: [number, number, number, number][] = [
    [0, 10, 10, 20],
    [0.35, 40, 20, 90],
    [0.55, 140, 30, 120],
    [0.75, 230, 90, 40],
    [0.9, 250, 190, 60],
    [1, 255, 255, 220],
  ];
  for (let i = 1; i < stops.length; i++) {
    const [p1, r1, g1, b1] = stops[i];
    const [p0, r0, g0, b0] = stops[i - 1];
    if (v <= p1) {
      const f = (v - p0) / (p1 - p0);
      return [r0 + (r1 - r0) * f, g0 + (g1 - g0) * f, b0 + (b1 - b0) * f];
    }
  }
  return [255, 255, 220];
}

function SpectrogramDialog({ track, onClose }: { track: TrackRow; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [data, setData] = useState<Spectrogram | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    ref.current?.showModal();
    spectrogram(track.id).then(setData, (e) => setError(errorText(e)));
  }, [track.id]);

  useEffect(() => {
    const c = canvas.current;
    if (!data || !c) return;
    c.width = data.cols;
    c.height = data.rows;
    const ctx = c.getContext("2d");
    if (!ctx) return;
    const img = ctx.createImageData(data.cols, data.rows);
    for (let i = 0; i < data.data.length; i++) {
      const [r, g, b] = colour(data.data[i] / 255);
      img.data[i * 4] = r;
      img.data[i * 4 + 1] = g;
      img.data[i * 4 + 2] = b;
      img.data[i * 4 + 3] = 255;
    }
    ctx.putImageData(img, 0, 0);
  }, [data]);

  const nyquist = data ? data.sampleRate / 2 : 0;
  // Frequency marks every 5 kHz (every 10 kHz above 50 kHz).
  const marks = data ? Array.from({ length: Math.floor(nyquist / (nyquist > 50000 ? 10000 : 5000)) }, (_, i) => (i + 1) * (nyquist > 50000 ? 10000 : 5000)) : [];

  return (
    <dialog ref={ref} className="dialog spectrogram-dialog" onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="dialog-header">
        <h2>
          {t.quality.spectrogram} · <span className="muted">{track.title}</span>
        </h2>
        <button className="icon-btn" onClick={onClose} aria-label={t.common.close}>
          <X size={18} />
        </button>
      </div>
      <section className="settings-section">
        <div className="spectrogram-wrap">
          <div className="spectrogram-axis" aria-hidden="true">
            {marks.map((f) => (
              <span key={f} style={{ bottom: `${(f / nyquist) * 100}%` }}>
                {khzFmt.format(f / 1000)}k
              </span>
            ))}
          </div>
          <div className="spectrogram-plot">
            {!data && !error && <div className="spectrogram-wait muted">{t.quality.computing}</div>}
            {error && <div className="spectrogram-wait error">{error}</div>}
            <canvas ref={canvas} className={data ? "" : "hidden"} />
            {data && track.qualityCutoff && isSuspicious(track.qualityVerdict) && (
              <div className="spectrogram-cut" style={{ bottom: `${(track.qualityCutoff / nyquist) * 100}%` }} title={verdictText(track)} />
            )}
          </div>
        </div>
        <p className="muted spectrogram-hint">{t.quality.spectrogramHint}</p>
      </section>
    </dialog>
  );
}
