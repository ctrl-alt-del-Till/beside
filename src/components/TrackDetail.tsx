import { formatKey } from "../lib/keys";
import { locale, t } from "../i18n";
import { errorText } from "../lib/errors";
import { Check, ListPlus, PanelRightClose } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useApp } from "../lib/app";
import { DETAIL_TABS, matchingTracks, type DetailTab, type Match } from "../lib/dj";
import { currentLine, getLyrics, LYRICS_SAVED_EVENT, type TrackLyrics } from "../lib/lyrics";
import { enqueue, formatTime, onPlayerPosition, playTracks, seek } from "../lib/player";
import { useQueueContext } from "../lib/useQueue";
import { formatWhen, getTrackCredits, isLossless, qualityText, type CreditRole, type TrackCredits, type TrackRow } from "../lib/views";
import { QualitySection } from "./QualityInfo";

export const TAB_LABELS: Record<DetailTab, string> = { details: t.detail.details, lyrics: t.detail.lyrics, dj: t.detail.dj };

type FactSource = Pick<
  TrackRow,
  "artist" | "album" | "durationMs" | "genre" | "format" | "bitrate" | "sampleRate" | "bitDepth" | "year" | "bpm" | "musicalKey" | "camelot"
>;

/** The main facts as label/value pairs, shared by the detail panel and the now playing dialog. */
export function trackFacts(track: FactSource): [string, string][] {
  const facts: [string, string][] = [
    [t.columns.artist, track.artist],
    [t.columns.album, track.album || "–"],
    [t.columns.duration, formatTime(track.durationMs)],
    [t.columns.genre, track.genre ?? "–"],
    [t.columns.quality, [track.format, qualityText(track), track.bitDepth && track.bitDepth > 1 ? `${track.bitDepth} bit` : ""].filter(Boolean).join(" · ")],
  ];
  if (track.year) facts.push([t.columns.year, String(track.year)]);
  if (track.bpm) facts.push([t.columns.bpm, String(Math.round(track.bpm))]);
  if (track.musicalKey) facts.push([t.columns.key, formatKey(track)]);
  return facts;
}

interface Props {
  track: TrackRow;
  playing: boolean;
  onClose: () => void;
  tab: DetailTab;
  onTab: (tab: DetailTab) => void;
  /** Sets the danceability by hand (null: back to the estimate). */
  onDance?: (value: number | null) => void;
}

export function TrackDetail({ track, playing, onClose, tab, onTab, onDance }: Props) {
  const facts = trackFacts(track);
  if (track.danceability !== null)
    facts.push([t.columns.dance, track.danceabilityManual ? `${track.danceability} · ${t.detail.danceManual}` : String(track.danceability)]);
  facts.push([t.detail.played, track.playCount ? t.detail.playedText(track.playCount, formatWhen(track.lastPlayed)) : t.detail.never]);
  if (track.skipCount) facts.push([t.detail.skipped, t.detail.skippedText(track.skipCount)]);
  facts.push([t.columns.added, formatWhen(track.addedAt)]);
  return (
    <aside className={`track-detail tab-${tab}`} aria-label={t.detail.label}>
      <div className="track-detail-head">
        <div className="detail-tabs" role="tablist">
          {DETAIL_TABS.map((id) => (
            <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? "active" : ""} onClick={() => onTab(id)}>
              {TAB_LABELS[id]}
            </button>
          ))}
        </div>
        <button className="icon-btn small" aria-label={t.detail.hide} title={t.detail.hideShort} onClick={onClose}>
          <PanelRightClose size={16} />
        </button>
      </div>
      <div className="track-detail-title">{track.title}</div>
      {tab === "lyrics" ? (
        <LyricsSection track={track} playing={playing} />
      ) : tab === "dj" ? (
        <DjSection track={track} onDance={onDance} />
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
      <CreditsSection track={track} />
      <div className="track-detail-label">{t.columns.comment}</div>
      <div className={`track-detail-comment${track.comment ? "" : " empty"}`}>
        {track.comment ?? t.detail.noComment}
      </div>
      <QualitySection track={track} checked={track.qualityVerdict !== null || track.dr !== null} />
      <div className="track-detail-label">{t.detail.file}</div>
      <div className="track-detail-path">{track.path}</div>
        </>
      )}
    </aside>
  );
}

