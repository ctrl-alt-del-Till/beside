import { Music, Pause, Play, SkipBack, SkipForward, Volume1, Volume2, VolumeX } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { coverUrl } from "../lib/library";
import {
  formatTime,
  nextTrack,
  previousTrack,
  seek,
  setVolume,
  togglePlay,
  type PlayerState,
} from "../lib/player";

interface Props {
  player: PlayerState | null;
}

export function PlayerBar({ player }: Props) {
  const track = player?.track ?? null;
  const playing = player?.status === "playing";
  const duration = player?.durationMs ?? 0;

  // While dragging, the slider shows the drag position instead of the live one.
  const [scrub, setScrub] = useState<number | null>(null);
  const position = scrub ?? player?.positionMs ?? 0;

  const [volume, setLocalVolume] = useState(player?.volume ?? 0.8);
  const volumeTouched = useRef(false);
  useEffect(() => {
    if (player && !volumeTouched.current) setLocalVolume(player.volume);
  }, [player?.volume]);

  const commitScrub = () => {
    if (scrub !== null) seek(scrub);
    setScrub(null);
  };

  const changeVolume = (v: number) => {
    volumeTouched.current = true;
    setLocalVolume(v);
    setVolume(v);
  };

  const VolumeIcon = volume === 0 ? VolumeX : volume < 0.5 ? Volume1 : Volume2;
  const progressPct = duration > 0 ? Math.min(100, (position / duration) * 100) : 0;

  return (
    <footer className="player">
      <div className="now-playing">
        <div className="cover-thumb">
          {track?.cover ? <img src={coverUrl(track.cover, "s")} alt="" draggable={false} /> : <Music size={20} />}
        </div>
        <div className="now-playing-text">
          {player?.error && !track ? (
            <div className="np-title error-text" title={player.error}>
              {player.error}
            </div>
          ) : (
            <>
              <div className="np-title" title={track?.title}>
                {track?.title ?? "Nichts wird abgespielt"}
              </div>
              <div className="np-artist" title={track?.artist}>
                {track ? track.artist : "—"}
              </div>
            </>
          )}
        </div>
      </div>

      <div className="transport">
        <div className="transport-buttons">
          <button className="icon-btn" aria-label="Zurück" title="Zurück" onClick={previousTrack} disabled={!track}>
            <SkipBack size={18} />
          </button>
          <button
            className="play-btn"
            aria-label={playing ? "Pause" : "Abspielen"}
            title={playing ? "Pause (Leertaste)" : "Abspielen (Leertaste)"}
            onClick={togglePlay}
            disabled={!player?.queueLen}
          >
            {playing ? <Pause size={18} /> : <Play size={18} />}
          </button>
          <button className="icon-btn" aria-label="Weiter" title="Weiter" onClick={nextTrack} disabled={!track}>
            <SkipForward size={18} />
          </button>
        </div>
        <div className="progress">
          <span className="time">{formatTime(position)}</span>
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
            aria-label="Position"
          />
          <span className="time">{formatTime(duration)}</span>
        </div>
      </div>

      <div className="volume">
        <button
          className="icon-btn"
          aria-label={volume === 0 ? "Ton an" : "Stumm"}
          onClick={() => changeVolume(volume === 0 ? 0.8 : 0)}
        >
          <VolumeIcon size={18} />
        </button>
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={volume}
          onChange={(e) => changeVolume(Number(e.target.value))}
          style={{ "--fill": `${volume * 100}%` } as CSSProperties}
          aria-label="Lautstärke"
        />
      </div>
    </footer>
  );
}
