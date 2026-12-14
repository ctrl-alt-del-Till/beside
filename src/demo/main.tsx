// README screenshot demo: the real UI with an invented library instead of the Rust backend.
// Open demo.html?shot=albums|album|search|stats|dj|quality|spectrogram|signal|eq|playing (see scripts/screenshots.sh). Not shipped.

import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { albums, COVERS, details, genreOf, history, LOSSY_SOURCE, NOW, rng, tracks } from "./data";
import type { Period } from "../lib/stats";
import type { TrackRow } from "../lib/views";

// The screenshot to show.
const shot = new URLSearchParams(location.search).get("shot") ?? "albums";

localStorage.setItem("ui.lang", "en");
localStorage.setItem("ui.detail.open", ["dj", "quality", "spectrogram"].includes(shot) ? "1" : "0");
localStorage.setItem("ui.detail.tab", shot === "dj" ? "dj" : "details");
// Album table columns per shot (the DR column starts hidden in the app).
const albumHidden: Record<string, string[]> = {
  dj: ["artist", "genre", "comment", "quality", "dr", "plays", "lastPlayed", "added", "year"],
  quality: ["artist", "genre", "comment", "bpm", "key", "plays", "lastPlayed", "added", "year"],
  spectrogram: ["artist", "genre", "comment", "bpm", "key", "plays", "lastPlayed", "added", "year"],
};
localStorage.setItem("columns:album", JSON.stringify({ widths: {}, hidden: albumHidden[shot] ?? ["artist", "year", "bpm", "key", "plays", "lastPlayed", "added", "dr"], seen: ["dr"] }));

const DAY = 86_400;
const byId = new Map(tracks.map((t) => [t.id, t]));
const playable = (t: TrackRow) => ({
  id: t.id, title: t.title, artist: t.artist, album: t.album, albumId: t.albumId, durationMs: t.durationMs, format: t.format,
  sampleRate: t.sampleRate, bitDepth: t.bitDepth, explicit: t.explicit, cover: `demo${t.albumId}`,
});
const queue = details.get(1)!.tracks.map(playable);
const playing = queue[2];

const playlistTree = {
  folders: [{ id: 1, name: "DJ Sets", parentId: null, position: 0, collapsed: false }],
  playlists: [
    { id: 1, name: "5 Stars", folderId: null, position: 0, pinned: true, trackCount: 64, durationMs: 15_840_000, lastUsedAt: NOW, smart: true },
    { id: 2, name: "Sunday Morning", folderId: null, position: 1, pinned: true, trackCount: 38, durationMs: 9_120_000, lastUsedAt: NOW, smart: false },
    { id: 3, name: "Warm-up 118–122", folderId: 1, position: 0, pinned: false, trackCount: 24, durationMs: 8_400_000, lastUsedAt: NOW, smart: true },
    { id: 4, name: "Peak Time", folderId: 1, position: 1, pinned: false, trackCount: 31, durationMs: 11_200_000, lastUsedAt: NOW, smart: false },
    { id: 5, name: "Road Trip", folderId: null, position: 2, pinned: false, trackCount: 52, durationMs: 12_480_000, lastUsedAt: NOW, smart: false },
    { id: 6, name: "Focus", folderId: null, position: 3, pinned: false, trackCount: 45, durationMs: 14_100_000, lastUsedAt: NOW, smart: false },
    { id: 7, name: "Never played", folderId: null, position: 4, pinned: false, trackCount: 112, durationMs: 27_600_000, lastUsedAt: NOW, smart: true },
  ],
};

// ---------- Search ----------

function search({ query }: { query: string }) {
  const q = query.trim().toLowerCase();
  const hit = (s: string | null) => !!s && s.toLowerCase().includes(q);
  const trackHits = tracks.filter((t) => hit(t.title) || hit(t.artist) || hit(t.album) || hit(t.genre));
  const albumHits = albums.filter((a) => hit(a.title) || hit(a.artist));
  const artistNames = [...new Set([...albumHits.map((a) => a.artist), ...trackHits.map((t) => t.artist)])].slice(0, 5);
  return {
    albums: albumHits,
    artists: artistNames.map((name) => ({ name, trackCount: tracks.filter((t) => t.artist === name).length, cover: `demo${tracks.find((t) => t.artist === name)!.albumId}` })),
    tracks: trackHits,
    trackTotal: trackHits.length,
    corrected: false,
    tookMs: 4,
  };
}

// ---------- Statistics (same shape as src-tauri/src/library/stats.rs) ----------

const pad = (n: number) => String(n).padStart(2, "0");
const dayKey = (s: number) => {
  const d = new Date(s * 1000);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};
