import { Music, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { t } from "../i18n";
import type { DetailTab } from "../lib/dj";
import { coverUrl } from "../lib/library";
import { usePersistentState } from "../lib/persist";
import type { PlayableTrack } from "../lib/player";
import { formatWhen, getTrack, isLossless, type TrackRow } from "../lib/views";
import { ExplicitBadge } from "./ExplicitBadge";
import { QualitySection } from "./QualityInfo";
import { DjSection, LyricsSection, TAB_LABELS, trackFacts } from "./TrackDetail";
import { modalRoot } from "../lib/modal";

/** The details sit next to the cover already, so their tab (with the rest) comes last. */
const TABS: readonly DetailTab[] = ["lyrics", "dj", "details"];

interface Props {
  track: PlayableTrack;
  /** Changes whenever library data may have changed (scan, quality check, play counts). */
  revision: number;
  onClose: () => void;
}

/** Large view of the playing track, opened from the cover in the player bar. Follows track changes; the player bar stays usable. */
export function NowPlayingDialog({ track, revision, onClose }: Props) {
  const backdrop = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const [loaded, setLoaded] = useState<TrackRow | null>(null);
  const [tab, setTab] = usePersistentState<DetailTab>("ui.nowPlaying.tab", "lyrics", TABS);
  // Never show the previous track's details. Files from outside the library have none at all.
  const row = loaded?.id === track.id ? loaded : null;

  useEffect(() => {
    let alive = true;
    getTrack(track.id).then((r) => alive && setLoaded(r), console.error);
    return () => {
      alive = false;
    };
  }, [track.id, revision]);

  // Focus moves into the dialog and back to where it was.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    return () => before?.focus?.();
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // A dialog opened on top (lyrics search, spectrogram) closes first.
      const top = [...document.querySelectorAll(".modal-backdrop")].pop();
      if (top === backdrop.current && !document.querySelector("dialog[open]")) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const cover = track.cover ? coverUrl(track.cover) : null;
  return createPortal(
    <div className="modal-backdrop np-backdrop" ref={backdrop} onMouseDown={onClose}>
      <div
        className={`np-dialog${row ? "" : " basic"}`}
        ref={dialog}
        role="dialog"
        aria-label={t.player.nowPlaying}
        tabIndex={-1}
        onMouseDown={(e) => e.stopPropagation()}
      >
        {cover && <img className="np-glow" src={cover} alt="" aria-hidden="true" draggable={false} />}
        <button className="icon-btn np-close" aria-label={t.common.close} title={t.common.close} onClick={onClose}>
          <X size={18} />
        </button>
        <div className="np-scroll">
          <div className="np-head">
            <div className="np-cover">{cover ? <img src={cover} alt="" draggable={false} /> : <Music size={56} />}</div>
            <div className="np-info">
              <div className="np-eyebrow">{t.player.nowPlaying}</div>
              <h2>
                {track.title}
                <ExplicitBadge explicit={track.explicit} />
              </h2>
              <dl className="np-facts">
                {trackFacts(row ?? { ...track, genre: null, bitrate: null, year: null, bpm: null, musicalKey: null, camelot: null }).map(([k, v]) => (
                  <div key={k}>
                    <dt>{k}</dt>
                    <dd className={k === t.columns.quality && isLossless(track.format) ? "lossless-text" : undefined}>{v}</dd>
                  </div>
                ))}
              </dl>
              {row && (
                <div className="np-quality-section">
                  <QualitySection key={row.id} track={row} checked={row.qualityVerdict !== null || row.dr !== null} />
                </div>
              )}
            </div>
          </div>
          {row && (
            <>
              <div className="np-tabs" role="tablist">
                {TABS.map((id) => (
                  <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? "active" : ""} onClick={() => setTab(id)}>
                    {TAB_LABELS[id]}
                  </button>
                ))}
              </div>
              <div className={`np-panel tab-${tab}`} role="tabpanel" aria-label={TAB_LABELS[tab]}>
                {tab === "lyrics" ? <LyricsSection track={row} playing /> : tab === "dj" ? <DjSection track={row} /> : <MoreDetails track={row} />}
              </div>
            </>
          )}
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}

/** What does not fit next to the cover: comment, play count, date added and file. */
function MoreDetails({ track }: { track: TrackRow }) {
  const facts: [string, string][] = [
    [t.columns.comment, track.comment ?? "–"],
    [t.detail.played, track.playCount ? t.detail.playedText(track.playCount, formatWhen(track.lastPlayed)) : t.detail.never],
    [t.columns.added, formatWhen(track.addedAt)],
    [t.detail.file, track.path],
  ];
  return (
    <dl className="np-facts">
      {facts.map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  );
}
