import { Disc3, Play } from "lucide-react";
import { useEffect, useState } from "react";
import { coverUrl, listAlbums, type AlbumSummary } from "../lib/library";
import { playAlbum } from "../lib/player";

interface Props {
  /** Reload trigger, changes after each scan. */
  revision: number;
  /** Album that is currently playing, highlighted in the grid. */
  playingAlbumId: number | null;
}

// First version of the album grid; virtualization and the album view follow in milestone 4.
export function AlbumGrid({ revision, playingAlbumId }: Props) {
  const [albums, setAlbums] = useState<AlbumSummary[]>([]);

  useEffect(() => {
    listAlbums().then(setAlbums, console.error);
  }, [revision]);

  return (
    <section className="view">
      <h1 className="view-title">Alben</h1>
      <div className="album-grid">
        {albums.map((a) => (
          <article
            key={a.id}
            className={`album-card${a.id === playingAlbumId ? " playing" : ""}`}
            title={`${a.title} – ${a.artist}`}
            onDoubleClick={() => playAlbum(a.id)}
          >
            <div className="album-cover">
              {a.cover ? (
                <img src={coverUrl(a.cover)} alt="" loading="lazy" decoding="async" draggable={false} />
              ) : (
                <Disc3 size={48} strokeWidth={1} />
              )}
              <button
                className="album-play"
                aria-label={`${a.title} abspielen`}
                onClick={(e) => {
                  e.stopPropagation();
                  playAlbum(a.id);
                }}
              >
                <Play size={20} fill="currentColor" />
              </button>
            </div>
            <div className="album-title">{a.title}</div>
            <div className="album-artist">
              {a.artist}
              {a.year ? ` · ${a.year}` : ""}
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}
