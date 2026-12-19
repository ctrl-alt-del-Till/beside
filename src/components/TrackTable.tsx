import { t, t as tr } from "../i18n";
import { isRemotePath } from "../lib/navidrome";
import { ExplicitBadge } from "./ExplicitBadge";
import { DrBadge, verdictText } from "./QualityInfo";
import { isSuspicious } from "../lib/quality";
import { useVirtualizer } from "@tanstack/react-virtual";
import { AlertTriangle, Cloud, ArrowDown, ArrowUp, Columns3, Volume2 } from "lucide-react";
import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { formatTime } from "../lib/player";
import { useAppearance } from "../lib/theme";
import { nextSelection, nextSort, useColumnLayout, type SortState } from "../lib/columns";
import { FocusTrackContext, useScrollElement } from "../lib/scroll";
import { formatWhen, isHiRes, isLossless, qualityText, type TrackRow } from "../lib/views";
import { currentDrag, endDrag, startDrag, type DragPayload } from "../lib/dnd";
import { useApp } from "../lib/app";
import { formatKey, keyOrder } from "../lib/keys";
import { CommentCell } from "./CommentCell";
import { Menu } from "./Menu";
import { StarRating } from "./Stars";

export type ColumnId =
  | "no" | "title" | "artist" | "album" | "duration" | "rating" | "genre"
  | "comment" | "quality" | "dr" | "year" | "bpm" | "key" | "dance" | "plays" | "lastPlayed" | "added";

interface ColumnDef {
  label: string;
  width: number;
  minWidth: number;
  align?: "right";
  /** Takes the remaining space (width acts as minimum). */
  grow?: boolean;
  sort?: (a: TrackRow, b: TrackRow) => number;
}

const text = (a: string | null | undefined, b: string | null | undefined) =>
  (a ?? "").localeCompare(b ?? "", "de", { sensitivity: "base", numeric: true });
const num = (a: number | null | undefined, b: number | null | undefined) => (a ?? -1) - (b ?? -1);
const albumOrder = (a: TrackRow, b: TrackRow) =>
  num(a.discNo ?? 1, b.discNo ?? 1) || num(a.trackNo ?? 9999, b.trackNo ?? 9999) || text(a.path, b.path);

export const COLUMNS: Record<ColumnId, ColumnDef> = {
  no: { label: "#", width: 48, minWidth: 36, align: "right", sort: albumOrder },
  title: { label: t.columns.title, width: 220, minWidth: 120, grow: true, sort: (a, b) => text(a.title, b.title) },
  artist: { label: t.columns.artist, width: 180, minWidth: 80, sort: (a, b) => text(a.artist, b.artist) },
  album: { label: t.columns.album, width: 180, minWidth: 80, sort: (a, b) => text(a.album, b.album) },
  duration: { label: t.columns.duration, width: 64, minWidth: 52, align: "right", sort: (a, b) => a.durationMs - b.durationMs },
  rating: { label: t.columns.rating, width: 112, minWidth: 100, sort: (a, b) => a.rating - b.rating },
  genre: { label: t.columns.genre, width: 120, minWidth: 60, sort: (a, b) => text(a.genre, b.genre) },
  comment: { label: t.columns.comment, width: 220, minWidth: 80, sort: (a, b) => text(a.comment, b.comment) },
  quality: { label: t.columns.quality, width: 190, minWidth: 90, sort: (a, b) => num(a.bitrate, b.bitrate) },
  dr: { label: t.quality.dr, width: 64, minWidth: 52, align: "right", sort: (a, b) => num(a.dr, b.dr) },
  year: { label: t.columns.year, width: 60, minWidth: 48, align: "right", sort: (a, b) => num(a.year, b.year) },
  bpm: { label: t.columns.bpm, width: 60, minWidth: 48, align: "right", sort: (a, b) => num(a.bpm, b.bpm) },
  key: { label: t.columns.key, width: 70, minWidth: 50, sort: (a, b) => keyOrder(a) - keyOrder(b) || text(a.musicalKey, b.musicalKey) },
  dance: { label: t.columns.dance, width: 96, minWidth: 56, align: "right", sort: (a, b) => num(a.danceability, b.danceability) },
  plays: { label: t.columns.plays, width: 100, minWidth: 60, align: "right", sort: (a, b) => a.playCount - b.playCount },
  lastPlayed: { label: t.columns.lastPlayed, width: 120, minWidth: 80, sort: (a, b) => num(a.lastPlayed, b.lastPlayed) },
  added: { label: t.columns.added, width: 110, minWidth: 80, sort: (a, b) => a.addedAt - b.addedAt },
};

