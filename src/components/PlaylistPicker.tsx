import { t } from "../i18n";
import { Check, ListMusic, Minus, Plus } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { PlaylistInfo } from "../lib/playlists";
import { modalRoot } from "../lib/modal";

/** Planned change per playlist: add the missing tracks, or remove all of them. */
export type MemberChange = "add" | "remove";

interface Props {
  playlists: PlaylistInfo[];
  count: number;
  /** Playlist id → how many of the tracks it already contains (absent = none). */
  membership: Map<number, number>;
  onPick: (playlistId: number) => void;
  onCreate: (name: string) => void;
  onApply: (changes: Map<number, MemberChange>) => void;
  onClose: () => void;
}

const RECENT = 5;

type CheckState = "on" | "off" | "mixed";

/** Next planned change when the check mark is clicked: off → on → off, partial → on → off → partial. */
function cycle(present: number, count: number, change: MemberChange | undefined): MemberChange | undefined {
  const full = present >= count;
  if (present === 0) return change ? undefined : "add";
  if (full) return change ? undefined : "remove";
  return change === undefined ? "add" : change === "add" ? "remove" : undefined;
}

/**
 * Quick picker: type to filter, arrows + Enter to add, recently used on top. Check marks show
 * where the tracks already are; ticking or unticking several and saving adds or removes them.
 */
export function PlaylistPicker({ playlists, count, membership, onPick, onCreate, onApply, onClose }: Props) {
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const [changes, setChanges] = useState<Map<number, MemberChange>>(new Map());

  const present = (id: number) => membership.get(id) ?? 0;
  const stateOf = (id: number): CheckState => {
    const c = changes.get(id);
    if (c === "add") return "on";
    if (c === "remove") return "off";
    const n = present(id);
    return n === 0 ? "off" : n >= count ? "on" : "mixed";
  };
  const toggle = (id: number) =>
    setChanges((prev) => {
      const next = new Map(prev);
      const c = cycle(present(id), count, prev.get(id));
      if (c) next.set(id, c);
      else next.delete(id);
      return next;
    });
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
      <div className="picker" role="dialog" aria-label={t.picker.label} onMouseDown={(e) => e.stopPropagation()}>
        <div className="picker-head">
          {t.picker.title(count)}
        </div>
        <input
          className="picker-input"
          autoFocus
          placeholder={t.picker.placeholder}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((a) => (a + 1) % total);
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => (a - 1 + total) % total);
            } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
              e.preventDefault();
              if (active < entries.length) toggle(entries[active].p.id);
            } else if (e.key === "s" && (e.ctrlKey || e.metaKey)) {
              e.preventDefault();
              if (changes.size) onApply(changes);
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
              {i === 0 && recent && <div className="picker-group">{t.picker.recent}</div>}
              {!recent && i > 0 && entries[i - 1].recent && <div className="picker-group">{t.picker.all}</div>}
              <div
                data-index={i}
                role="option"
                aria-selected={i === active}
                className={`picker-item${i === active ? " active" : ""}${changes.has(p.id) ? " changed" : ""}`}
                onMouseEnter={() => setActive(i)}
                onClick={() => choose(i)}
              >
                <CheckBox
                  state={stateOf(p.id)}
                  label={t.picker.toggle(p.name)}
                  title={present(p.id) ? t.picker.contains(present(p.id), count) : t.picker.toggleHint}
                  onToggle={() => toggle(p.id)}
                />
                <ListMusic size={16} />
                <span className="picker-name">{p.name}</span>
                <span className="picker-count">{p.trackCount}</span>
              </div>
            </div>
          ))}
          <button
            data-index={entries.length}
            className={`picker-item create${active === entries.length ? " active" : ""}`}
            onMouseEnter={() => setActive(entries.length)}
            onClick={() => choose(entries.length)}
          >
            <Plus size={16} />
            <span className="picker-name">{filter.trim() ? t.picker.newNamed(filter.trim()) : t.picker.new}</span>
          </button>
        </div>
        <div className="picker-foot">
          <span>{t.picker.keys}</span>
          {changes.size > 0 && (
            <span className="picker-apply">
              <button className="btn" onClick={() => setChanges(new Map())}>
                {t.picker.reset}
              </button>
              <button className="btn primary" onClick={() => onApply(changes)}>
                {t.picker.apply(changes.size)}
              </button>
            </span>
          )}
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}

function CheckBox({ state, label, title, onToggle }: { state: CheckState; label: string; title: string; onToggle: () => void }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={state === "on" ? true : state === "mixed" ? "mixed" : false}
      aria-label={label}
      title={title}
      tabIndex={-1}
      className={`picker-check ${state}`}
      onMouseDown={(e) => e.preventDefault()}
      onClick={(e) => {
        e.stopPropagation();
        onToggle();
      }}
    >
      {state === "on" ? <Check size={13} strokeWidth={3} /> : state === "mixed" ? <Minus size={13} strokeWidth={3} /> : null}
    </button>
  );
}
