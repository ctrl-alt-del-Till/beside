import { errorText } from "../lib/errors";
import { t } from "../i18n";
import { Disc3, Play } from "lucide-react";
import { useState } from "react";
import { useApp } from "../lib/app";
import { coverUrl, type AlbumSummary } from "../lib/library";
import { enqueue, playAlbum } from "../lib/player";
import { albumTrackIds } from "../lib/playlists";
import { getAlbum, revealTracks } from "../lib/views";
import { loudnessStart } from "../lib/loudness";
import { endDrag, startDrag } from "../lib/dnd";
import { Menu } from "./Menu";

interface Props {
  album: AlbumSummary;
  playing: boolean;
  onOpen: (albumId: number) => void;
  /** Extra line under the artist. */
  note?: string | null;
}

export function AlbumCard({ album: a, playing, onOpen, note }: Props) {
  const app = useApp();
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  return (
    <article
      className={`album-card${playing ? " playing" : ""}`}
      title={`${a.title} – ${a.artist}`}
      tabIndex={0}
      draggable
      onDragStart={(e) => startDrag(e, { kind: "album", albumId: a.id, label: `${a.title} – ${a.artist}` })}
      onDragEnd={endDrag}
      onClick={() => onOpen(a.id)}
      onKeyDown={(e) => e.key === "Enter" && onOpen(a.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <div className="album-cover">
        {a.cover ? (
          <img src={coverUrl(a.cover)} alt="" loading="lazy" decoding="async" draggable={false} />
        ) : (
          <Disc3 size={48} strokeWidth={1} />
        )}
        <button
          className="album-play"
          aria-label={t.menu.playItem(a.title)}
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
      {note && <div className="album-note">{note}</div>}
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <div className="menu-heading">{a.title}</div>
          <button className="menu-item" onClick={(e) => { e.stopPropagation(); setMenu(null); playAlbum(a.id); }}>
            {t.menu.play}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); enqueue(await albumTrackIds(a.id)); }}>
            {t.menu.enqueue}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); app.addToPlaylist(await albumTrackIds(a.id)); }}>
            {t.menu.addToPlaylist}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); const d = await getAlbum(a.id); if (d) app.editTags(d.tracks); }}>
            {t.menu.editTags}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); const d = await getAlbum(a.id); if (d) app.findLyrics(d.tracks); }}>
            {t.menu.findLyricsMany}
          </button>
          <button
            className="menu-item"
            onClick={async (e) => {
              e.stopPropagation();
              setMenu(null);
              loudnessStart(await albumTrackIds(a.id)).then(() => app.toast(t.menu.measureLoudnessStarted), (err) => app.toast(errorText(err)));
            }}
          >
            {t.menu.measureLoudness}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); const d = await getAlbum(a.id); if (d) app.findCover(d.tracks); }}>
            {t.menu.findCover}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); const d = await getAlbum(a.id); if (d) app.findDiscogs(d.tracks); }}>
            {t.menu.discogs}
          </button>
          <button className="menu-item" onClick={async (e) => { e.stopPropagation(); setMenu(null); const d = await getAlbum(a.id); if (d?.tracks.length) revealTracks(d.tracks.map((tr) => tr.id)).catch((e) => app.toast(errorText(e))); }}>
            {t.menu.reveal}
          </button>
          <button className="menu-item" onClick={(e) => { e.stopPropagation(); setMenu(null); app.openArtist(a.artist); }}>
            {t.menu.goToArtist}
          </button>
        </Menu>
      )}
    </article>
  );
}
