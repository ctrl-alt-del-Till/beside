import { errorText } from "../lib/errors";
import { isRemotePath } from "../lib/navidrome";
import { t } from "../i18n";
import { useEffect, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { PanelRightOpen } from "lucide-react";
import { useApp } from "../lib/app";
import { DETAIL_TABS } from "../lib/dj";
import { analysisStart } from "../lib/analysis";
import { qualityStart } from "../lib/quality";
import { loudnessStart } from "../lib/loudness";
import { usePersistentState } from "../lib/persist";
import { enqueue, playTracks } from "../lib/player";
import { useTrackEdits } from "../lib/useTrackEdits";
import { revealTracks, type AlbumRating, type TrackRow } from "../lib/views";
import { Menu } from "./Menu";
import { TrackDetail } from "./TrackDetail";
import { rowKey, TrackTable, type ColumnId } from "./TrackTable";

/** Missing BPM, key or danceability. */
const needsAnalysis = (r: TrackRow) => !r.bpm || !r.musicalKey?.trim() || r.danceability === null;

const ALL: ColumnId[] = ["no", "title", "artist", "album", "duration", "rating", "genre", "comment", "quality", "dr", "year", "bpm", "key", "dance", "plays", "lastPlayed", "added"];

export interface RowAction {
  label: string;
  danger?: boolean;
  onClick: (rows: TrackRow[]) => void;
}

interface Props {
  tracks: TrackRow[];
  setTracks: Dispatch<SetStateAction<TrackRow[]>>;
  storageKey: string;
  playingTrackId: number | null;
  columns?: ColumnId[];
  defaultHidden?: ColumnId[];
  discHeaders?: boolean;
  /** Rating of an album changed (the list decides nothing: compare the id). */
  onAlbumRating?: (rating: AlbumRating, albumId: number) => void;
  /** Extra context-menu entries, e.g. "remove from playlist". */
  extraActions?: RowAction[];
  /** Delete/Backspace on a selection (playlists only). */
  onDelete?: (rows: TrackRow[]) => void;
  /** Set in playlists: rows can be reordered by dragging. */
  playlistId?: number;
  onReorder?: (itemIds: number[], beforeItemId: number | null) => void;
  /** Set: rows it returns false for are dimmed (e.g. other genres in an album). */
  isMatch?: (track: TrackRow) => boolean;
}

/** Track table with selection, playback, editing, context menu and the detail panel. */
export function TrackList({ tracks, setTracks, storageKey, playingTrackId, columns = ALL, defaultHidden, discHeaders, onAlbumRating, extraActions, onDelete, playlistId, onReorder, isMatch }: Props) {
  const app = useApp();
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [menu, setMenu] = useState<{ rows: TrackRow[]; x: number; y: number } | null>(null);
  const { onRate, onComment, onDance } = useTrackEdits(setTracks, onAlbumRating);

  const selectedRows = useMemo(() => tracks.filter((t) => selected.has(rowKey(t))), [tracks, selected]);
  const detail = selectedRows.length === 1 ? selectedRows[0] : null;
  const [detailOpen, setDetailOpen] = usePersistentState("ui.detail.open", "1", ["1", "0"]);
  const showDetail = detail !== null && detailOpen === "1";
  const [detailTab, setDetailTab] = usePersistentState("ui.detail.tab", "details", DETAIL_TABS);

  // Ctrl/Cmd+P: add the selection to a playlist. Delete: remove from playlist.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest("input, textarea, select, [contenteditable=true]") || !selectedRows.length) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        app.addToPlaylist(selectedRows.map((r) => r.id));
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "i") {
        e.preventDefault();
        app.editTags(selectedRows);
      } else if (onDelete && (e.key === "Delete" || e.key === "Backspace")) {
        e.preventDefault();
        onDelete(selectedRows);
        setSelected(new Set());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selectedRows, app, onDelete]);

  // Navidrome songs: no file to write into or to show.
  const fileActions = !menu?.rows.some((r) => isRemotePath(r.path));
  const actions: RowAction[] = [
    { label: t.menu.play, onClick: (rows) => playTracks(rows.map((r) => r.id), 0) },
    { label: t.menu.enqueue, onClick: (rows) => enqueue(rows.map((r) => r.id)) },
    { label: t.menu.addToPlaylistKey, onClick: (rows) => app.addToPlaylist(rows.map((r) => r.id)) },
    ...(fileActions
      ? [
          { label: t.menu.editTagsKey, onClick: (rows: TrackRow[]) => app.editTags(rows) },
          { label: t.menu.findLyrics, onClick: (rows: TrackRow[]) => app.findLyrics(rows) },
          // One song or one album: a cover belongs to an album, never to a mixed selection.
          ...(menu && new Set(menu.rows.map((r) => r.albumId ?? `t${r.id}`)).size === 1
            ? [{ label: t.menu.findCover, onClick: (rows: TrackRow[]) => app.findCover(rows) }]
            : []),
          { label: t.menu.discogs, onClick: (rows: TrackRow[]) => app.findDiscogs(rows) },
        ]
      : []),
    ...(menu?.rows.some(needsAnalysis)
      ? [
          {
            label: t.menu.analyse,
            onClick: (rows: TrackRow[]) =>
              analysisStart(rows.filter(needsAnalysis).map((r) => r.id)).then(
                () => app.toast(t.menu.analyseStarted),
                (e) => app.toast(errorText(e)),
              ),
          },
        ]
      : []),
    {
      label: t.menu.checkQuality,
      onClick: (rows: TrackRow[]) =>
        qualityStart(rows.map((r) => r.id)).then(
          () => app.toast(t.menu.checkQualityStarted),
          (e) => app.toast(errorText(e)),
        ),
    },
    {
      label: t.menu.measureLoudness,
      onClick: (rows: TrackRow[]) =>
        loudnessStart(rows.map((r) => r.id)).then(
          () => app.toast(t.menu.measureLoudnessStarted),
          (e) => app.toast(errorText(e)),
        ),
    },
    ...(fileActions
      ? [{ label: t.menu.reveal, onClick: (rows: TrackRow[]) => revealTracks(rows.map((r) => r.id)).catch((e) => app.toast(errorText(e))) }]
      : []),
    ...(extraActions ?? []),
  ];

  return (
    <div className={`track-list${showDetail ? " with-detail" : detail ? " with-rail" : ""}`}>
      <div className="track-list-main">
        <TrackTable
          tracks={tracks}
          columns={columns}
          defaultHidden={defaultHidden}
          storageKey={storageKey}
          playingTrackId={playingTrackId}
          discHeaders={discHeaders}
          isMatch={isMatch}
          selected={selected}
          onSelect={setSelected}
          onPlay={(ordered, index) => playTracks(ordered.map((t) => t.id), index)}
          onRate={onRate}
          onComment={onComment}
          onContextMenu={(rows, x, y) => setMenu({ rows, x, y })}
          dragPayload={(rows) => ({
            kind: "tracks",
            trackIds: rows.map((r) => r.id),
            itemIds: playlistId !== undefined ? rows.map((r) => r.itemId!) : undefined,
            playlistId,
            label: rows.length === 1 ? rows[0].title : `${rows.length} Titel`,
          })}
          reorderPlaylistId={playlistId}
          onReorder={onReorder}
        />
      </div>
      {detail && showDetail && (
        <TrackDetail track={detail} playing={detail.id === playingTrackId} onClose={() => setDetailOpen("0")} tab={detailTab} onTab={setDetailTab} onDance={(v) => onDance(detail, v).catch((e) => app.toast(errorText(e)))} />
      )}
      {detail && !showDetail && (
        <button className="detail-rail" aria-label={t.detail.show} title={t.detail.showHint} onClick={() => setDetailOpen("1")}>
          <PanelRightOpen size={16} />
        </button>
      )}
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <div className="menu-heading">{menu.rows.length === 1 ? menu.rows[0].title : `${menu.rows.length} Titel`}</div>
          {actions.map((a) => (
            <button
              key={a.label}
              className={`menu-item${a.danger ? " danger" : ""}`}
              onClick={() => {
                a.onClick(menu.rows);
                setMenu(null);
              }}
            >
              {a.label}
            </button>
          ))}
          {menu.rows.length === 1 && (menu.rows[0].camelot || menu.rows[0].bpm) && (
            <button
              className="menu-item"
              onClick={() => {
                setSelected(new Set([rowKey(menu.rows[0])]));
                setDetailTab("dj");
                setDetailOpen("1");
                setMenu(null);
              }}
            >
              {t.menu.matching}
            </button>
          )}
          {menu.rows.length === 1 && menu.rows[0].albumId !== null && (
            <button className="menu-item" onClick={() => { app.openAlbum(menu.rows[0].albumId!); setMenu(null); }}>
              {t.menu.goToAlbum}
            </button>
          )}
          {menu.rows.length === 1 && (
            <button className="menu-item" onClick={() => { app.openArtist(menu.rows[0].artist); setMenu(null); }}>
              {t.menu.goToArtist}
            </button>
          )}
        </Menu>
      )}
    </div>
  );
}
