import { t } from "../i18n";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { listAlbums, type AlbumSummary } from "../lib/library";
import { AlbumCard } from "./AlbumCard";
import { useScrollElement } from "../lib/scroll";
import { useAppearance } from "../lib/theme";

interface Props {
  /** Reload trigger, changes after each scan. */
  revision: number;
  /** Album that is currently playing, highlighted in the grid. */
  playingAlbumId: number | null;
  onOpen: (albumId: number) => void;
}

const MIN_CARD = 180;
const GAP = 20;
/** Card height beyond the square cover: title and artist lines plus spacing. */
const TEXT_HEIGHT = 58;
/** The optional note line under the artist. */
const NOTE_HEIGHT = 18;

export function AlbumGrid({ revision, playingAlbumId, onOpen }: Props) {
  const [albums, setAlbums] = useState<AlbumSummary[]>([]);

  useEffect(() => {
    listAlbums().then(setAlbums, console.error);
  }, [revision]);

  return (
    <section className="view">
      <h1 className="view-title">{t.views.albums.label}</h1>
      <VirtualAlbumGrid albums={albums} playingAlbumId={playingAlbumId} onOpen={onOpen} />
    </section>
  );
}

interface GridProps {
  albums: AlbumSummary[];
  playingAlbumId: number | null;
  onOpen: (albumId: number) => void;
  /** Extra line under the artist, e.g. how many tracks of the album match. */
  note?: (album: AlbumSummary) => string | null;
}

/** Album cards in a virtualised grid that fills the width; the page scroller scrolls it. */
export function VirtualAlbumGrid({ albums, playingAlbumId, onOpen, note }: GridProps) {
  const scrollEl = useScrollElement();
  const gridRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [scrollMargin, setScrollMargin] = useState(0);

  useLayoutEffect(() => {
    const el = gridRef.current;
    if (!el || !scrollEl) return;
    const measure = () => {
      setWidth(el.clientWidth);
      setScrollMargin(el.getBoundingClientRect().top - scrollEl.getBoundingClientRect().top + scrollEl.scrollTop);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [scrollEl]);

  const minCard = useAppearance().density === "compact" ? 140 : MIN_CARD;
  const columns = Math.max(1, Math.floor((width + GAP) / (minCard + GAP)));
  const cardWidth = width > 0 ? (width - GAP * (columns - 1)) / columns : minCard;
  const rowHeight = cardWidth + TEXT_HEIGHT + (note ? NOTE_HEIGHT : 0) + 24;
  const rows = Math.ceil(albums.length / columns);

  const virtualizer = useVirtualizer({
    count: rows,
    getScrollElement: () => scrollEl,
    estimateSize: () => rowHeight,
    overscan: 3,
    scrollMargin,
  });
  useEffect(() => virtualizer.measure(), [rowHeight, virtualizer]);

  return (
    <div ref={gridRef} className="album-grid-virtual" style={{ height: virtualizer.getTotalSize() }}>
      {virtualizer.getVirtualItems().map((row) => (
        <div
          key={row.key}
          className="album-grid-row"
          style={{
            transform: `translateY(${row.start - scrollMargin}px)`,
            gridTemplateColumns: `repeat(${columns}, 1fr)`,
            gap: GAP,
          }}
        >
          {albums.slice(row.index * columns, row.index * columns + columns).map((a) => (
            <AlbumCard key={a.id} album={a} playing={a.id === playingAlbumId} onOpen={onOpen} note={note?.(a)} />
          ))}
        </div>
      ))}
    </div>
  );
}
