import { useCallback, useState } from "react";

export interface ColumnLayout {
  widths: Record<string, number>;
  hidden: string[];
}

/** Column widths and visibility, remembered per table in localStorage. */
export function useColumnLayout(storageKey: string, defaults: ColumnLayout) {
  const [layout, setLayout] = useState<ColumnLayout>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem(storageKey) ?? "null") as ColumnLayout | null;
      return saved ? { widths: { ...defaults.widths, ...saved.widths }, hidden: saved.hidden ?? defaults.hidden } : defaults;
    } catch {
      return defaults;
    }
  });

  const update = useCallback(
    (next: ColumnLayout) => {
      setLayout(next);
      localStorage.setItem(storageKey, JSON.stringify(next));
    },
    [storageKey],
  );

  return [layout, update] as const;
}

export type SortDir = "asc" | "desc";
export interface SortState {
  column: string;
  dir: SortDir;
}

/** Header click cycles: ascending, descending, original order. */
export function nextSort(current: SortState | null, column: string): SortState | null {
  if (!current || current.column !== column) return { column, dir: "asc" };
  if (current.dir === "asc") return { column, dir: "desc" };
  return null;
}

/** Selection rules of desktop lists: click, Ctrl/Cmd toggles, Shift selects a range. */
export function nextSelection(
  selected: Set<number>,
  anchor: number | null,
  ids: number[],
  clicked: number,
  mods: { toggle: boolean; range: boolean },
): { selected: Set<number>; anchor: number } {
  if (mods.range && anchor !== null) {
    const a = ids.indexOf(anchor);
    const b = ids.indexOf(clicked);
    if (a >= 0 && b >= 0) {
      const [from, to] = a < b ? [a, b] : [b, a];
      const range = ids.slice(from, to + 1);
      const next = mods.toggle ? new Set(selected) : new Set<number>();
      range.forEach((id) => next.add(id));
      return { selected: next, anchor };
    }
  }
  if (mods.toggle) {
    const next = new Set(selected);
    if (next.has(clicked)) next.delete(clicked);
    else next.add(clicked);
    return { selected: next, anchor: clicked };
  }
  return { selected: new Set([clicked]), anchor: clicked };
}