const ROW_HEIGHT = 50;

/** Row identity: the playlist entry if there is one, else the track. */
export const rowKey = (t: TrackRow) => t.itemId ?? t.id;

interface Props {
  tracks: TrackRow[];
  /** Columns in display order; the user can hide any of them except the title. */
  columns: ColumnId[];
  defaultHidden?: ColumnId[];
  storageKey: string;
  playingTrackId: number | null;
  /** Insert disc headers when unsorted and the tracks span several discs. */
  discHeaders?: boolean;
  /** Set: rows it returns false for are dimmed. */
  isMatch?: (track: TrackRow) => boolean;
  selected: Set<number>;
  onSelect: (selected: Set<number>) => void;
  onPlay: (ordered: TrackRow[], index: number) => void;
  onRate: (track: TrackRow, stars: number) => void;
  onComment: (track: TrackRow, comment: string) => Promise<void>;
  /** Right-click on rows; receives the affected rows (the selection, or the clicked row). */
  onContextMenu?: (rows: TrackRow[], x: number, y: number) => void;
  /** Builds the drag payload for the dragged rows. */
  dragPayload?: (rows: TrackRow[]) => DragPayload;
  /** Playlist whose rows may be reordered by dragging (only while unsorted). */
  reorderPlaylistId?: number;
  onReorder?: (keys: number[], beforeKey: number | null) => void;
}

type Item = { kind: "track"; track: TrackRow } | { kind: "disc"; disc: number };

