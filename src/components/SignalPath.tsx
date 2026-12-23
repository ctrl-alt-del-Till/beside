import { locale, t } from "../i18n";
import { Check, Info } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { PlayableTrack, SignalPath as Path } from "../lib/player";
import { dsdLabel, isDsd, isHiRes, isLossless } from "../lib/views";
import { errorText } from "../lib/errors";

const khz = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
const rate = (hz: number) => `${khz.format(hz / 1000)} kHz`;
const db = new Intl.NumberFormat(locale, { maximumFractionDigits: 1, signDisplay: "always" });

/** "24/96" style short quality, e.g. for the player bar. */
function shortQuality(track: PlayableTrack): string {
  if (isDsd(track.format)) return `${track.format} ${dsdLabel(track.sampleRate)}`;
  if (!isLossless(track.format) || !track.sampleRate) return track.format;
  const bits = track.bitDepth ? `${track.bitDepth}/` : "";
  return `${track.format} ${bits}${khz.format(track.sampleRate / 1000)}`;
}

/** Quality badge of the playing track; a click shows what happens to the sound on its way. */
export function SignalPathButton({ track, signal }: { track: PlayableTrack; signal: Path | null }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    const key = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", key);
    };
  }, [open]);

  const hiRes = isHiRes(track);
  return (
    <div className="signal" ref={box}>
      <button className={`np-quality${hiRes ? " hires" : ""}`} onClick={() => setOpen(!open)} title={t.quality.signalPath} aria-expanded={open}>
        {shortQuality(track)}
        {hiRes && <span className="hires-badge">{t.quality.hiRes}</span>}
      </button>
      {open && (
        <div className="signal-pop" role="dialog" aria-label={t.quality.signalPath}>
          <h3>{t.quality.signalPath}</h3>
          {signal ? <Steps s={signal} /> : <p className="muted">{t.player.nothing}</p>}
        </div>
      )}
    </div>
  );
}

function Steps({ s }: { s: Path }) {
  const changes: string[] = [];
  if (s.dop) changes.push(t.quality.dopStep);
  if (s.dsdPcmRate) changes.push(t.quality.dsdToPcm(rate(s.dsdPcmRate)));
  const pcmRate = s.dsdPcmRate ?? s.sourceRate;
  if (s.resampled && pcmRate) changes.push(t.quality.resampled(rate(pcmRate), rate(s.outputRate)));
  if (s.replayGainDb !== null) changes.push(t.quality.replayGain(db.format(s.replayGainDb), s.replayGainMeasured));
  if (s.eq) changes.push(t.quality.eq);
  if (s.attenuated) changes.push(t.quality.volume);
  const source = s.dsdPcmRate
    ? [s.format, dsdLabel(s.sourceRate), s.sourceRate ? `${khz.format(s.sourceRate / 1_000_000)} MHz` : null].filter(Boolean).join(" · ")
    : [s.format, s.sourceBits ? `${s.sourceBits} bit` : null, s.sourceRate ? rate(s.sourceRate) : null].filter(Boolean).join(" · ");
  return (
    <>
      <div className="signal-step">
        <span className="signal-label">{t.quality.source}</span>
        <span>{source}</span>
      </div>
      {changes.map((c) => (
        <div key={c} className="signal-step change">
          <span className="signal-label">↓</span>
          <span>{c}</span>
        </div>
      ))}
      <div className="signal-step">
        <span className="signal-label">{t.quality.device}</span>
        <span>
          {s.device}
          <small>
            {rate(s.outputRate)} · {t.quality.channels(s.outputChannels)} · {s.outputFormat}
          </small>
        </span>
      </div>
      <p className={`signal-verdict${s.bitPerfect || !changes.length ? " clean" : ""}`}>
        {s.bitPerfect || !changes.length ? <Check size={14} /> : <Info size={14} />}
        {s.bitPerfect ? t.quality.bitPerfect : changes.length ? t.quality.changed : t.quality.untouched}
      </p>
      {s.exclusiveError && <p className="signal-note error-text">{t.quality.fallback(errorText(s.exclusiveError))}</p>}
      <p className="muted signal-note">{s.exclusive ? t.quality.exclusiveNote : t.quality.sharedNote}</p>
    </>
  );
}
