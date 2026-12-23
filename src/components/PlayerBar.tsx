import { errorText } from "../lib/errors";
import { t } from "../i18n";
import { ExplicitBadge } from "./ExplicitBadge";
import { ListMusic, Music, PictureInPicture2, SkipBack, SkipForward, SlidersVertical, Volume1, Volume2, VolumeX } from "lucide-react";
import { EqualizerDialog } from "./EqualizerDialog";
import { SignalPathButton } from "./SignalPath";
import { openMiniPlayer } from "../lib/mini";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { coverUrl } from "../lib/library";
import { useCoverAccent } from "../lib/theme";
import { Spectrum } from "./Spectrum";
import { StarRating } from "./Stars";
import { useApp } from "../lib/app";
import { getTrack, onRated, rateTrack } from "../lib/views";
import { VinylIcon } from "./VinylIcon";
import { displayLines, useStreamTitle } from "../lib/radio";
import { endDrag, startDrag } from "../lib/dnd";
import { Menu } from "./Menu";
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
  queueOpen: boolean;
  onToggleQueue: () => void;
  infoOpen: boolean;
  onToggleInfo: () => void;
  /** Back to what is playing: its album (or the radio view). */
  onGoToPlaying: () => void;
  onOpenArtist: (name: string) => void;
}

