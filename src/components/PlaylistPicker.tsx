import { locale } from "../i18n";
import { ListMusic, Plus } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { PlaylistInfo } from "../lib/playlists";

interface Props {
  playlists: PlaylistInfo[];
  count: number;
  onPick: (playlistId: number) => void;
  onCreate: (name: string) => void;
  onClose: () => void;
}

const RECENT = 5;

/** Quick picker: type to filter, arrows + Enter to choose, recently used on top. */
export function PlaylistPicker({ playlists, count, onPick, onCreate, onClose }: Props) {
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);

  const entries = useMemo(() => {
    const f = filter.trim().toLowerCase();
    const byName = [...playlists].sort((a, b) => a.name.localeCompare(b.name, "de", { sensitivity: "base" }));
    if (f) return byName.filter((p) => p.name.toLowerCase().includes(f)).map((p) => ({ p, recent: false }));
    const recent = [...playlists]
      .filter((p) => p.lastUsedAt)
      .sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0))
      .slice(0, RECENT);
    const recentIds = new Set(recent.map((p) => p.id));
    return [...recent.map((p) => ({ p, recent: true })), ...byName.filter((p) => !recentIds.has(p.id)).map((p) => ({ p, recent: false }))];
  }, [playlists, filter]);

  // Last row: create a new playlist (named after the filter text, if any).
  const total = entries.length + 1;
  useEffect(() => setActive(0), [filter]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const choose = (i: number) => {
    if (i < entries.length) onPick(entries[i].p.id);
    else onCreate(filter.trim());
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={onClose}>
      <div className="picker" role="dialog" aria-label="Zu Playlist hinzufügen" onMouseDown={(e) => e.stopPropagation()}>
        <div className="picker-head">
          {count === 1 ? "1 Titel" : `${count.toLocaleString(locale)} Titel`} zu Playlist hinzufügen
        </div>
        <input
          className="picker-input"
          autoFocus
          placeholder="Playlist suchen oder neuen Namen eingeben …"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((a) => (a + 1) % total);
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => (a - 1 + total) % total);
            } else if (e.key === "Enter") {
              e.preventDefault();
              choose(active);
            } else if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
        />
        <div className="picker-list" ref={listRef} role="listbox">
          {entries.map(({ p, recent }, i) => (
            <div key={p.id}>
              {i === 0 && recent && <div className="picker-group">Zuletzt benutzt</div>}
              {!recent && i > 0 && entries[i - 1].recent && <div className="picker-group">Alle Playlists</div>}
              <button
                data-index={i}
                role="option"
                aria-selected={i === active}
                className={`picker-item${i === active ? " active" : ""}`}
                onMouseEnter={() => setActive(i)}
                onClick={() => choose(i)}
              >
                <ListMusic size={16} />
                <span className="picker-name">{p.name}</span>
                <span className="picker-count">{p.trackCount}</span>
              </button>
            </div>
          ))}
          <button
            data-index={entries.length}
            className={`picker-item create${active === entries.length ? " active" : ""}`}
            onMouseEnter={() => setActive(entries.length)}
            onClick={() => choose(entries.length)}
          >
            <Plus size={16} />
            <span className="picker-name">{filter.trim() ? `Neue Playlist „${filter.trim()}“` : "Neue Playlist …"}</span>
          </button>
        </div>
        <div className="picker-foot">↑↓ wählen · Enter hinzufügen · Esc abbrechen</div>
      </div>
    </div>,
    document.body,
  );
}