const monthKey = (s: number) => dayKey(s).slice(0, 7);

function range(p: Period): [number, number] {
  if (p.kind === "days") return [NOW - p.days * DAY, NOW + 1];
  if (p.kind === "year") return [new Date(p.year, 0, 1).getTime() / 1000, new Date(p.year + 1, 0, 1).getTime() / 1000];
  return [0, NOW + 1];
}

function totals(from: number, to: number) {
  const plays = history.filter((h) => h.at >= from && h.at < to).map((h) => byId.get(h.trackId)!);
  return {
    plays: plays.length,
    listenMs: plays.reduce((s, t) => s + t.durationMs, 0),
    tracks: new Set(plays.map((t) => t.id)).size,
    artists: new Set(plays.map((t) => t.artist)).size,
    albums: new Set(plays.map((t) => t.albumId)).size,
  };
}

function countBy<T>(items: T[], key: (t: T) => string | number) {
  const m = new Map<string | number, T[]>();
  for (const i of items) m.set(key(i), [...(m.get(key(i)) ?? []), i]);
  return [...m.entries()].sort((a, b) => b[1].length - a[1].length);
}

function listening({ period }: { period: Period }) {
  const [from, to] = range(period);
  const inRange = history.filter((h) => h.at >= from && h.at < to);
  const plays = inRange.map((h) => byId.get(h.trackId)!);
  const prev = period.kind === "days" ? totals(from - (to - 1 - from), from) : period.kind === "year" ? totals(...range({ kind: "year", year: period.year - 1 })) : null;
  const bucket = period.kind === "days" && period.days <= 92 ? "day" : "month";
  const heatmap = Array.from({ length: 7 }, () => Array(24).fill(0));
  for (const h of inRange) {
    const d = new Date(h.at * 1000);
    heatmap[d.getDay()][d.getHours()]++;
  }
  const historySince = history[0]?.at ?? null;
  return {
    from: period.kind === "all" ? historySince : from,
    to,
    totals: totals(from, to),
    previous: prev,
    topArtists: countBy(plays, (t) => t.artist).slice(0, 10).map(([name, ts]) => ({ name, plays: ts.length, listenMs: ts.reduce((s, t) => s + t.durationMs, 0), cover: `demo${ts[0].albumId}` })),
    topAlbums: countBy(plays, (t) => t.albumId!).slice(0, 12).map(([id, ts]) => ({ id, title: ts[0].album, artist: ts[0].artist, cover: `demo${id}`, plays: ts.length })),
    topTracks: countBy(plays, (t) => t.id).slice(0, 50).map(([, ts]) => ({ track: ts[0], plays: ts.length, cover: `demo${ts[0].albumId}` })),
    bucket,
    timeline: countBy(inRange, (h) => (bucket === "day" ? dayKey(h.at) : monthKey(h.at)))
      .map(([key, hs]) => ({ key, plays: hs.length, listenMs: hs.reduce((s, h) => s + byId.get(h.trackId)!.durationMs, 0) }))
      .sort((a, b) => String(a.key).localeCompare(String(b.key))),
    heatmap,
    genres: countBy(plays, (t) => t.genre ?? "").slice(0, 10).map(([genre, ts]) => ({ genre, plays: ts.length })),
    historySince,
    years: [...new Set(history.map((h) => new Date(h.at * 1000).getFullYear()))].sort((a, b) => b - a),
  };
}

function libraryStats() {
  const ratings = [0, 0, 0, 0, 0, 0];
  tracks.forEach((t) => ratings[t.rating]++);
  const formats = countBy(tracks, (t) => t.format).map(([genre, ts]) => ({ genre: String(genre), plays: ts.length }));
  const r = rng(7);
  const added = Array.from({ length: 12 }, (_, i) => {
    const d = new Date();
    d.setMonth(d.getMonth() - 11 + i, 1);
    return { key: monthKey(d.getTime() / 1000), listenMs: 0, plays: Math.floor(10 + r() * 80) };
  });
  return {
    library: {
      tracks: 4_812, albums: 402, artists: 236, sizeBytes: 168_400_000_000, durationMs: 1_155_000_000,
      lossless: 3_610, neverPlayed: 1_204, totalPlays: 23_918, ratings: ratings.map((n) => n * 26), added, formats: formats.map((f) => ({ ...f, plays: f.plays * 26 })),
    },
    rediscover: tracks.filter((t) => t.albumId === 12 || t.albumId === 8).slice(0, 8).map((t) => ({ ...t, playCount: 14 + (t.id % 9) })),
  };
}