/** Composer and other credits from the tags; nothing if the tags have none. */
export function CreditsSection({ track }: { track: TrackRow }) {
  const [credits, setCredits] = useState<TrackCredits | null>(null);
  useEffect(() => {
    let alive = true;
    setCredits(null);
    getTrackCredits(track.id).then((c) => alive && setCredits(c), console.error);
    return () => {
      alive = false;
    };
  }, [track]);
  if (!credits || (!credits.composer && credits.credits.length === 0)) return null;
  // Names of one role together, roles in the order the backend gives them.
  const byRole = new Map<CreditRole, string[]>();
  for (const c of credits.credits) byRole.set(c.role, [...(byRole.get(c.role) ?? []), c.name]);
  return (
    <>
      <div className="track-detail-label">{t.credits.title}</div>
      <dl className="credits">
        {credits.composer && (
          <div>
            <dt>{t.credits.composer}</dt>
            <dd>{credits.composer}</dd>
          </div>
        )}
        {[...byRole].map(([role, names]) => (
          <div key={role}>
            <dt>{t.credits.roles[role] ?? role}</dt>
            <dd>{names.join(", ")}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}

const LIMIT = 100;
const pct = new Intl.NumberFormat(locale, { maximumFractionDigits: 1, signDisplay: "exceptZero" });
const RELATION: Record<string, string> = { same: t.detail.djSame, adjacent: t.detail.djAdjacent, relative: t.detail.djRelative };

/** Danceability as a number field: Enter or leaving it saves, empty goes back to the estimate. */
function DanceEditor({ track, onDance }: { track: TrackRow; onDance: (value: number | null) => void }) {
  const current = track.danceability === null ? "" : String(track.danceability);
  const [text, setText] = useState(current);
  useEffect(() => setText(current), [current, track.id]);

  const commit = () => {
    const trimmed = text.trim();
    const n = trimmed === "" ? null : Math.round(Number(trimmed));
    if (n !== null && !Number.isFinite(n)) return setText(current);
    const value = n === null ? null : Math.min(100, Math.max(0, n));
    if (value === null ? !track.danceabilityManual : value === track.danceability && track.danceabilityManual) return setText(current);
    onDance(value);
  };

  return (
    <div className="dance-edit">
      <label className="track-detail-label" htmlFor={`dance-${track.id}`}>
        {t.columns.dance}
      </label>
      <div className="dance-edit-row">
        <input
          id={`dance-${track.id}`}
          className="dance-input"
          type="number"
          min={0}
          max={100}
          inputMode="numeric"
          value={text}
          placeholder="–"
          title={t.detail.danceHint}
          onChange={(e) => setText(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            else if (e.key === "Escape") {
              setText(current);
              e.stopPropagation();
            }
          }}
        />
        <span className="dance-source">{track.danceabilityManual ? t.detail.danceManual : track.danceability !== null ? t.detail.danceEstimated : ""}</span>
        {track.danceabilityManual && (
          <button className="link-btn" onClick={() => onDance(null)}>
            {t.detail.danceReset}
          </button>
        )}
      </div>
    </div>
  );
}

/** Tracks that mix with this one: compatible key and tempo. With `onDance` the danceability can be set by hand. */
export function DjSection({ track, onDance }: { track: TrackRow; onDance?: (value: number | null) => void }) {
  const app = useApp();
  const queue = useQueueContext();
  const [matches, setMatches] = useState<Match[] | null>(null);
  const hasBasis = Boolean(track.camelot || (track.bpm && track.bpm > 0));

  useEffect(() => {
    let alive = true;
    setMatches(null);
    if (hasBasis) matchingTracks(track.id).then((m) => alive && setMatches(m), (e) => app.toast(errorText(e)));
    return () => {
      alive = false;
    };
    // `app` changes identity on every render of the app; the track decides.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [track.id, track.camelot, track.bpm, hasBasis]);

  const basis = [
    track.camelot && formatKey(track),
    track.bpm && `${Math.round(track.bpm)} BPM`,
    !onDance && track.danceability !== null && t.detail.djDance(track.danceability),
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <>
      {basis && <div className="dj-basis">{basis}</div>}
      {onDance && <DanceEditor track={track} onDance={onDance} />}
      <div className="track-detail-label dj-rule">{t.detail.djRule}</div>
      {!hasBasis && <div className="track-detail-comment empty">{t.detail.djNothing}</div>}
      {matches && matches.length === 0 && <div className="track-detail-comment empty">{t.detail.djEmpty}</div>}
      {matches && matches.length > 0 && (
        <>
          <div className="track-detail-label">{t.detail.djCount(matches.length, matches.length >= LIMIT)}</div>
          <ul className="dj-list">
            {matches.map((m) => (
              <li key={m.track.id} className="dj-item">
                <button className="dj-play" onClick={() => playTracks([m.track.id], 0)} title={t.menu.playItem(m.track.title)}>
                  <span className="dj-title">{m.track.title}</span>
                  <span className="dj-artist">{m.track.artist}</span>
                </button>
                <div className="dj-meta">
                  {m.track.camelot && <span className={`dj-key${m.relation === "same" ? " same" : ""}`} title={m.relation ? RELATION[m.relation] : undefined}>{formatKey(m.track)}</span>}
                  {m.track.bpm !== null && (
                    <span className="dj-bpm" title={m.tempo === 2 ? t.detail.djHalf : m.tempo === 0.5 ? t.detail.djDouble : undefined}>
                      {Math.round(m.track.bpm)} BPM
                      {m.tempo === 2 ? " · ½×" : m.tempo === 0.5 ? " · 2×" : ""}
                      {m.bpmDiff !== null && Math.abs(m.bpmDiff) >= 0.05 ? ` · ${pct.format(m.bpmDiff)} %` : ""}
                    </span>
                  )}
                </div>
                {queue?.upcoming.has(m.track.id) ? (
                  <button className="icon-btn small dj-enqueue queued" aria-label={`${m.track.title}: ${t.queue.queued}`} title={t.queue.queued} onClick={() => queue.setOpen(true)}>
                    <Check size={15} />
                  </button>
                ) : (
                  <button className="icon-btn small dj-enqueue" aria-label={`${m.track.title}: ${t.menu.enqueue}`} title={t.menu.enqueue} onClick={() => enqueue([m.track.id])}>
                    <ListPlus size={15} />
                  </button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  );
}

/** Lyrics from the file. Synced lyrics follow the playback and jump there on click. */
export function LyricsSection({ track, playing }: { track: TrackRow; playing: boolean }) {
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
              {i === current && l.words?.length
                ? l.words.map((w, k) => (
                    <span key={k} className={w.timeMs <= positionMs ? "sung" : undefined}>
                      {w.text}
                    </span>
                  ))
                : l.text || "♪"}
            </button>
          ))}
        </div>
      ) : (
        hasText && <div className="lyrics-box">{lyrics.plain}</div>
      )}
    </>
  );
}
