import { ChevronRight, Folder, FolderOpen, Mic2, Play, Tags } from "lucide-react";
import { useEffect, useState } from "react";
import { coverUrl } from "../lib/library";
import { playTracks } from "../lib/player";
import {
  countLabel,
  getArtist,
  getArtists,
  getFolder,
  getGenres,
  getGenreTracks,
  listAllTracks,
  type ArtistDetail,
  type ArtistSummary,
  type FolderListing,
  type GenreSummary,
  type TrackRow,
} from "../lib/views";
import { AlbumCard } from "./AlbumCard";
import { TrackList } from "./TrackList";
import { VirtualList } from "./VirtualList";

interface Common {
  revision: number;
  playingTrackId: number | null;
}

function PlayAllButton({ tracks, label = "Alle abspielen" }: { tracks: TrackRow[]; label?: string }) {
  return (
    <button className="btn primary" disabled={!tracks.length} onClick={() => playTracks(tracks.map((t) => t.id), 0)}>
      <Play size={14} fill="currentColor" /> {label}
    </button>
  );
}

// ---------- Titel ----------

export function TracksView({ revision, playingTrackId }: Common) {
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    listAllTracks().then((t) => {
      setTracks(t);
      setLoaded(true);
    }, console.error);
  }, [revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">Titel</h1>
        {loaded && <span className="view-count">{countLabel(tracks.length, "Titel", "Titel")}</span>}
        <div className="view-head-actions">{loaded && <PlayAllButton tracks={tracks} />}</div>
      </div>
      {!loaded ? (
        <p className="muted">Lade …</p>
      ) : (
        <TrackList
          tracks={tracks}
          setTracks={setTracks}
          storageKey="tracks"
          playingTrackId={playingTrackId}
          defaultHidden={["year", "bpm", "key", "plays", "comment"]}
        />
      )}
    </section>
  );
}

// ---------- Künstler ----------

function Avatar({ cover, round = true }: { cover: string | null; round?: boolean }) {
  return (
    <div className={`avatar${round ? " round" : ""}`}>
      {cover ? <img src={coverUrl(cover, "s")} alt="" loading="lazy" draggable={false} /> : <Mic2 size={18} />}
    </div>
  );
}

export function ArtistsView({ revision, onOpen }: { revision: number; onOpen: (name: string) => void }) {
  const [artists, setArtists] = useState<ArtistSummary[]>([]);
  useEffect(() => {
    getArtists().then(setArtists, console.error);
  }, [revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">Künstler</h1>
        <span className="view-count">{countLabel(artists.length, "Künstler", "Künstler")}</span>
      </div>
      <VirtualList
        items={artists}
        rowHeight={60}
        getKey={(a) => a.name}
        renderRow={(a) => (
          <button className="list-row" onClick={() => onOpen(a.name)}>
            <Avatar cover={a.cover} />
            <span className="list-row-text">
              <span className="list-row-title">{a.name}</span>
              <span className="list-row-sub">
                {countLabel(a.albumCount, "Album", "Alben")} · {countLabel(a.trackCount, "Titel", "Titel")}
              </span>
            </span>
            <ChevronRight size={16} className="list-row-chevron" />
          </button>
        )}
      />
    </section>
  );
}

export function ArtistView({
  name,
  revision,
  playingTrackId,
  playingAlbumId,
  onOpenAlbum,
}: Common & { name: string; playingAlbumId: number | null; onOpenAlbum: (id: number) => void }) {
  const [artist, setArtist] = useState<ArtistDetail | null>(null);
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  useEffect(() => {
    getArtist(name).then((a) => {
      setArtist(a);
      setTracks(a.tracks);
    }, console.error);
  }, [name, revision]);

  if (!artist) return <section className="view" />;
  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{artist.name}</h1>
        <span className="view-count">
          {countLabel(artist.albums.length, "Album", "Alben")} · {countLabel(tracks.length, "Titel", "Titel")}
        </span>
        <div className="view-head-actions">
          <PlayAllButton tracks={tracks} />
        </div>
      </div>
      {artist.albums.length > 0 && (
        <>
          <h2 className="section-title">Alben</h2>
          <div className="album-grid">
            {artist.albums.map((a) => (
              <AlbumCard key={a.id} album={a} playing={a.id === playingAlbumId} onOpen={onOpenAlbum} />
            ))}
          </div>
        </>
      )}
      <h2 className="section-title">Titel</h2>
      <TrackList
        tracks={tracks}
        setTracks={setTracks}
        storageKey="artist"
        playingTrackId={playingTrackId}
        defaultHidden={["artist", "year", "bpm", "key", "plays"]}
      />
    </section>
  );
}

