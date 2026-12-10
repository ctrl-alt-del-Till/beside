import { invoke } from "@tauri-apps/api/core";
import type { TrackRow } from "./views";

export type Period = { kind: "days"; days: number } | { kind: "year"; year: number } | { kind: "all" };

export interface Totals {
  plays: number;
  listenMs: number;
  tracks: number;
  artists: number;
  albums: number;
}

export interface Point {
  key: string;
  listenMs: number;
  plays: number;
}

export interface Share {
  genre: string;
  plays: number;
}

export interface ListeningStats {
  from: number;
  to: number;
  totals: Totals;
  previous: Totals | null;
  topArtists: { name: string; plays: number; listenMs: number; cover: string | null }[];
  topAlbums: { id: number; title: string; artist: string; cover: string | null; plays: number }[];
  topTracks: { track: TrackRow; plays: number; cover: string | null }[];
  bucket: "day" | "month";
  timeline: Point[];
  /** [weekday, 0 = Sunday][hour] → plays */
  heatmap: number[][];
  genres: Share[];
  historySince: number | null;
  years: number[];
}

export interface LibraryStats {
  tracks: number;
  albums: number;
  artists: number;
  sizeBytes: number;
  durationMs: number;
  lossless: number;
  neverPlayed: number;
  totalPlays: number;
  ratings: number[];
  added: Point[];
  formats: Share[];
}

export const statsListening = (period: Period) => invoke<ListeningStats>("stats_listening", { period });
export const statsLibrary = () => invoke<{ library: LibraryStats; rediscover: TrackRow[] }>("stats_library");

const pad = (n: number) => String(n).padStart(2, "0");
const dayKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const monthKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}`;

/** All buckets from `from` to `to` (unix seconds), with gaps filled with zero. */
export function fillTimeline(points: Point[], bucket: "day" | "month", from: number, to: number): Point[] {
  const byKey = new Map(points.map((p) => [p.key, p]));
  const out: Point[] = [];
  const d = new Date(from * 1000);
  const end = new Date(Math.min(to, Date.now() / 1000 + 1) * 1000);
  if (bucket === "month") d.setDate(1);
  d.setHours(12, 0, 0, 0);
  // Bounded, in case of odd input.
  for (let i = 0; i < 2000 && d <= end; i++) {
    const key = bucket === "day" ? dayKey(d) : monthKey(d);
    out.push(byKey.get(key) ?? { key, listenMs: 0, plays: 0 });
    if (bucket === "day") d.setDate(d.getDate() + 1);
    else d.setMonth(d.getMonth() + 1);
  }
  return out;
}
