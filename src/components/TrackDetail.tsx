import { t } from "../i18n";
import { PanelRightClose } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useApp } from "../lib/app";
import { currentLine, getLyrics, LYRICS_SAVED_EVENT, type TrackLyrics } from "../lib/lyrics";
import { formatTime, onPlayerPosition, seek } from "../lib/player";
import { usePersistentState } from "../lib/persist";
import { formatWhen, isLossless, qualityText, type TrackRow } from "../lib/views";

const TABS = ["details", "lyrics"] as const;

export function TrackDetail({ track, playing, onClose }: { track: TrackRow; playing: boolean; onClose: () => void }) {
  const [tab, setTab] = usePersistentState("ui.detail.tab", "details", TABS);
  const facts: [string, string][] = [
    [t.columns.artist, track.artist],
    [t.columns.album, track.album || "–"],
    [t.columns.duration, formatTime(track.durationMs)],
    [t.columns.genre, track.genre ?? "–"],
    [t.columns.quality, [track.format, qualityText(track), track.bitDepth ? `${track.bitDepth} bit` : ""].filter(Boolean).join(" · ")],
  ];
  if (track.year) facts.push([t.columns.year, String(track.year)]);
  if (track.bpm) facts.push([t.columns.bpm, String(Math.round(track.bpm))]);
  if (track.musicalKey) facts.push([t.columns.key, track.musicalKey]);
  facts.push([t.detail.played, track.playCount ? t.detail.playedText(track.playCount, formatWhen(track.lastPlayed)) : t.detail.never]);
  facts.push([t.columns.added, formatWhen(track.addedAt)]);
  return (
    <aside className={`track-detail tab-${tab}`} aria-label={t.detail.label}>
      <div className="track-detail-head">
        <div className="detail-tabs" role="tablist">
          <button role="tab" aria-selected={tab === "details"} className={tab === "details" ? "active" : ""} onClick={() => setTab("details")}>
            {t.detail.details}
          </button>
          <button role="tab" aria-selected={tab === "lyrics"} className={tab === "lyrics" ? "active" : ""} onClick={() => setTab("lyrics")}>
            {t.detail.lyrics}
          </button>
        </div>
        <button className="icon-btn small" aria-label={t.detail.hide} title={t.detail.hideShort} onClick={onClose}>
          <PanelRightClose size={16} />
        </button>
      </div>
      <div className="track-detail-title">{track.title}</div>
      {tab === "lyrics" ? (
        <LyricsSection track={track} playing={playing} />
      ) : (
        <>
      <dl>
        {facts.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd className={k === t.columns.quality && isLossless(track.format) ? "lossless-text" : undefined}>{v}</dd>
          </div>
        ))}
      </dl>
      <div className="track-detail-label">{t.columns.comment}</div>
      <div className={`track-detail-comment${track.comment ? "" : " empty"}`}>
        {track.comment ?? t.detail.noComment}
      </div>
      <div className="track-detail-label">{t.detail.file}</div>
      <div className="track-detail-path">{track.path}</div>
        </>
      )}
    </aside>
  );
}

/** Lyrics from the file. Synced lyrics follow the playback and jump there on click. */
function LyricsSection({ track, playing }: { track: TrackRow; playing: boolean }) {
  const app = useApp();
  const [lyrics, setLyrics] = useState<TrackLyrics | null>(null);
  const [positionMs, setPositionMs] = useState(-1);
  const boxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let alive = true;
    const load = () => getLyrics(track.id).then((l) => alive && setLyrics(l), console.error);
    setLyrics(null);
    load();
    window.addEventListener(LYRICS_SAVED_EVENT, load);
    return () => {
      alive = false;
      window.removeEventListener(LYRICS_SAVED_EVENT, load);
    };
  }, [track.id]);

  const synced = playing && (lyrics?.lines.length ?? 0) > 0;
  useEffect(() => {
    setPositionMs(-1);
    if (!synced) return;
    const un = onPlayerPosition(setPositionMs);
    return () => {
      un.then((f) => f());
    };
  }, [synced]);

  const current = synced && lyrics ? currentLine(lyrics.lines, positionMs) : -1;

  // Keep the current line in the middle of the lyrics box (without scrolling the page).
  useEffect(() => {
    const box = boxRef.current;
    const el = current >= 0 ? (box?.children[current] as HTMLElement | undefined) : undefined;
    if (box && el) box.scrollTo({ top: el.offsetTop - box.clientHeight / 2 + el.clientHeight / 2, behavior: "smooth" });
  }, [current]);

  if (!lyrics) return null;
  const hasText = lyrics.plain || lyrics.lines.length > 0;
  return (
    <>
      {lyrics.lines.length > 0 && (
        <div className="track-detail-label">
          <span className="lyrics-tag">{t.lyrics.synced}</span>
          {!playing && t.detail.syncedWhenPlaying}
        </div>
      )}
      {!hasText && (
        <div className="track-detail-comment empty">
          {t.detail.noLyrics}{" "}
          <button className="link-btn" onClick={() => app.findLyrics([track])}>
            {t.detail.search}
          </button>
        </div>
      )}
      {synced && lyrics.lines.length > 0 ? (
        <div className="lyrics-box synced" ref={boxRef}>
          {lyrics.lines.map((l, i) => (
            <button
              key={i}
              className={`lyrics-line${i === current ? " current" : ""}${i < current ? " past" : ""}`}
              onClick={() => seek(l.timeMs)}
              title={t.detail.jumpTo(formatTime(l.timeMs))}
            >
              {l.text || "♪"}
            </button>
          ))}
        </div>
      ) : (
        hasText && <div className="lyrics-box">{lyrics.plain}</div>
      )}
    </>
  );
}
