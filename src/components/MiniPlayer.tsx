import { t } from "../i18n";
import { Maximize2, Music, Pin, PinOff, SkipBack, SkipForward, X } from "lucide-react";
import { useEffect, useState, type CSSProperties } from "react";
import { coverUrl } from "../lib/library";
import { closeMiniPlayer, miniOnTop, quitApp, setMiniOnTop } from "../lib/mini";
import { formatTime, nextTrack, previousTrack, seek, setVolume, togglePlay } from "../lib/player";
import { usePlayer } from "../lib/usePlayer";
import { ExplicitBadge } from "./ExplicitBadge";
import { displayLines, useStreamTitle } from "../lib/radio";
import { useCoverAccent } from "../lib/theme";
import { VinylIcon } from "./VinylIcon";

/**
 * The mini player window: cover, title, transport, progress and volume. The window has no frame;
 * it is moved by dragging any empty spot (`data-tauri-drag-region`).
 */
export function MiniPlayer() {
  const player = usePlayer();
  const track = player?.track ?? null;
  useCoverAccent(track?.cover);
  const playing = player?.status === "playing";
  const duration = player?.durationMs ?? 0;
  const [scrub, setScrub] = useState<number | null>(null);
  const position = scrub ?? player?.positionMs ?? 0;
  const [volume, setLocalVolume] = useState<number | null>(null);
  const shownVolume = volume ?? player?.volume ?? 0.8;
  const [onTop, setOnTop] = useState(false);

  useEffect(() => {
    miniOnTop().then(setOnTop, console.error);
    document.title = "BeSide";
    // Space plays/pauses here too (no text fields in this window).
    const onKey = (e: KeyboardEvent) => {
      if (e.code === "Space" && !(e.target instanceof HTMLInputElement)) {
        e.preventDefault();
        togglePlay();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const toggleOnTop = () => {
    const next = !onTop;
    setOnTop(next);
    setMiniOnTop(next).catch(console.error);
  };

  const commitScrub = () => {
    if (scrub !== null) seek(scrub);
    setScrub(null);
  };
  const progressPct = duration > 0 ? Math.min(100, (position / duration) * 100) : 0;
  const lines = displayLines(track, useStreamTitle(track), t.radio.live);

  return (
    <div className="mini" data-tauri-drag-region>
      <div className="mini-cover" data-tauri-drag-region>
        {track?.cover ? <img src={coverUrl(track.cover, "l")} alt="" draggable={false} data-tauri-drag-region /> : <Music size={28} />}
      </div>
      <div className="mini-main" data-tauri-drag-region>
        <div className="mini-head" data-tauri-drag-region>
          <div className="mini-text" data-tauri-drag-region>
            <div className="mini-title" title={lines.title ?? undefined} data-tauri-drag-region>
              {lines.title ?? t.player.nothing}
              <ExplicitBadge explicit={track?.explicit} />
            </div>
            <div className="mini-artist" title={lines.artist ?? undefined} data-tauri-drag-region>
              {lines.artist ?? "—"}
            </div>
          </div>
          <div className="mini-window-buttons">
            <button className={`icon-btn small${onTop ? " active" : ""}`} onClick={toggleOnTop} aria-pressed={onTop} title={onTop ? t.mini.unpin : t.mini.pin} aria-label={onTop ? t.mini.unpin : t.mini.pin}>
              {onTop ? <PinOff size={14} /> : <Pin size={14} />}
            </button>
            <button className="icon-btn small" onClick={() => closeMiniPlayer()} title={t.mini.back} aria-label={t.mini.back}>
              <Maximize2 size={14} />
            </button>
            <button className="icon-btn small" onClick={() => quitApp()} title={t.mini.quit} aria-label={t.mini.quit}>
              <X size={14} />
            </button>
          </div>
        </div>
        <div className="mini-progress">
          <span className="time">{formatTime(position)}</span>
          {track?.live ? (
            <>
              <span className="live-line" aria-hidden="true" />
              <span className="live-badge">{t.radio.live}</span>
            </>
          ) : (
          <>
          <input
            type="range"
            min={0}
            max={Math.max(duration, 1)}
            step={1000}
            value={position}
            disabled={!track}
            onChange={(e) => setScrub(Number(e.target.value))}
            onPointerUp={commitScrub}
            onKeyUp={commitScrub}
            onBlur={() => setScrub(null)}
            style={{ "--fill": `${progressPct}%` } as CSSProperties}
            aria-label={t.player.position}
          />
          <span className="time">{formatTime(duration)}</span>
          </>
          )}
        </div>
        <div className="mini-controls" data-tauri-drag-region>
          <button className="icon-btn" aria-label={t.player.previous} title={t.player.previous} onClick={previousTrack} disabled={!track}>
            <SkipBack size={16} />
          </button>
          <button className="play-btn" aria-label={playing ? t.player.pause : t.player.play} title={playing ? t.player.pauseHint : t.player.playHint} onClick={togglePlay} disabled={!player?.queueLen}>
            <VinylIcon playing={playing} />
          </button>
          <button className="icon-btn" aria-label={t.player.next} title={t.player.next} onClick={nextTrack} disabled={!track}>
            <SkipForward size={16} />
          </button>
          <input
            className="mini-volume"
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={player?.volumeFixed ? 1 : shownVolume}
            disabled={player?.volumeFixed}
            title={player?.volumeFixed ? t.quality.volumeFixed : undefined}
            onChange={(e) => {
              const v = Number(e.target.value);
              setLocalVolume(v);
              setVolume(v);
            }}
            style={{ "--fill": `${shownVolume * 100}%` } as CSSProperties}
            aria-label={t.player.volume}
          />
        </div>
      </div>
    </div>
  );
}
