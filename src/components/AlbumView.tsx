import { Recommendations } from "./Recommendations";
import { DrBadge } from "./QualityInfo";
import { t } from "../i18n";
import { Activity, AlertTriangle, CheckCircle2, Disc3, ListPlus, Loader2, Play, Shuffle, Tags } from "lucide-react";
import { useCallback, useEffect, useMemo, useState, type CSSProperties, type Dispatch, type SetStateAction } from "react";
import { useApp } from "../lib/app";
import { errorText } from "../lib/errors";
import { coverUrl } from "../lib/library";
import { useAppearance, useCoverColor } from "../lib/theme";
import { isSuspicious, qualityStart } from "../lib/quality";
import { playTracks } from "../lib/player";
import { formatLongDuration, formatRating, getAlbum, type AlbumDetail, type AlbumRating, type TrackRow } from "../lib/views";
import { HalfStars } from "./Stars";
import { TrackList } from "./TrackList";
import type { ColumnId } from "./TrackTable";

const COLUMNS: ColumnId[] = ["no", "title", "artist", "duration", "rating", "genre", "comment", "quality", "dr", "year", "bpm", "key", "dance", "plays", "lastPlayed", "added"];
const HIDDEN: ColumnId[] = ["artist", "year", "bpm", "key", "plays", "lastPlayed", "added"];

interface Props {
  albumId: number;
  /** Opened from a genre: its tracks are highlighted, the others dimmed. */
  genre?: string;
  playingTrackId: number | null;
  /** Reload trigger, changes after each scan. */
  revision: number;
  /** A sound quality check is running (only one at a time). */
  checkingQuality: boolean;
}

