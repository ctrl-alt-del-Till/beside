import { t } from "../i18n";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Grid2x2, Grid3x3, Square } from "lucide-react";
import { listAlbums, type AlbumSummary } from "../lib/library";
import { AlbumCard } from "./AlbumCard";
import { useScrollElement } from "../lib/scroll";
import { useAppearance } from "../lib/theme";
import { AlphaRail, RAIL_MIN_ITEMS, firstIndexByLetter } from "./AlphaRail";

interface Props {
  /** Reload trigger, changes after each scan. */
  revision: number;
  /** Album that is currently playing, highlighted in the grid. */
  playingAlbumId: number | null;
  onOpen: (albumId: number) => void;
}

/** Smallest card width per grid size (comfortable density; compact takes 80 %). */
const MIN_CARD: Record<GridSize, number> = { small: 130, normal: 180, large: 250 };

export type GridSize = "small" | "normal" | "large";
const GRID_SIZES: GridSize[] = ["small", "normal", "large"];
const GRID_KEY = "ui.gridSize";
const GRID_EVENT = "beside:grid-size";

const loadGridSize = (): GridSize => {
  const v = localStorage.getItem(GRID_KEY) as GridSize;
  return GRID_SIZES.includes(v) ? v : "normal";
};

/** Cover size of all album grids, remembered on this device. */
export function useGridSize(): [GridSize, (s: GridSize) => void] {
  const [size, setSize] = useState(loadGridSize);
  useEffect(() => {
    const on = () => setSize(loadGridSize());
    window.addEventListener(GRID_EVENT, on);
    return () => window.removeEventListener(GRID_EVENT, on);
  }, []);
  const set = (s: GridSize) => {
    localStorage.setItem(GRID_KEY, s);
    window.dispatchEvent(new Event(GRID_EVENT));
  };
  return [size, set];
}

/** Three buttons: small, normal or large covers. */
export function GridSizeSwitch() {
  const [size, setSize] = useGridSize();
  const icons = { small: Grid3x3, normal: Grid2x2, large: Square };
  return (
    <div className="view-switch" role="group" aria-label={t.libviews.gridSize}>
      {GRID_SIZES.map((s) => {
        const Icon = icons[s];
        return (
          <button
            key={s}
            className={`icon-btn${size === s ? " active" : ""}`}
            aria-pressed={size === s}
            title={t.libviews.gridSizes[s]}
            aria-label={t.libviews.gridSizes[s]}
            onClick={() => setSize(s)}
          >
            <Icon size={16} />
          </button>
        );
      })}
    </div>
  );
}

const GAP = 20;
/** Card height beyond the square cover: title and artist lines plus spacing. */
const TEXT_HEIGHT = 58;
/** The optional note line under the artist. */
const NOTE_HEIGHT = 18;

const byArtist = (a: AlbumSummary) => a.artist;

export function AlbumGrid({ revision, playingAlbumId, onOpen }: Props) {
  const [albums, setAlbums] = useState<AlbumSummary[]>([]);

  useEffect(() => {
    listAlbums().then(setAlbums, console.error);
  }, [revision]);

  return (
    <section className="view">
      <div className="view-head">
        <h1 className="view-title">{t.views.albums.label}</h1>
        <span className="view-count">{t.count.albums(albums.length)}</span>
        <div className="view-head-actions">
          <GridSizeSwitch />
        </div>
      </div>
      {/* Albums are sorted by album artist: the rail goes by that. */}
      <VirtualAlbumGrid albums={albums} playingAlbumId={playingAlbumId} onOpen={onOpen} railName={byArtist} />
    </section>
  );
}

interface GridProps {
  albums: AlbumSummary[];
  playingAlbumId: number | null;
  onOpen: (albumId: number) => void;
  /** Extra line under the artist, e.g. how many tracks of the album match. */
  note?: (album: AlbumSummary) => string | null;
  /** Name the albums are sorted by: shows the A–Z rail (long lists only). */
  railName?: (album: AlbumSummary) => string;
}

/** Album cards in a virtualised grid that fills the width; the page scroller scrolls it. */
export function VirtualAlbumGrid({ albums, playingAlbumId, onOpen, note, railName }: GridProps) {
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

  const [size] = useGridSize();
  const minCard = Math.round(MIN_CARD[size] * (useAppearance().density === "compact" ? 0.8 : 1));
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

  const first = useMemo(
    () => (railName && albums.length >= RAIL_MIN_ITEMS ? firstIndexByLetter(albums, railName) : null),
    [albums, railName],
  );

  return (
    <>
    {first && <AlphaRail first={first} onJump={(i) => virtualizer.scrollToIndex(Math.floor(i / columns), { align: "start" })} />}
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
    </>
  );
}
