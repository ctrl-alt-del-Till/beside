import { ListMusic, Pencil, Play, Shuffle, Sparkles } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useApp } from "../lib/app";
import { playTracks } from "../lib/player";
import { getPlaylist, moveInPlaylist, removeFromPlaylist, renamePlaylist, type PlaylistDetail } from "../lib/playlists";
import { countLabel, formatLongDuration, type TrackRow } from "../lib/views";
import { TrackList } from "./TrackList";

interface Props {
  playlistId: number;
  playingTrackId: number | null;
  revision: number;
  /** Changes when playlists changed elsewhere (e.g. tracks added from another view). */
  playlistsRevision: number;
  /** Changes when ratings, comments or play counts changed (smart playlists follow). */
  dataRevision: number;
  onChanged: () => void;
}

function shuffled<T>(items: T[]): T[] {
  const out = [...items];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

export function PlaylistView({ playlistId, playingTrackId, revision, playlistsRevision, dataRevision, onChanged }: Props) {
  const app = useApp();
  const [playlist, setPlaylist] = useState<PlaylistDetail | null>(null);
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  const [missing, setMissing] = useState(false);
  const [editingName, setEditingName] = useState(false);

  const load = useCallback(() => {
    getPlaylist(playlistId).then((p) => {
      setPlaylist(p);
      setTracks(p?.tracks ?? []);
      setMissing(p === null);
    }, console.error);
  }, [playlistId]);
  useEffect(load, [load, revision, playlistsRevision]);
  // Smart playlists are live: re-run the rules when ratings or play counts change.
  const isSmart = !!playlist?.rules;
  useEffect(() => {
    if (!isSmart) return;
    const t = window.setTimeout(load, 400);
    return () => clearTimeout(t);
  }, [dataRevision, isSmart, load]);

  const remove = useCallback(
    async (rows: TrackRow[]) => {
      const ids = rows.map((r) => r.itemId!).filter((id) => id !== undefined);
      await removeFromPlaylist(playlistId, ids);
      setTracks((ts) => ts.filter((t) => !ids.includes(t.itemId!)));
      onChanged();
      app.toast(`${countLabel(ids.length, "Titel", "Titel")} entfernt.`);
    },
    [playlistId, onChanged, app],
  );

  const reorder = useCallback(
    async (itemIds: number[], before: number | null) => {
      // Show the new order right away, then store it.
      setTracks((ts) => {
        const moving = new Set(itemIds);
        const moved = ts.filter((t) => moving.has(t.itemId!));
        const rest = ts.filter((t) => !moving.has(t.itemId!));
        const at = before === null ? rest.length : rest.findIndex((t) => t.itemId === before);
        rest.splice(at < 0 ? rest.length : at, 0, ...moved);
        return rest;
      });
      await moveInPlaylist(playlistId, itemIds, before);
    },
    [playlistId],
  );

  if (missing) return <section className="view"><p className="muted">Diese Playlist gibt es nicht mehr.</p></section>;
  if (!playlist) return <section className="view" />;

  const ids = tracks.map((t) => t.id);
  const duration = tracks.reduce((s, t) => s + t.durationMs, 0);

  return (
    <section className="view">
      <header className="playlist-header">
        <div className={`playlist-icon${playlist.rules ? " smart" : ""}`}>
          {playlist.rules ? <Sparkles size={56} strokeWidth={1.25} /> : <ListMusic size={56} strokeWidth={1.25} />}
        </div>
        <div className="album-header-text">
          <div className="eyebrow">{playlist.rules ? "Smart-Playlist · aktualisiert sich selbst" : "Playlist"}</div>
          {editingName ? (
            <input
              className="playlist-name-input"
              autoFocus
              defaultValue={playlist.name}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                if (e.key === "Escape") setEditingName(false);
              }}
              onBlur={async (e) => {
                const name = e.currentTarget.value;
                setEditingName(false);
                if (name.trim() && name !== playlist.name) {
                  await renamePlaylist(playlist.id, name);
                  setPlaylist({ ...playlist, name: name.trim() });
                  onChanged();
                }
              }}
            />
          ) : (
            <h1 className="playlist-title" onDoubleClick={() => setEditingName(true)} title="Doppelklick zum Umbenennen">
              {playlist.name}
            </h1>
          )}
          <div className="album-header-meta">
            {countLabel(tracks.length, "Titel", "Titel")}
            {tracks.length > 0 && ` · ${formatLongDuration(duration)}`}
          </div>
          <div className="album-header-actions">
            <button className="btn primary large" disabled={!tracks.length} onClick={() => playTracks(ids, 0)}>
              <Play size={16} fill="currentColor" /> Abspielen
            </button>
            <button className="btn large" disabled={!tracks.length} onClick={() => playTracks(shuffled(ids), 0)}>
              <Shuffle size={16} /> Zufall
            </button>
            {playlist.rules && (
              <button className="btn large" onClick={() => app.editSmart({ id: playlist.id, name: playlist.name, rules: playlist.rules! })}>
                <Pencil size={16} /> Regeln bearbeiten
              </button>
            )}
          </div>
        </div>
      </header>
      {tracks.length === 0 ? (
        <p className="muted">
          {playlist.rules
            ? "Gerade passt kein Titel zu den Regeln."
            : "Noch leer. Füge Titel per Rechtsklick „Zu Playlist hinzufügen“, mit Strg+P oder über „+ Playlist“ im Album hinzu."}
        </p>
      ) : playlist.rules ? (
        <TrackList
          tracks={tracks}
          setTracks={setTracks}
          storageKey="smart"
          playingTrackId={playingTrackId}
          defaultHidden={["year", "bpm", "key", "comment"]}
        />
      ) : (
        <TrackList
          tracks={tracks}
          setTracks={setTracks}
          storageKey="playlist"
          playingTrackId={playingTrackId}
          defaultHidden={["year", "bpm", "key", "plays", "comment"]}
          extraActions={[{ label: "Aus Playlist entfernen   Entf", danger: true, onClick: remove }]}
          onDelete={remove}
          playlistId={playlistId}
          onReorder={reorder}
        />
      )}
    </section>
  );
}