function shuffled<T>(items: T[]): T[] {
  const out = [...items];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

export function AlbumView({ albumId, genre, playingTrackId, revision, checkingQuality }: Props) {
  const app = useApp();
  const [album, setAlbum] = useState<AlbumDetail | null>(null);
  const [highlight, setHighlight] = useState(genre);
  useEffect(() => setHighlight(genre), [genre]);
  const [missing, setMissing] = useState(false);

  useEffect(() => {
    getAlbum(albumId).then((a) => {
      setAlbum(a);
      setMissing(a === null);
    }, console.error);
  }, [albumId, revision]);

  const setTracks = useCallback<Dispatch<SetStateAction<TrackRow[]>>>(
    (action) => setAlbum((a) => a && { ...a, tracks: typeof action === "function" ? action(a.tracks) : action }),
    [],
  );
  const onAlbumRating = useCallback((rating: AlbumRating, id: number) => setAlbum((a) => a && a.id === id ? { ...a, rating } : a), []);
  const appearance = useAppearance();
  const tint = useCoverColor(album?.cover, appearance.coverHeader);
  // Same comparison as the genre view (case and surrounding spaces ignored).
  const isMatch = useCallback(
    (tr: TrackRow) => !!highlight && tr.genre?.trim().toLowerCase() === highlight.trim().toLowerCase(),
    [highlight],
  );
  const matchCount = useMemo(() => (album ? album.tracks.filter(isMatch).length : 0), [album, isMatch]);

  if (missing) {
    return (
      <section className="view">
        <p className="muted">{t.album.gone}</p>
      </section>
    );
  }
  if (!album) return <section className="view" />;

  const r = album.rating;
  const ids = album.tracks.map((t) => t.id);
  // Album DR: mean of the measured tracks, as the DR meter reports albums.
  const drs = album.tracks.map((tr) => tr.dr).filter((d): d is number => d !== null);
  const albumDr = drs.length ? Math.round(drs.reduce((a, b) => a + b, 0) / drs.length) : null;

  const checked = album.tracks.filter((tr) => tr.qualityVerdict !== null).length;
  const suspicious = album.tracks.filter((tr) => isSuspicious(tr.qualityVerdict)).length;
  // MP3/AAC have no authenticity check: say "nothing suspicious" only if there was something to judge.
  const judged = album.tracks.some((tr) => tr.qualityVerdict === "ok");
  const checkQuality = () => qualityStart(ids).then(() => app.toast(t.menu.checkQualityStarted), (e) => app.toast(errorText(e)));

  return (
    <section className={`view album-view${tint ? " tinted" : ""}`} style={tint ? ({ "--cover": tint } as CSSProperties) : undefined}>
      <header className="album-header">
        <div className="album-header-cover">
          {album.cover ? <img src={coverUrl(album.cover)} alt="" draggable={false} /> : <Disc3 size={72} strokeWidth={1} />}
        </div>
        <div className="album-header-text">
          <div className="eyebrow">{t.album.eyebrow}</div>
          <h1>{album.title}</h1>
          <div className="album-header-artist">
            <button className="album-header-artist-link" title={t.tracks.openArtist(album.artist)} onClick={() => app.openArtist(album.artist)}>
              {album.artist}
            </button>
          </div>
          <div className="album-header-meta">
            {[album.year, t.count.tracks(album.tracks.length), formatLongDuration(album.durationMs)].filter(Boolean).join(" · ")}
            {albumDr !== null && (
              <DrBadge dr={albumDr} title={`${t.quality.drAlbum(albumDr, drs.length, album.tracks.length)} · ${t.quality.drHint}`} />
            )}
          </div>
          {(suspicious > 0 || judged) && (
            <div className={`album-header-quality ${suspicious ? "quality-warn" : "quality-ok"}`}>
              {suspicious ? <AlertTriangle size={14} /> : <CheckCircle2 size={14} />}
              {[suspicious ? t.album.suspicious(suspicious) : t.album.unsuspicious, checked < album.tracks.length && t.album.checkedOf(checked, album.tracks.length)]
                .filter(Boolean)
                .join(" · ")}
            </div>
          )}
          <div className="album-header-rating" aria-label={r.average ? t.album.ratingLabel(formatRating(r.average)) : t.album.noRatings}>
            <HalfStars value={r.stars} />
            <span className="muted-inline">
              {r.average !== null ? t.album.ratingText(formatRating(r.average), r.rated, r.total) : t.album.noRatings}
            </span>
          </div>
          <div className="album-header-actions">
            <button className="btn primary large" onClick={() => playTracks(ids, 0)}>
              <Play size={16} fill="currentColor" /> {t.menu.play}
            </button>
            <button className="btn large" onClick={() => playTracks(shuffled(ids), 0)}>
              <Shuffle size={16} /> {t.album.shuffle}
            </button>
            <button className="btn large" onClick={() => app.addToPlaylist(ids)} title={t.album.addAllHint}>
              <ListPlus size={16} /> {t.album.playlist}
            </button>
            <button className="btn large" onClick={() => app.editTags(album.tracks)} title={t.album.tagsHint}>
              <Tags size={16} /> {t.album.tags}
            </button>
            <button className="btn large" onClick={checkQuality} disabled={checkingQuality} title={t.album.checkQualityHint}>
              {checkingQuality ? <Loader2 size={16} className="spin" /> : <Activity size={16} />}
              {checkingQuality ? t.album.checkingQuality : t.album.checkQuality}
            </button>
          </div>
        </div>
      </header>

      {highlight && matchCount > 0 && matchCount < album.tracks.length && (
        <div className="album-highlight">
          <span>{t.album.genreHighlight(matchCount, album.tracks.length, highlight)}</span>
          <button className="btn" onClick={() => setHighlight(undefined)}>
            {t.album.clearHighlight}
          </button>
        </div>
      )}
      <TrackList
        tracks={album.tracks}
        setTracks={setTracks}
        storageKey="album"
        playingTrackId={playingTrackId}
        columns={COLUMNS}
        defaultHidden={HIDDEN}
        discHeaders
        onAlbumRating={onAlbumRating}
        isMatch={matchCount > 0 && matchCount < album.tracks.length ? isMatch : undefined}
      />
      <Recommendations albumId={album.id} artist={album.artist} />
    </section>
  );
}
