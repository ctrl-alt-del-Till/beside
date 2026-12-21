import { Recommendations } from "./Recommendations";
import { ArtistInfoPanel } from "./ArtistInfoPanel";
import { t } from "../i18n";
import { ChevronRight, Folder, FolderOpen, LayoutGrid, List, Mic2, Play, Tags } from "lucide-react";
import { Fragment, useEffect, useMemo, useState } from "react";
import { coverUrl, listAlbums, type AlbumSummary } from "../lib/library";
import { usePersistentState } from "../lib/persist";
import { playTracks } from "../lib/player";
import {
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
import { VirtualAlbumGrid } from "./AlbumGrid";
import { TrackList } from "./TrackList";
import { VirtualList } from "./VirtualList";

interface Common {
  revision: number;
  playingTrackId: number | null;
}

function PlayAllButton({ tracks, label = t.libviews.playAll }: { tracks: TrackRow[]; label?: string }) {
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
        <h1 className="view-title">{t.views.tracks.label}</h1>
        {loaded && <span className="view-count">{t.count.tracks(tracks.length)}</span>}
        <div className="view-head-actions">{loaded && <PlayAllButton tracks={tracks} />}</div>
      </div>
      {!loaded ? (
        <p className="muted">{t.libviews.loading}</p>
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

/** Lists sorted by name get the A–Z rail (stable function: the rail's letters are memoised on it). */
const railByName = (item: { name: string }) => item.name;

export function ArtistsView({ revision, onOpen }: { revision: number; onOpen: (name: string) => void }) {
  const [artists, setArtists] = useState<ArtistSummary[]>([]);
  useEffect(() => {
    getArtists().then(setArtists, console.error);
  }, [revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{t.views.artists.label}</h1>
        <span className="view-count">{t.count.artists(artists.length)}</span>
      </div>
      <VirtualList
        items={artists}
        rowHeight={60}
        getKey={(a) => a.name}
        railName={railByName}
        renderRow={(a) => (
          <button className="list-row" onClick={() => onOpen(a.name)}>
            <Avatar cover={a.cover} />
            <span className="list-row-text">
              <span className="list-row-title">{a.name}</span>
              <span className="list-row-sub">
                {t.count.albums(a.albumCount)} · {t.count.tracks(a.trackCount)}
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
          {t.count.albums(artist.albums.length)} · {t.count.tracks(tracks.length)}
        </span>
        <div className="view-head-actions">
          <PlayAllButton tracks={tracks} />
        </div>
      </div>
      <ArtistInfoPanel name={artist.name} />
      {artist.releases.map((g) => (
        <Fragment key={g.kind}>
          <h2 className="section-title">
            {t.views.releaseKinds[g.kind]} <span className="section-count">{g.albums.length}</span>
          </h2>
          <div className="album-grid">
            {g.albums.map((a) => (
              <AlbumCard key={a.id} album={a} playing={a.id === playingAlbumId} onOpen={onOpenAlbum} />
            ))}
          </div>
        </Fragment>
      ))}
      {artist.appearsOn.length > 0 && (
        <>
          <h2 className="section-title">
            {t.views.appearsOn} <span className="section-count">{artist.appearsOn.length}</span>
          </h2>
          <div className="album-grid">
            {artist.appearsOn.map((a) => (
              <AlbumCard key={a.id} album={a} playing={a.id === playingAlbumId} onOpen={onOpenAlbum} />
            ))}
          </div>
        </>
      )}
      <h2 className="section-title">{t.views.tracks.label}</h2>
      <TrackList
        tracks={tracks}
        setTracks={setTracks}
        storageKey="artist"
        playingTrackId={playingTrackId}
        defaultHidden={["artist", "year", "bpm", "key", "plays"]}
      />
      <Recommendations artist={artist.name} />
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
        <h1 className="view-title">{t.views.genres.label}</h1>
        <span className="view-count">{t.count.genres(genres.length)}</span>
      </div>
      <VirtualList
        items={genres}
        rowHeight={52}
        getKey={(g) => g.name}
        railName={railByName}
        renderRow={(g) => (
          <button className="list-row" onClick={() => onOpen(g.name)}>
            <div className="avatar">
              <Tags size={18} />
            </div>
            <span className="list-row-text">
              <span className="list-row-title">{g.name}</span>
              <span className="list-row-sub">
                {t.count.tracks(g.trackCount)} · {t.count.albums(g.albumCount)}
              </span>
            </span>
            <ChevronRight size={16} className="list-row-chevron" />
          </button>
        )}
      />
    </section>
  );
}

const GENRE_MODES = ["albums", "tracks"] as const;

export function GenreView({
  name,
  revision,
  playingTrackId,
  playingAlbumId,
  onOpenAlbum,
}: Common & { name: string; playingAlbumId: number | null; onOpenAlbum: (id: number) => void }) {
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  const [albums, setAlbums] = useState<AlbumSummary[] | null>(null);
  const [mode, setMode] = usePersistentState("ui.genreView", "albums", GENRE_MODES);
  useEffect(() => {
    getGenreTracks(name).then(setTracks, console.error);
  }, [name, revision]);
  useEffect(() => {
    if (mode === "albums") listAlbums().then(setAlbums, console.error);
  }, [mode, revision]);

  // Albums with at least one track of the genre, in the usual album order.
  const matches = useMemo(() => {
    const counts = new Map<number, number>();
    for (const tr of tracks) if (tr.albumId !== null) counts.set(tr.albumId, (counts.get(tr.albumId) ?? 0) + 1);
    return counts;
  }, [tracks]);
  const genreAlbums = useMemo(() => (albums ?? []).filter((a) => matches.has(a.id)), [albums, matches]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{name}</h1>
        <span className="view-count">
          {t.count.albums(matches.size)} · {t.count.tracks(tracks.length)}
        </span>
        <div className="view-head-actions">
          <div className="view-switch" role="group">
            <button
              className={`icon-btn${mode === "albums" ? " active" : ""}`}
              aria-pressed={mode === "albums"}
              title={t.libviews.viewAlbums}
              aria-label={t.libviews.viewAlbums}
              onClick={() => setMode("albums")}
            >
              <LayoutGrid size={16} />
            </button>
            <button
              className={`icon-btn${mode === "tracks" ? " active" : ""}`}
              aria-pressed={mode === "tracks"}
              title={t.libviews.viewTracks}
              aria-label={t.libviews.viewTracks}
              onClick={() => setMode("tracks")}
            >
              <List size={16} />
            </button>
          </div>
          <PlayAllButton tracks={tracks} />
        </div>
      </div>
      {mode === "albums" ? (
        <VirtualAlbumGrid
          albums={genreAlbums}
          playingAlbumId={playingAlbumId}
          onOpen={onOpenAlbum}
          note={(a) => {
            const n = matches.get(a.id) ?? 0;
            return n < a.trackCount ? t.libviews.matchOf(n, a.trackCount) : null;
          }}
        />
      ) : (
        tracks.length > 0 && (
          <TrackList
            tracks={tracks}
            setTracks={setTracks}
            storageKey="genre"
            playingTrackId={playingTrackId}
            defaultHidden={["genre", "year", "bpm", "key", "plays"]}
          />
        )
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
        <h1 className="view-title">{crumbs.length ? crumbs[crumbs.length - 1].name : t.views.folders.label}</h1>
        {tracks.length > 0 && (
          <div className="view-head-actions">
            <PlayAllButton tracks={tracks} label={t.libviews.playFolder} />
          </div>
        )}
      </div>
      {listing.path && (
        <nav className="breadcrumbs" aria-label={t.libviews.folderPath}>
          <button onClick={() => onOpen(null)}>{t.settings.folders}</button>
          {crumbs.map((c, i) => (
            <span key={c.path}>
              <ChevronRight size={12} />
              {i === crumbs.length - 1 ? <span>{c.name}</span> : <button onClick={() => onOpen(c.path)}>{c.name}</button>}
            </span>
          ))}
        </nav>
      )}
      {listing.folders.length === 0 && tracks.length === 0 && <p className="muted">{t.libviews.folderEmpty}</p>}
      {listing.folders.length > 0 && (
        <div className="folder-rows">
          {listing.folders.map((f) => (
            <button key={f.path} className="list-row" onClick={() => onOpen(f.path)} title={f.path}>
              <div className="avatar">{listing.path ? <Folder size={18} /> : <FolderOpen size={18} />}</div>
              <span className="list-row-text">
                <span className="list-row-title">{f.name}</span>
                <span className="list-row-sub">{t.count.tracks(f.trackCount)}</span>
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
