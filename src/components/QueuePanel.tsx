import { ListMusic, Music, Sparkles, X } from "lucide-react";
import { useEffect, useState } from "react";
import { t } from "../i18n";
import { ExplicitBadge } from "./ExplicitBadge";
import { coverUrl } from "../lib/library";
import { AUTOMIX_EVENT, formatTime, getAutomix, jumpTo, setAutomix, type PlayableTrack } from "../lib/player";
import { formatLongDuration } from "../lib/views";
import type { QueueState } from "../lib/useQueue";

/** Side panel with the current track and what comes next. Click jumps there. */
export function QueuePanel({ queue }: { queue: QueueState }) {
  const { tracks, index, setOpen } = queue;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setOpen]);

  const start = index === null ? 0 : index + 1;
  const current = index !== null ? tracks[index] : undefined;
  const next = tracks.slice(start);
  const nextMs = next.reduce((sum, tr) => sum + tr.durationMs, 0);
  const [automix, setAutomixState] = useAutomix();

  return (
    <aside className="queue-panel" aria-label={t.queue.title}>
      <div className="queue-head">
        <h2>
          <ListMusic size={18} /> {t.queue.title}
        </h2>
        <button
          className={`automix-toggle${automix ? " on" : ""}`}
          aria-pressed={automix}
          title={t.automix.hint}
          onClick={() => setAutomixState(!automix)}
        >
          <Sparkles size={14} /> {t.automix.label}
        </button>
        <button className="icon-btn small" aria-label={t.common.close} title={t.common.close} onClick={() => setOpen(false)}>
          <X size={16} />
        </button>
      </div>
      <div className="queue-body">
        {current && (
          <>
            <div className="queue-label">{t.queue.now}</div>
            <QueueItem track={current} current onClick={() => {}} />
          </>
        )}
        <div className="queue-label">
          {t.queue.next}
          {next.length > 0 && <span className="queue-sum">{t.queue.summary(next.length, formatLongDuration(nextMs))}</span>}
        </div>
        {next.length === 0 ? (
          <p className="queue-empty">{automix && current ? t.automix.soon : t.queue.empty}</p>
        ) : (
          <ol className="queue-list">
            {next.map((tr, i) => (
              <li key={`${start + i}-${tr.id}`}>
                <QueueItem track={tr} onClick={() => jumpTo(start + i)} />
              </li>
            ))}
          </ol>
        )}
      </div>
    </aside>
  );
}

function QueueItem({ track, current, onClick }: { track: PlayableTrack; current?: boolean; onClick: () => void }) {
  return (
    <button
      className={`queue-item${current ? " current" : ""}`}
      onClick={onClick}
      disabled={current}
      title={current ? undefined : t.menu.playItem(track.title)}
    >
      <span className="queue-cover">{track.cover ? <img src={coverUrl(track.cover, "s")} alt="" draggable={false} /> : <Music size={14} />}</span>
      <span className="queue-text">
        <span className="queue-title">
          {track.title}
          <ExplicitBadge explicit={track.explicit} />
        </span>
        <span className="queue-artist">
          {track.automix && <span className="automix-tag" title={t.automix.tagHint}>{t.automix.label}</span>}
          {track.artist}
        </span>
      </span>
      <span className="queue-time">{formatTime(track.durationMs)}</span>
    </button>
  );
}

/** AutoMix on/off, shared by the queue panel and the settings. */
export function useAutomix(): [boolean, (on: boolean) => void] {
  const [on, setOn] = useState(false);
  useEffect(() => {
    getAutomix().then(setOn, console.error);
    const onChange = (e: Event) => setOn((e as CustomEvent<boolean>).detail);
    window.addEventListener(AUTOMIX_EVENT, onChange);
    return () => window.removeEventListener(AUTOMIX_EVENT, onChange);
  }, []);
  const set = (value: boolean) => {
    setOn(value);
    window.dispatchEvent(new CustomEvent(AUTOMIX_EVENT, { detail: value }));
    setAutomix(value).catch(console.error);
  };
  return [on, set];
}