export function TrackTable(props: Props) {
  const app = useApp();
  const { tracks, columns, storageKey, playingTrackId, selected, onSelect } = props;
  const scrollEl = useScrollElement();
  const [sort, setSort] = useState<SortState | null>(null);
  const anchor = useRef<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [dropAt, setDropAt] = useState<{ key: number; after: boolean } | null>(null);

  const defaults = useMemo(
    () => ({
      widths: Object.fromEntries(columns.map((c) => [c, COLUMNS[c].width])),
      hidden: props.defaultHidden ?? [],
    }),
    [columns, props.defaultHidden],
  );
  const [layout, setLayout] = useColumnLayout(`columns:${storageKey}`, defaults);
  const visible = columns.filter((c) => c === "title" || !layout.hidden.includes(c));

  const sorted = useMemo(() => {
    if (!sort) return tracks;
    const cmp = COLUMNS[sort.column as ColumnId].sort ?? (() => 0);
    const out = [...tracks].sort(cmp);
    return sort.dir === "desc" ? out.reverse() : out;
  }, [tracks, sort]);

  const items: Item[] = useMemo(() => {
    const discs = new Set(sorted.map((t) => t.discNo ?? 1));
    if (!props.discHeaders || sort || discs.size < 2) return sorted.map((track) => ({ kind: "track", track }));
    const out: Item[] = [];
    let last: number | null = null;
    for (const track of sorted) {
      const d = track.discNo ?? 1;
      if (d !== last) out.push({ kind: "disc", disc: d });
      last = d;
      out.push({ kind: "track", track });
    }
    return out;
  }, [sorted, sort, props.discHeaders]);

  const ids = useMemo(() => sorted.map(rowKey), [sorted]);
  const compact = useAppearance().density === "compact";

  // The list scrolls with the whole content area; measure where it starts in there.
  const listRef = useRef<HTMLDivElement>(null);
  const [scrollMargin, setScrollMargin] = useState(0);
  useLayoutEffect(() => {
    if (!listRef.current || !scrollEl) return;
    const measure = () => {
      if (!listRef.current) return;
      const top = listRef.current.getBoundingClientRect().top - scrollEl.getBoundingClientRect().top + scrollEl.scrollTop;
      setScrollMargin(top);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(scrollEl);
    return () => ro.disconnect();
  }, [scrollEl]);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollEl,
    estimateSize: (i) => (items[i].kind === "disc" ? 40 : ROW_HEIGHT) * (compact ? 0.75 : 1),
    overscan: 10,
    scrollMargin,
    getItemKey: (i) => {
      const it = items[i];
      return it.kind === "disc" ? `disc-${it.disc}` : rowKey(it.track);
    },
  });

  // "Back to what is playing": bring that row into view, unless it already is.
  const focus = useContext(FocusTrackContext);
  useEffect(() => {
    if (focus.trackId === null || !scrollEl || !listRef.current) return;
    const index = items.findIndex((it) => it.kind === "track" && it.track.id === focus.trackId);
    if (index < 0) return;
    // Measured here: `scrollMargin` is not up to date yet right after mounting.
    const view = scrollEl.getBoundingClientRect();
    const height = ROW_HEIGHT * (compact ? 0.75 : 1);
    const before = items.slice(0, index).reduce((sum, it) => sum + (it.kind === "disc" ? 40 * (compact ? 0.75 : 1) : height), 0);
    const top = listRef.current.getBoundingClientRect().top + before;
    if (top < view.top || top + height > view.bottom) {
      scrollEl.scrollTo({ top: scrollEl.scrollTop + top - view.top - (view.height - height) / 2 });
    }
    focus.done();
  }, [focus, items, scrollEl, compact]);

  const template = visible
    .map((c) => {
      const w = layout.widths[c] ?? COLUMNS[c].width;
      return COLUMNS[c].grow ? `minmax(${w}px, 1fr)` : `${w}px`;
    })
    .join(" ");
  const minWidth = visible.reduce((sum, c) => sum + (layout.widths[c] ?? COLUMNS[c].width) + 12, 24);
  const gridStyle = { gridTemplateColumns: template } as CSSProperties;

  const select = (id: number, e: React.MouseEvent) => {
    const r = nextSelection(selected, anchor.current, ids, id, { toggle: e.ctrlKey || e.metaKey, range: e.shiftKey });
    anchor.current = r.anchor;
    onSelect(r.selected);
  };

  // Ctrl/Cmd+A selects all, Escape clears.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest("input, textarea, select, [contenteditable=true]")) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        onSelect(new Set(ids));
      } else if (e.key === "Escape" && selected.size) onSelect(new Set());
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ids, selected, onSelect]);

  const startResize = (col: ColumnId, e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const startW = layout.widths[col] ?? COLUMNS[col].width;
    let current = layout;
    const move = (ev: PointerEvent) => {
      const w = Math.max(COLUMNS[col].minWidth, Math.round(startW + ev.clientX - startX));
      current = { ...current, widths: { ...current.widths, [col]: w } };
      setLayout(current);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.classList.remove("resizing");
    };
    document.body.classList.add("resizing");
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const toggleColumn = (col: ColumnId) => {
    const hidden = layout.hidden.includes(col) ? layout.hidden.filter((c) => c !== col) : [...layout.hidden, col];
    setLayout({ ...layout, hidden });
  };

  const cell = (col: ColumnId, t: TrackRow, index: number): ReactNode => {
    const playing = t.id === playingTrackId;
    switch (col) {
      case "no":
        return playing ? <Volume2 size={14} className="playing-icon" aria-label={tr.tracks.playing} /> : t.trackNo ?? "";
      case "title":
        return (
          <>
          <button
            className="title-cell"
            title={t.title}
            onClick={(e) => {
              e.stopPropagation();
              select(rowKey(t), e);
              props.onPlay(sorted, index);
            }}
          >
            {t.title}
          </button>
          <ExplicitBadge explicit={t.explicit} />
          </>
        );
      case "artist":
        return t.artist ? (
          <button
            className="link-cell"
            title={tr.tracks.openArtist(t.artist)}
            onClick={(e) => {
              e.stopPropagation();
              app.openArtist(t.artist);
            }}
          >
            {t.artist}
          </button>
        ) : null;
      case "album":
        return t.albumId !== null && t.album ? (
          <button
            className="link-cell"
            title={tr.tracks.openAlbum(t.album)}
            onClick={(e) => {
              e.stopPropagation();
              app.openAlbum(t.albumId!);
            }}
          >
            {t.album}
          </button>
        ) : (
          <span className="ellipsis" title={t.album}>{t.album}</span>
        );
      case "duration":
        return formatTime(t.durationMs);
      case "rating":
        return <StarRating value={t.rating} label={t.title} onRate={(v) => props.onRate(t, v)} />;
      case "genre":
        return <span className="ellipsis muted-cell" title={t.genre ?? ""}>{t.genre ?? ""}</span>;
      case "comment":
        return <CommentCell comment={t.comment} trackTitle={t.title} onSave={(c) => props.onComment(t, c)} />;
      case "quality":
        return (
          <span className="quality">
            {isRemotePath(t.path) && (
              <span className="remote-badge" title={tr.navidrome.streamed} aria-label={tr.navidrome.streamed}>
                <Cloud size={13} />
              </span>
            )}
            <span className={`format-badge${isLossless(t.format) ? " lossless" : ""}`}>{t.format}</span>
            {isHiRes(t) && <span className="hires-badge" title={t.bitDepth ? tr.quality.hiResHint(t.bitDepth) : undefined}>{tr.quality.hiRes}</span>}
            <span className="ellipsis">{qualityText(t)}</span>
            {isSuspicious(t.qualityVerdict) && (
              <span className="quality-flag" title={`${verdictText(t)} · ${tr.quality.suspiciousHint}`} aria-label={verdictText(t)}>
                <AlertTriangle size={13} />
              </span>
            )}
          </span>
        );
      case "dr":
        return t.dr !== null ? <DrBadge dr={t.dr} /> : "";
      case "year":
        return t.year ?? "";
      case "bpm":
        return t.bpm ? Math.round(t.bpm) : "";
      case "key":
        return <span className="ellipsis" title={t.musicalKey ?? undefined}>{formatKey(t)}</span>;
      case "dance":
        return t.danceability ?? "";
      case "plays":
        return t.playCount || "";
      case "lastPlayed":
        return <span className="muted-cell">{formatWhen(t.lastPlayed)}</span>;
      case "added":
        return <span className="muted-cell">{formatWhen(t.addedAt)}</span>;
    }
  };

  const trackIndex = new Map(sorted.map((t, i) => [rowKey(t), i]));

  /** Rows a drag starting on `t` carries: the selection if `t` is part of it. */
  const dragRows = (t: TrackRow): TrackRow[] => {
    const key = rowKey(t);
    if (selected.has(key)) return sorted.filter((r) => selected.has(rowKey(r)));
    anchor.current = key;
    onSelect(new Set([key]));
    return [t];
  };

  const canReorder = (e: React.DragEvent) => {
    if (!props.onReorder || sort) return null;
    const p = currentDrag(e);
    return p?.kind === "tracks" && p.playlistId === props.reorderPlaylistId && p.itemIds ? p : null;
  };

  const dropOnRow = (e: React.DragEvent, t: TrackRow) => {
    const p = canReorder(e);
    setDropAt(null);
    if (!p || !p.itemIds) return;
    e.preventDefault();
    const moving = new Set(p.itemIds);
    const key = rowKey(t);
    const r = e.currentTarget.getBoundingClientRect();
    const after = e.clientY > r.top + r.height / 2;
    // Insert before the first row at/after the drop point that is not being moved.
    const start = (trackIndex.get(key) ?? 0) + (after ? 1 : 0);
    const before = sorted.slice(start).find((row) => !moving.has(rowKey(row)));
    props.onReorder!(p.itemIds, before ? rowKey(before) : null);
  };

  return (
    <div className="track-table" style={{ minWidth }}>
      <div
        className="track-header"
        style={gridStyle}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ x: e.clientX, y: e.clientY });
        }}
      >
        {visible.map((c) => {
          const def = COLUMNS[c];
          const active = sort?.column === c;
          return (
            <div key={c} className={`th${def.align === "right" ? " right" : ""}`}>
              <button
                className="th-label"
                onClick={() => setSort(nextSort(sort, c))}
                title={t.tracks.sortBy(def.label === "#" ? t.tracks.number : def.label)}
              >
                {def.label}
                {active && (sort.dir === "asc" ? <ArrowUp size={12} /> : <ArrowDown size={12} />)}
              </button>
              <div
                className="col-resize"
                onPointerDown={(e) => startResize(c, e)}
                role="separator"
                aria-label={t.tracks.resize(def.label)}
              />
            </div>
          );
        })}
        <button
          className="icon-btn small columns-btn"
          aria-label={t.tracks.toggleColumns}
          title={t.tracks.columns}
          onClick={(e) => setMenu({ x: e.clientX, y: e.clientY })}
        >
          <Columns3 size={14} />
        </button>
      </div>

      <div ref={listRef} className="track-body" style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((v) => {
          const item = items[v.index];
          const style: CSSProperties = { transform: `translateY(${v.start - scrollMargin}px)` };
          if (item.kind === "disc") {
            return (
              <div key={v.key} data-index={v.index} ref={virtualizer.measureElement} className="disc-row" style={style}>
                CD {item.disc}
              </div>
            );
          }
          const t = item.track;
          const key = rowKey(t);
          const classes = ["track-row"];
          if (t.id === playingTrackId) classes.push("playing");
          if (selected.has(key)) classes.push("selected");
          if (props.isMatch && !props.isMatch(t)) classes.push("dimmed");
          if (dropAt?.key === key) classes.push(dropAt.after ? "drop-after" : "drop-before");
          return (
            <div
              key={v.key}
              data-index={v.index}
              ref={virtualizer.measureElement}
              className={classes.join(" ")}
              style={{ ...style, ...gridStyle }}
              aria-selected={selected.has(key)}
              onClick={(e) => select(key, e)}
              draggable={!!props.dragPayload}
              onDragStart={(e) => props.dragPayload && startDrag(e, props.dragPayload(dragRows(t)))}
              onDragEnd={() => {
                endDrag();
                setDropAt(null);
              }}
              onDragOver={(e) => {
                if (!canReorder(e)) return;
                e.preventDefault();
                e.dataTransfer.dropEffect = "move";
                const r = e.currentTarget.getBoundingClientRect();
                const after = e.clientY > r.top + r.height / 2;
                if (dropAt?.key !== key || dropAt.after !== after) setDropAt({ key, after });
              }}
              onDragLeave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node)) setDropAt((d) => (d?.key === key ? null : d));
              }}
              onDrop={(e) => dropOnRow(e, t)}
              onContextMenu={(e) => {
                if (!props.onContextMenu) return;
                e.preventDefault();
                let rows: TrackRow[];
                if (selected.has(key)) {
                  rows = sorted.filter((r) => selected.has(rowKey(r)));
                } else {
                  anchor.current = key;
                  onSelect(new Set([key]));
                  rows = [t];
                }
                props.onContextMenu(rows, e.clientX, e.clientY);
              }}
            >
              {visible.map((c) => (
                <div key={c} className={`td td-${c}${COLUMNS[c].align === "right" ? " right" : ""}`}>
                  {cell(c, t, trackIndex.get(key) ?? 0)}
                </div>
              ))}
            </div>
          );
        })}
      </div>

      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <div className="menu-heading">{t.tracks.columns}</div>
          {columns
            .filter((c) => c !== "title")
            .map((c) => (
              <label key={c} className="menu-item" role="menuitemcheckbox" aria-checked={!layout.hidden.includes(c)}>
                <input type="checkbox" checked={!layout.hidden.includes(c)} onChange={() => toggleColumn(c)} />
                {COLUMNS[c].label === "#" ? t.tracks.numberShort : COLUMNS[c].label}
              </label>
            ))}
          <button
            className="menu-item"
            onClick={() => {
              setLayout(defaults);
              setMenu(null);
            }}
          >
            {t.tracks.resetColumns}
          </button>
        </Menu>
      )}
    </div>
  );
}
