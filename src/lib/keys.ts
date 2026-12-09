/** Musical keys: display as Camelot + note name, sorting along the Camelot wheel. */
import type { TrackRow } from "./views";

const NAMES: Record<string, string> = {
  "1A": "Abm", "2A": "Ebm", "3A": "Bbm", "4A": "Fm", "5A": "Cm", "6A": "Gm",
  "7A": "Dm", "8A": "Am", "9A": "Em", "10A": "Bm", "11A": "F#m", "12A": "Dbm",
  "1B": "B", "2B": "F#", "3B": "Db", "4B": "Ab", "5B": "Eb", "6B": "Bb",
  "7B": "F", "8B": "C", "9B": "G", "10B": "D", "11B": "A", "12B": "E",
};

/** All 24 codes, row A (minor) and row B (major). */
export const CAMELOT_CODES = [
  ...Array.from({ length: 12 }, (_, i) => `${i + 1}A`),
  ...Array.from({ length: 12 }, (_, i) => `${i + 1}B`),
];

export const keyName = (code: string) => NAMES[code] ?? code;

export type KeyFormat = "both" | "camelot" | "raw";
export const KEY_FORMATS: KeyFormat[] = ["both", "camelot", "raw"];
const STORAGE = "ui.keyFormat";

export function loadKeyFormat(): KeyFormat {
  const v = localStorage.getItem(STORAGE);
  return KEY_FORMATS.includes(v as KeyFormat) ? (v as KeyFormat) : "both";
}

export function saveKeyFormat(f: KeyFormat) {
  localStorage.setItem(STORAGE, f);
}

const format = loadKeyFormat();

/** "3A · Bbm", "3A" or the tag value, depending on the setting. */
export function formatKey(t: Pick<TrackRow, "camelot" | "musicalKey">): string {
  if (!t.camelot || format === "raw") return t.musicalKey ?? "";
  return format === "camelot" ? t.camelot : `${t.camelot} · ${keyName(t.camelot)}`;
}

/** Sort value along the wheel: 1A, 1B, 2A, 2B …; unknown keys last. */
export function keyOrder(t: Pick<TrackRow, "camelot">): number {
  if (!t.camelot) return 999;
  const n = parseInt(t.camelot, 10);
  return n * 2 + (t.camelot.endsWith("B") ? 1 : 0);
}

/** The key and the keys that mix with it: ±1 on the wheel and the relative major/minor. */
export function compatibleKeys(code: string): string[] {
  const n = parseInt(code, 10);
  const letter = code.endsWith("B") ? "B" : "A";
  const wrap = (x: number) => ((x - 1 + 12) % 12) + 1;
  return [code, `${wrap(n + 1)}${letter}`, `${wrap(n - 1)}${letter}`, `${n}${letter === "A" ? "B" : "A"}`];
}
