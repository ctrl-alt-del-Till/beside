import { Disc3, Play } from "lucide-react";
import { coverUrl, type AlbumSummary } from "../lib/library";
import { playAlbum } from "../lib/player";

interface Props {
  album: AlbumSummary;
  playing: boolean;
  onOpen: (albumId: number) => void;
}

export function AlbumCard({ album: a, playing, onOpen }: Props) {
  return (
    <article
      className={`album-card${playing ? " playing" : ""}`}
      title={`${a.title} – ${a.artist}`}
      tabIndex={0}
      onClick={() => onOpen(a.id)}
      onKeyDown={(e) => e.key === "Enter" && onOpen(a.id)}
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
  );
}