// ---------- DJ, quality, signal path ----------

const CAMELOT_NUM = (c: string | null) => (c ? Number(c.slice(0, -1)) : 0);
function matchingTracks({ trackId }: { trackId: number }) {
  const ref = byId.get(trackId)!;
  return tracks
    .filter((t) => t.id !== trackId && t.bpm && ref.bpm && t.camelot && ref.camelot)
    .map((t) => {
      const [a, b] = [CAMELOT_NUM(ref.camelot), CAMELOT_NUM(t.camelot)];
      const sameMode = ref.camelot!.slice(-1) === t.camelot!.slice(-1);
      const dist = Math.min(Math.abs(a - b), 12 - Math.abs(a - b));
      const relation = sameMode && dist === 0 ? "same" : sameMode && dist === 1 ? "adjacent" : !sameMode && dist === 0 ? "relative" : null;
      const bpmDiff = ((t.bpm! - ref.bpm!) / ref.bpm!) * 100;
      return { track: t, relation, tempo: 1, bpmDiff: Math.round(bpmDiff * 10) / 10 };
    })
    .filter((m) => m.relation && Math.abs(m.bpmDiff) <= 6)
    .sort((x, y) => Math.abs(x.bpmDiff) - Math.abs(y.bpmDiff))
    .slice(0, 12);
}

/** A believable spectrogram: music energy falling with frequency, beats over time; a wall at 16 kHz for the "lossy" tracks. */
function spectrogram({ trackId }: { trackId: number }) {
  const cols = 600;
  const rows = 256;
  const rate = 44_100;
  const cut = LOSSY_SOURCE.has(trackId) ? 16_000 : null;
  const r = rng(trackId);
  const buf = new ArrayBuffer(8 + cols * rows);
  const view = new DataView(buf);
  view.setUint16(0, cols, true);
  view.setUint16(2, rows, true);
  view.setUint32(4, rate, true);
  const data = new Uint8Array(buf, 8);
  for (let row = 0; row < rows; row++) {
    const f = ((rows - 1 - row) / rows) * (rate / 2);
    for (let col = 0; col < cols; col++) {
      const intro = Math.min(1, col / 40) * Math.min(1, (cols - col) / 30);
      const beat = (col % 12 < 2 ? 18 : 0) * Math.max(0, 1 - f / 12_000);
      const breakdown = col > 330 && col < 380 ? -25 : 0;
      let db = -18 - 34 * Math.log10(1 + f / 600) + beat + breakdown + (r() - 0.5) * 10;
      db = db * intro - 120 * (1 - intro);
      if (cut && f > cut) db = -112 + (r() - 0.5) * 6;
      data[row * cols + col] = Math.max(0, Math.min(255, Math.round(((db + 120) / 120) * 255)));
    }
  }
  return buf;
}

const signal = {
  format: playing.format, sourceRate: playing.sampleRate, sourceBits: playing.bitDepth, dsdPcmRate: null, resampled: true, replayGainDb: -3.4,
  eq: true, attenuated: true, device: "Speakers (Topping E30 II)", outputRate: 48_000, outputChannels: 2, outputFormat: "F32",
  exclusive: false, dop: false, bitPerfect: false, exclusiveError: null,
};

// ---------- IPC ----------

