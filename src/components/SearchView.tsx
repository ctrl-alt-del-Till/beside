import { locale, t } from "../i18n";
import { ListPlus, Mic2, Play, Quote, SearchX } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useApp } from "../lib/app";
import { coverUrl } from "../lib/library";
import { nameFromSearch, rulesFromSearch } from "../lib/smart";
import { playTracks } from "../lib/player";
import { hasFilters, searchLibrary, type LyricHit, type SearchFilters, type SearchResults } from "../lib/search";
import type { TrackRow } from "../lib/views";
import { AlbumCard } from "./AlbumCard";
import { FilterChips } from "./FilterChips";
import { TrackList } from "./TrackList";

interface Props {
  query: string;
  filters: SearchFilters;
  onFilters: (f: SearchFilters) => void;
  revision: number;
  playingTrackId: number | null;
  playingAlbumId: number | null;
  onOpenAlbum: (id: number) => void;
  onOpenArtist: (name: string) => void;
}

const DEBOUNCE_MS = 60;

export function SearchView({ query, filters, onFilters, revision, playingTrackId, playingAlbumId, onOpenAlbum, onOpenArtist }: Props) {
  const app = useApp();
  const [results, setResults] = useState<SearchResults | null>(null);
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  const request = useRef(0);

  useEffect(() => {
    const id = ++request.current;
    const timer = window.setTimeout(() => {
      searchLibrary(query, filters).then((r) => {
        // Only the latest request may update the page.
        if (id !== request.current) return;
        setResults(r);
        setTracks(r.tracks);
      }, console.error);
    }, DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [query, filters, revision]);

  const active = query.trim() !== "" || hasFilters(filters);
  const empty = results && results.trackTotal === 0 && results.albums.length === 0 && results.artists.length === 0 && results.lyrics.length === 0;

  return (
    <section className="view search-view">
      <div className="search-toolbar">
        <FilterChips filters={filters} onChange={onFilters} revision={revision} />
        <button
          className="btn"
          disabled={!active}
          onClick={() => app.editSmart({ name: nameFromSearch(query, filters), rules: rulesFromSearch(query, filters) })}
          title={t.search.saveSmartHint}
        >
          <ListPlus size={16} /> {t.search.saveSmart}
        </button>
      </div>

      {!active && <p className="muted">{t.search.prompt}</p>}

      {active && empty && (
        <div className="empty">
          <SearchX size={48} strokeWidth={1.25} />
          <p>{query.trim() ? t.search.nothingFor(query.trim()) : t.search.noFilterMatch}</p>
        </div>
      )}

      {active && results && !empty && (
        <>
          {results.corrected && (
            <p className="search-note">{t.search.fuzzyNote}</p>
          )}

          {results.albums.length > 0 && (
            <>
              <h2 className="section-title">{t.views.albums.label}</h2>
              <div className="album-grid search-albums">
                {results.albums.map((a) => (
                  <AlbumCard key={a.id} album={a} playing={a.id === playingAlbumId} onOpen={onOpenAlbum} />
                ))}
              </div>
            </>
          )}

          {results.artists.length > 0 && (
            <>
              <h2 className="section-title">{t.views.artists.label}</h2>
              <div className="artist-hits">
                {results.artists.map((a) => (
                  <button key={a.name} className="artist-hit" onClick={() => onOpenArtist(a.name)}>
                    <span className="avatar round">
                      {a.cover ? <img src={coverUrl(a.cover, "s")} alt="" draggable={false} /> : <Mic2 size={16} />}
                    </span>
                    <span className="artist-hit-name">{a.name}</span>
                  </button>
                ))}
              </div>
            </>
          )}

          {results.lyrics.length > 0 && (
            <LyricHits hits={results.lyrics} playingTrackId={playingTrackId} onOpenAlbum={onOpenAlbum} />
          )}

          {tracks.length > 0 && (
            <>
              <div className="section-head">
                <h2 className="section-title">{t.views.tracks.label}</h2>
                <span className="view-count">
                  {results.trackTotal > tracks.length
                    ? t.search.ofTotal(tracks.length.toLocaleString(locale), results.trackTotal.toLocaleString(locale))
                    : results.trackTotal.toLocaleString(locale)}
                </span>
                <button className="btn primary small-btn" onClick={() => playTracks(tracks.map((t) => t.id), 0)}>
                  <Play size={14} fill="currentColor" /> {t.menu.play}
                </button>
              </div>
              <TrackList
                tracks={tracks}
                setTracks={setTracks}
                storageKey="search"
                playingTrackId={playingTrackId}
                defaultHidden={["year", "bpm", "key", "plays"]}
              />
            </>
          )}
          <p className="search-timing">{results.tookMs.toLocaleString(locale, { maximumFractionDigits: 1 })} ms</p>
        </>
      )}
    </section>
  );
}

/** Lines shown before "Show all". */
const LYRICS_SHOWN = 5;

/** Songs found by a line of their lyrics: click plays, the album name opens the album. */
function LyricHits({ hits, playingTrackId, onOpenAlbum }: { hits: LyricHit[]; playingTrackId: number | null; onOpenAlbum: (id: number) => void }) {
  const [all, setAll] = useState(false);
  useEffect(() => setAll(false), [hits]);
  const shown = all ? hits : hits.slice(0, LYRICS_SHOWN);
  return (
    <>
      <div className="section-head">
        <h2 className="section-title">{t.search.lyrics}</h2>
        <span className="view-count">{hits.length.toLocaleString(locale)}</span>
      </div>
      <ul className="lyric-hits">
        {shown.map(({ track, line }) => (
          <li key={track.id} className={track.id === playingTrackId ? "playing" : undefined}>
            <button className="lyric-hit" onClick={() => playTracks([track.id], 0)} title={t.menu.play}>
              <Quote size={14} className="lyric-hit-icon" />
              <span className="lyric-hit-line">{line}</span>
              <span className="lyric-hit-title">
                {track.title} · {track.artist}
              </span>
            </button>
            {track.albumId !== null && (
              <button className="link-btn lyric-hit-album" onClick={() => onOpenAlbum(track.albumId!)}>
                {track.album}
              </button>
            )}
          </li>
        ))}
      </ul>
      {hits.length > LYRICS_SHOWN && !all && (
        <button className="link-btn lyric-hits-more" onClick={() => setAll(true)}>
          {t.search.showAll(hits.length)}
        </button>
      )}
    </>
  );
}
