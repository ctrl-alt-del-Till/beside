import { Disc3, ListPlus, Play, Shuffle, Tags } from "lucide-react";
import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from "react";
import { useApp } from "../lib/app";
import { coverUrl } from "../lib/library";
import { playTracks } from "../lib/player";
import { formatLongDuration, formatRating, getAlbum, type AlbumDetail, type AlbumRating, type TrackRow } from "../lib/views";
import { HalfStars } from "./Stars";
import { TrackList } from "./TrackList";
import type { ColumnId } from "./TrackTable";

const COLUMNS: ColumnId[] = ["no", "title", "artist", "duration", "rating", "genre", "comment", "quality", "year", "bpm", "key", "plays", "lastPlayed", "added"];
const HIDDEN: ColumnId[] = ["artist", "year", "bpm", "key", "plays", "lastPlayed", "added"];

interface Props {
  albumId: number;
  playingTrackId: number | null;
  /** Reload trigger, changes after each scan. */
  revision: number;
}

function shuffled<T>(items: T[]): T[] {
  const out = [...items];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

export function AlbumView({ albumId, playingTrackId, revision }: Props) {
  const app = useApp();
  const [album, setAlbum] = useState<AlbumDetail | null>(null);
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
  const onAlbumRating = useCallback((rating: AlbumRating) => setAlbum((a) => a && { ...a, rating }), []);

  if (missing) {
    return (
      <section className="view">
        <p className="muted">Dieses Album gibt es nicht mehr.</p>
      </section>
    );
  }
  if (!album) return <section className="view" />;

  const r = album.rating;
  const ids = album.tracks.map((t) => t.id);

  return (
    <section className="view album-view">
      <header className="album-header">
        <div className="album-header-cover">
          {album.cover ? <img src={coverUrl(album.cover)} alt="" draggable={false} /> : <Disc3 size={72} strokeWidth={1} />}
        </div>
        <div className="album-header-text">
          <div className="eyebrow">Album</div>
          <h1>{album.title}</h1>
          <div className="album-header-artist">{album.artist}</div>
          <div className="album-header-meta">
            {[album.year, `${album.tracks.length} Titel`, formatLongDuration(album.durationMs)].filter(Boolean).join(" · ")}
          </div>
          <div className="album-header-rating" aria-label={r.average ? `Albumbewertung ${formatRating(r.average)} von 5` : "Noch keine Bewertungen"}>
            <HalfStars value={r.stars} />
            <span className="muted-inline">
              {r.average !== null ? `${formatRating(r.average)} · aus ${r.rated} von ${r.total} Tracks` : "Noch keine Bewertungen"}
            </span>
          </div>
          <div className="album-header-actions">
            <button className="btn primary large" onClick={() => playTracks(ids, 0)}>
              <Play size={16} fill="currentColor" /> Abspielen
            </button>
            <button className="btn large" onClick={() => playTracks(shuffled(ids), 0)}>
              <Shuffle size={16} /> Zufall
            </button>
            <button className="btn large" onClick={() => app.addToPlaylist(ids)} title="Ganzes Album zu einer Playlist hinzufügen">
              <ListPlus size={16} /> Playlist
            </button>
            <button className="btn large" onClick={() => app.editTags(album.tracks)} title="Tags aller Titel des Albums bearbeiten">
              <Tags size={16} /> Tags
            </button>
          </div>
        </div>
      </header>

      <TrackList
        tracks={album.tracks}
        setTracks={setTracks}
        storageKey="album"
        playingTrackId={playingTrackId}
        columns={COLUMNS}
        defaultHidden={HIDDEN}
        discHeaders
        onAlbumRating={onAlbumRating}
      />
    </section>
  );
}