// ---------- Genres ----------

export function GenresView({ revision, onOpen }: { revision: number; onOpen: (name: string) => void }) {
  const [genres, setGenres] = useState<GenreSummary[]>([]);
  useEffect(() => {
    getGenres().then(setGenres, console.error);
  }, [revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">Genres</h1>
        <span className="view-count">{countLabel(genres.length, "Genre", "Genres")}</span>
      </div>
      <VirtualList
        items={genres}
        rowHeight={52}
        getKey={(g) => g.name}
        renderRow={(g) => (
          <button className="list-row" onClick={() => onOpen(g.name)}>
            <div className="avatar">
              <Tags size={18} />
            </div>
            <span className="list-row-text">
              <span className="list-row-title">{g.name}</span>
              <span className="list-row-sub">
                {countLabel(g.trackCount, "Titel", "Titel")} · {countLabel(g.albumCount, "Album", "Alben")}
              </span>
            </span>
            <ChevronRight size={16} className="list-row-chevron" />
          </button>
        )}
      />
    </section>
  );
}

export function GenreView({ name, revision, playingTrackId }: Common & { name: string }) {
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  useEffect(() => {
    getGenreTracks(name).then(setTracks, console.error);
  }, [name, revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{name}</h1>
        <span className="view-count">{countLabel(tracks.length, "Titel", "Titel")}</span>
        <div className="view-head-actions">
          <PlayAllButton tracks={tracks} />
        </div>
      </div>
      {tracks.length > 0 && (
        <TrackList
          tracks={tracks}
          setTracks={setTracks}
          storageKey="genre"
          playingTrackId={playingTrackId}
          defaultHidden={["genre", "year", "bpm", "key", "plays"]}
        />
      )}
    </section>
  );
}

// ---------- Ordner ----------

export function FoldersView({
  path,
  revision,
  playingTrackId,
  onOpen,
}: Common & { path: string | null; onOpen: (path: string | null) => void }) {
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  useEffect(() => {
    getFolder(path).then((l) => {
      setListing(l);
      setTracks(l.tracks);
    }, console.error);
  }, [path, revision]);

  if (!listing) return <section className="view" />;
  const crumbs = listing.crumbs;

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{crumbs.length ? crumbs[crumbs.length - 1].name : "Ordner"}</h1>
        {tracks.length > 0 && (
          <div className="view-head-actions">
            <PlayAllButton tracks={tracks} label="Ordner abspielen" />
          </div>
        )}
      </div>
      {listing.path && (
        <nav className="breadcrumbs" aria-label="Ordnerpfad">
          <button onClick={() => onOpen(null)}>Musikordner</button>
          {crumbs.map((c, i) => (
            <span key={c.path}>
              <ChevronRight size={12} />
              {i === crumbs.length - 1 ? <span>{c.name}</span> : <button onClick={() => onOpen(c.path)}>{c.name}</button>}
            </span>
          ))}
        </nav>
      )}
      {listing.folders.length === 0 && tracks.length === 0 && <p className="muted">Dieser Ordner ist leer.</p>}
      {listing.folders.length > 0 && (
        <div className="folder-rows">
          {listing.folders.map((f) => (
            <button key={f.path} className="list-row" onClick={() => onOpen(f.path)} title={f.path}>
              <div className="avatar">{listing.path ? <Folder size={18} /> : <FolderOpen size={18} />}</div>
              <span className="list-row-text">
                <span className="list-row-title">{f.name}</span>
                <span className="list-row-sub">{countLabel(f.trackCount, "Titel", "Titel")}</span>
              </span>
              <ChevronRight size={16} className="list-row-chevron" />
            </button>
          ))}
        </div>
      )}
      {tracks.length > 0 && (
        <TrackList
          tracks={tracks}
          setTracks={setTracks}
          storageKey="folder"
          playingTrackId={playingTrackId}
          defaultHidden={["year", "bpm", "key", "plays"]}
        />
      )}
    </section>
  );
}