export function PlayerBar({ player, queueOpen, onToggleQueue, infoOpen, onToggleInfo, onGoToPlaying, onOpenArtist }: Props) {
  const track = player?.track ?? null;
  const playing = player?.status === "playing";
  const duration = player?.durationMs ?? 0;
  const [eqOpen, setEqOpen] = useState(false);

  // While dragging, the slider shows the drag position instead of the live one.
  const [scrub, setScrub] = useState<number | null>(null);
  const position = scrub ?? player?.positionMs ?? 0;

  useCoverAccent(track?.cover);

  // Stars of the playing track; null: nothing to rate (radio, a file outside the library).
  const app = useApp();
  const { dataChanged } = app;
  const [rating, setRating] = useState<number | null>(null);
  const trackId = track && !track.live && track.id > 0 ? track.id : null;
  useEffect(() => {
    setRating(null);
    if (trackId === null) return;
    let alive = true;
    getTrack(trackId).then((r) => alive && setRating(r ? r.rating : null), console.error);
    const off = onRated((d) => d.trackId === trackId && setRating(d.rating));
    return () => {
      alive = false;
      off();
    };
  }, [trackId]);
  const rate = (stars: number) => {
    if (trackId === null) return;
    rateTrack(trackId, stars).then(dataChanged, console.error);
  };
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
  const live = !!track?.live;
  const lines = displayLines(track, useStreamTitle(track), t.radio.live);

  // The playing track can go to a playlist from here, without leaving the current view:
  // drag cover or text onto a playlist in the sidebar, or right-click for the menu.
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  useEffect(() => setMenu(null), [trackId]);
  const nowPlayingProps =
    trackId !== null && track
      ? {
          draggable: true,
          onDragStart: (e: React.DragEvent) => startDrag(e, { kind: "tracks", trackIds: [trackId], label: track.title }),
          onDragEnd: endDrag,
          onContextMenu: (e: React.MouseEvent) => {
            e.preventDefault();
            setMenu({ x: e.clientX, y: e.clientY });
          },
        }
      : {};

  return (
    <footer className="player">
      <div className="now-playing" {...nowPlayingProps}>
        {track ? (
          <button
            className="cover-thumb cover-btn"
            aria-label={t.player.showNowPlaying}
            aria-haspopup="dialog"
            aria-expanded={infoOpen}
            title={t.player.showNowPlaying}
            onClick={onToggleInfo}
          >
            {track.cover ? <img src={coverUrl(track.cover, "s")} alt="" draggable={false} /> : <Music size={20} />}
          </button>
        ) : (
          <div className="cover-thumb">
            <Music size={20} />
          </div>
        )}
        <div className="now-playing-text">
          {player?.error && !track ? (
            <div className="np-title error-text" title={errorText(player.error)}>
              {errorText(player.error)}
            </div>
          ) : (
            <>
              <div className="np-title" title={lines.title ?? undefined}>
                {track && (track.live || track.albumId !== null) ? (
                  <button className="np-link" title={`${lines.title ?? ""} · ${live ? t.player.goToRadio : t.player.goToAlbum}`} onClick={onGoToPlaying}>
                    {lines.title}
                  </button>
                ) : (
                  (lines.title ?? t.player.nothing)
                )}
                <ExplicitBadge explicit={track?.explicit} />
              </div>
              <div className="np-artist" title={lines.artist ?? undefined}>
                {track && !live && track.albumId !== null && track.artist ? (
                  <button className="np-link" title={t.tracks.openArtist(track.artist)} onClick={() => onOpenArtist(track.artist)}>
                    {track.artist}
                  </button>
                ) : track ? (
                  lines.artist
                ) : (
                  "—"
                )}
              </div>
              {track && !live && track.album && (
                <div className="np-album" title={track.album}>
                  {track.albumId !== null ? (
                    <button className="np-link" title={`${track.album} · ${t.player.goToAlbum}`} onClick={onGoToPlaying}>
                      {track.album}
                    </button>
                  ) : (
                    track.album
                  )}
                </div>
              )}
              {track && (
                <div className="np-meta">
                  <SignalPathButton track={track} signal={player?.signal ?? null} />
                  {rating !== null && <StarRating className="np-stars" value={rating} label={track.title} onRate={rate} size={13} />}
                </div>
              )}
            </>
          )}
        </div>
      </div>

      <div className="transport">
        <div className="transport-buttons">
          <button className="icon-btn" aria-label={t.player.previous} title={t.player.previous} onClick={previousTrack} disabled={!track}>
            <SkipBack size={18} />
          </button>
          <button
            className="play-btn"
            aria-label={playing ? t.player.pause : t.player.play}
            title={playing ? t.player.pauseHint : t.player.playHint}
            onClick={togglePlay}
            disabled={!player?.queueLen}
          >
            <VinylIcon playing={playing} />
          </button>
          <button className="icon-btn" aria-label={t.player.next} title={t.player.next} onClick={nextTrack} disabled={!track}>
            <SkipForward size={18} />
          </button>
        </div>
        <div className="progress">
          <span className="time">{formatTime(position)}</span>
          {live ? (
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
      </div>

      <div className="volume">
        <Spectrum playing={playing} />
        <button className={`icon-btn${eqOpen ? " active" : ""}`} aria-label={t.eq.open} title={t.eq.open} onClick={() => setEqOpen(true)}>
          <SlidersVertical size={18} />
        </button>
        <button className="icon-btn" aria-label={t.mini.open} title={t.mini.open} onClick={() => openMiniPlayer().catch(console.error)}>
          <PictureInPicture2 size={18} />
        </button>
        <button
          className={`icon-btn${queueOpen ? " active" : ""}`}
          aria-label={t.player.queue}
          aria-pressed={queueOpen}
          title={t.player.queue}
          onClick={onToggleQueue}
        >
          <ListMusic size={18} />
        </button>
        <button
          className="icon-btn"
          aria-label={volume === 0 ? t.player.unmute : t.player.mute}
          disabled={player?.volumeFixed}
          onClick={() => changeVolume(volume === 0 ? 0.8 : 0)}
        >
          <VolumeIcon size={18} />
        </button>
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={player?.volumeFixed ? 1 : volume}
          disabled={player?.volumeFixed}
          title={player?.volumeFixed ? t.quality.volumeFixed : undefined}
          onChange={(e) => changeVolume(Number(e.target.value))}
          style={{ "--fill": `${(player?.volumeFixed ? 1 : volume) * 100}%` } as CSSProperties}
          aria-label={t.player.volume}
        />
      </div>
      {menu && track && trackId !== null && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <div className="menu-heading">{track.title}</div>
          <button className="menu-item" onClick={() => { setMenu(null); app.addToPlaylist([trackId]); }}>
            {t.menu.addToPlaylist}
          </button>
          {track.albumId !== null && (
            <button className="menu-item" onClick={() => { setMenu(null); onGoToPlaying(); }}>
              {t.menu.goToAlbum}
            </button>
          )}
          {track.artist && (
            <button className="menu-item" onClick={() => { setMenu(null); onOpenArtist(track.artist); }}>
              {t.menu.goToArtist}
            </button>
          )}
        </Menu>
      )}
      {/* Outside .volume: its input styles must not reach the dialog's sliders. */}
      {eqOpen && <EqualizerDialog onClose={() => setEqOpen(false)} />}
    </footer>
  );
}