const handlers: Record<string, (args: never) => unknown> = {
  library_status: () => ({ folders: ["D:\\Music"], trackCount: tracks.length, albumCount: albums.length, scanning: false }),
  analysis_status: () => ({ running: false, missing: 0 }),
  list_albums: () => [...albums].sort((a, b) => a.artist.localeCompare(b.artist)),
  get_album: ({ albumId }: { albumId: number }) => details.get(albumId) ?? null,
  get_track: ({ trackId }: { trackId: number }) => byId.get(trackId) ?? null,
  get_lyrics: () => ({
    plain: null,
    lines: ["City lights are fading slow", "Every window holds a glow", "We were running out of time", "Now the morning feels like mine", "", "Hold the line, hold the night", "Carry me into the light"].map((text, i) => ({ timeMs: 112_000 + i * 8_000, text })),
  }),
  player_state: () => ({ status: "playing", track: playing, index: 2, queueLen: queue.length, queueRev: 1, positionMs: 132_000, durationMs: playing.durationMs, volume: 0.8, replayGain: "album", error: null, signal, volumeFixed: false }),
  quality_status: () => ({ running: false, missing: 0 }),
  matching_tracks: matchingTracks,
  quality_spectrogram: spectrogram,
  player_get_eq: () => ({ enabled: true, preampDb: 0, autoPreamp: true, gainsDb: [4, 3.5, 2, 0.5, -1, -1, 0, 1.5, 3, 3.5] }),
  player_set_eq: () => null,
  player_devices: () => ({ devices: [{ id: "1", name: "Speakers (Topping E30 II)" }, { id: "2", name: "Headphones (Realtek)" }], defaultName: "Speakers (Topping E30 II)", selected: null }),
  player_queue: () => queue,
  playlist_tree: () => playlistTree,
  duplicates_count: () => 0,
  search_filter_options: () => ({ genres: [...new Set(tracks.map((t) => t.genre!))].sort(), formats: ["AAC", "ALAC", "FLAC", "MP3"], keys: ["8A", "9A", "10A", "11B", "5A"] }),
  search_library: search,
  recommend_local: ({ albumId }: { albumId: number | null }) => ({
    local: albums
      .filter((a) => a.id !== albumId && (genreOf(a.id) === genreOf(albumId ?? 0) || [13, 11, 17, 9, 6].includes(a.id)))
      .slice(0, 6)
      .map((album) => ({ album, reason: genreOf(album.id) === genreOf(albumId ?? 0) ? { kind: "genre", value: genreOf(album.id) } : { kind: "together", value: 3 } })),
  }),
  artist_info: () => ({ mbid: "demo", kind: "Person", country: "NL", area: "Rotterdam", begin: "2012", end: null, disambiguation: null, genres: ["electronic", "downtempo"], members: [], links: [], bio: null, image: null, fetchedAt: NOW }),
  recommend_discover: () => [
    { mbid: "a", name: "Mira Chen", comment: null, inLibrary: "Mira Chen" },
    { mbid: "b", name: "Lumen Drift", comment: null, inLibrary: null },
    { mbid: "c", name: "Static Bloom", comment: null, inLibrary: "Static Bloom" },
    { mbid: "d", name: "Oda Marlow", comment: null, inLibrary: null },
    { mbid: "e", name: "Tessellate", comment: null, inLibrary: null },
  ],
  stats_listening: listening,
  stats_library: libraryStats,
  app_setting_get: () => null,
};

mockIPC(
  (cmd, args) => {
    const h = handlers[cmd];
    if (h) return h(args as never);
    return null;
  },
  { shouldMockEvents: true },
);

// Covers: the app asks for `${key}_${size}.jpg` through the "cover" protocol.
(window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (p: string) => string } }).__TAURI_INTERNALS__.convertFileSrc = (p: string) =>
  COVERS.get(p.replace(/_[ls]\.jpg$/, "")) ?? "";

// A lively spectrum in the player bar.
let tick = 0;
setInterval(() => {
  tick++;
  const levels = Array.from({ length: 24 }, (_, i) => {
    const base = 200 - i * 6 + Math.sin(tick / 4 + i / 2) * 30 + Math.sin(tick / 1.7 + i) * 20;
    return Math.max(0, Math.min(255, Math.round(base)));
  });
  emit("player://spectrum", levels);
}, 33);

const { default: ReactDOM } = await import("react-dom/client");
await import("@fontsource-variable/inter");
await import("../styles.css");
const { default: App } = await import("../App");
const { applyTheme, loadTheme } = await import("../lib/theme");
applyTheme(loadTheme());

const albumOf: Record<string, number> = { album: 1, playing: 1, dj: 1, signal: 1, eq: 1, quality: 9, spectrogram: 9 };
const props: Parameters<typeof App>[0] =
  albumOf[shot]
    ? { initialRoute: { view: "album" as const, albumId: albumOf[shot] } }
    : shot === "search"
      ? { initialQuery: "night" }
      : shot === "stats"
        ? { initialRoute: { view: "stats" as const } }
        : {};

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<App {...props} />);

// Clicks for the shots that show an open panel or dialog.
const waitFor = async (sel: string): Promise<HTMLElement> => {
  for (let i = 0; i < 100; i++) {
    const el = document.querySelector<HTMLElement>(sel);
    if (el) return el;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`not found: ${sel}`);
};
const rowOf = async (n: number) => {
  await waitFor(".track-row");
  return document.querySelectorAll<HTMLElement>(".track-row")[n];
};
if (shot === "dj" || shot === "quality" || shot === "spectrogram") (await rowOf(2)).click();
if (shot === "spectrogram") (await waitFor(".quality-spectrum-btn")).click();
if (shot === "playing") (await waitFor(".cover-btn")).click();
if (shot === "signal") (await waitFor(".np-quality")).click();
if (shot === "eq") (await waitFor('button[aria-label="Equalizer"]')).click();
